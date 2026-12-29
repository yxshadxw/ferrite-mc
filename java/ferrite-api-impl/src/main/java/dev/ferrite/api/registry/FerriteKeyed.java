package dev.ferrite.api.registry;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Supplier;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.GameEvent;
import org.bukkit.Keyed;
import org.bukkit.MusicInstrument;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.Sound;
import org.bukkit.generator.structure.Structure;
import org.bukkit.generator.structure.StructureType;

/**
 * The registries whose entries are little more than their name: variants, patterns, professions and
 * the like. What such an entry tells beyond that comes from its file in the generated data.
 */
public final class FerriteKeyed {

    private FerriteKeyed() {}

    /** Where the entries of a registry are listed, and what they are. */
    private record Source(Class<?> type, boolean files) {}

    private static final Map<String, Source> SOURCES = Map.ofEntries(
            listed("game_event", GameEvent.class),
            listed("game_rule", org.bukkit.GameRule.class),
            listed("worldgen/structure_type", StructureType.class),
            listed("villager_profession", org.bukkit.entity.Villager.Profession.class),
            listed("villager_type", org.bukkit.entity.Villager.Type.class),
            listed("map_decoration_type", org.bukkit.map.MapCursor.Type.class),
            listed("fluid", org.bukkit.Fluid.class),
            listed("particle_type", org.bukkit.Particle.class),
            listed("potion", org.bukkit.potion.PotionType.class),
            files("worldgen/structure", Structure.class),
            files("trim_material", org.bukkit.inventory.meta.trim.TrimMaterial.class),
            files("trim_pattern", org.bukkit.inventory.meta.trim.TrimPattern.class),
            files("wolf_variant", org.bukkit.entity.Wolf.Variant.class),
            files("wolf_sound_variant", org.bukkit.entity.Wolf.SoundVariant.class),
            files("banner_pattern", org.bukkit.block.banner.PatternType.class),
            files("decorated_pot_pattern", io.papermc.paper.block.pot.PotPatternType.class),
            files("painting_variant", org.bukkit.Art.class),
            files("instrument", MusicInstrument.class),
            files("cat_variant", org.bukkit.entity.Cat.Type.class),
            files("cat_sound_variant", org.bukkit.entity.Cat.SoundVariant.class),
            files("frog_variant", org.bukkit.entity.Frog.Variant.class),
            files("chicken_variant", org.bukkit.entity.Chicken.Variant.class),
            files("chicken_sound_variant", org.bukkit.entity.Chicken.SoundVariant.class),
            files("cow_variant", org.bukkit.entity.Cow.Variant.class),
            files("cow_sound_variant", org.bukkit.entity.Cow.SoundVariant.class),
            files("pig_variant", org.bukkit.entity.Pig.Variant.class),
            files("pig_sound_variant", org.bukkit.entity.Pig.SoundVariant.class),
            files("zombie_nautilus_variant", org.bukkit.entity.ZombieNautilus.Variant.class),
            files("sulfur_cube_archetype", org.bukkit.entity.SulfurCube.Archetype.class),
            files("dialog", io.papermc.paper.dialog.Dialog.class));

    private static Map.Entry<String, Source> listed(String name, Class<?> type) {
        return Map.entry(name, new Source(type, false));
    }

    private static Map.Entry<String, Source> files(String name, Class<?> type) {
        return Map.entry(name, new Source(type, true));
    }

    /** The registry of that name, or {@code null} when its entries are not of this simple kind. */
    public static Registry<?> build(VanillaData data, String name) {
        if (name.equals("memory_module_type")) {
            Map<NamespacedKey, Supplier<Keyed>> memories = new LinkedHashMap<>();
            for (var memory : org.bukkit.entity.memory.MemoryKey.values()) {
                memories.put(memory.getKey(), () -> memory);
            }
            return new FerriteRegistry<>(name, memories);
        }
        Source source = SOURCES.get(name);
        if (source == null) {
            return null;
        }
        Map<String, JsonObject> details = source.files() ? data.directory(name) : Map.of();
        Collection<String> ids = source.files()
                ? details.keySet()
                : data.registry("minecraft:" + name).keySet();
        Map<NamespacedKey, Supplier<Keyed>> entries = new LinkedHashMap<>();
        for (String id : ids) {
            NamespacedKey key = NamespacedKey.fromString(id);
            int ordinal = entries.size();
            JsonObject detail = details.getOrDefault(id, new JsonObject());
            entries.put(key, () -> create(source.type(), key, ordinal, detail));
        }
        return new FerriteRegistry<>(name, entries);
    }

    private static Keyed create(Class<?> type, NamespacedKey key, int ordinal, JsonObject detail) {
        if (type.isEnum()) {
            for (Object constant : type.getEnumConstants()) {
                if (key.equals(keyOf(constant))) {
                    return (Keyed) constant;
                }
            }
            return null;
        }
        if (type == org.bukkit.GameRule.class) {
            return FerriteGameRule.of(key);
        }
        if (type == GameEvent.class) {
            return new Event(key);
        }
        if (type == StructureType.class) {
            return new Kind(key);
        }
        if (type == Structure.class) {
            return new Built(key, NamespacedKey.fromString(detail.get("type").getAsString()));
        }
        if (type == MusicInstrument.class) {
            return new Instrument(key, detail);
        }
        return (Keyed) Proxy.newProxyInstance(
                type.getClassLoader(), new Class<?>[] {type}, new Named(type, key, ordinal, detail));
    }

    private static NamespacedKey keyOf(Object constant) {
        try {
            return ((Keyed) constant).getKey();
        } catch (IllegalArgumentException | IllegalStateException keyless) {
            return null;
        }
    }

