package dev.ferrite.api.block;

import com.destroystokyo.paper.loottable.LootableInventory;
import com.destroystokyo.paper.profile.PlayerProfile;
import dev.ferrite.api.inventory.BlockInventories;
import dev.ferrite.api.item.FerriteComponentCodec;
import dev.ferrite.api.item.FerriteItemMeta;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import dev.ferrite.api.item.FerriteTypedMetas;
import io.papermc.paper.block.TileStateInventoryHolder;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.lang.reflect.Type;
import java.util.ArrayList;
import java.util.EnumMap;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.Nameable;
import org.bukkit.NamespacedKey;
import org.bukkit.OfflinePlayer;
import org.bukkit.Registry;
import org.bukkit.SkullType;
import org.bukkit.block.*;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.Directional;
import org.bukkit.block.data.Rotatable;
import org.bukkit.block.sign.Side;
import org.bukkit.block.sign.SignSide;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.inventory.BlockInventoryHolder;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.SkullMeta;
import org.bukkit.loot.LootTable;
import org.bukkit.loot.LootTables;
import org.bukkit.loot.Lootable;
import org.bukkit.material.Colorable;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.spawner.BaseSpawner;

/** Which interface the state of a block has, and what the methods of those interfaces do. */
@SuppressWarnings({"deprecation", "removal"})
final class TileMethods {

    @FunctionalInterface
    interface Call {
        Object run(Tile tile, Object[] args) throws Throwable;
    }

    private record Entry(Class<?> of, Call call) {}

    private record Wanted(Class<?> api, String name, int parameters) {}

    private static final Map<Material, Class<?>> KINDS = new EnumMap<>(Material.class);
    private static final Map<String, List<Entry>> CALLS = new HashMap<>();
    private static final Map<Wanted, List<Call>> FOUND = new ConcurrentHashMap<>();
    private static final LegacyComponentSerializer LEGACY = LegacyComponentSerializer.legacySection();
    private static final int LINES = 4;

    /**
     * {@code Type: getter setter field=default, …}, where a dash stands for no method. The type of the
     * value comes from the method.
     */
    private static final String FIELDS =
            """
            Furnace: getBurnTime setBurnTime lit_time_remaining, getCookTime setCookTime cooking_time_spent, \
            getCookTimeTotal setCookTimeTotal cooking_total_time=200
            BrewingStand: getBrewingTime setBrewingTime BrewTime, getFuelLevel setFuelLevel Fuel
            Hopper: getTransferCooldown setTransferCooldown TransferCooldown
            Crafter: getCraftingTicks setCraftingTicks crafting_ticks_remaining, isTriggered setTriggered triggered
            CommandBlock: getCommand setCommand Command, name name CustomName
            Lectern: getPage setPage Page
            ChiseledBookshelf: getLastInteractedSlot setLastInteractedSlot last_interacted_slot=-1
            Banner: getPatterns setPatterns patterns
            Skull: getNoteBlockSound setNoteBlockSound note_block_sound, customName customName custom_name
            Sign: isWaxed setWaxed is_waxed
            BaseSpawner: getDelay setDelay Delay=20, getRequiredPlayerRange setRequiredPlayerRange RequiredPlayerRange=16, \
            getSpawnRange setSpawnRange SpawnRange=4
            Spawner: getMinSpawnDelay setMinSpawnDelay MinSpawnDelay=200, getMaxSpawnDelay setMaxSpawnDelay MaxSpawnDelay=800, \
            getSpawnCount setSpawnCount SpawnCount=4, getMaxNearbyEntities setMaxNearbyEntities MaxNearbyEntities=6
            EndGateway: getAge setAge Age, isExactTeleport setExactTeleport ExactTeleport
            SculkSensor: getLastVibrationFrequency setLastVibrationFrequency last_vibration_frequency
            SculkShrieker: getWarningLevel setWarningLevel warning_level
            Structure: getStructureName setStructureName name, getAuthor setAuthor author, \
            isIgnoreEntities setIgnoreEntities ignoreEntities=1, isShowAir setShowAir showair, \
            isBoundingBoxVisible setBoundingBoxVisible showboundingbox=1, getIntegrity setIntegrity integrity=1, \
            getSeed setSeed seed, getMetadata setMetadata metadata
            BrushableBlock: getItem setItem item
            Lootable: getSeed setSeed LootTableSeed
            """;

    static {
        kinds();
        fields();
        everything();
        containers();
        signs();
        skulls();
        small();
    }

    private TileMethods() {}

