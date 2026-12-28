package dev.ferrite.api.block;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import dev.ferrite.api.item.ItemTypes;
import dev.ferrite.api.registry.FerriteRegistry;
import dev.ferrite.api.registry.VanillaData;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Collection;
import java.util.EnumSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Supplier;
import org.bukkit.Instrument;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.block.BlockType;
import org.bukkit.block.data.BlockData;

/** Bukkit's {@link BlockType}s, which also answer for the blocks among the {@link Material}s. */
public final class BlockTypes {
    private BlockTypes() {}

    /** Materials that are only items, for a server without generated data. */
    private static final Set<Material> ONLY_ITEMS = EnumSet.of(
            Material.DIAMOND, Material.APPLE, Material.STICK, Material.IRON_INGOT, Material.DIAMOND_SWORD);

    /** Blocks that do something when they are clicked, besides those of {@link #USABLE_TAGS}. */
    private static final Set<String> USABLE = Set.of(
            "barrel", "beacon", "bee_nest", "beehive", "bell", "blast_furnace", "brewing_stand", "cake",
            "cartography_table", "cave_vines", "cave_vines_plant", "chain_command_block", "chest",
            "chiseled_bookshelf", "command_block", "comparator", "composter", "crafter", "crafting_table",
            "daylight_detector", "decorated_pot", "deepslate_redstone_ore", "dispenser", "dragon_egg", "dropper",
            "enchanting_table", "ender_chest", "furnace", "grindstone", "hopper", "jigsaw", "jukebox", "lectern",
            "lever", "light", "loom", "moving_piston", "note_block", "pumpkin", "redstone_ore", "redstone_wire",
            "repeater", "repeating_command_block", "respawn_anchor", "smithing_table", "smoker", "stonecutter",
            "structure_block", "sweet_berry_bush", "tnt", "trapped_chest", "vault", "test_block",
            "test_instance_block");
    private static final List<String> USABLE_TAGS = List.of(
            "all_signs", "anvil", "beds", "buttons", "campfires", "candle_cakes", "candles", "cauldrons",
            "copper_chests", "doors", "fence_gates", "fences", "flower_pots", "shulker_boxes", "trapdoors",
            "wooden_shelves");

    private static final class Holder {
        static final FerriteRegistry<BlockType> REGISTRY = build();
    }

    /** What the server knows about blocks besides their states. */
    private record Traits(float friction, boolean falls, int burns, int catches, int instrument) {}

    private static volatile Map<String, Traits> traits;

    public static Registry<BlockType> registry() {
        return Holder.REGISTRY;
    }

    private static FerriteRegistry<BlockType> build() {
        Set<String> known = VanillaData.get().blocks();
        Map<NamespacedKey, Supplier<BlockType>> all = new LinkedHashMap<>();
        for (Material material : Material.values()) {
            if (material.isLegacy()) {
                continue;
            }
            NamespacedKey key = material.getKey();
            if (known.isEmpty() ? !ONLY_ITEMS.contains(material) : known.contains(key.toString())) {
                all.put(key, () -> make(key, material));
            }
        }
        return new FerriteRegistry<>("block", all);
    }

    private static Traits traits(NamespacedKey key) {
        Map<String, Traits> known = traits;
        if (known == null) {
            known = new LinkedHashMap<>();
            if (BlockStates.ask("block.traits", "{}") instanceof JsonObject answer) {
                for (var entry : answer.entrySet()) {
                    JsonArray block = entry.getValue().getAsJsonArray();
                    known.put(entry.getKey(), new Traits(
                            block.get(0).getAsFloat(),
                            block.get(1).getAsBoolean(),
                            block.get(2).getAsInt(),
                            block.get(3).getAsInt(),
                            block.get(4).getAsInt()));
                }
                traits = known;
            }
        }
        return known.getOrDefault(key.toString(), new Traits(0.6F, false, 0, 0, 0));
    }

    private static BlockStates.Physics physics(Material material) {
        return BlockStates.physics(BlockStates.initial(material));
    }

    private static BlockType make(NamespacedKey key, Material material) {
        return (BlockType) Proxy.newProxyInstance(
                BlockTypes.class.getClassLoader(),
                new Class<?>[] {BlockType.Typed.class},
                (proxy, method, args) -> switch (method.getName()) {
                    case "getKey", "key" -> key;
                    case "typed" -> proxy;
                    case "asMaterial" -> material;
                    case "hasItemType" -> material == Material.AIR || ItemTypes.registry().get(key) != null;
                    case "getItemType" -> ItemTypes.registry().getOrThrow(key);
                    case "getBlockDataClass" -> material.data;
                    case "createBlockData" -> data(material, args == null ? null : args[0]);
                    case "createBlockDataStates" -> states(material);
                    case "isAir" -> material == Material.AIR
                            || material == Material.CAVE_AIR
                            || material == Material.VOID_AIR;
                    case "isSolid" -> {
                        BlockStates.Physics physics = physics(material);
                        yield physics == null ? FerriteBlock.isSolidMaterial(material) : physics.solid();
                    }
                    case "hasCollision" -> {
                        BlockStates.Physics physics = physics(material);
                        yield physics == null
                                ? FerriteBlock.isSolidMaterial(material)
                                : !physics.boxes().isEmpty();
                    }
                    case "isOccluding" -> {
                        BlockStates.Physics physics = physics(material);
                        yield physics == null ? FerriteBlock.isOccludingMaterial(material) : physics.occluding();
                    }
                    case "getHardness" -> {
                        BlockStates.Physics physics = physics(material);
                        yield physics == null ? 0.0F : physics.hardness();
                    }
                    case "getBlastResistance" -> {
                        BlockStates.Physics physics = physics(material);
                        yield physics == null ? 0.0F : physics.resistance();
                    }
                    case "getSlipperiness" -> traits(key).friction();
                    case "hasGravity" -> traits(key).falls();
                    case "isFlammable" -> traits(key).catches() > 0;
                    case "isBurnable" -> traits(key).burns() > 0;
                    case "getInstrument" -> Instrument.values()[traits(key).instrument()];
                    case "isInteractable" -> USABLE.contains(key.getKey())
                            || USABLE_TAGS.stream().anyMatch(tag ->
                                    VanillaData.get().tagValues("blocks", tag).contains(key.toString()));
                    case "getTranslationKey", "translationKey" ->
                            "block." + key.getNamespace() + "." + key.getKey();
                    case "isEnabledByFeature" -> true;
                    case "requiredFeatures" -> Set.of();
                    case "toString" -> "BlockType{" + key + "}";
                    case "hashCode" -> key.hashCode();
                    case "equals" -> proxy == args[0];
                    default -> throw new UnsupportedOperationException("BlockType#" + method.getName());
                });
    }

    @SuppressWarnings("unchecked")
    private static BlockData data(Material material, Object how) {
        if (how instanceof String text) {
            return FerriteBlockData.parse(material, text);
        }
        BlockData data = FerriteBlockData.of(material);
        if (how instanceof Consumer<?> change) {
            ((Consumer<BlockData>) change).accept(data);
        }
        return data;
    }

    private static Collection<BlockData> states(Material material) {
        BlockStates.Kind kind = BlockStates.of(material);
        List<BlockData> all = new ArrayList<>();
        for (int at = 0; kind.first >= 0 && at < kind.count; at++) {
            all.add(FerriteBlockData.of(kind.first + at));
        }
        return all.isEmpty() ? List.of(FerriteBlockData.of(material)) : List.copyOf(all);
    }
}
