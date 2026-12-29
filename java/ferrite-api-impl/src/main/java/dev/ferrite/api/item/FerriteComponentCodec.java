package dev.ferrite.api.item;

import static dev.ferrite.api.item.FerriteItemTree.flag;
import static dev.ferrite.api.item.FerriteItemTree.integer;
import static dev.ferrite.api.item.FerriteItemTree.list;
import static dev.ferrite.api.item.FerriteItemTree.map;
import static dev.ferrite.api.item.FerriteItemTree.string;

import com.destroystokyo.paper.profile.ProfileProperty;
import com.google.gson.JsonElement;
import dev.ferrite.api.registry.FerriteKeySet;
import dev.ferrite.api.registry.VanillaData;
import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.BannerPatternLayers;
import io.papermc.paper.datacomponent.item.BlockItemDataProperties;
import io.papermc.paper.datacomponent.item.BundleContents;
import io.papermc.paper.datacomponent.item.ChargedProjectiles;
import io.papermc.paper.datacomponent.item.DyedItemColor;
import io.papermc.paper.datacomponent.item.ItemAdventurePredicate;
import io.papermc.paper.datacomponent.item.ItemArmorTrim;
import io.papermc.paper.datacomponent.item.ItemAttributeModifiers;
import io.papermc.paper.datacomponent.item.ItemContainerContents;
import io.papermc.paper.datacomponent.item.ItemEnchantments;
import io.papermc.paper.datacomponent.item.ItemLore;
import io.papermc.paper.datacomponent.item.JukeboxPlayable;
import io.papermc.paper.datacomponent.item.LodestoneTracker;
import io.papermc.paper.datacomponent.item.MapDecorations;
import io.papermc.paper.datacomponent.item.MapId;
import io.papermc.paper.datacomponent.item.OminousBottleAmplifier;
import io.papermc.paper.datacomponent.item.SulfurCubeContent;
import io.papermc.paper.datacomponent.item.SuspiciousStewEffects;
import io.papermc.paper.datacomponent.item.attribute.AttributeModifierDisplay;
import io.papermc.paper.datacomponent.item.UseRemainder;
import io.papermc.paper.datacomponent.item.consumable.ConsumeEffect;
import io.papermc.paper.potion.SuspiciousEffectEntry;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.set.RegistryKeySet;
import io.papermc.paper.registry.tag.Tag;
import io.papermc.paper.registry.tag.TagKey;
import io.papermc.paper.text.Filtered;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.util.TriState;
import org.bukkit.Bukkit;
import org.bukkit.Color;
import org.bukkit.FireworkEffect;
import org.bukkit.Keyed;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.banner.PatternType;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ItemType;
import org.bukkit.inventory.meta.trim.ArmorTrim;
import org.bukkit.inventory.meta.trim.TrimMaterial;
import org.bukkit.inventory.meta.trim.TrimPattern;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/**
 * Turns the values of item components into the plain form items are saved in and back. What a
 * component holds is read from the declarations of the API; only where the saved form differs from
 * a map of those properties is it written out here.
 */
public final class FerriteComponentCodec {

    /** Properties whose saved name is not their own in snake case. */
    private static final Map<String, String> SAVED_NAMES = Map.ofEntries(
            Map.entry("BlocksAttacks.disableSound", "disabled_sound"),
            Map.entry("Consumable.consumeEffects", "on_consume_effects"),
            Map.entry("Fireworks.effects", "explosions"),
            Map.entry("ItemDamageFunction.threshold", "threshold"),
            Map.entry("PotionContents.customEffects", "custom_effects"),
            Map.entry("Repairable.types", "items"),
            Map.entry("ResolvableProfile.uuid", "id"),
            Map.entry("SeededContainerLoot.lootTable", "loot_table"),
            Map.entry("SignText.lines", "messages"),
            Map.entry("SkinPatch.body", "texture"),
            Map.entry("ApplyStatusEffects.probability", "probability"),
            Map.entry("RemoveStatusEffects.removeEffects", "effects"),
            Map.entry("TeleportRandomly.directionalParticles", "directional_particles"));

