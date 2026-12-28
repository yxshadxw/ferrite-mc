package dev.ferrite.api.item;

import io.papermc.paper.datacomponent.DataComponentBuilder;
import io.papermc.paper.datacomponent.item.ItemAttributeModifiers;
import io.papermc.paper.datacomponent.item.ResolvableProfile;
import io.papermc.paper.text.Filtered;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.function.Consumer;
import net.kyori.adventure.inventory.Book;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.format.TextDecoration;

/**
 * The values of item components, and their builders. The API declares both as interfaces whose
 * methods name the properties, so one implementation that keeps properties by name serves them all.
 */
public final class FerriteComponentValues {

    /** What properties are when nobody set them, where that is not zero, false or empty. */
    private static final Map<String, Object> DEFAULTS = Map.ofEntries(
            Map.entry("AttackRange.maxReach", 3.0f),
            Map.entry("AttackRange.maxCreativeReach", 5.0f),
            Map.entry("AttackRange.hitboxMargin", 0.3f),
            Map.entry("AttackRange.mobFactor", 1.0f),
            Map.entry("BlocksAttacks.disableCooldownScale", 1.0f),
            Map.entry("DamageReduction.horizontalBlockingAngle", 90.0f),
            Map.entry("ItemDamageFunction.threshold", 1.0f),
            Map.entry("ItemDamageFunction.factor", 1.0f),
            Map.entry("Consumable.consumeSeconds", 1.6f),
            Map.entry(
                    "Consumable.animation",
                    io.papermc.paper.datacomponent.item.consumable.ItemUseAnimation.EAT),
            Map.entry("Consumable.sound", Key.key("minecraft:entity.generic.eat")),
            Map.entry("Consumable.hasConsumeParticles", true),
            Map.entry("Equippable.equipSound", Key.key("minecraft:item.armor.equip_generic")),
            Map.entry("Equippable.shearSound", Key.key("minecraft:item.shears.snip")),
            Map.entry("Equippable.dispensable", true),
            Map.entry("Equippable.swappable", true),
            Map.entry("Equippable.damageOnHurt", true),
            Map.entry("Fireworks.flightDuration", 1),
            Map.entry("KineticWeapon.contactCooldownTicks", 10),
            Map.entry("KineticWeapon.damageMultiplier", 1.0f),
            Map.entry("LodestoneTracker.tracked", true),
            Map.entry("PiercingWeapon.dealsKnockback", true),
            Map.entry(
                    "SwingAnimation.type",
                    io.papermc.paper.datacomponent.item.SwingAnimation.Animation.WHACK),
            Map.entry("SwingAnimation.duration", 6),
            Map.entry("SignText.color", org.bukkit.DyeColor.BLACK),
            Map.entry("Tool.defaultMiningSpeed", 1.0f),
            Map.entry("Tool.damagePerBlock", 1),
            Map.entry("Tool.canDestroyBlocksInCreative", true),
            Map.entry("UseEffects.interactVibrations", true),
            Map.entry("UseEffects.speedMultiplier", 0.2f),
            Map.entry("Weapon.itemDamagePerAttack", 1));

    private FerriteComponentValues() {}

    /** A value of that type with these properties. */
    public static <T> T value(Class<T> type, Map<String, ?> properties) {
        Map<String, Object> known = new LinkedHashMap<>(properties);
        return type.cast(Proxy.newProxyInstance(
                type.getClassLoader(), new Class<?>[] {type}, new Value(type, known)));
    }

    /** A builder of that type which makes values of {@code made}. */
    public static <B> B builder(Class<B> type, Class<?> made, Map<String, ?> properties) {
        return type.cast(Proxy.newProxyInstance(
                type.getClassLoader(),
                new Class<?>[] {type},
                new Builder(type, made, new LinkedHashMap<>(properties))));
    }