    // --- Which blocks ---

    private static void kinds() {
        for (Material material : Material.values()) {
            if (material.isLegacy()) {
                continue;
            }
            Class<?> kind = kind(material.name());
            if (kind != null) {
                KINDS.put(material, kind);
            }
        }
        // Items with a similar name.
        KINDS.remove(Material.ITEM_FRAME);
    }

    private static Class<?> kind(String name) {
        switch (name) {
            case "BARREL": return Barrel.class;
            case "BEACON": return Beacon.class;
            case "BEE_NEST", "BEEHIVE": return Beehive.class;
            case "BELL": return Bell.class;
            case "BLAST_FURNACE": return BlastFurnace.class;
            case "BREWING_STAND": return BrewingStand.class;
            case "SUSPICIOUS_SAND": return SuspiciousSand.class;
            case "SUSPICIOUS_GRAVEL": return BrushableBlock.class;
            case "CALIBRATED_SCULK_SENSOR": return CalibratedSculkSensor.class;
            case "CAMPFIRE", "SOUL_CAMPFIRE": return Campfire.class;
            case "CHISELED_BOOKSHELF": return ChiseledBookshelf.class;
            case "COMMAND_BLOCK", "CHAIN_COMMAND_BLOCK", "REPEATING_COMMAND_BLOCK": return CommandBlock.class;
            case "COMPARATOR": return Comparator.class;
            case "CONDUIT": return Conduit.class;
            case "CRAFTER": return Crafter.class;
            case "CREAKING_HEART": return CreakingHeart.class;
            case "SPAWNER": return CreatureSpawner.class;
            case "DAYLIGHT_DETECTOR": return DaylightDetector.class;
            case "DECORATED_POT": return DecoratedPot.class;
            case "DISPENSER": return Dispenser.class;
            case "DROPPER": return Dropper.class;
            case "ENCHANTING_TABLE": return EnchantingTable.class;
            case "END_GATEWAY": return EndGateway.class;
            case "ENDER_CHEST": return EnderChest.class;
            case "FURNACE": return Furnace.class;
            case "HOPPER": return Hopper.class;
            case "JIGSAW": return Jigsaw.class;
            case "JUKEBOX": return Jukebox.class;
            case "LECTERN": return Lectern.class;
            case "MOVING_PISTON": return TileState.class;
            case "POTENT_SULFUR": return PotentSulfur.class;
            case "SCULK_CATALYST": return SculkCatalyst.class;
            case "SCULK_SENSOR": return SculkSensor.class;
            case "SCULK_SHRIEKER": return SculkShrieker.class;
            case "SMOKER": return Smoker.class;
            case "STRUCTURE_BLOCK": return Structure.class;
            case "TEST_BLOCK": return TestBlock.class;
            case "TEST_INSTANCE_BLOCK": return TestInstanceBlock.class;
            case "TRIAL_SPAWNER": return TrialSpawner.class;
            case "VAULT": return Vault.class;
            case "PISTON_HEAD", "BAMBOO_SHELF": break;
            default: break;
        }
        if (name.endsWith("_HANGING_SIGN")) {
            return HangingSign.class;
        }
        if (name.endsWith("_SIGN")) {
            return Sign.class;
        }
        if (name.endsWith("_BANNER")) {
            return Banner.class;
        }
        if (name.endsWith("_BED")) {
            return Bed.class;
        }
        if (name.endsWith("SHULKER_BOX")) {
            return ShulkerBox.class;
        }
        if (name.endsWith("_SHELF")) {
            return Shelf.class;
        }
        if (name.endsWith("_SKULL") || name.endsWith("_HEAD") && !name.equals("PISTON_HEAD")) {
            return Skull.class;
        }
        if (name.endsWith("COPPER_GOLEM_STATUE")) {
            return CopperGolemStatue.class;
        }
        // Copper chests come in several colors.
        return name.equals("CHEST") || name.endsWith("_CHEST") ? Chest.class : null;
    }

    /** The interface of the block's state; {@code null} for blocks without data. */
    static Class<?> api(Material material) {
        return KINDS.get(material);
    }

    // --- The table ---

    private static void on(Class<?> of, String name, int parameters, Call call) {
        List<Entry> entries = CALLS.computeIfAbsent(name + "/" + parameters, key -> new ArrayList<>());
        entries.removeIf(entry -> entry.of == of);
        entries.add(new Entry(of, call));
    }