    /** Constants whose saved name is not their own in lower case. */
    private static final Map<String, String> SAVED_CONSTANTS = Map.of(
            "Type.BLACK_AND_WHITE", "white_splotched",
            "Type.SALT_AND_PEPPER", "salt",
            "Type.THE_KILLER_BUNNY", "evil",
            "Variant.RED", "red_blue",
            "Variant.CYAN", "yellow_blue");

    private static final Map<String, Class<?>> CONSUME_EFFECTS = Map.of(
            "minecraft:apply_effects", ConsumeEffect.ApplyStatusEffects.class,
            "minecraft:remove_effects", ConsumeEffect.RemoveStatusEffects.class,
            "minecraft:clear_all_effects", ConsumeEffect.ClearAllStatusEffects.class,
            "minecraft:play_sound", ConsumeEffect.PlaySound.class,
            "minecraft:teleport_randomly", ConsumeEffect.TeleportRandomly.class);

    /** Values that are saved as their only property itself. */
    private static final Set<Class<?>> INLINE = Set.of(
            BannerPatternLayers.class,
            BundleContents.class,
            ChargedProjectiles.class,
            ItemAdventurePredicate.class,
            ItemAttributeModifiers.class,
            ItemLore.class,
            JukeboxPlayable.class,
            SuspiciousStewEffects.class,
            UseRemainder.class);

    private FerriteComponentCodec() {}

    /** What the values of each component are. Apart, so that it is filled when first needed. */
    private static final class Declared {

        static final Map<String, Type> COMPONENTS = new HashMap<>();
        static final Map<Class<?>, RegistryKey<?>> REGISTRIES = new HashMap<>();

        static {
            try {
                for (Field field : DataComponentTypes.class.getFields()) {
                    if (field.getGenericType() instanceof ParameterizedType valued
                            && field.get(null) instanceof DataComponentType type) {
                        COMPONENTS.put(type.key().asString(), valued.getActualTypeArguments()[0]);
                    }
                }
                for (Field field : RegistryKey.class.getFields()) {
                    if (field.getGenericType() instanceof ParameterizedType key
                            && field.get(null) instanceof RegistryKey<?> registry) {
                        REGISTRIES.putIfAbsent(raw(key.getActualTypeArguments()[0]), registry);
                    }
                }
            } catch (IllegalAccessException impossible) {
                throw new IllegalStateException(impossible);
            }
        }
    }

    /** Whether the API has a type for the values of that component. */
    public static boolean knows(String component) {
        return Declared.COMPONENTS.containsKey(component);
    }

    public static Object write(String component, Object value) {
        return write(declared(component), value);
    }

    public static Object read(String component, Object tree) {
        return tree == null ? null : read(declared(component), tree);
    }

    /** Whether every item of that material has the component from the start. */
    public static boolean hasPrototype(Material material, String component) {
        return saved(material, component) != null;
    }

    /** What every item of that material has for the component; {@code null} for nothing. */
    public static Object prototype(Material material, String component) {
        JsonElement saved = saved(material, component);
        return saved == null ? null : read(component, FerriteItemTree.fromJson(saved));
    }

    private static JsonElement saved(Material material, String component) {
        return material.isLegacy() || !component.startsWith("minecraft:")
                ? null
                : VanillaData.get()
                        .itemComponent(
                                material.getKey().getKey(), component.substring("minecraft:".length()));
    }

    private static Type declared(String component) {
        Type type = Declared.COMPONENTS.get(component);
        if (type == null) {
            throw new IllegalArgumentException("the API has no value for the component " + component);
        }
        return type;
    }

    private static Class<?> raw(Type type) {
        return switch (type) {
            case Class<?> known -> known;
            case ParameterizedType generic -> (Class<?>) generic.getRawType();
            default -> Object.class;
        };
    }