    /** The properties that make up a value of that type, by name, with their types. */
    static Map<String, Method> properties(Class<?> type) {
        Map<String, Method> properties = new LinkedHashMap<>();
        for (Method method : type.getMethods()) {
            if (method.getParameterCount() == 0
                    && !java.lang.reflect.Modifier.isStatic(method.getModifiers())
                    && !method.isDefault()
                    && !Set.of("toBuilder", "styledLines", "allEffects", "computeEffectiveColor",
                                    "resolve", "dynamic", "asBook")
                            .contains(method.getName())) {
                properties.put(method.getName(), method);
            }
        }
        return properties;
    }

    private static Object unset(Class<?> owner, Method method) {
        Object known = DEFAULTS.get(owner.getSimpleName() + "." + method.getName());
        if (known != null) {
            return known;
        }
        Class<?> type = method.getReturnType();
        if (type == ResolvableProfile.SkinPatch.class) {
            return value(type, Map.of());
        }
        if (type == int.class) {
            return 0;
        }
        if (type == long.class) {
            return 0L;
        }
        if (type == float.class) {
            return 0.0f;
        }
        if (type == double.class) {
            return 0.0;
        }
        if (type == boolean.class) {
            return false;
        }
        if (type == List.class || type == Collection.class) {
            return List.of();
        }
        if (type == Set.class) {
            return Set.of();
        }
        return type == Map.class ? Map.of() : null;
    }

    private static Object plain(Object given) {
        if (given instanceof Component || !(given instanceof ComponentLike text)) {
            return given;
        }
        return text.asComponent();
    }

    private static Object callDefault(Object self, Method method, Object[] arguments) throws Throwable {
        if (!method.isDefault()) {
            throw new UnsupportedOperationException(
                    method.getDeclaringClass().getName() + "#" + method.getName() + " is not implemented");
        }
        try {
            return InvocationHandler.invokeDefault(self, method, arguments);
        } catch (InvocationTargetException wrapped) {
            throw wrapped.getCause();
        }
    }

    private record Value(Class<?> type, Map<String, Object> properties) implements InvocationHandler {

        @Override
        public Object invoke(Object self, Method method, Object[] arguments) throws Throwable {
            String name = method.getName();
            switch (name) {
                case "equals" -> {
                    return arguments[0] != null
                            && Proxy.isProxyClass(arguments[0].getClass())
                            && Proxy.getInvocationHandler(arguments[0]) instanceof Value other
                            && other.type == this.type
                            && all().equals(other.all());
                }
                case "hashCode" -> {
                    return all().hashCode();
                }
                case "toString" -> {
                    return this.type.getSimpleName() + all();
                }
                case "toBuilder" -> {
                    // The declared type is only a type variable for most of them.
                    return builder(
                            Class.forName(this.type.getName() + "$Builder", false, this.type.getClassLoader()),
                            this.type,
                            this.properties);
                }
                case "styledLines" -> {
                    List<Component> lines = new ArrayList<>();
                    for (Object line : (List<?>) get("lines")) {
                        lines.add(((Component) line)
                                .decorationIfAbsent(TextDecoration.ITALIC, TextDecoration.State.TRUE)
                                .colorIfAbsent(net.kyori.adventure.text.format.NamedTextColor.DARK_PURPLE));
                    }
                    return lines;
                }
                case "allEffects", "computeEffectiveColor" -> {
                    FerriteItemMeta potion = FerriteTypedMetas.create(org.bukkit.Material.POTION);
                    potion.component(
                            "minecraft:potion_contents",
                            FerriteComponentCodec.write("minecraft:potion_contents", self));
                    var meta = (org.bukkit.inventory.meta.PotionMeta) potion;
                    return name.equals("allEffects") ? meta.getAllEffects() : meta.computeEffectiveColor();
                }
                case "decoration" -> {
                    return ((Map<?, ?>) get("decorations")).get(arguments[0]);
                }
                case "damageToApply" -> {
                    float damage = (Float) arguments[0];
                    return damage < (Float) get("threshold")
                            ? 0
                            : (int) Math.floor((Float) get("base") + (Float) get("factor") * damage);
                }
                case "dynamic" -> {
                    return this.properties.get("uuid") == null || this.properties.get("name") == null;
                }
                case "resolve" -> {
                    var profile = new dev.ferrite.api.entity.FerritePlayerProfile(
                            (java.util.UUID) get("uuid"), (String) get("name"));
                    for (Object property : (Collection<?>) get("properties")) {
                        profile.setProperty((com.destroystokyo.paper.profile.ProfileProperty) property);
                    }
                    return CompletableFuture.completedFuture(profile);
                }
                case "asBook" -> {
                    return book();
                }
                default -> {
                    if (method.isDefault() || method.getParameterCount() != 0) {
                        return callDefault(self, method, arguments);
                    }
                    Object known = this.properties.get(name);
                    return known != null ? known : unset(this.type, method);
                }
            }
        }