    /** What the method does for states of the type {@code api}; {@code null} when nothing does. */
    static Call find(Class<?> api, Method method) {
        Wanted wanted = new Wanted(api, method.getName(), method.getParameterCount());
        List<Call> found = FOUND.get(wanted);
        if (found == null) {
            Entry best = null;
            for (Entry entry : CALLS.getOrDefault(wanted.name + "/" + wanted.parameters, List.of())) {
                if (entry.of.isAssignableFrom(api) && (best == null || best.of.isAssignableFrom(entry.of))) {
                    best = entry;
                }
            }
            found = best == null ? List.of() : List.of(best.call);
            FOUND.put(wanted, found);
        }
        return found.isEmpty() ? null : found.getFirst();
    }

    private static Class<?> named(String name) {
        for (String in : List.of("org.bukkit.block.", "org.bukkit.spawner.", "org.bukkit.loot.")) {
            try {
                return Class.forName(in + name);
            } catch (ClassNotFoundException elsewhere) {
                // The next package.
            }
        }
        throw new IllegalStateException("no block state " + name);
    }

    private static Method method(Class<?> of, String name, int parameters) {
        for (Method method : of.getMethods()) {
            if (method.getName().equals(name)
                    && method.getParameterCount() == parameters
                    && !method.isBridge()
                    && !(parameters == 1 && org.bukkit.entity.LivingEntity.class == method.getParameterTypes()[0])) {
                return method;
            }
        }
        throw new IllegalStateException(of.getSimpleName() + " has no " + name + " with " + parameters);
    }

    private static void fields() {
        for (String line : FIELDS.lines().toList()) {
            int colon = line.indexOf(':');
            Class<?> of = named(line.substring(0, colon));
            for (String field : line.substring(colon + 1).split(",")) {
                String[] words = field.trim().split(" ");
                int equals = words[2].indexOf('=');
                String path = equals < 0 ? words[2] : words[2].substring(0, equals);
                Object otherwise = equals < 0 ? null : (Object) Integer.valueOf(words[2].substring(equals + 1));
                if (!words[0].equals("-")) {
                    Type type = method(of, words[0], 0).getGenericReturnType();
                    on(of, words[0], 0, (tile, args) -> value(type, tile.get(path), otherwise));
                }
                if (!words[1].equals("-")) {
                    Type type = method(of, words[1], 1).getGenericParameterTypes()[0];
                    on(of, words[1], 1, (tile, args) -> {
                        tile.put(path, args[0] == null ? null : FerriteComponentCodec.write(type, args[0]));
                        return null;
                    });
                }
            }
        }
    }

    private static Object value(Type type, Object tree, Object otherwise) {
        Object saved = tree == null ? otherwise : tree;
        if (type == short.class) {
            return (short) FerriteItemTree.integer(saved, 0);
        }
        if (type == String.class) {
            return saved == null ? "" : saved.toString();
        }
        if (saved == null) {
            if (type instanceof Class<?> plain && plain.isPrimitive()) {
                saved = 0;
            } else if (type instanceof java.lang.reflect.ParameterizedType) {
                return new ArrayList<>();
            } else {
                return null;
            }
        }
        return FerriteComponentCodec.read(type, saved);
    }

    private static String legacy(Component text) {
        return text == null ? null : LEGACY.serialize(text);
    }

    private static Component component(Object legacy) {
        return legacy == null ? null : LEGACY.deserialize((String) legacy);
    }

    private static DyeColor dye(Object saved, DyeColor otherwise) {
        return saved == null ? otherwise : DyeColor.valueOf(saved.toString().toUpperCase(Locale.ROOT));
    }

    // --- All of them ---

    private static void everything() {
        on(Object.class, "equals", 1, (tile, args) -> tile.equals(args[0]));
        on(Object.class, "hashCode", 0, (tile, args) -> tile.hashCode());
        on(Object.class, "toString", 0, (tile, args) -> tile.toString());
        on(TileState.class, "getPersistentDataContainer", 0, (tile, args) -> tile.stored());
        on(TileState.class, "isSnapshot", 0, (tile, args) -> tile.snapshot());
        on(Nameable.class, "customName", 0, (tile, args) -> name(tile));
        on(Nameable.class, "customName", 1, (tile, args) -> name(tile, (Component) args[0]));
        on(Nameable.class, "getCustomName", 0, (tile, args) -> legacy(name(tile)));
        on(Nameable.class, "setCustomName", 1, (tile, args) -> name(tile, component(args[0])));
        on(CommandBlock.class, "getName", 0, (tile, args) -> {
            Component name = name(tile);
            return name == null ? "@" : legacy(name);
        });
        on(CommandBlock.class, "setName", 1, (tile, args) -> name(tile, component(args[0])));
    }

