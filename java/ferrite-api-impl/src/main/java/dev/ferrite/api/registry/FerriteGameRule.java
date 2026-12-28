package dev.ferrite.api.registry;

import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.function.Function;
import org.bukkit.GameRule;
import org.bukkit.NamespacedKey;

/** A game rule by its name in the {@code game_rule} registry. */
public final class FerriteGameRule<T> extends GameRule<T> {

    /**
     * What is known about the rules. Not in {@link FerriteGameRule} itself: initializing that class
     * initializes {@link GameRule} first, which already asks for every rule.
     */
    private static final class Known {

        /** The rules that hold a number, with what a new world starts with. All others are flags. */
        static final Map<String, Integer> NUMBERS = Map.ofEntries(
                Map.entry("fire_spread_radius_around_player", 128),
                Map.entry("max_block_modifications", 32768),
                Map.entry("max_command_forks", 65536),
                Map.entry("max_command_sequence_length", 65536),
                Map.entry("max_entity_cramming", 24),
                Map.entry("max_minecart_speed", 8),
                Map.entry("max_snow_accumulation_height", 1),
                Map.entry("players_nether_portal_creative_delay", 0),
                Map.entry("players_nether_portal_default_delay", 80),
                Map.entry("players_sleeping_percentage", 100),
                Map.entry("random_tick_speed", 3),
                Map.entry("respawn_radius", 10));

        /** The flags a new world starts without. */
        static final java.util.Set<String> OFF = java.util.Set.of(
                "immediate_respawn",
                "keep_inventory",
                "lava_source_conversion",
                "limited_crafting",
                "reduced_debug_info",
                "tnt_explosion_drop_decay",
                "universal_anger");

        /** The names of before 1.21.11 that are not the present one in another spelling. */
        static final Map<String, String> OLD_NAMES = new HashMap<>(Map.ofEntries(
                Map.entry("doDaylightCycle", "advance_time"),
                Map.entry("doWeatherCycle", "advance_weather"),
                Map.entry("doMobSpawning", "spawn_mobs"),
                Map.entry("doMobLoot", "mob_drops"),
                Map.entry("doTileDrops", "block_drops"),
                Map.entry("doEntityDrops", "entity_drops"),
                Map.entry("naturalRegeneration", "natural_health_regeneration"),
                Map.entry("announceAdvancements", "show_advancement_messages"),
                Map.entry("maxCommandChainLength", "max_command_sequence_length"),
                Map.entry("maxCommandForkCount", "max_command_forks"),
                Map.entry("commandModificationBlockLimit", "max_block_modifications"),
                Map.entry("snowAccumulationHeight", "max_snow_accumulation_height"),
                Map.entry("spawnRadius", "respawn_radius"),
                Map.entry("doInsomnia", "spawn_phantoms"),
                Map.entry("doPatrolSpawning", "spawn_patrols"),
                Map.entry("doTraderSpawning", "spawn_wandering_traders"),
                Map.entry("doWardenSpawning", "spawn_wardens"),
                Map.entry("doVinesSpread", "spread_vines"),
                Map.entry("doImmediateRespawn", "immediate_respawn"),
                Map.entry("doLimitedCrafting", "limited_crafting"),
                Map.entry("commandBlocksEnabled", "command_blocks_work"),
                Map.entry("spawnerBlocksEnabled", "spawner_blocks_work")));
    }

    private final NamespacedKey key;
    private final Class<T> type;
    private final T initial;

    private FerriteGameRule(NamespacedKey key, Class<T> type, T initial) {
        this.key = key;
        this.type = type;
        this.initial = initial;
    }

    static GameRule<?> of(NamespacedKey key) {
        Integer number = Known.NUMBERS.get(key.getKey());
        return number != null
                ? new FerriteGameRule<>(key, Integer.class, number)
                : new FerriteGameRule<>(key, Boolean.class, !Known.OFF.contains(key.getKey()));
    }

    /** The registry name of a rule given by any name it has had, with or without namespace. */
    public static String canonical(String name) {
        String path = name.startsWith("minecraft:") ? name.substring("minecraft:".length()) : name;
        String renamed = Known.OLD_NAMES.get(path);
        return renamed != null
                ? renamed
                : path.replaceAll("([A-Z])", "_$1").toLowerCase(Locale.ROOT);
    }

    @Override
    public String getName() {
        return this.key.getKey();
    }

    @Override
    public Class<T> getType() {
        return this.type;
    }

    @Override
    public T getDefaultValue() {
        return this.initial;
    }

    @Override
    public NamespacedKey getKey() {
        return this.key;
    }

    @Override
    public String translationKey() {
        return "gamerule." + this.key.getNamespace() + "." + this.key.getKey();
    }

    @Override
    public java.util.Set<org.bukkit.FeatureFlag> requiredFeatures() {
        return java.util.Set.of();
    }

    @Override
    public String toString() {
        return "GameRule[" + this.key + "]";
    }

    /** An old rule whose value is another form of a present rule's, such as its opposite. */
    public static final class Legacy<M, L> extends GameRule<L> {

        private final GameRule<M> modern;
        private final Function<L, M> toModern;
        private final Function<M, L> toLegacy;
        private final Class<L> type;

        public Legacy(
                GameRule<M> modern, Function<L, M> toModern, Function<M, L> toLegacy, Class<L> type) {
            this.modern = modern;
            this.toModern = toModern;
            this.toLegacy = toLegacy;
            this.type = type;
        }

        public GameRule<M> modern() {
            return this.modern;
        }

        public M toModern(L value) {
            return this.toModern.apply(value);
        }

        public L toLegacy(M value) {
            return this.toLegacy.apply(value);
        }

        @Override
        public String getName() {
            return this.modern.getName();
        }

        @Override
        public Class<L> getType() {
            return this.type;
        }

        @Override
        public L getDefaultValue() {
            return this.toLegacy.apply(this.modern.getDefaultValue());
        }

        @Override
        public NamespacedKey getKey() {
            return this.modern.getKey();
        }

        @Override
        public String translationKey() {
            return this.modern.translationKey();
        }

        @Override
        public java.util.Set<org.bukkit.FeatureFlag> requiredFeatures() {
            return java.util.Set.of();
        }
    }
}
