package dev.ferrite.api.server;

import com.google.gson.JsonObject;
import dev.ferrite.api.internal.Unsupported;
import dev.ferrite.api.item.FerriteItemNbt;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.event.HoverEvent;
import org.bukkit.Bukkit;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.UnsafeValues;
import org.bukkit.World;
import org.bukkit.advancement.Advancement;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Entity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.material.MaterialData;
import org.bukkit.plugin.InvalidPluginException;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.potion.PotionType;

/** The part of the API that is meant for the API itself, and which plugins use anyway. */
@SuppressWarnings({"deprecation", "removal"})
final class FerriteUnsafe implements UnsafeValues {

    /** The versions of the API a plugin may ask for in its description. */
    private static final int FIRST_API = 13;

    private final int dataVersion;
    private final int protocol;

    FerriteUnsafe(int dataVersion, int protocol) {
        this.dataVersion = dataVersion;
        this.protocol = protocol;
    }

    @Override
    public Material toLegacy(Material material) {
        return material == null ? null : FerriteLegacyMaterials.legacy(material);
    }

    @Override
    public Material fromLegacy(Material material) {
        return material == null ? null : FerriteLegacyMaterials.modern(material, 0);
    }

    @Override
    public Material fromLegacy(MaterialData material) {
        return fromLegacy(material, false);
    }

    @Override
    public Material fromLegacy(MaterialData material, boolean itemPriority) {
        return FerriteLegacyMaterials.modern(material.getItemType(), material.getData());
    }

    @Override
    public BlockData fromLegacy(Material material, byte data) {
        return Bukkit.createBlockData(FerriteLegacyMaterials.modern(material, data));
    }

    @Override
    public Material getMaterial(String name, int version) {
        Material known = Material.getMaterial(name);
        if (known != null) {
            return known;
        }
        Material old = Material.getMaterial("LEGACY_" + name);
        return old == null ? null : FerriteLegacyMaterials.modern(old, 0);
    }

    @Override
    public int getDataVersion() {
        return this.dataVersion;
    }

    @Override
    public ItemStack modifyItemStack(ItemStack stack, String arguments) {
        ItemStack changed = Bukkit.getItemFactory().createItemStack(stack.getType().getKey() + arguments);
        stack.setItemMeta(changed.getItemMeta());
        return stack;
    }

    @Override
    public void checkSupported(PluginDescriptionFile description) throws InvalidPluginException {
        String wanted = description.getAPIVersion();
        if (wanted != null && !isSupportedApiVersion(wanted)) {
            throw new InvalidPluginException("Unsupported API version " + wanted);
        }
    }

    @Override
    public byte[] processClass(PluginDescriptionFile description, String path, byte[] bytes) {
        return bytes;
    }

    @Override
    public Advancement loadAdvancement(Key key, String advancement, boolean reload) {
        throw Unsupported.exception("UnsafeValues#loadAdvancement");
    }

    @Override
    public List<Advancement> loadAdvancements(Map<Key, String> advancements, boolean reload) {
        throw Unsupported.exception("UnsafeValues#loadAdvancements");
    }

    @Override
    public boolean removeAdvancement(NamespacedKey key) {
        return false;
    }

    @Override
    public PotionType.InternalPotionData getInternalPotionData(NamespacedKey key) {
        return FerritePotions.of(key);
    }

    @Override
    public String get(Class<?> type, String name) {
        return name;
    }

    @Override
    public <B extends Keyed> B get(RegistryKey<B> registry, NamespacedKey key) {
        return RegistryAccess.registryAccess().getRegistry(registry).get(key);
    }

    @Override
    public boolean isSupportedApiVersion(String version) {
        String[] parts = version.split("\\.");
        try {
            int major = Integer.parseInt(parts[0]);
            return major > 1 || parts.length > 1 && Integer.parseInt(parts[1]) >= FIRST_API;
        } catch (NumberFormatException notAVersion) {
            return false;
        }
    }

    @Override
    public JsonObject serializeItemAsJson(ItemStack stack) {
        JsonObject json = FerriteItemNbt.encodeItemJson(stack);
        json.addProperty("DataVersion", this.dataVersion);
        return json;
    }

    @Override
    public ItemStack deserializeItemFromJson(JsonObject json) {
        return FerriteItemNbt.decodeItemJson(json);
    }

    @Override
    public byte[] serializeEntity(
            Entity entity, io.papermc.paper.entity.EntitySerializationFlag... flags) {
        throw Unsupported.exception("UnsafeValues#serializeEntity");
    }

    @Override
    public Entity deserializeEntity(
            byte[] data, World world, boolean preserveUuid, boolean preservePassengers) {
        throw Unsupported.exception("UnsafeValues#deserializeEntity");
    }

    @Override
    public int nextEntityId(World world) {
        // Far above the numbers the server gives out, for entities only shown to clients.
        return NEXT_ENTITY.getAndIncrement();
    }

    private static final java.util.concurrent.atomic.AtomicInteger NEXT_ENTITY =
            new java.util.concurrent.atomic.AtomicInteger(1 << 30);

    @Override
    public String getMainLevelName() {
        return Bukkit.getWorlds().isEmpty() ? "world" : Bukkit.getWorlds().getFirst().getName();
    }

    @Override
    public int getProtocolVersion() {
        return this.protocol;
    }

    @Override
    public ItemStack deserializeStack(Map<String, Object> saved) {
        return ItemStack.deserialize(saved);
    }

    @Override
    public ItemStack deserializeItemHover(HoverEvent.ShowItem hover) {
        Material material = Material.matchMaterial(hover.item().asString());
        return material == null ? ItemStack.empty() : new ItemStack(material, hover.count());
    }
}