    private static Component name(Tile tile) {
        Object saved = tile.get("CustomName");
        return saved == null ? null : FerriteItemTree.toText(saved);
    }

    private static Object name(Tile tile, Component name) {
        tile.put("CustomName", name == null ? null : FerriteItemTree.fromText(name));
        return null;
    }

    // --- Containers ---

    private static void containers() {
        on(BlockInventoryHolder.class, "getBlock", 0, (tile, args) -> tile.getBlock());
        on(InventoryHolder.class, "getInventory", 0, (tile, args) -> tile.liveItems(true));
        on(TileStateInventoryHolder.class, "getSnapshotInventory", 0, (tile, args) ->
                tile.snapshot() ? tile.items() : tile.liveItems(false));
        on(Chest.class, "getBlockInventory", 0, (tile, args) -> tile.liveItems(false));

        on(Lockable.class, "isLocked", 0, (tile, args) -> tile.get("lock") != null);
        on(Lockable.class, "getLock", 0, (tile, args) -> {
            Object name = FerriteItemTree.map(
                            FerriteItemTree.map(FerriteItemTree.map(tile.get("lock")).get("components")))
                    .get("minecraft:custom_name");
            return name == null ? "" : legacy(FerriteItemTree.toText(name));
        });
        on(Lockable.class, "setLock", 1, (tile, args) -> {
            String key = (String) args[0];
            tile.put("lock", key == null || key.isEmpty()
                    ? null
                    : Map.of("components", Map.of(
                            "minecraft:custom_name", FerriteItemTree.fromText(component(key)))));
            return null;
        });

        on(Lootable.class, "getLootTable", 0, (tile, args) -> {
            Object key = tile.get("LootTable");
            return key == null ? null : Bukkit.getLootTable(NamespacedKey.fromString(key.toString()));
        });
        on(Lootable.class, "setLootTable", 1, (tile, args) -> loot(tile, (LootTable) args[0], null));
        on(Lootable.class, "setLootTable", 2, (tile, args) -> loot(tile, (LootTable) args[0], (Long) args[1]));
        // Loot fills a container once.
        on(LootableInventory.class, "isRefillEnabled", 0, (tile, args) -> false);
        on(LootableInventory.class, "hasPendingRefill", 0, (tile, args) -> false);
        on(LootableInventory.class, "hasBeenFilled", 0, (tile, args) -> tile.get("LootTable") == null);
        on(LootableInventory.class, "getNextRefill", 0, (tile, args) -> -1L);

        on(Lidded.class, "isOpen", 0, (tile, args) -> {
            Inventory items = tile.isPlaced() ? tile.liveItems(false) : null;
            return items != null && !items.getViewers().isEmpty();
        });

        on(Furnace.class, "setBurnTime", 1, (tile, args) -> {
            int ticks = (Short) args[0];
            tile.put("lit_time_remaining", ticks);
            if (tile.getBlockData() instanceof org.bukkit.block.data.Lightable fire && fire.isLit() != ticks > 0) {
                fire.setLit(ticks > 0);
                tile.setBlockData(fire);
            }
            return null;
        });
        on(BrewingStand.class, "getRecipeBrewTime", 0, (tile, args) -> 400);
        on(Crafter.class, "isSlotDisabled", 1, (tile, args) ->
                tile.get("disabled_slots") instanceof int[] all
                        && java.util.Arrays.stream(all).anyMatch(slot -> slot == (Integer) args[0]));
        on(Crafter.class, "setSlotDisabled", 2, (tile, args) -> {
            int[] all = tile.get("disabled_slots") instanceof int[] some ? some : new int[0];
            int slot = (Integer) args[0];
            java.util.stream.IntStream kept = java.util.Arrays.stream(all).filter(other -> other != slot);
            tile.put("disabled_slots", ((Boolean) args[1]
                            ? java.util.stream.IntStream.concat(kept, java.util.stream.IntStream.of(slot))
                            : kept)
                    .toArray());
            return null;
        });
        on(ShulkerBox.class, "getColor", 0, (tile, args) -> color(tile.getType(), "_SHULKER_BOX"));

        on(Jukebox.class, "getRecord", 0, (tile, args) -> {
            ItemStack disc = tile.liveItems(false).getItem(0);
            return disc == null ? new ItemStack(Material.AIR, 0) : disc;
        });
        on(Jukebox.class, "setRecord", 1, (tile, args) -> {
            tile.items().setItem(0, (ItemStack) args[0]);
            return null;
        });
        on(Jukebox.class, "hasRecord", 0, (tile, args) -> !tile.items().isEmpty());
        on(Jukebox.class, "getPlaying", 0, (tile, args) -> {
            ItemStack disc = tile.items().getItem(0);
            return disc == null ? Material.AIR : disc.getType();
        });
        on(Jukebox.class, "setPlaying", 1, (tile, args) -> {
            Material disc = (Material) args[0];
            tile.items().setItem(0, disc == null || !disc.isRecord() ? null : new ItemStack(disc));
            return null;
        });
        on(DecoratedPot.class, "getSherds", 0, (tile, args) -> sherds(tile));
        on(DecoratedPot.class, "getShards", 0, (tile, args) -> List.copyOf(sherds(tile).values()));
        on(DecoratedPot.class, "getSherd", 1, (tile, args) -> sherds(tile).get((DecoratedPot.Side) args[0]));
        on(DecoratedPot.class, "setSherd", 2, (tile, args) -> {
            Map<DecoratedPot.Side, Material> all = sherds(tile);
            all.put((DecoratedPot.Side) args[0], args[1] == null ? Material.BRICK : (Material) args[1]);
            tile.put("sherds", all.values().stream().map(sherd -> sherd.getKey().toString()).toList());
            return null;
        });
    }

