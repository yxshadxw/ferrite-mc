package io.papermc.paper.datacomponent.item;

import dev.ferrite.api.item.FerriteComponentValues;
import java.util.List;
import java.util.Map;

/**
 * Where the API gets the values of item components from. It stands in this package because the API
 * keeps the interface to itself. Each value is the set of properties it was made with, see
 * {@link FerriteComponentValues}.
 */
public final class FerriteItemComponentTypes implements ItemComponentTypesBridge {

    public FerriteItemComponentTypes() {}

    @Override
    public ChargedProjectiles.Builder chargedProjectiles() {
        return FerriteComponentValues.builder(ChargedProjectiles.Builder.class, ChargedProjectiles.class, Map.of());
    }

    @Override
    public PotDecorations.Builder potDecorations() {
        return FerriteComponentValues.builder(PotDecorations.Builder.class, PotDecorations.class, Map.of());
    }

    @Override
    public ItemLore.Builder lore() {
        return FerriteComponentValues.builder(ItemLore.Builder.class, ItemLore.class, Map.of());
    }

    @Override
    public ItemEnchantments.Builder enchantments() {
        return FerriteComponentValues.builder(ItemEnchantments.Builder.class, ItemEnchantments.class, Map.of());
    }

    @Override
    public ItemAttributeModifiers.Builder modifiers() {
        return FerriteComponentValues.builder(ItemAttributeModifiers.Builder.class, ItemAttributeModifiers.class, Map.of());
    }

    @Override
    public FoodProperties.Builder food() {
        return FerriteComponentValues.builder(FoodProperties.Builder.class, FoodProperties.class, Map.of());
    }

    @Override
    public DyedItemColor.Builder dyedItemColor() {
        return FerriteComponentValues.builder(DyedItemColor.Builder.class, DyedItemColor.class, Map.of());
    }

    @Override
    public PotionContents.Builder potionContents() {
        return FerriteComponentValues.builder(PotionContents.Builder.class, PotionContents.class, Map.of());
    }

    @Override
    public BundleContents.Builder bundleContents() {
        return FerriteComponentValues.builder(BundleContents.Builder.class, BundleContents.class, Map.of());
    }

    @Override
    public SuspiciousStewEffects.Builder suspiciousStewEffects() {
        return FerriteComponentValues.builder(SuspiciousStewEffects.Builder.class, SuspiciousStewEffects.class, Map.of());
    }

    @Override
    public MapDecorations.Builder mapDecorations() {
        return FerriteComponentValues.builder(MapDecorations.Builder.class, MapDecorations.class, Map.of());
    }

    @Override
    public MapDecorations.DecorationEntry mapDecorationEntry(org.bukkit.map.MapCursor.Type type, double x, double z, float rotation) {
        return FerriteComponentValues.value(MapDecorations.DecorationEntry.class, Map.of("type", type, "x", x, "z", z, "rotation", rotation));
    }

    @Override
    public SeededContainerLoot.Builder seededContainerLoot(net.kyori.adventure.key.Key lootTable) {
        return FerriteComponentValues.builder(SeededContainerLoot.Builder.class, SeededContainerLoot.class, Map.of("lootTable", lootTable));
    }

    @Override
    public WrittenBookContent.Builder writtenBookContent(io.papermc.paper.text.Filtered<String> title, String author) {
        return FerriteComponentValues.builder(WrittenBookContent.Builder.class, WrittenBookContent.class, Map.of("title", title, "author", author));
    }

    @Override
    public WritableBookContent.Builder writeableBookContent() {
        return FerriteComponentValues.builder(WritableBookContent.Builder.class, WritableBookContent.class, Map.of());
    }

    @Override
    public ItemArmorTrim.Builder itemArmorTrim(org.bukkit.inventory.meta.trim.ArmorTrim armorTrim) {
        return FerriteComponentValues.builder(ItemArmorTrim.Builder.class, ItemArmorTrim.class, Map.of("armorTrim", armorTrim));
    }