    private static Component text(JsonObject detail, String name) {
        JsonElement text = detail.get(name);
        return text == null
                ? Component.empty()
                : GsonComponentSerializer.gson().deserializeFromTree(text);
    }

    private static String translation(JsonObject detail, NamespacedKey key) {
        JsonElement text = detail.get("description");
        return text instanceof JsonObject object && object.has("translate")
                ? object.get("translate").getAsString()
                : key.toString();
    }

    /** Answers for an entry of an interface type. */
    private record Named(Class<?> type, NamespacedKey key, int ordinal, JsonObject detail)
            implements InvocationHandler {

        @Override
        public Object invoke(Object self, Method method, Object[] arguments) throws Throwable {
            return switch (method.getName()) {
                case "getKey", "key" -> this.key;
                case "name" -> name();
                case "toString" -> name();
                case "ordinal", "getId" -> this.ordinal;
                case "getValue" -> (byte) this.ordinal;
                case "hashCode" -> this.key.hashCode();
                case "equals" -> self == arguments[0];
                case "compareTo" -> Integer.compare(this.ordinal, other(arguments[0]));
                case "getTranslationKey" -> translation(this.detail, this.key);
                case "translationKey" ->
                    this.type == org.bukkit.entity.Villager.Profession.class
                            ? "entity.minecraft.villager." + this.key.getKey()
                            : translation(this.detail, this.key);
                case "description", "title", "author" -> text(this.detail, method.getName());
                case "getIdentifier" -> this.key.getKey();
                case "getBlockWidth" -> this.detail.get("width").getAsInt();
                case "getBlockHeight" -> this.detail.get("height").getAsInt();
                case "assetId" -> Key.key(this.detail.get("asset_id").getAsString());
                default -> {
                    if (!method.isDefault()) {
                        throw new UnsupportedOperationException(
                                this.type.getName() + "#" + method.getName() + " is not implemented");
                    }
                    try {
                        yield InvocationHandler.invokeDefault(self, method, arguments);
                    } catch (InvocationTargetException wrapped) {
                        throw wrapped.getCause();
                    }
                }
            };
        }

        private String name() {
            return this.key.getNamespace().equals(NamespacedKey.MINECRAFT)
                    ? this.key.getKey().toUpperCase(Locale.ROOT)
                    : this.key.toString();
        }

        private static int other(Object entry) {
            return ((Named) Proxy.getInvocationHandler(entry)).ordinal;
        }
    }

    private static final class Event extends GameEvent {
        private static final List<List<String>> FREQUENCIES = List.of(
                List.of("step", "swim", "flap"),
                List.of("projectile_land", "hit_ground", "splash"),
                List.of("item_interact_finish", "projectile_shoot", "instrument_play"),
                List.of("entity_action", "elytra_glide", "unequip"),
                List.of("entity_dismount", "equip"),
                List.of("entity_mount", "entity_interact", "shear"),
                List.of("entity_damage"),
                List.of("drink", "eat"),
                List.of("container_close", "block_close", "block_deactivate", "block_detach"),
                List.of("container_open", "block_open", "block_activate", "block_attach", "prime_fuse",
                        "note_block_play"),
                List.of("block_change"),
                List.of("block_destroy", "fluid_pickup"),
                List.of("block_place", "fluid_place"),
                List.of("entity_place", "lightning_strike", "teleport"),
                List.of("entity_die", "explode"));

        private final NamespacedKey key;

        Event(NamespacedKey key) {
            this.key = key;
        }

        @Override
        public NamespacedKey getKey() {
            return this.key;
        }

        @Override
        public int getRange() {
            return switch (this.key.getKey()) {
                case "jukebox_play", "jukebox_stop_play" -> 10;
                case "shriek" -> 32;
                default -> 16;
            };
        }

        @Override
        public int getVibrationLevel() {
            String name = this.key.getKey();
            if (name.startsWith("resonate_")) {
                return Integer.parseInt(name.substring("resonate_".length()));
            }
            for (int index = 0; index < FREQUENCIES.size(); index++) {
                if (FREQUENCIES.get(index).contains(name)) {
                    return index + 1;
                }
            }
            return 0;
        }

        @Override
        public String toString() {
            return "GameEvent[" + this.key + "]";
        }
    }

    private static final class Kind extends StructureType {
        private final NamespacedKey key;

        Kind(NamespacedKey key) {
            this.key = key;
        }

        @Override
        public NamespacedKey getKey() {
            return this.key;
        }
    }

    private static final class Built extends Structure {
        private final NamespacedKey key;
        private final NamespacedKey type;

        Built(NamespacedKey key, NamespacedKey type) {
            this.key = key;
            this.type = type;
        }

        @Override
        public NamespacedKey getKey() {
            return this.key;
        }

        @Override
        public StructureType getStructureType() {
            return Registry.STRUCTURE_TYPE.get(this.type);
        }
    }

    private static final class Instrument extends MusicInstrument {
        private final NamespacedKey key;
        private final JsonObject detail;

        Instrument(NamespacedKey key, JsonObject detail) {
            this.key = key;
            this.detail = detail;
        }

        @Override
        public NamespacedKey getKey() {
            return this.key;
        }

        @Override
        public float getDuration() {
            return this.detail.get("use_duration").getAsFloat();
        }

        @Override
        public float getRange() {
            return this.detail.get("range").getAsFloat();
        }

        @Override
        public Component description() {
            return text(this.detail, "description");
        }

        @Override
        public Sound getSound() {
            return Registry.SOUND_EVENT.get(
                    NamespacedKey.fromString(this.detail.get("sound_event").getAsString()));
        }

        @Override
        public String translationKey() {
            return translation(this.detail, this.key);
        }
    }
}