    private static Object loot(Tile tile, LootTable table, Long seed) {
        tile.put("LootTable", table == null ? null : table.getKey().toString());
        if (table == null) {
            tile.put("LootTableSeed", null);
        } else if (seed != null) {
            tile.put("LootTableSeed", seed);
        }
        return null;
    }

    private static Map<DecoratedPot.Side, Material> sherds(Tile tile) {
        Map<DecoratedPot.Side, Material> all = new EnumMap<>(DecoratedPot.Side.class);
        List<?> saved = FerriteItemTree.list(tile.get("sherds"));
        for (DecoratedPot.Side side : DecoratedPot.Side.values()) {
            Material sherd = side.ordinal() < saved.size()
                    ? Material.matchMaterial(saved.get(side.ordinal()).toString())
                    : null;
            all.put(side, sherd == null ? Material.BRICK : sherd);
        }
        return all;
    }

    /** The color in the name of a block; {@code null} without one. */
    private static DyeColor color(Material material, String kind) {
        String name = material.name();
        if (!name.endsWith(kind)) {
            return null;
        }
        return DyeColor.valueOf(name.substring(0, name.length() - kind.length()));
    }

    /** The same block in another color. */
    private static Object recolor(Tile tile, DyeColor color, String... kinds) {
        for (String kind : kinds) {
            String name = tile.getType().name();
            if (name.endsWith(kind)) {
                Material other = Material.valueOf(color.name() + kind);
                String data = tile.getBlockData().getAsString();
                int states = data.indexOf('[');
                tile.setBlockData(Bukkit.createBlockData(
                        other.getKey() + (states < 0 ? "" : data.substring(states))));
                return null;
            }
        }
        return null;
    }

    // --- Signs ---

    private static void signs() {
        for (Method method : SignSide.class.getMethods()) {
            // Without a side, the front is meant.
            on(Sign.class, method.getName(), method.getParameterCount(), (tile, args) ->
                    call(method, side(tile, Side.FRONT), args));
        }
        on(Sign.class, "getSide", 1, (tile, args) -> side(tile, (Side) args[0]));
        on(Sign.class, "getTargetSide", 1, (tile, args) -> side(tile, facing(tile, ((Entity) args[0]).getLocation())));
        on(Sign.class, "getInteractableSideFor", 2, (tile, args) ->
                facing(tile, new Location(null, (Double) args[0], 0, (Double) args[1])));
        on(Sign.class, "isEditable", 0, (tile, args) -> !flag(tile, "is_waxed"));
        on(Sign.class, "setEditable", 1, (tile, args) -> {
            tile.put("is_waxed", (byte) ((Boolean) args[0] ? 0 : 1));
            return null;
        });
        on(Sign.class, "getAllowedEditor", 0, (tile, args) -> null);
        on(Sign.class, "getAllowedEditorUniqueId", 0, (tile, args) -> null);
    }

    private static boolean flag(Tile tile, String field) {
        return FerriteItemTree.flag(tile.get(field), false);
    }

    private static Object call(Method method, Object on, Object[] args) throws Throwable {
        try {
            return method.invoke(on, args);
        } catch (InvocationTargetException thrown) {
            throw thrown.getCause();
        }
    }