    private static Type element(Type type, int index) {
        return ((ParameterizedType) type).getActualTypeArguments()[index];
    }

    /** The saved form of a value the API declares as {@code declared}; {@code null} for none. */
    public static Object write(Type declared, Object value) {
        Class<?> type = raw(declared);
        return switch (value) {
            case null -> null;
            case Boolean flag -> (byte) (flag ? 1 : 0);
            case Number number -> number;
            case String text -> text;
            case Component text -> FerriteItemTree.fromText(text);
            case ItemStack item -> FerriteItemNbt.itemTree(item);
            case Color color -> color.asRGB();
            case UUID id -> FerriteItemTree.fromUuid(id);
            case TriState state -> state == TriState.NOT_SET ? null : (byte) (state == TriState.TRUE ? 1 : 0);
            case FireworkEffect effect -> FerriteTypedMetas.explosion(effect);
            case PotionEffect effect -> FerriteTypedMetas.tree(List.of(effect)).getFirst();
            case Pattern pattern -> Map.of(
                    "pattern", id(pattern.getPattern()),
                    "color", constant(pattern.getColor()));
            case ProfileProperty property -> {
                Map<String, Object> tree = new LinkedHashMap<>();
                tree.put("name", property.getName());
                tree.put("value", property.getValue());
                if (property.getSignature() != null) {
                    tree.put("signature", property.getSignature());
                }
                yield tree;
            }
            case SuspiciousEffectEntry effect -> Map.of(
                    "id", effect.effect().getKey().toString(), "duration", effect.duration());
            case Filtered<?> text -> {
                Map<String, Object> tree = new LinkedHashMap<>();
                tree.put("raw", write(Object.class, text.raw()));
                if (text.filtered() != null) {
                    tree.put("filtered", write(Object.class, text.filtered()));
                }
                yield tree;
            }
            case io.papermc.paper.item.MapPostProcessing after -> after.ordinal();
            case org.bukkit.inventory.EquipmentSlot slot -> switch (slot) {
                case HAND -> "mainhand";
                case OFF_HAND -> "offhand";
                default -> constant(slot);
            };
            case org.bukkit.profile.PlayerTextures.SkinModel model ->
                    model == org.bukkit.profile.PlayerTextures.SkinModel.SLIM ? "slim" : "wide";
            case Tag<?> tag -> "#" + tag.tagKey().key().asString();
            case RegistryKeySet<?> keys -> {
                List<Object> ids = new ArrayList<>();
                for (TypedKey<?> key : keys.values()) {
                    ids.add(key.key().asString());
                }
                yield ids;
            }
            case Collection<?> many -> {
                List<Object> trees = new ArrayList<>();
                Type element = element(declared, 0);
                many.forEach(one -> trees.add(write(element, one)));
                yield trees;
            }
            case Enum<?> constant when !(value instanceof Keyed) -> constant(constant);
            case Keyed keyed -> id(keyed);
            case Key key -> key.asString();
            default -> writeProperties(type, value);
        };
    }

    private static String constant(Enum<?> constant) {
        String own = constant.getDeclaringClass().getSimpleName() + "." + constant.name();
        return SAVED_CONSTANTS.getOrDefault(own, constant.name().toLowerCase(Locale.ROOT));
    }

    private static String id(Keyed keyed) {
        return keyed.getKey().toString();
    }

