package dev.ferrite.api.entity;

import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.item.FerriteItemTree;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import org.bukkit.Material;
import org.bukkit.entity.Entity;
import org.bukkit.inventory.EntityEquipment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/** What a living entity that is not a player wears and holds, in its saved data. */
public final class FerriteEntityEquipment implements EntityEquipment {

    public static final float DEFAULT_DROP_CHANCE = 0.085f;

    private final FerriteEntity holder;

    FerriteEntityEquipment(FerriteEntity holder) {
        this.holder = holder;
    }

    /** The name of a slot in the saved data; {@code null} for one entities do not have. */
    private static String name(EquipmentSlot slot) {
        return switch (Objects.requireNonNull(slot, "slot")) {
            case HAND -> "mainhand";
            case OFF_HAND -> "offhand";
            case FEET -> "feet";
            case LEGS -> "legs";
            case CHEST -> "chest";
            case HEAD -> "head";
            case BODY -> "body";
            case SADDLE -> "saddle";
            default -> null;
        };
    }

    @Override
    public void setItem(EquipmentSlot slot, ItemStack item) {
        setItem(slot, item, false);
    }

    @Override
    public void setItem(EquipmentSlot slot, ItemStack item, boolean silent) {
        String name = name(slot);
        if (name == null) {
            return;
        }
        Map<String, Object> worn = new LinkedHashMap<>(FerriteItemTree.map(this.holder.get("equipment")));
        if (item == null || item.getType().isAir() || item.getAmount() <= 0) {
            worn.remove(name);
        } else {
            worn.put(name, FerriteItemNbt.itemTree(item));
        }
        this.holder.put("equipment", worn.isEmpty() ? null : worn);
    }

    @Override
    public ItemStack getItem(EquipmentSlot slot) {
        String name = name(slot);
        Object tree = name == null ? null : FerriteItemTree.map(this.holder.get("equipment")).get(name);
        return tree == null ? null : FerriteItemNbt.treeItem(tree);
    }

    @Override
    public ItemStack getItemInMainHand() {
        ItemStack item = getItem(EquipmentSlot.HAND);
        return item != null ? item : new ItemStack(Material.AIR);
    }

    @Override
    public void setItemInMainHand(ItemStack item) {
        setItem(EquipmentSlot.HAND, item);
    }

    @Override
    public void setItemInMainHand(ItemStack item, boolean silent) {
        setItem(EquipmentSlot.HAND, item, silent);
    }

    @Override
    public ItemStack getItemInOffHand() {
        ItemStack item = getItem(EquipmentSlot.OFF_HAND);
        return item != null ? item : new ItemStack(Material.AIR);
    }

    @Override
    public void setItemInOffHand(ItemStack item) {
        setItem(EquipmentSlot.OFF_HAND, item);
    }

    @Override
    public void setItemInOffHand(ItemStack item, boolean silent) {
        setItem(EquipmentSlot.OFF_HAND, item, silent);
    }

    @Override
    @Deprecated
    public ItemStack getItemInHand() {
        return getItemInMainHand();
    }

    @Override
    @Deprecated
    public void setItemInHand(ItemStack stack) {
        setItemInMainHand(stack);
    }

    @Override
    public ItemStack getHelmet() {
        return getItem(EquipmentSlot.HEAD);
    }

    @Override
    public void setHelmet(ItemStack helmet) {
        setItem(EquipmentSlot.HEAD, helmet);
    }

    @Override
    public void setHelmet(ItemStack helmet, boolean silent) {
        setItem(EquipmentSlot.HEAD, helmet, silent);
    }

    @Override
    public ItemStack getChestplate() {
        return getItem(EquipmentSlot.CHEST);
    }

    @Override
    public void setChestplate(ItemStack chestplate) {
        setItem(EquipmentSlot.CHEST, chestplate);
    }

    @Override
    public void setChestplate(ItemStack chestplate, boolean silent) {
        setItem(EquipmentSlot.CHEST, chestplate, silent);
    }

    @Override
    public ItemStack getLeggings() {
        return getItem(EquipmentSlot.LEGS);
    }

    @Override
    public void setLeggings(ItemStack leggings) {
        setItem(EquipmentSlot.LEGS, leggings);
    }

