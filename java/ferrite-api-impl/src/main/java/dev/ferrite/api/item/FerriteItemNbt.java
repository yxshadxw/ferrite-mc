package dev.ferrite.api.item;

import com.google.gson.JsonObject;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.zip.GZIPInputStream;
import java.util.zip.GZIPOutputStream;
import java.util.Set;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.persistence.PersistentDataType;

/**
 * Clean-room 26.3 named binary NBT encoder/decoder for {@link ItemStack} snapshots over the
 * host v2 {@code nbt_base64} slot field.
 */
public final class FerriteItemNbt {

    private static final byte TAG_END = 0;
    private static final byte TAG_BYTE = 1;
    private static final byte TAG_SHORT = 2;
    private static final byte TAG_INT = 3;
    private static final byte TAG_LONG = 4;
    private static final byte TAG_FLOAT = 5;
    private static final byte TAG_DOUBLE = 6;
    private static final byte TAG_BYTE_ARRAY = 7;
    private static final byte TAG_STRING = 8;
    private static final byte TAG_LIST = 9;
    /** The version vanilla 26.3 saves its data with. */
    public static final int DATA_VERSION = 5023;

    private static final byte TAG_COMPOUND = 10;
    private static final byte TAG_INT_ARRAY = 11;
    private static final byte TAG_LONG_ARRAY = 12;

    /** The components {@link FerriteItemMeta} keeps in fields of its own. */
    private static final Set<String> WITH_FIELDS = Set.of(
            "minecraft:custom_name",
            "minecraft:item_name",
            "minecraft:lore",
            "minecraft:damage",
            "minecraft:max_damage",
            "minecraft:unbreakable",
            "minecraft:glider",
            "minecraft:rarity",
            "minecraft:damage_resistant",
            "minecraft:use_remainder",
            "minecraft:repairable",
            "minecraft:can_break",
            "minecraft:can_place_on",
            "minecraft:max_stack_size",
            "minecraft:enchantment_glint_override",
            "minecraft:enchantments",
            "minecraft:custom_model_data",
            "minecraft:hide_tooltip",
            "minecraft:item_model",
            "minecraft:tooltip_style",
            "minecraft:custom_data");

    /** Components the metas keep in a field when a plugin sets them, and as they came otherwise. */
    private static final List<String> ONLY_FIELDS = List.of(
            "minecraft:enchantable",
            "minecraft:food",
            "minecraft:attribute_modifiers",
            "minecraft:use_cooldown",
            "minecraft:jukebox_playable",
            "minecraft:tool",
            "minecraft:equippable");

    private FerriteItemNbt() {}

    /** The saved form of an item as plain values: strings, numbers, arrays, lists and maps. */
    public static Map<String, Object> itemTree(ItemStack stack) {
        Map<String, NbtTag> compound = stack == null ? null : encodeItemCompound(stack);
        return compound == null ? Map.of() : asMap(toTree(new NbtCompound(compound)));
    }

    /** The item {@link #itemTree} describes; {@code null} for none. */
    public static ItemStack treeItem(Object tree) {
        if (fromTree(tree) instanceof NbtCompound compound && !compound.entries().isEmpty()) {
            return decodeItemCompound(compound.entries(), null, -1);
        }
        return null;
    }

    /** The saved form of an item as JSON. */
    public static JsonObject encodeItemJson(ItemStack stack) {
        return FerriteItemTree.toJson(itemTree(stack)).getAsJsonObject();
    }

    /** The item {@link #encodeItemJson} wrote; an empty stack for none. */
    public static ItemStack decodeItemJson(JsonObject json) {
        ItemStack stack = treeItem(FerriteItemTree.fromJson(json));
        return stack == null ? ItemStack.empty() : stack;
    }

    /** An item the way the server takes it: {@code id}, {@code count} and all its data; {@code null} for none. */
    public static Map<String, Object> toServer(ItemStack stack) {
        if (stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0) {
            return null;
        }
        Map<String, Object> item = new java.util.LinkedHashMap<>();
        item.put("id", stack.getType().getKey().toString());
        item.put("count", stack.getAmount());
        String data = encodeItemBase64(stack);
        if (data != null) {
            item.put("nbt_base64", data);
        }
        return item;
    }

    /** The item the server sent; an empty stack for none. */
    public static ItemStack fromServer(com.google.gson.JsonElement sent) {
        if (sent == null || sent.isJsonNull()) {
            return ItemStack.empty();
        }
        JsonObject item = sent.getAsJsonObject();
        Material material = Material.matchMaterial(item.get("id").getAsString());
        int count = item.get("count").getAsInt();
        if (material == null || count <= 0) {
            return ItemStack.empty();
        }
        ItemStack stack = item.has("nbt_base64") && !item.get("nbt_base64").isJsonNull()
                ? decodeItemBase64(item.get("nbt_base64").getAsString(), material, count)
                : null;
        return stack == null ? new ItemStack(material, count) : stack;
    }