    @Override
    public LodestoneTracker.Builder lodestoneTracker() {
        return FerriteComponentValues.builder(LodestoneTracker.Builder.class, LodestoneTracker.class, Map.of());
    }

    @Override
    public Fireworks.Builder fireworks() {
        return FerriteComponentValues.builder(Fireworks.Builder.class, Fireworks.class, Map.of());
    }

    @Override
    public ResolvableProfile.Builder resolvableProfile() {
        return FerriteComponentValues.builder(ResolvableProfile.Builder.class, ResolvableProfile.class, Map.of());
    }

    @Override
    public ResolvableProfile.SkinPatchBuilder skinPatch() {
        return FerriteComponentValues.builder(ResolvableProfile.SkinPatchBuilder.class, ResolvableProfile.SkinPatch.class, Map.of());
    }

    @Override
    public ResolvableProfile.SkinPatch emptySkinPatch() {
        return FerriteComponentValues.value(ResolvableProfile.SkinPatch.class, Map.of());
    }

    @Override
    public BannerPatternLayers.Builder bannerPatternLayers() {
        return FerriteComponentValues.builder(BannerPatternLayers.Builder.class, BannerPatternLayers.class, Map.of());
    }

    @Override
    public BlockItemDataProperties.Builder blockItemStateProperties() {
        return () -> new dev.ferrite.api.item.FerriteBlockItemData(Map.of());
    }

    @Override
    public ItemContainerContents.Builder itemContainerContents() {
        return FerriteComponentValues.builder(ItemContainerContents.Builder.class, ItemContainerContents.class, Map.of());
    }

    @Override
    public JukeboxPlayable.Builder jukeboxPlayable(org.bukkit.JukeboxSong jukeboxSong) {
        return FerriteComponentValues.builder(JukeboxPlayable.Builder.class, JukeboxPlayable.class, Map.of("jukeboxSong", jukeboxSong));
    }

    @Override
    public Tool.Builder tool() {
        return FerriteComponentValues.builder(Tool.Builder.class, Tool.class, Map.of());
    }

    @Override
    public Tool.Rule toolRule(io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.block.BlockType> blocks, Float speed, net.kyori.adventure.util.TriState correctForDrops) {
        return FerriteComponentValues.value(Tool.Rule.class, Map.of("blocks", blocks, "speed", speed, "correctForDrops", correctForDrops));
    }

    @Override
    public ItemAdventurePredicate.Builder itemAdventurePredicate() {
        return FerriteComponentValues.builder(ItemAdventurePredicate.Builder.class, ItemAdventurePredicate.class, Map.of());
    }

    @Override
    public CustomModelData.Builder customModelData() {
        return FerriteComponentValues.builder(CustomModelData.Builder.class, CustomModelData.class, Map.of());
    }

    @Override
    public MapId mapId(int id) {
        return FerriteComponentValues.value(MapId.class, Map.of("id", id));
    }

    @Override
    public UseRemainder useRemainder(org.bukkit.inventory.ItemStack transformInto) {
        return FerriteComponentValues.value(UseRemainder.class, Map.of("transformInto", transformInto));
    }

    @Override
    public Consumable.Builder consumable() {
        return FerriteComponentValues.builder(Consumable.Builder.class, Consumable.class, Map.of());
    }

    @Override
    public UseCooldown.Builder useCooldown(float seconds) {
        return FerriteComponentValues.builder(UseCooldown.Builder.class, UseCooldown.class, Map.of("seconds", seconds));
    }

    @Override
    public DamageResistant damageResistant(io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.damage.DamageType> types) {
        return FerriteComponentValues.value(DamageResistant.class, Map.of("types", types));
    }

    @Override
    public Enchantable enchantable(int value) {
        return FerriteComponentValues.value(Enchantable.class, Map.of("value", value));
    }