    private static Object writeProperties(Class<?> type, Object value) {
        switch (value) {
            case DyedItemColor color -> {
                return color.color().asRGB();
            }
            case MapId map -> {
                return map.id();
            }
            case OminousBottleAmplifier bottle -> {
                return bottle.amplifier();
            }
            case SulfurCubeContent cube -> {
                return FerriteItemNbt.itemTree(cube.absorbedItem());
            }
            case ItemContainerContents container -> {
                List<Object> slots = new ArrayList<>();
                for (int slot = 0; slot < container.contents().size(); slot++) {
                    ItemStack item = container.contents().get(slot);
                    if (item != null && !item.isEmpty()) {
                        slots.add(Map.of("slot", slot, "item", FerriteItemNbt.itemTree(item)));
                    }
                }
                return slots;
            }
            case ItemArmorTrim trim -> {
                return Map.of(
                        "material", id(trim.armorTrim().getMaterial()),
                        "pattern", id(trim.armorTrim().getPattern()));
            }
            case ItemEnchantments enchantments -> {
                Map<String, Object> levels = new LinkedHashMap<>();
                enchantments.enchantments().forEach((enchantment, level) -> levels.put(id(enchantment), level));
                return levels;
            }
            case MapDecorations decorations -> {
                Map<String, Object> trees = new LinkedHashMap<>();
                decorations.decorations().forEach((name, decoration) -> trees.put(
                        name, writeProperties(MapDecorations.DecorationEntry.class, decoration)));
                return trees;
            }
            case ItemAttributeModifiers.Entry entry -> {
                Map<String, Object> tree = new LinkedHashMap<>();
                tree.put("type", id(entry.attribute()));
                tree.put("id", id(entry.modifier()));
                tree.put("amount", entry.modifier().getAmount());
                tree.put(
                        "operation",
                        switch (entry.modifier().getOperation()) {
                            case ADD_NUMBER -> "add_value";
                            case ADD_SCALAR -> "add_multiplied_base";
                            case MULTIPLY_SCALAR_1 -> "add_multiplied_total";
                        });
                tree.put("slot", entry.modifier().getSlotGroup().toString());
                if (entry.display() instanceof AttributeModifierDisplay.Hidden) {
                    tree.put("display", Map.of("type", "hidden"));
                } else if (entry.display() instanceof AttributeModifierDisplay.OverrideText other) {
                    tree.put("display", Map.of("type", "override", "value", FerriteItemTree.fromText(other.text())));
                }
                return tree;
            }
            case BlockItemDataProperties properties -> {
                return FerriteBlockItemData.properties(properties);
            }
            case LodestoneTracker tracker -> {
                Map<String, Object> tree = new LinkedHashMap<>();
                Location target = tracker.location();
                if (target != null) {
                    tree.put("target", Map.of(
                            "dimension", target.getWorld().getKey().toString(),
                            "pos", new int[] {target.getBlockX(), target.getBlockY(), target.getBlockZ()}));
                }
                tree.put("tracked", (byte) (tracker.tracked() ? 1 : 0));
                return tree;
            }
            default -> {}
        }
        if (INLINE.contains(type)) {
            try {
                Method only = FerriteComponentValues.properties(type).values().iterator().next();
                return write(only.getGenericReturnType(), only.invoke(value));
            } catch (ReflectiveOperationException broken) {
                throw new IllegalArgumentException("cannot read " + type.getSimpleName(), broken);
            }
        }
        Map<String, Object> tree = new LinkedHashMap<>();
        if (value instanceof ConsumeEffect) {
            CONSUME_EFFECTS.forEach((id, effect) -> {
                if (effect.isInstance(value)) {
                    tree.put("type", id);
                }
            });
        }
        Class<?> shape = value instanceof ConsumeEffect
                ? CONSUME_EFFECTS.get(String.valueOf(tree.get("type")))
                : type;
        FerriteComponentValues.properties(shape).forEach((name, property) -> {
            try {
                Object part = property.invoke(value);
                Object saved = part instanceof ItemType item
                        ? Map.of("id", item.getKey().toString())
                        : write(property.getGenericReturnType(), part);
                if (name.equals("skinPatch")) {
                    tree.putAll(map(saved));
                } else if (saved != null) {
                    tree.put(savedName(shape, name), saved);
                }
            } catch (ReflectiveOperationException broken) {
                throw new IllegalArgumentException(
                        "cannot read " + shape.getSimpleName() + "#" + name, broken);
            }
        });
        return tree;
    }