    /** Named binary data in Base64, the form entities and block entities cross to the server in. */
    public static String writeTree(Map<String, Object> tree) {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (DataOutputStream out = new DataOutputStream(bytes)) {
            out.writeByte(TAG_COMPOUND);
            writeUtf(out, "");
            fromTree(tree).write(out);
        } catch (IOException impossible) {
            throw new IllegalStateException(impossible);
        }
        return Base64.getEncoder().encodeToString(bytes.toByteArray());
    }

    /** What {@link #writeTree} wrote. */
    public static Map<String, Object> readTree(String base64) {
        byte[] bytes = Base64.getDecoder().decode(base64);
        try (DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes))) {
            if (in.readByte() != TAG_COMPOUND) {
                throw new IllegalArgumentException("the data is not a compound");
            }
            readUtf(in);
            return asMap(toTree(new NbtCompound(readCompoundBody(in))));
        } catch (IOException corrupt) {
            throw new IllegalArgumentException("corrupt data", corrupt);
        }
    }

    /** The saved form of what plugins keep on something. */
    public static Map<String, Object> storedTree(PersistentDataContainer stored) {
        return asMap(toTree(new NbtCompound(encodePdc(stored))));
    }

    /** Reads what {@link #storedTree} wrote. */
    public static void readStored(Object tree, PersistentDataContainer into) {
        if (tree instanceof Map<?, ?> && fromTree(tree) instanceof NbtCompound compound) {
            decodePdc(compound.entries(), into);
        }
    }

    static String encodeTree(Map<String, Object> tree) {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (DataOutputStream out = new DataOutputStream(bytes)) {
            fromTree(tree).write(out);
        } catch (IOException impossible) {
            throw new IllegalStateException(impossible);
        }
        return Base64.getEncoder().encodeToString(bytes.toByteArray());
    }

    static Map<String, Object> decodeTree(String base64) {
        byte[] bytes = Base64.getDecoder().decode(base64);
        try (DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes))) {
            return asMap(toTree(new NbtCompound(readCompoundBody(in))));
        } catch (IOException corrupt) {
            throw new IllegalArgumentException("corrupt item components", corrupt);
        }
    }

    @SuppressWarnings("unchecked")
    private static Map<String, Object> asMap(Object tree) {
        return (Map<String, Object>) tree;
    }

    private static Object toTree(NbtTag tag) {
        return switch (tag) {
            case NbtByte value -> value.value();
            case NbtShort value -> value.value();
            case NbtInt value -> value.value();
            case NbtLong value -> value.value();
            case NbtFloat value -> value.value();
            case NbtDouble value -> value.value();
            case NbtByteArray value -> value.value();
            case NbtIntArray value -> value.value();
            case NbtLongArray value -> value.value();
            case NbtString value -> value.value();
            case NbtList list -> list.elements().stream().map(FerriteItemNbt::unwrapped).toList();
            case NbtCompound compound -> {
                Map<String, Object> map = new LinkedHashMap<>();
                compound.entries().forEach((key, value) -> map.put(key, toTree(value)));
                yield map;
            }
            default -> throw new IllegalArgumentException("unexpected tag " + tag);
        };
    }

    /** An element of a list; the game wraps those of lists with several types, see {@link #fromTree}. */
    private static Object unwrapped(NbtTag element) {
        return element instanceof NbtCompound wrap && wrap.entries().size() == 1 && wrap.entries().containsKey("")
                ? toTree(wrap.entries().get(""))
                : toTree(element);
    }

    private static NbtTag fromTree(Object value) {
        return switch (value) {
            case Boolean flag -> new NbtByte((byte) (flag ? 1 : 0));
            case Byte number -> new NbtByte(number);
            case Short number -> new NbtShort(number);
            case Integer number -> new NbtInt(number);
            case Long number -> new NbtLong(number);
            case Float number -> new NbtFloat(number);
            case Double number -> new NbtDouble(number);
            case byte[] array -> new NbtByteArray(array);
            case int[] array -> new NbtIntArray(array);
            case long[] array -> new NbtLongArray(array);
            case String text -> new NbtString(text);
            case List<?> list -> {
                List<NbtTag> elements = new ArrayList<>(list.size());
                for (Object element : list) {
                    elements.add(fromTree(element));
                }
                byte type = elements.isEmpty() ? 0 : elements.get(0).typeId();
                if (elements.stream().anyMatch(element -> element.typeId() != type)) {
                    // Lists hold one type; others are wrapped the way the game wraps them.
                    elements.replaceAll(element -> element instanceof NbtCompound
                            ? element
                            : new NbtCompound(Map.of("", element)));
                }
                yield new NbtList(elements.isEmpty() ? 0 : elements.get(0).typeId(), elements);
            }
            case Map<?, ?> map -> {
                Map<String, NbtTag> entries = new LinkedHashMap<>();
                map.forEach((key, element) -> entries.put(String.valueOf(key), fromTree(element)));
                yield new NbtCompound(entries);
            }
            case null, default -> throw new IllegalArgumentException("no tag for " + value);
        };
    }

    /**
     * Encodes {@code stack}'s 26.3 item save NBT (`id`, `count`, `components`) as Base64, or
     * returns {@code null} when the stack is empty or has no non-default metadata.
     */
    public static String encodeItemBase64(ItemStack stack) {
        if (stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0 || !stack.hasItemMeta()) {
            return null;
        }
        ItemMeta meta = stack.getItemMeta();
        if (meta == null) {
            return null;
        }
        ItemStack carrier = new ItemStack(Material.STONE);
        carrier.setItemMeta(meta);
        Map<String, NbtTag> components = encodeComponents(carrier, meta);
        if (components.isEmpty()) {
            return null;
        }
        Map<String, NbtTag> root = encodeItemCompound(stack);
        if (root == null) {
            return null;
        }
        try {
            ByteArrayOutputStream baos = new ByteArrayOutputStream();
            DataOutputStream out = new DataOutputStream(baos);
            out.writeByte(TAG_COMPOUND);
            writeUtf(out, "");
            writeCompoundBody(out, root);
            out.flush();
            return Base64.getEncoder().encodeToString(baos.toByteArray());
        } catch (IOException error) {
            throw new UncheckedIOException(error);
        }
    }

    /**
     * Encodes the full item save NBT ({@code id}, {@code count}, {@code components}) as the
     * compressed form of {@link ItemStack#serializeAsBytes()}, with the version of the data as
     * other servers write it. Empty stacks produce an empty array.
     */
    public static byte[] encodeItemBytes(ItemStack stack) {
        Objects.requireNonNull(stack, "stack");
        if (stack.getType() == Material.AIR || stack.getAmount() <= 0) {
            return new byte[0];
        }
        Map<String, NbtTag> root = new LinkedHashMap<>(encodeItemCompound(stack));
        root.put("DataVersion", new NbtInt(DATA_VERSION));
        try {
            ByteArrayOutputStream baos = new ByteArrayOutputStream();
            try (DataOutputStream out = new DataOutputStream(new GZIPOutputStream(baos))) {
                out.writeByte(TAG_COMPOUND);
                writeUtf(out, "");
                writeCompoundBody(out, root);
            }
            return baos.toByteArray();
        } catch (IOException error) {
            throw new UncheckedIOException(error);
        }
    }

    /** Decodes binary item save NBT produced by {@link #encodeItemBytes(ItemStack)}. */
    public static ItemStack decodeItemBytes(
            byte[] bytes, Material fallbackMaterial, int count) {
        Objects.requireNonNull(bytes, "bytes");
        if (bytes.length == 0) {
            return new ItemStack(Material.AIR, 0);
        }
        Map<String, NbtTag> root;
        try {
            InputStream plain = new ByteArrayInputStream(bytes);
            boolean compressed = bytes.length > 1 && bytes[0] == 0x1f && bytes[1] == (byte) 0x8b;
            DataInputStream in = new DataInputStream(compressed ? new GZIPInputStream(plain) : plain);
            byte rootType = in.readByte();
            if (rootType != TAG_COMPOUND) {
                throw new IllegalArgumentException("item bytes root tag must be a compound");
            }
            readUtf(in);
            root = readCompoundBody(in);
        } catch (IOException error) {
            throw new IllegalArgumentException("invalid binary nbt: " + error.getMessage(), error);
        }
        return decodeItemCompound(root, fallbackMaterial, count);
    }

    private static Map<String, NbtTag> encodeItemCompound(ItemStack stack) {
        if (stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0) {
            return null;
        }
        Map<String, NbtTag> root = new LinkedHashMap<>();
        root.put("id", new NbtString(stack.getType().getKey().toString()));
        root.put("count", new NbtInt(stack.getAmount()));
        if (stack.hasItemMeta()) {
            ItemMeta meta = stack.getItemMeta();
            if (meta != null) {
                Map<String, NbtTag> components = encodeComponents(stack, meta);
                if (!components.isEmpty()) {
                    root.put("components", new NbtCompound(components));
                }
            }
        }
        return root;
    }

    /**
     * Decodes a Base64 named binary NBT {@code nbt_base64} payload into an {@link ItemStack}.
     * Throws {@link IllegalArgumentException} on malformed Base64, corrupt NBT, or unknown item id.
     */
    public static ItemStack decodeItemBase64(String nbtBase64, Material fallbackMaterial, int count) {
        Objects.requireNonNull(nbtBase64, "nbtBase64");
        byte[] bytes;
        try {
            bytes = Base64.getDecoder().decode(nbtBase64);
        } catch (IllegalArgumentException invalidBase64) {
            throw new IllegalArgumentException("invalid nbt_base64", invalidBase64);
        }

        Map<String, NbtTag> root;
        try {
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes));
            byte rootType = in.readByte();
            if (rootType != TAG_COMPOUND) {
                throw new IllegalArgumentException("item nbt_base64 root tag must be a compound");
            }
            readUtf(in);
            root = readCompoundBody(in);
        } catch (IOException error) {
            throw new IllegalArgumentException("invalid binary nbt: " + error.getMessage(), error);
        }

        return decodeItemCompound(root, fallbackMaterial, count);
    }

    private static ItemStack decodeItemCompound(
            Map<String, NbtTag> root, Material fallbackMaterial, int count) {
        Material material = fallbackMaterial;
        if (root.get("id") instanceof NbtString idTag) {
            Material resolved = Material.matchMaterial(idTag.value());
            if (resolved == null) {
                throw new IllegalArgumentException("unknown item id in nbt: " + idTag.value());
            }
            material = resolved;
        }
        int resolvedCount = count;
        if (resolvedCount < 0 && root.get("count") instanceof NbtInt countTag) {
            resolvedCount = countTag.value();
        } else if (resolvedCount < 0) {
            resolvedCount = 1;
        }
        if (material == null || material == Material.AIR || resolvedCount <= 0) {
            return null;
        }

        ItemStack stack = new ItemStack(material, resolvedCount);
        if (root.get("components") instanceof NbtCompound components) {
            applyComponents(stack, components.entries());
        }
        return stack;
    }

    private static Map<String, NbtTag> encodeComponents(ItemStack stack, ItemMeta meta) {
        Map<String, NbtTag> components = new LinkedHashMap<>();
        if (meta.hasDisplayName()) {
            Component display = meta.displayName();
            String text = display != null
                    ? LegacyComponentSerializer.legacySection().serialize(display)
                    : meta.getDisplayName();
            components.put("minecraft:custom_name", new NbtString(text));
        }
        if (meta.hasItemName()) {
            Component itemName = meta.itemName();
            String text = itemName != null
                    ? LegacyComponentSerializer.legacySection().serialize(itemName)
                    : meta.getItemName();
            components.put("minecraft:item_name", new NbtString(text));
        }
        if (meta.hasLore()) {
            List<Component> lore = meta.lore();
            List<NbtTag> lines = new ArrayList<>();
            if (lore != null) {
                for (Component line : lore) {
                    lines.add(new NbtString(LegacyComponentSerializer.legacySection().serialize(line)));
                }
            }
            if (!lines.isEmpty()) {
                components.put("minecraft:lore", new NbtList(TAG_STRING, lines));
            }
        }
        if (meta instanceof Damageable damageable && damageable.hasDamage()) {
            components.put("minecraft:damage", new NbtInt(damageable.getDamage()));
        }
        if (meta instanceof Damageable damageable && damageable.hasMaxDamage()) {
            components.put("minecraft:max_damage", new NbtInt(damageable.getMaxDamage()));
        }
        if (meta.isUnbreakable()) {
            components.put("minecraft:unbreakable", new NbtCompound(Map.of()));
        }
        if (meta.isGlider()) {
            components.put("minecraft:glider", new NbtCompound(Map.of()));
        }
        if (meta.hasRarity()) {
            components.put(
                    "minecraft:rarity",
                    new NbtString(meta.getRarity().name().toLowerCase(Locale.ROOT)));
        }
        if (meta.hasEnchantmentGlintOverride()) {
            components.put(
                    "minecraft:enchantment_glint_override",
                    new NbtByte((byte) (Boolean.TRUE.equals(meta.getEnchantmentGlintOverride()) ? 1 : 0)));
        }
        if (meta.hasEnchants()) {
            Map<String, NbtTag> enchants = new LinkedHashMap<>();
            for (Map.Entry<Enchantment, Integer> entry : meta.getEnchants().entrySet()) {
                enchants.put(entry.getKey().getKey().toString(), new NbtInt(entry.getValue()));
            }
            components.put("minecraft:enchantments", new NbtCompound(enchants));
        }
        if (meta.hasCustomModelData()) {
            components.put(
                    "minecraft:custom_model_data",
                    new NbtCompound(Map.of(
                            "floats",
                            new NbtList(TAG_FLOAT, List.of(new NbtFloat((float) meta.getCustomModelData()))))));
        }
        if (meta instanceof FerriteItemMeta ferriteMeta) {
            if (ferriteMeta.damageResistantHolder() != null) {
                components.put(
                        "minecraft:damage_resistant",
                        new NbtCompound(Map.of(
                                "types", encodeHolderSet(ferriteMeta.damageResistantHolder()))));
            }
            if (ferriteMeta.hasUseRemainder()) {
                Map<String, NbtTag> remainderRoot = encodeItemCompound(ferriteMeta.getUseRemainder());
                if (remainderRoot != null) {
                    components.put("minecraft:use_remainder", new NbtCompound(remainderRoot));
                }
            }
            if (ferriteMeta.repairableItems() != null) {
                components.put(
                        "minecraft:repairable",
                        new NbtCompound(Map.of(
                                "items", encodeHolderSet(ferriteMeta.repairableItems()))));
            }
            if (ferriteMeta.canBreakPredicates() != null) {
                components.put(
                        "minecraft:can_break",
                        encodeBlockPredicates(ferriteMeta.canBreakPredicates()));
            }
            if (ferriteMeta.canPlaceOnPredicates() != null) {
                components.put(
                        "minecraft:can_place_on",
                        encodeBlockPredicates(ferriteMeta.canPlaceOnPredicates()));
            }
        }
        if (meta.hasItemModel()) {
            components.put("minecraft:item_model", new NbtString(meta.getItemModel().toString()));
        }
        if (meta.hasTooltipStyle()) {
            components.put("minecraft:tooltip_style", new NbtString(meta.getTooltipStyle().toString()));
        }
        if (meta instanceof FerriteItemMeta ferriteMeta) {
            for (Map.Entry<String, Object> entry : ferriteMeta.components().entrySet()) {
                components.putIfAbsent(entry.getKey(), fromTree(entry.getValue()));
            }
        }
        for (String field : ONLY_FIELDS) {
            Object given = stack.fieldData(field);
            if (given != null) {
                components.put(field, fromTree(FerriteComponentCodec.write(field, given)));
            }
        }
        if (meta.hasMaxStackSize()) {
            components.put("minecraft:max_stack_size", new NbtInt(meta.getMaxStackSize()));
        }
        if (meta.isHideTooltip()) {
            Map<String, NbtTag> display = new LinkedHashMap<>();
            if (components.get("minecraft:tooltip_display") instanceof NbtCompound given) {
                display.putAll(given.entries());
            }
            display.put("hide_tooltip", new NbtByte((byte) 1));
            components.put("minecraft:tooltip_display", new NbtCompound(display));
        }
        PersistentDataContainer pdc = meta.getPersistentDataContainer();
        if (!pdc.isEmpty()) {
            Map<String, NbtTag> customData = encodePdc(pdc);
            if (!customData.isEmpty()) {
                components.put("minecraft:custom_data", new NbtCompound(customData));
            }
        }
        return components;
    }

    private static NbtTag encodeBlockPredicates(List<FerriteHolderSet> predicates) {
        List<NbtTag> list = new ArrayList<>(predicates.size());
        for (FerriteHolderSet set : predicates) {
            list.add(new NbtCompound(Map.of("blocks", encodeHolderSet(set))));
        }
        return new NbtList(TAG_COMPOUND, list);
    }

    private static List<FerriteHolderSet> decodeBlockPredicates(NbtTag tag) {
        if (tag instanceof NbtCompound single) {
            FerriteHolderSet parsed = decodeHolderSet(single.entries().get("blocks"));
            return parsed == null ? null : List.of(parsed);
        }
        if (tag instanceof NbtList list) {
            List<FerriteHolderSet> result = new ArrayList<>(list.elements().size());
            for (NbtTag entry : list.elements()) {
                if (entry instanceof NbtCompound compound) {
                    FerriteHolderSet parsed = decodeHolderSet(compound.entries().get("blocks"));
                    if (parsed != null) {
                        result.add(parsed);
                    }
                }
            }
            return result.isEmpty() ? null : result;
        }
        return null;
    }

    private static NbtTag encodeHolderSet(FerriteHolderSet holderSet) {
        if (holderSet.tag() != null) {
            return new NbtString("#" + holderSet.tag());
        }
        List<NbtTag> entries = new ArrayList<>(holderSet.ids().size());
        for (String id : holderSet.ids()) {
            entries.add(new NbtString(id));
        }
        return new NbtList(TAG_STRING, entries);
    }

    private static FerriteHolderSet decodeHolderSet(NbtTag tag) {
        if (tag instanceof NbtString str) {
            if (str.value().startsWith("#")) {
                return FerriteHolderSet.ofTag(str.value());
            }
            return FerriteHolderSet.ofIds(List.of(str.value()));
        }
        if (tag instanceof NbtList list) {
            List<String> ids = new ArrayList<>(list.elements().size());
            for (NbtTag elem : list.elements()) {
                if (elem instanceof NbtString str) {
                    ids.add(str.value());
                }
            }
            return FerriteHolderSet.ofIds(ids);
        }
        return null;
    }

    private static void applyComponents(ItemStack stack, Map<String, NbtTag> components) {
        ItemMeta meta = stack.getItemMeta();
        if (meta == null) {
            return;
        }
        if (components.get("minecraft:custom_name") instanceof NbtString nameTag) {
            meta.displayName(LegacyComponentSerializer.legacySection().deserialize(nameTag.value()));
        }
        if (components.get("minecraft:item_name") instanceof NbtString itemNameTag) {
            meta.itemName(LegacyComponentSerializer.legacySection().deserialize(itemNameTag.value()));
        }
        if (components.get("minecraft:lore") instanceof NbtList loreTag) {
            List<Component> lines = new ArrayList<>();
            for (NbtTag entry : loreTag.elements()) {
                if (entry instanceof NbtString line) {
                    lines.add(LegacyComponentSerializer.legacySection().deserialize(line.value()));
                }
            }
            meta.lore(lines);
        }
        if (components.get("minecraft:damage") instanceof NbtInt dmg && meta instanceof Damageable damageable) {
            damageable.setDamage(dmg.value());
        }
        if (components.get("minecraft:max_damage") instanceof NbtInt maxDmg && meta instanceof Damageable damageable) {
            damageable.setMaxDamage(maxDmg.value());
        }
        if (components.containsKey("minecraft:unbreakable")) {
            meta.setUnbreakable(true);
        }
        if (components.containsKey("minecraft:glider")) {
            meta.setGlider(true);
        }
        if (components.get("minecraft:rarity") instanceof NbtString rarityTag) {
            meta.setRarity(ItemRarity.valueOf(rarityTag.value().toUpperCase(Locale.ROOT)));
        }
        if (meta instanceof FerriteItemMeta ferriteMeta) {
            if (components.get("minecraft:damage_resistant") instanceof NbtCompound dmgRes
                    && dmgRes.entries().get("types") != null) {
                FerriteHolderSet parsed = decodeHolderSet(dmgRes.entries().get("types"));
                if (parsed != null) {
                    ferriteMeta.setDamageResistantHolder(parsed);
                }
            }
            if (components.get("minecraft:use_remainder") instanceof NbtCompound remainderTag) {
                ferriteMeta.setUseRemainder(decodeItemCompound(remainderTag.entries(), null, -1));
            }
            if (components.get("minecraft:repairable") instanceof NbtCompound repairableTag
                    && repairableTag.entries().get("items") != null) {
                FerriteHolderSet parsed = decodeHolderSet(repairableTag.entries().get("items"));
                if (parsed != null) {
                    ferriteMeta.setRepairableItems(parsed);
                }
            }
            if (components.containsKey("minecraft:can_break")) {
                ferriteMeta.setCanBreakPredicates(
                        decodeBlockPredicates(components.get("minecraft:can_break")));
            }
            if (components.containsKey("minecraft:can_place_on")) {
                ferriteMeta.setCanPlaceOnPredicates(
                        decodeBlockPredicates(components.get("minecraft:can_place_on")));
            }
        }
        if (components.get("minecraft:max_stack_size") instanceof NbtInt maxStack) {
            meta.setMaxStackSize(maxStack.value());
        }
        if (components.get("minecraft:enchantment_glint_override") instanceof NbtByte glint) {
            meta.setEnchantmentGlintOverride(glint.value() != 0);
        }
        if (components.get("minecraft:enchantments") instanceof NbtCompound enchants) {
            var registry = RegistryAccess.registryAccess().getRegistry(RegistryKey.ENCHANTMENT);
            for (Map.Entry<String, NbtTag> entry : enchants.entries().entrySet()) {
                if (entry.getValue() instanceof NbtInt level) {
                    NamespacedKey key = NamespacedKey.fromString(entry.getKey());
                    Enchantment enchant = key == null ? null : registry.get(key);
                    if (enchant != null) {
                        meta.addEnchant(enchant, level.value(), true);
                    }
                }
            }
        }
        if (components.get("minecraft:custom_model_data") instanceof NbtCompound cmd
                && cmd.entries().get("floats") instanceof NbtList floats
                && !floats.elements().isEmpty()
                && floats.elements().get(0) instanceof NbtFloat first) {
            meta.setCustomModelData(Math.round(first.value()));
        }
        if (components.containsKey("minecraft:hide_tooltip")
                || components.get("minecraft:tooltip_display") instanceof NbtCompound display
                        && display.entries().get("hide_tooltip") instanceof NbtByte hidden
                        && hidden.value() != 0) {
            meta.setHideTooltip(true);
        }
        if (components.get("minecraft:item_model") instanceof NbtString model) {
            meta.setItemModel(NamespacedKey.fromString(model.value()));
        }
        if (components.get("minecraft:tooltip_style") instanceof NbtString style) {
            meta.setTooltipStyle(NamespacedKey.fromString(style.value()));
        }
        if (meta instanceof FerriteItemMeta ferriteMeta) {
            for (Map.Entry<String, NbtTag> entry : components.entrySet()) {
                if (!WITH_FIELDS.contains(entry.getKey())) {
                    ferriteMeta.component(entry.getKey(), toTree(entry.getValue()));
                }
            }
        }
        if (components.get("minecraft:custom_data") instanceof NbtCompound customData) {
            decodePdc(customData.entries(), meta.getPersistentDataContainer());
        }
        stack.setItemMeta(meta);
    }

    private static Map<String, NbtTag> encodePdc(PersistentDataContainer pdc) {
        Map<String, NbtTag> out = new LinkedHashMap<>();
        for (NamespacedKey key : pdc.getKeys()) {
            NbtTag tag = encodePdcKey(pdc, key);
            if (tag != null) {
                out.put(key.toString(), tag);
            }
        }
        return out;
    }

    private static NbtTag encodePdcKey(PersistentDataContainer pdc, NamespacedKey key) {
        if (pdc.has(key, PersistentDataType.BYTE)) {
            return new NbtByte(pdc.get(key, PersistentDataType.BYTE));
        }
        if (pdc.has(key, PersistentDataType.SHORT)) {
            return new NbtShort(pdc.get(key, PersistentDataType.SHORT));
        }
        if (pdc.has(key, PersistentDataType.INTEGER)) {
            return new NbtInt(pdc.get(key, PersistentDataType.INTEGER));
        }
        if (pdc.has(key, PersistentDataType.LONG)) {
            return new NbtLong(pdc.get(key, PersistentDataType.LONG));
        }
        if (pdc.has(key, PersistentDataType.FLOAT)) {
            return new NbtFloat(pdc.get(key, PersistentDataType.FLOAT));
        }
        if (pdc.has(key, PersistentDataType.DOUBLE)) {
            return new NbtDouble(pdc.get(key, PersistentDataType.DOUBLE));
        }
        if (pdc.has(key, PersistentDataType.BOOLEAN)) {
            return new NbtByte((byte) (Boolean.TRUE.equals(pdc.get(key, PersistentDataType.BOOLEAN)) ? 1 : 0));
        }
        if (pdc.has(key, PersistentDataType.STRING)) {
            return new NbtString(pdc.get(key, PersistentDataType.STRING));
        }
        if (pdc.has(key, PersistentDataType.BYTE_ARRAY)) {
            return new NbtByteArray(pdc.get(key, PersistentDataType.BYTE_ARRAY));
        }
        if (pdc.has(key, PersistentDataType.INTEGER_ARRAY)) {
            return new NbtIntArray(pdc.get(key, PersistentDataType.INTEGER_ARRAY));
        }
        if (pdc.has(key, PersistentDataType.LONG_ARRAY)) {
            return new NbtLongArray(pdc.get(key, PersistentDataType.LONG_ARRAY));
        }
        if (pdc.has(key, PersistentDataType.TAG_CONTAINER)) {
            PersistentDataContainer nested = pdc.get(key, PersistentDataType.TAG_CONTAINER);
            return nested == null ? null : new NbtCompound(encodePdc(nested));
        }
        return null;
    }

    private static void decodePdc(Map<String, NbtTag> entries, PersistentDataContainer pdc) {
        for (Map.Entry<String, NbtTag> entry : entries.entrySet()) {
            NamespacedKey key = NamespacedKey.fromString(entry.getKey());
            if (key == null) {
                continue;
            }
            switch (entry.getValue()) {
                case NbtByte b -> pdc.set(key, PersistentDataType.BYTE, b.value());
                case NbtShort s -> pdc.set(key, PersistentDataType.SHORT, s.value());
                case NbtInt i -> pdc.set(key, PersistentDataType.INTEGER, i.value());
                case NbtLong l -> pdc.set(key, PersistentDataType.LONG, l.value());
                case NbtFloat f -> pdc.set(key, PersistentDataType.FLOAT, f.value());
                case NbtDouble d -> pdc.set(key, PersistentDataType.DOUBLE, d.value());
                case NbtString str -> pdc.set(key, PersistentDataType.STRING, str.value());
                case NbtByteArray ba -> pdc.set(key, PersistentDataType.BYTE_ARRAY, ba.value());
                case NbtIntArray ia -> pdc.set(key, PersistentDataType.INTEGER_ARRAY, ia.value());
                case NbtLongArray la -> pdc.set(key, PersistentDataType.LONG_ARRAY, la.value());
                case NbtCompound nested -> {
                    PersistentDataContainer child = pdc.getAdapterContext().newPersistentDataContainer();
                    decodePdc(nested.entries(), child);
                    pdc.set(key, PersistentDataType.TAG_CONTAINER, child);
                }
                case NbtList ignored -> {}
            }
        }
    }

    private static void writeCompoundBody(DataOutputStream out, Map<String, NbtTag> entries)
            throws IOException {
        for (Map.Entry<String, NbtTag> entry : entries.entrySet()) {
            out.writeByte(entry.getValue().typeId());
            writeUtf(out, entry.getKey());
            entry.getValue().write(out);
        }
        out.writeByte(TAG_END);
    }

    private static Map<String, NbtTag> readCompoundBody(DataInputStream in) throws IOException {
        Map<String, NbtTag> entries = new LinkedHashMap<>();
        while (true) {
            byte type = in.readByte();
            if (type == TAG_END) {
                return entries;
            }
            String key = readUtf(in);
            entries.put(key, readTagPayload(type, in));
        }
    }

    private static NbtTag readTagPayload(byte type, DataInputStream in) throws IOException {
        return switch (type) {
            case TAG_BYTE -> new NbtByte(in.readByte());
            case TAG_SHORT -> new NbtShort(in.readShort());
            case TAG_INT -> new NbtInt(in.readInt());
            case TAG_LONG -> new NbtLong(in.readLong());
            case TAG_FLOAT -> new NbtFloat(in.readFloat());
            case TAG_DOUBLE -> new NbtDouble(in.readDouble());
            case TAG_BYTE_ARRAY -> {
                int len = in.readInt();
                byte[] arr = new byte[len];
                in.readFully(arr);
                yield new NbtByteArray(arr);
            }
            case TAG_STRING -> new NbtString(readUtf(in));
            case TAG_LIST -> {
                byte elemType = in.readByte();
                int len = in.readInt();
                List<NbtTag> list = new ArrayList<>(Math.max(0, len));
                for (int i = 0; i < len; i++) {
                    list.add(readTagPayload(elemType, in));
                }
                yield new NbtList(elemType, list);
            }
            case TAG_COMPOUND -> new NbtCompound(readCompoundBody(in));
            case TAG_INT_ARRAY -> {
                int len = in.readInt();
                int[] arr = new int[len];
                for (int i = 0; i < len; i++) {
                    arr[i] = in.readInt();
                }
                yield new NbtIntArray(arr);
            }
            case TAG_LONG_ARRAY -> {
                int len = in.readInt();
                long[] arr = new long[len];
                for (int i = 0; i < len; i++) {
                    arr[i] = in.readLong();
                }
                yield new NbtLongArray(arr);
            }
            default -> throw new IOException("unknown NBT tag type " + type);
        };
    }

    private static void writeUtf(DataOutputStream out, String value) throws IOException {
        byte[] bytes = value.getBytes(StandardCharsets.UTF_8);
        out.writeShort(bytes.length);
        out.write(bytes);
    }

    private static String readUtf(DataInputStream in) throws IOException {
        int len = in.readUnsignedShort();
        byte[] bytes = new byte[len];
        in.readFully(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    private sealed interface NbtTag
            permits NbtByte, NbtShort, NbtInt, NbtLong, NbtFloat, NbtDouble,
                    NbtByteArray, NbtString, NbtList, NbtCompound, NbtIntArray, NbtLongArray {
        byte typeId();

        void write(DataOutputStream out) throws IOException;
    }

    private record NbtByte(byte value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_BYTE;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeByte(value);
        }
    }

    private record NbtShort(short value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_SHORT;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeShort(value);
        }
    }

    private record NbtInt(int value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_INT;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeInt(value);
        }
    }

    private record NbtLong(long value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_LONG;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeLong(value);
        }
    }

    private record NbtFloat(float value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_FLOAT;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeFloat(value);
        }
    }

    private record NbtDouble(double value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_DOUBLE;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeDouble(value);
        }
    }

    private record NbtByteArray(byte[] value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_BYTE_ARRAY;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeInt(value.length);
            out.write(value);
        }
    }

    private record NbtString(String value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_STRING;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            writeUtf(out, value);
        }
    }

    private record NbtList(byte elementType, List<NbtTag> elements) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_LIST;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeByte(elementType);
            out.writeInt(elements.size());
            for (NbtTag element : elements) {
                element.write(out);
            }
        }
    }

    private record NbtCompound(Map<String, NbtTag> entries) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_COMPOUND;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            writeCompoundBody(out, entries);
        }
    }

    private record NbtIntArray(int[] value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_INT_ARRAY;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeInt(value.length);
            for (int v : value) {
                out.writeInt(v);
            }
        }
    }

    private record NbtLongArray(long[] value) implements NbtTag {
        @Override
        public byte typeId() {
            return TAG_LONG_ARRAY;
        }

        @Override
        public void write(DataOutputStream out) throws IOException {
            out.writeInt(value.length);
            for (long v : value) {
                out.writeLong(v);
            }
        }
    }
}