    @Override
    public Repairable repairable(io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.inventory.ItemType> types) {
        return FerriteComponentValues.value(Repairable.class, Map.of("types", types));
    }

    @Override
    public Equippable.Builder equippable(org.bukkit.inventory.EquipmentSlot slot) {
        return FerriteComponentValues.builder(Equippable.Builder.class, Equippable.class, Map.of("slot", slot));
    }

    @Override
    public DeathProtection.Builder deathProtection() {
        return FerriteComponentValues.builder(DeathProtection.Builder.class, DeathProtection.class, Map.of());
    }

    @Override
    public OminousBottleAmplifier ominousBottleAmplifier(int amplifier) {
        return FerriteComponentValues.value(OminousBottleAmplifier.class, Map.of("amplifier", amplifier));
    }

    @Override
    public BlocksAttacks.Builder blocksAttacks() {
        return FerriteComponentValues.builder(BlocksAttacks.Builder.class, BlocksAttacks.class, Map.of());
    }

    @Override
    public TooltipDisplay.Builder tooltipDisplay() {
        return FerriteComponentValues.builder(TooltipDisplay.Builder.class, TooltipDisplay.class, Map.of());
    }

    @Override
    public Weapon.Builder weapon() {
        return FerriteComponentValues.builder(Weapon.Builder.class, Weapon.class, Map.of());
    }

    @Override
    public KineticWeapon.Builder kineticWeapon() {
        return FerriteComponentValues.builder(KineticWeapon.Builder.class, KineticWeapon.class, Map.of());
    }

    @Override
    public KineticWeapon.Condition kineticWeaponCondition(int maxDurationTicks, float minSpeed, float minRelativeSpeed) {
        return FerriteComponentValues.value(KineticWeapon.Condition.class, Map.of("maxDurationTicks", maxDurationTicks, "minSpeed", minSpeed, "minRelativeSpeed", minRelativeSpeed));
    }

    @Override
    public UseEffects.Builder useEffects() {
        return FerriteComponentValues.builder(UseEffects.Builder.class, UseEffects.class, Map.of());
    }

    @Override
    public PiercingWeapon.Builder piercingWeapon() {
        return FerriteComponentValues.builder(PiercingWeapon.Builder.class, PiercingWeapon.class, Map.of());
    }

    @Override
    public AttackRange.Builder attackRange() {
        return FerriteComponentValues.builder(AttackRange.Builder.class, AttackRange.class, Map.of());
    }

    @Override
    public SwingAnimation.Builder swingAnimation() {
        return FerriteComponentValues.builder(SwingAnimation.Builder.class, SwingAnimation.class, Map.of());
    }

    @Override
    public SulfurCubeContent sulfurCubeContent(org.bukkit.inventory.ItemStack absorbedItem) {
        return FerriteComponentValues.value(SulfurCubeContent.class, Map.of("absorbedItem", absorbedItem));
    }

    @Override
    public MobVisibility mobVisibility(io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.entity.EntityType> targetingEntityTypes, float visibility) {
        return FerriteComponentValues.value(MobVisibility.class, Map.of("targetingEntityTypes", targetingEntityTypes, "visibility", visibility));
    }

    @Override
    public VillagerFood villagerFood(int nutrition) {
        return FerriteComponentValues.value(VillagerFood.class, Map.of("nutrition", nutrition));
    }

    @Override
    public SignText.Builder signText() {
        return FerriteComponentValues.builder(SignText.Builder.class, SignText.class, Map.of());
    }

    @Override
    public ResolvableProfile resolvableProfile(com.destroystokyo.paper.profile.PlayerProfile profile) {
        ResolvableProfile.Builder builder = resolvableProfile();
        if (profile.getName() != null && !profile.getName().isEmpty()) {
            builder.name(profile.getName());
        }
        if (profile.getId() != null) {
            builder.uuid(profile.getId());
        }
        return builder.addProperties(List.copyOf(profile.getProperties())).build();
    }
}