    /** The side of a sign that somebody at {@code from} looks at. */
    private static Side facing(Tile tile, Location from) {
        BlockData data = tile.getBlockData();
        BlockFace face = data instanceof Rotatable standing
                ? standing.getRotation()
                : data instanceof Directional hanging ? hanging.getFacing() : BlockFace.SOUTH;
        double x = from.getX() - tile.getX() - 0.5;
        double z = from.getZ() - tile.getZ() - 0.5;
        return x * face.getModX() + z * face.getModZ() >= 0 ? Side.FRONT : Side.BACK;
    }

    private static SignSide side(Tile tile, Side side) {
        String path = side == Side.FRONT ? "front_text" : "back_text";
        return new SignSide() {
            @Override
            public List<Component> lines() {
                List<?> saved = FerriteItemTree.list(tile.get(path + ".messages"));
                List<Component> lines = new ArrayList<>(LINES);
                for (int line = 0; line < LINES; line++) {
                    lines.add(line < saved.size() ? FerriteItemTree.toText(saved.get(line)) : Component.empty());
                }
                // Changes to the list are changes to the sign.
                return new java.util.AbstractList<>() {
                    @Override
                    public Component get(int index) {
                        return lines.get(index);
                    }

                    @Override
                    public Component set(int index, Component text) {
                        Component old = lines.set(index, text == null ? Component.empty() : text);
                        tile.put(path + ".messages", lines.stream()
                                .map(FerriteItemTree::fromText)
                                .toList());
                        return old;
                    }

                    @Override
                    public int size() {
                        return LINES;
                    }
                };
            }

            private void check(int index) {
                if (index < 0 || index >= LINES) {
                    throw new IndexOutOfBoundsException("a sign has the lines 0 to 3, not " + index);
                }
            }

            @Override
            public Component line(int index) {
                check(index);
                return lines().get(index);
            }

            @Override
            public void line(int index, Component line) {
                check(index);
                lines().set(index, line);
            }

            @Override
            public String[] getLines() {
                return lines().stream().map(TileMethods::legacy).toArray(String[]::new);
            }

            @Override
            public String getLine(int index) {
                return legacy(line(index));
            }

            @Override
            public void setLine(int index, String line) {
                line(index, component(line));
            }

            @Override
            public boolean isGlowingText() {
                return flag(tile, path + ".has_glowing_text");
            }

            @Override
            public void setGlowingText(boolean glowing) {
                tile.put(path + ".has_glowing_text", (byte) (glowing ? 1 : 0));
            }

            @Override
            public DyeColor getColor() {
                return dye(tile.get(path + ".color"), DyeColor.BLACK);
            }

            @Override
            public void setColor(DyeColor color) {
                tile.put(path + ".color", color.name().toLowerCase(Locale.ROOT));
            }
        };
    }

    // --- Heads ---

    /** The methods that items and blocks have in common work on an item with the same profile. */
    private static void skulls() {
        for (Method method : SkullMeta.class.getDeclaredMethods()) {
            if (method.getName().contains("Sound")) {
                continue;
            }
            on(Skull.class, method.getName(), method.getParameterCount(), (tile, args) -> {
                FerriteItemMeta item = FerriteTypedMetas.create(Material.PLAYER_HEAD);
                item.component("minecraft:profile", tile.get("profile"));
                Object answer = call(method, item, args);
                if (args.length > 0) {
                    tile.put("profile", item.component("minecraft:profile"));
                }
                return answer;
            });
        }
        String profile = "minecraft:profile";
        on(Skull.class, "getProfile", 0, (tile, args) ->
                tile.get("profile") == null ? null : FerriteComponentCodec.read(profile, tile.get("profile")));
        on(Skull.class, "setProfile", 1, (tile, args) -> {
            tile.put("profile", args[0] == null ? null : FerriteComponentCodec.write(profile, args[0]));
            return null;
        });
        on(Skull.class, "getRotation", 0, (tile, args) -> switch (tile.getBlockData()) {
            case Rotatable standing -> standing.getRotation();
            case Directional hanging -> hanging.getFacing();
            default -> BlockFace.SELF;
        });
        on(Skull.class, "setRotation", 1, (tile, args) -> {
            BlockData data = tile.getBlockData();
            if (data instanceof Rotatable standing) {
                standing.setRotation((BlockFace) args[0]);
            } else if (data instanceof Directional hanging) {
                hanging.setFacing((BlockFace) args[0]);
            }
            tile.setBlockData(data);
            return null;
        });
        on(Skull.class, "getSkullType", 0, (tile, args) -> switch (tile.getType()) {
            case SKELETON_SKULL, SKELETON_WALL_SKULL -> SkullType.SKELETON;
            case WITHER_SKELETON_SKULL, WITHER_SKELETON_WALL_SKULL -> SkullType.WITHER;
            case ZOMBIE_HEAD, ZOMBIE_WALL_HEAD -> SkullType.ZOMBIE;
            case PIGLIN_HEAD, PIGLIN_WALL_HEAD -> SkullType.PIGLIN;
            case CREEPER_HEAD, CREEPER_WALL_HEAD -> SkullType.CREEPER;
            case DRAGON_HEAD, DRAGON_WALL_HEAD -> SkullType.DRAGON;
            default -> SkullType.PLAYER;
        });
    }