        private Object get(String name) {
            Object known = this.properties.get(name);
            return known != null ? known : unset(this.type, FerriteComponentValues.properties(this.type).get(name));
        }

        private Map<String, Object> all() {
            Map<String, Object> all = new LinkedHashMap<>();
            for (String name : new java.util.TreeSet<>(FerriteComponentValues.properties(this.type).keySet())) {
                all.put(name, get(name));
            }
            return all;
        }

        private Book book() {
            List<Component> pages = new ArrayList<>();
            for (Object page : (List<?>) get("pages")) {
                Object raw = ((Filtered<?>) page).raw();
                pages.add(raw instanceof Component text ? text : Component.text(String.valueOf(raw)));
            }
            Object title = this.properties.get("title");
            return Book.book(
                    title == null
                            ? Component.empty()
                            : Component.text(String.valueOf(((Filtered<?>) title).raw())),
                    Component.text(String.valueOf(this.properties.getOrDefault("author", ""))),
                    pages);
        }
    }

    private record Builder(Class<?> type, Class<?> made, Map<String, Object> properties)
            implements InvocationHandler {

        @Override
        public Object invoke(Object self, Method method, Object[] arguments) throws Throwable {
            String name = method.getName();
            if (name.equals("build")) {
                return value(this.made, copied());
            }
            if (method.getDeclaringClass() == Object.class) {
                return switch (name) {
                    case "equals" -> self == arguments[0];
                    case "hashCode" -> System.identityHashCode(self);
                    default -> this.type.getName() + this.properties;
                };
            }
            if (method.isDefault()) {
                return callDefault(self, method, arguments);
            }
            if (name.equals("addModifier")) {
                collect("modifiers").add(value(
                        ItemAttributeModifiers.Entry.class,
                        Map.of(
                                "attribute", arguments[0],
                                "modifier", grouped(
                                        (org.bukkit.attribute.AttributeModifier) arguments[1],
                                        (org.bukkit.inventory.EquipmentSlotGroup) arguments[2]),
                                "display", arguments[3])));
            } else if (name.equals("line")) {
                List<Object> lines = new ArrayList<>((Collection<?>) this.properties.getOrDefault("lines", List.of()));
                while (lines.size() <= (Integer) arguments[0]) {
                    lines.add(Component.empty());
                }
                lines.set((Integer) arguments[0], plain(arguments[1]));
                this.properties.put("lines", lines);
            } else if (name.startsWith("add") || name.startsWith("put")) {
                add(name, arguments);
            } else {
                set(name, arguments[0]);
            }
            return self;
        }

        private static org.bukkit.attribute.AttributeModifier grouped(
                org.bukkit.attribute.AttributeModifier modifier,
                org.bukkit.inventory.EquipmentSlotGroup group) {
            return modifier.getSlotGroup() == group
                    ? modifier
                    : new org.bukkit.attribute.AttributeModifier(
                            modifier.getKey(), modifier.getAmount(), modifier.getOperation(), group);
        }

        @SuppressWarnings("unchecked")
        private void set(String name, Object given) {
            if (name.equals("skinPatch") && given instanceof Consumer<?> consumer) {
                var patch = ResolvableProfile.SkinPatch.skinPatch();
                ((Consumer<Object>) consumer).accept(patch);
                given = ((DataComponentBuilder<?>) patch).build();
            }
            String property = switch (name) {
                case "filteredTitle" -> "title";
                case "effects" -> FerriteComponentValues.properties(this.made).containsKey("effects")
                        ? "effects"
                        : "consumeEffects";
                default -> name;
            };
            if (given == null) {
                this.properties.remove(property);
            } else if (given instanceof Collection<?> many) {
                this.properties.remove(property);
                Collection<Object> kept = collect(property);
                many.forEach(one -> kept.add(plain(one)));
            } else {
                this.properties.put(property, name.equals("title") ? Filtered.of(given, null) : plain(given));
            }
        }

        /** The property that collects what a method like {@code addColor} or {@code addAll} is given. */
        private void add(String name, Object[] arguments) {
            String wanted = name.substring(3).replace("Filtered", "").toLowerCase(Locale.ROOT);
            Map<String, Method> collections = new LinkedHashMap<>();
            FerriteComponentValues.properties(this.made).forEach((property, method) -> {
                Class<?> returned = method.getReturnType();
                if (Collection.class.isAssignableFrom(returned) || returned == Map.class) {
                    collections.put(property, method);
                }
            });
            String property = collections.keySet().stream()
                    .filter(candidate -> !wanted.isEmpty()
                            && candidate.toLowerCase(Locale.ROOT).startsWith(wanted))
                    .findFirst()
                    .orElseGet(() -> collections.keySet().iterator().next());
            if (collections.get(property).getReturnType() == Map.class) {
                Map<Object, Object> map = new LinkedHashMap<>(
                        (Map<?, ?>) this.properties.getOrDefault(property, Map.of()));
                if (arguments.length == 2) {
                    map.put(arguments[0], arguments[1]);
                } else {
                    map.putAll((Map<?, ?>) arguments[0]);
                }
                this.properties.put(property, map);
                return;
            }
            Collection<?> given = arguments[0] instanceof Collection<?> many
                    ? many
                    : arguments[0] instanceof Object[] array ? Arrays.asList(array) : List.of(arguments[0]);
            boolean filtered = collections.get(property).getGenericReturnType()
                            instanceof ParameterizedType element
                    && element.getActualTypeArguments()[0].getTypeName().startsWith(Filtered.class.getName());
            Collection<Object> kept = collect(property);
            for (Object one : given) {
                Object value = plain(one);
                if (filtered) {
                    value = value instanceof Filtered<?> both
                            ? Filtered.of(plain(both.raw()), plain(both.filtered()))
                            : Filtered.of(value, null);
                }
                kept.add(value);
            }
        }

        /** The property's own, changeable collection. */
        @SuppressWarnings("unchecked")
        private Collection<Object> collect(String property) {
            Collection<?> before = (Collection<?>) this.properties.getOrDefault(property, List.of());
            boolean set = FerriteComponentValues.properties(this.made).get(property).getReturnType() == Set.class;
            Collection<Object> own = set ? new LinkedHashSet<>(before) : new ArrayList<>(before);
            this.properties.put(property, own);
            return own;
        }

        private Map<String, Object> copied() {
            Map<String, Object> copy = new LinkedHashMap<>();
            this.properties.forEach((name, value) -> copy.put(
                    name,
                    switch (value) {
                        case List<?> list -> List.copyOf(list);
                        case Set<?> set -> java.util.Collections.unmodifiableSet(new LinkedHashSet<>(set));
                        case Map<?, ?> map -> java.util.Collections.unmodifiableMap(new LinkedHashMap<>(map));
                        default -> value;
                    }));
            return copy;
        }
    }
}