    @Override
    public void setLeggings(ItemStack leggings, boolean silent) {
        setItem(EquipmentSlot.LEGS, leggings, silent);
    }

    @Override
    public ItemStack getBoots() {
        return getItem(EquipmentSlot.FEET);
    }

    @Override
    public void setBoots(ItemStack boots) {
        setItem(EquipmentSlot.FEET, boots);
    }

    @Override
    public void setBoots(ItemStack boots, boolean silent) {
        setItem(EquipmentSlot.FEET, boots, silent);
    }

    @Override
    public ItemStack[] getArmorContents() {
        return new ItemStack[] {getBoots(), getLeggings(), getChestplate(), getHelmet()};
    }

    @Override
    public void setArmorContents(ItemStack[] items) {
        if (items == null) {
            setBoots(null);
            setLeggings(null);
            setChestplate(null);
            setHelmet(null);
            return;
        }
        setBoots(items.length > 0 ? items[0] : null);
        setLeggings(items.length > 1 ? items[1] : null);
        setChestplate(items.length > 2 ? items[2] : null);
        setHelmet(items.length > 3 ? items[3] : null);
    }

    @Override
    public void clear() {
        setItem(EquipmentSlot.HAND, null);
        setItem(EquipmentSlot.OFF_HAND, null);
        setItem(EquipmentSlot.FEET, null);
        setItem(EquipmentSlot.LEGS, null);
        setItem(EquipmentSlot.CHEST, null);
        setItem(EquipmentSlot.HEAD, null);
    }

    @Override
    @Deprecated
    public float getItemInHandDropChance() {
        return getItemInMainHandDropChance();
    }

    @Override
    @Deprecated
    public void setItemInHandDropChance(float chance) {
        setItemInMainHandDropChance(chance);
    }

    @Override
    public float getItemInMainHandDropChance() {
        return getDropChance(EquipmentSlot.HAND);
    }

    @Override
    public void setItemInMainHandDropChance(float chance) {
        setDropChance(EquipmentSlot.HAND, chance);
    }

    @Override
    public float getItemInOffHandDropChance() {
        return getDropChance(EquipmentSlot.OFF_HAND);
    }

    @Override
    public void setItemInOffHandDropChance(float chance) {
        setDropChance(EquipmentSlot.OFF_HAND, chance);
    }

    @Override
    public float getHelmetDropChance() {
        return getDropChance(EquipmentSlot.HEAD);
    }

    @Override
    public void setHelmetDropChance(float chance) {
        setDropChance(EquipmentSlot.HEAD, chance);
    }

    @Override
    public float getChestplateDropChance() {
        return getDropChance(EquipmentSlot.CHEST);
    }

    @Override
    public void setChestplateDropChance(float chance) {
        setDropChance(EquipmentSlot.CHEST, chance);
    }

    @Override
    public float getLeggingsDropChance() {
        return getDropChance(EquipmentSlot.LEGS);
    }

    @Override
    public void setLeggingsDropChance(float chance) {
        setDropChance(EquipmentSlot.LEGS, chance);
    }

    @Override
    public float getBootsDropChance() {
        return getDropChance(EquipmentSlot.FEET);
    }

    @Override
    public void setBootsDropChance(float chance) {
        setDropChance(EquipmentSlot.FEET, chance);
    }

    @Override
    public Entity getHolder() {
        return this.holder.self();
    }

    @Override
    public float getDropChance(EquipmentSlot slot) {
        String name = name(slot);
        Object chance = name == null ? null : FerriteItemTree.map(this.holder.get("drop_chances")).get(name);
        return chance instanceof Number number ? number.floatValue() : DEFAULT_DROP_CHANCE;
    }

    @Override
    public void setDropChance(EquipmentSlot slot, float chance) {
        String name = name(slot);
        if (!Float.isFinite(chance)) {
            throw new IllegalArgumentException("drop chance must be finite");
        }
        if (name != null) {
            Map<String, Object> chances = new LinkedHashMap<>(FerriteItemTree.map(this.holder.get("drop_chances")));
            chances.put(name, chance);
            this.holder.put("drop_chances", chances);
        }
    }
}