    // --- The others ---

    private static void small() {
        on(Bed.class, "getColor", 0, (tile, args) -> color(tile.getType(), "_BED"));
        on(Bed.class, "setColor", 1, (tile, args) -> recolor(tile, (DyeColor) args[0], "_BED"));
        on(Banner.class, "getBaseColor", 0, (tile, args) -> tile.getType().name().endsWith("_WALL_BANNER")
                ? color(tile.getType(), "_WALL_BANNER")
                : color(tile.getType(), "_BANNER"));
        on(Banner.class, "setBaseColor", 1, (tile, args) ->
                recolor(tile, (DyeColor) args[0], "_WALL_BANNER", "_BANNER"));
        on(Banner.class, "numberOfPatterns", 0, (tile, args) -> FerriteItemTree.list(tile.get("patterns")).size());
        on(Banner.class, "getPattern", 1, (tile, args) -> ((Banner) tile.proxy()).getPatterns().get((Integer) args[0]));
        on(Banner.class, "addPattern", 1, (tile, args) -> {
            List<Pattern> all = new ArrayList<>(((Banner) tile.proxy()).getPatterns());
            all.add((Pattern) args[0]);
            ((Banner) tile.proxy()).setPatterns(all);
            return null;
        });
        on(Banner.class, "removePattern", 1, (tile, args) -> {
            List<Pattern> all = new ArrayList<>(((Banner) tile.proxy()).getPatterns());
            Pattern removed = all.remove((int) (Integer) args[0]);
            ((Banner) tile.proxy()).setPatterns(all);
            return removed;
        });
        on(Banner.class, "setPattern", 2, (tile, args) -> {
            List<Pattern> all = new ArrayList<>(((Banner) tile.proxy()).getPatterns());
            all.set((Integer) args[0], (Pattern) args[1]);
            ((Banner) tile.proxy()).setPatterns(all);
            return null;
        });

        String spawned = "SpawnData.entity.id";
        on(BaseSpawner.class, "getSpawnedType", 0, (tile, args) -> {
            Object id = tile.get(spawned);
            return id == null ? null : Registry.ENTITY_TYPE.get(NamespacedKey.fromString(id.toString()));
        });
        on(BaseSpawner.class, "setSpawnedType", 1, (tile, args) -> {
            tile.put("SpawnPotentials", null);
            tile.put("SpawnData", args[0] == null
                    ? null
                    : Map.of("entity", Map.of("id", ((EntityType) args[0]).getKey().toString())));
            return null;
        });
        on(CreatureSpawner.class, "getCreatureTypeName", 0, (tile, args) -> {
            EntityType type = ((CreatureSpawner) tile.proxy()).getSpawnedType();
            return type == null ? null : type.getName();
        });
        on(CreatureSpawner.class, "setCreatureTypeByName", 1, (tile, args) -> {
            EntityType type = EntityType.fromName((String) args[0]);
            if (type != null) {
                ((CreatureSpawner) tile.proxy()).setSpawnedType(type);
            }
            return null;
        });
        on(CreatureSpawner.class, "isActivated", 0, (tile, args) -> {
            int range = ((CreatureSpawner) tile.proxy()).getRequiredPlayerRange();
            Location middle = tile.getLocation().add(0.5, 0.5, 0.5);
            return middle.getNearbyPlayers(range).stream()
                    .anyMatch(player -> player.getLocation().distanceSquared(middle) < (double) range * range);
        });

        on(Beacon.class, "getPrimaryEffect", 0, (tile, args) -> effect(tile, "primary_effect"));
        on(Beacon.class, "getSecondaryEffect", 0, (tile, args) -> effect(tile, "secondary_effect"));
        on(Beacon.class, "setPrimaryEffect", 1, (tile, args) -> effect(tile, "primary_effect", args[0]));
        on(Beacon.class, "setSecondaryEffect", 1, (tile, args) -> effect(tile, "secondary_effect", args[0]));
        on(Beacon.class, "getTier", 0, (tile, args) -> FerriteItemTree.integer(tile.get("Levels"), 0));

        on(Campfire.class, "getSize", 0, (tile, args) -> 4);
        on(Campfire.class, "getItem", 1, (tile, args) -> {
            for (Object entry : FerriteItemTree.list(tile.get("Items"))) {
                if (FerriteItemTree.integer(FerriteItemTree.map(entry).get("Slot"), 0) == (Integer) args[0]) {
                    return TileItems.item(entry);
                }
            }
            return null;
        });
        on(Campfire.class, "setItem", 2, (tile, args) -> {
            List<Object> all = new ArrayList<>(FerriteItemTree.list(tile.get("Items")));
            all.removeIf(entry ->
                    FerriteItemTree.integer(FerriteItemTree.map(entry).get("Slot"), 0) == (Integer) args[0]);
            if (args[1] instanceof ItemStack item && !item.isEmpty()) {
                Map<String, Object> entry = new LinkedHashMap<>(FerriteItemNbt.itemTree(item));
                entry.put("Slot", (byte) (int) (Integer) args[0]);
                all.add(entry);
            }
            tile.put("Items", all);
            return null;
        });
        for (String time : List.of("CookTime CookingTimes", "CookTimeTotal CookingTotalTimes")) {
            String[] words = time.split(" ");
            on(Campfire.class, "get" + words[0], 1, (tile, args) ->
                    tile.get(words[1]) instanceof int[] all ? all[(Integer) args[0]] : 0);
            on(Campfire.class, "set" + words[0], 2, (tile, args) -> {
                int[] all = tile.get(words[1]) instanceof int[] some ? some.clone() : new int[4];
                all[(Integer) args[0]] = (Integer) args[1];
                tile.put(words[1], all);
                return null;
            });
        }

        on(EntityBlockStorage.class, "getEntityCount", 0, (tile, args) ->
                FerriteItemTree.list(tile.get("bees")).size());
        on(EntityBlockStorage.class, "getMaxEntities", 0, (tile, args) -> 3);
        on(EntityBlockStorage.class, "isFull", 0, (tile, args) ->
                FerriteItemTree.list(tile.get("bees")).size() >= 3);
        on(EntityBlockStorage.class, "clearEntities", 0, (tile, args) -> {
            tile.put("bees", List.of());
            return null;
        });
        on(Beehive.class, "getFlower", 0, (tile, args) -> place(tile, "flower_pos"));
        on(Beehive.class, "setFlower", 1, (tile, args) -> place(tile, "flower_pos", (Location) args[0]));
        on(Beehive.class, "isSedated", 0, (tile, args) -> {
            for (int down = 1; down <= 5 && tile.isPlaced(); down++) {
                Block below = tile.getBlock().getRelative(0, -down, 0);
                if (below.getBlockData() instanceof org.bukkit.block.data.type.Campfire fire) {
                    return fire.isLit();
                }
                if (below.getType().isOccluding()) {
                    return false;
                }
            }
            return false;
        });
        on(EndGateway.class, "getExitLocation", 0, (tile, args) -> place(tile, "exit_portal"));
        on(EndGateway.class, "setExitLocation", 1, (tile, args) -> place(tile, "exit_portal", (Location) args[0]));
    }

    private static PotionEffect effect(Tile tile, String field) {
        Object id = tile.get(field);
        PotionEffectType type = id == null ? null : Registry.MOB_EFFECT.get(NamespacedKey.fromString(id.toString()));
        return type == null ? null : new PotionEffect(type, 340, 0, true, true);
    }

    private static Object effect(Tile tile, String field, Object type) {
        tile.put(field, type == null ? null : ((PotionEffectType) type).getKey().toString());
        return null;
    }

    private static Location place(Tile tile, String field) {
        return tile.get(field) instanceof int[] at && at.length == 3
                ? new Location(tile.isPlaced() ? tile.getWorld() : null, at[0], at[1], at[2])
                : null;
    }

    private static Object place(Tile tile, String field, Location at) {
        tile.put(field, at == null ? null : new int[] {at.getBlockX(), at.getBlockY(), at.getBlockZ()});
        return null;
    }
}