    private static String savedName(Class<?> type, String property) {
        String known = SAVED_NAMES.get(type.getSimpleName() + "." + property);
        return known != null ? known : property.replaceAll("([A-Z])", "_$1").toLowerCase(Locale.ROOT);
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    /** The value whose saved form is {@code tree}. */
    public static Object read(Type declared, Object tree) {
        Class<?> type = raw(declared);
        if (type == int.class || type == Integer.class) {
            return integer(tree, 0);
        }
        if (type == long.class || type == Long.class) {
            return tree instanceof Number number ? number.longValue() : 0L;
        }
        if (type == float.class || type == Float.class) {
            return tree instanceof Number number ? number.floatValue() : 0.0f;
        }
        if (type == double.class || type == Double.class) {
            return tree instanceof Number number ? number.doubleValue() : 0.0;
        }
        if (type == boolean.class || type == Boolean.class) {
            return flag(tree, false);
        }
        if (type == String.class) {
            return string(FerriteItemTree.raw(tree));
        }
        if (type == Component.class) {
            return FerriteItemTree.toText(tree);
        }
        if (type == ItemStack.class) {
            return FerriteItemNbt.treeItem(tree);
        }
        if (type == Color.class) {
            return Color.fromRGB(integer(tree, 0) & 0xffffff);
        }
        if (type == UUID.class) {
            return FerriteItemTree.toUuid(tree);
        }
        if (type == TriState.class) {
            return TriState.byBoolean(flag(tree, false));
        }
        if (type == FireworkEffect.class) {
            return FerriteTypedMetas.explosion(tree);
        }
        if (type == PotionEffect.class) {
            return FerriteTypedMetas.effects(List.of(tree)).stream().findFirst().orElse(null);
        }
        if (type == Pattern.class) {
            PatternType shape = (PatternType) keyed(PatternType.class, map(tree).get("pattern"));
            return shape == null ? null : new Pattern(FerriteTypedMetas.dye(map(tree).get("color")), shape);
        }
        if (type == ProfileProperty.class) {
            Map<String, Object> property = map(tree);
            return new ProfileProperty(
                    String.valueOf(property.get("name")),
                    String.valueOf(property.get("value")),
                    string(property.get("signature")));
        }
        if (type == SuspiciousEffectEntry.class) {
            PotionEffectType effect = (PotionEffectType) keyed(PotionEffectType.class, map(tree).get("id"));
            return effect == null
                    ? null
                    : SuspiciousEffectEntry.create(effect, integer(map(tree).get("duration"), 160));
        }
        if (type == Filtered.class) {
            Type text = element(declared, 0);
            Object filtered = map(tree).get("filtered");
            return Filtered.of(
                    read(text, FerriteItemTree.raw(tree)), filtered == null ? null : read(text, filtered));
        }
        if (type == io.papermc.paper.item.MapPostProcessing.class) {
            var all = io.papermc.paper.item.MapPostProcessing.values();
            return all[Math.floorMod(integer(tree, 0), all.length)];
        }
        if (type == org.bukkit.inventory.EquipmentSlot.class) {
            return switch (String.valueOf(tree)) {
                case "mainhand" -> org.bukkit.inventory.EquipmentSlot.HAND;
                case "offhand" -> org.bukkit.inventory.EquipmentSlot.OFF_HAND;
                default -> constant((Class) type, tree);
            };
        }
        if (type == org.bukkit.profile.PlayerTextures.SkinModel.class) {
            return "slim".equals(tree)
                    ? org.bukkit.profile.PlayerTextures.SkinModel.SLIM
                    : org.bukkit.profile.PlayerTextures.SkinModel.CLASSIC;
        }
        if (type == RegistryKeySet.class) {
            return keys(raw(element(declared, 0)), tree);
        }
        if (Collection.class.isAssignableFrom(type)) {
            List<Object> read = new ArrayList<>();
            Collection<?> trees = tree instanceof Collection<?> many ? many : List.of(tree);
            for (Object one : trees) {
                Object value = read(element(declared, 0), one);
                if (value != null) {
                    read.add(value);
                }
            }
            return type == Set.class ? new java.util.LinkedHashSet<>(read) : read;
        }
        if (Keyed.class.isAssignableFrom(type)) {
            Object known = keyed(type, type == ItemType.class ? idOf(tree) : tree);
            return known != null || !type.isEnum() ? known : constant((Class) type, tree);
        }
        if (type.isEnum()) {
            return constant((Class) type, tree);
        }
        if (type == Key.class) {
            return tree instanceof String id ? Key.key(id) : null;
        }
        if (type == ConsumeEffect.class) {
            Class<?> effect = CONSUME_EFFECTS.get(String.valueOf(map(tree).get("type")));
            return effect == null ? null : readProperties(effect, map(tree));
        }
        return readValue(type, tree);
    }

    private static Object idOf(Object tree) {
        return tree instanceof Map<?, ?> item ? item.get("id") : tree;
    }

    private static <E extends Enum<E>> E constant(Class<E> type, Object tree) {
        String name = String.valueOf(tree).replace("minecraft:", "");
        for (E constant : type.getEnumConstants()) {
            if (constant(constant).equals(name)) {
                return constant;
            }
        }
        return null;
    }

    private static Object keyed(Class<?> type, Object id) {
        RegistryKey<?> registry = Declared.REGISTRIES.get(type);
        NamespacedKey key = id instanceof String text ? NamespacedKey.fromString(text) : null;
        return registry == null || key == null
                ? null
                : RegistryAccess.registryAccess().getRegistry((RegistryKey<? extends Keyed>) registry).get(key);
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static RegistryKeySet<?> keys(Class<?> type, Object tree) {
        RegistryKey registry = Declared.REGISTRIES.get(type);
        if (tree instanceof String text && text.startsWith("#")) {
            Registry<?> entries = RegistryAccess.registryAccess().getRegistry(registry);
            return entries.getTag(TagKey.create(registry, Key.key(text.substring(1))));
        }
        List<String> ids = new ArrayList<>();
        (tree instanceof String one ? List.of(one) : list(tree)).forEach(id -> ids.add(String.valueOf(id)));
        return new FerriteKeySet<>(registry, ids);
    }

    private static Object readValue(Class<?> type, Object tree) {
        if (type == DyedItemColor.class) {
            return FerriteComponentValues.value(
                    type, Map.of("color", Color.fromRGB(integer(tree, 0) & 0xffffff)));
        }
        if (type == MapId.class) {
            return FerriteComponentValues.value(type, Map.of("id", integer(tree, 0)));
        }
        if (type == OminousBottleAmplifier.class) {
            return FerriteComponentValues.value(type, Map.of("amplifier", integer(tree, 0)));
        }
        if (type == ItemContainerContents.class) {
            List<ItemStack> contents = new ArrayList<>();
            for (Object one : list(tree)) {
                int slot = integer(map(one).get("slot"), 0);
                while (contents.size() <= slot) {
                    contents.add(ItemStack.empty());
                }
                contents.set(slot, FerriteItemNbt.treeItem(map(one).get("item")));
            }
            return FerriteComponentValues.value(type, Map.of("contents", contents));
        }
        if (type == SulfurCubeContent.class) {
            return FerriteComponentValues.value(type, Map.of("absorbedItem", FerriteItemNbt.treeItem(tree)));
        }
        if (type == ItemArmorTrim.class) {
            TrimMaterial material = (TrimMaterial) keyed(TrimMaterial.class, map(tree).get("material"));
            TrimPattern pattern = (TrimPattern) keyed(TrimPattern.class, map(tree).get("pattern"));
            return material == null || pattern == null
                    ? null
                    : FerriteComponentValues.value(type, Map.of("armorTrim", new ArmorTrim(material, pattern)));
        }
        if (type == ItemEnchantments.class) {
            Map<Object, Object> levels = new LinkedHashMap<>();
            map(tree).forEach((id, level) -> {
                Object enchantment = keyed(Enchantment.class, id);
                if (enchantment != null) {
                    levels.put(enchantment, integer(level, 1));
                }
            });
            return FerriteComponentValues.value(type, Map.of("enchantments", levels));
        }
        if (type == MapDecorations.class) {
            Map<Object, Object> decorations = new LinkedHashMap<>();
            map(tree).forEach((name, one) ->
                    decorations.put(name, readProperties(MapDecorations.DecorationEntry.class, map(one))));
            return FerriteComponentValues.value(type, Map.of("decorations", decorations));
        }
        if (type == ItemAttributeModifiers.Entry.class) {
            return modifier(map(tree));
        }
        if (type == BlockItemDataProperties.class) {
            return new FerriteBlockItemData(map(tree));
        }
        if (type == LodestoneTracker.class) {
            Map<String, Object> properties = new HashMap<>();
            properties.put("tracked", flag(map(tree).get("tracked"), true));
            Map<String, Object> target = map(map(tree).get("target"));
            NamespacedKey dimension =
                    target.get("dimension") instanceof String id ? NamespacedKey.fromString(id) : null;
            var world = dimension == null ? null : Bukkit.getWorld(dimension);
            if (world != null && target.get("pos") instanceof int[] pos && pos.length == 3) {
                properties.put("location", new Location(world, pos[0], pos[1], pos[2]));
            }
            return FerriteComponentValues.value(type, properties);
        }
        Map<String, Method> properties = FerriteComponentValues.properties(type);
        if (INLINE.contains(type)) {
            var only = properties.entrySet().iterator().next();
            return FerriteComponentValues.value(
                    type, Map.of(only.getKey(), read(only.getValue().getGenericReturnType(), tree)));
        }
        return readProperties(type, map(tree));
    }

    private static Object modifier(Map<String, Object> tree) {
        Attribute attribute = (Attribute) keyed(Attribute.class, tree.get("type"));
        EquipmentSlotGroup slot = EquipmentSlotGroup.getByName(String.valueOf(tree.getOrDefault("slot", "any")));
        if (attribute == null || !(tree.get("id") instanceof String id)) {
            return null;
        }
        Map<String, Object> shown = map(tree.get("display"));
        AttributeModifier modifier = new AttributeModifier(
                NamespacedKey.fromString(id),
                tree.get("amount") instanceof Number amount ? amount.doubleValue() : 0.0,
                switch (String.valueOf(tree.get("operation"))) {
                    case "add_multiplied_base" -> AttributeModifier.Operation.ADD_SCALAR;
                    case "add_multiplied_total" -> AttributeModifier.Operation.MULTIPLY_SCALAR_1;
                    default -> AttributeModifier.Operation.ADD_NUMBER;
                },
                slot == null ? EquipmentSlotGroup.ANY : slot);
        AttributeModifierDisplay display =
                switch (String.valueOf(shown.get("type")).replace("minecraft:", "")) {
                    case "hidden" -> AttributeModifierDisplay.hidden();
                    case "override" -> AttributeModifierDisplay.override(FerriteItemTree.toText(shown.get("value")));
                    default -> AttributeModifierDisplay.reset();
                };
        return FerriteComponentValues.value(
                ItemAttributeModifiers.Entry.class,
                Map.of("attribute", attribute, "modifier", modifier, "display", display));
    }

    private static Object readProperties(Class<?> type, Map<String, Object> tree) {
        Map<String, Object> values = new HashMap<>();
        FerriteComponentValues.properties(type).forEach((name, property) -> {
            Object saved = name.equals("skinPatch") ? tree : tree.get(savedName(type, name));
            Object value = saved == null ? null : read(property.getGenericReturnType(), saved);
            if (value != null) {
                values.put(name, value);
            }
        });
        return FerriteComponentValues.value(type, values);
    }
}
