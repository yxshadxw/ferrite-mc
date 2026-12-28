package dev.ferrite.api;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.destroystokyo.paper.profile.ProfileProperty;
import dev.ferrite.api.item.FerriteItemNbt;
import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.BannerPatternLayers;
import io.papermc.paper.datacomponent.item.BlocksAttacks;
import io.papermc.paper.datacomponent.item.BundleContents;
import io.papermc.paper.datacomponent.item.Consumable;
import io.papermc.paper.datacomponent.item.DeathProtection;
import io.papermc.paper.datacomponent.item.DyedItemColor;
import io.papermc.paper.datacomponent.item.Fireworks;
import io.papermc.paper.datacomponent.item.FoodProperties;
import io.papermc.paper.datacomponent.item.ItemContainerContents;
import io.papermc.paper.datacomponent.item.ItemEnchantments;
import io.papermc.paper.datacomponent.item.ItemLore;
import io.papermc.paper.datacomponent.item.PotionContents;
import io.papermc.paper.datacomponent.item.ResolvableProfile;
import io.papermc.paper.datacomponent.item.TooltipDisplay;
import io.papermc.paper.datacomponent.item.Weapon;
import io.papermc.paper.datacomponent.item.WrittenBookContent;
import io.papermc.paper.datacomponent.item.blocksattacks.DamageReduction;
import io.papermc.paper.datacomponent.item.consumable.ConsumeEffect;
import io.papermc.paper.datacomponent.item.consumable.ItemUseAnimation;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FireworkEffect;
import org.bukkit.Material;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.banner.PatternType;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.Rabbit;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;
import dev.ferrite.api.test.TestServer;
import org.junit.jupiter.api.Test;

/** Sets item data through the component API and reads it from the saved form of the item. */
class ItemDataComponentTest {

    private static <T> void keeps(Material material, DataComponentType.Valued<T> type, T value) {
        ItemStack stack = new ItemStack(material);
        stack.setData(type, value);
        assertTrue(stack.isDataOverridden(type), type.key().asString());
        ItemStack saved = FerriteItemNbt.decodeItemBase64(FerriteItemNbt.encodeItemBase64(stack), null, -1);
        assertEquals(value, saved.getData(type), type.key().asString());
        assertTrue(saved.getDataTypes().contains(type), type.key().asString());
        saved.resetData(type);
        assertFalse(saved.isDataOverridden(type), type.key().asString());
    }

    @Test
    void valuesSurviveBeingSaved() throws Exception {
        try (TestServer server = new TestServer()) {
            ItemStack apple = new ItemStack(Material.APPLE, 3);
            PotionEffect speed = new PotionEffect(PotionEffectType.SPEED, 200, 1);

            keeps(Material.STONE, DataComponentTypes.REPAIR_COST, 7);
            keeps(Material.STONE, DataComponentTypes.MINIMUM_ATTACK_CHARGE, 0.5f);
            keeps(Material.STONE, DataComponentTypes.NOTE_BLOCK_SOUND, Key.key("minecraft:block.bell.use"));
            keeps(Material.STONE, DataComponentTypes.DYE, DyeColor.LIGHT_BLUE);
            keeps(Material.STONE, DataComponentTypes.RABBIT_VARIANT, Rabbit.Type.THE_KILLER_BUNNY);
            keeps(Material.STONE, DataComponentTypes.RECIPES, List.of(Key.key("minecraft:stick")));
            keeps(Material.STONE, DataComponentTypes.WEAPON,
                    Weapon.weapon().itemDamagePerAttack(3).disableBlockingForSeconds(2.5f).build());
            keeps(Material.LEATHER_BOOTS, DataComponentTypes.DYED_COLOR, DyedItemColor.dyedItemColor(Color.AQUA));
            keeps(Material.BUNDLE, DataComponentTypes.BUNDLE_CONTENTS,
                    BundleContents.bundleContents().add(apple).add(new ItemStack(Material.STONE)).build());
            keeps(Material.CHEST, DataComponentTypes.CONTAINER,
                    ItemContainerContents.containerContents().addAll(List.of(ItemStack.empty(), apple)).build());
            keeps(Material.FIREWORK_ROCKET, DataComponentTypes.FIREWORKS,
                    Fireworks.fireworks()
                            .flightDuration(3)
                            .addEffect(FireworkEffect.builder().withColor(Color.RED).trail(true).build())
                            .build());
            keeps(Material.WHITE_BANNER, DataComponentTypes.BANNER_PATTERNS,
                    BannerPatternLayers.bannerPatternLayers()
                            .add(new Pattern(DyeColor.RED, PatternType.CREEPER))
                            .build());
            keeps(Material.ENCHANTED_BOOK, DataComponentTypes.STORED_ENCHANTMENTS,
                    ItemEnchantments.itemEnchantments().add(Enchantment.SHARPNESS, 4).build());
            keeps(Material.TOTEM_OF_UNDYING, DataComponentTypes.DEATH_PROTECTION,
                    DeathProtection.deathProtection()
                            .addEffect(ConsumeEffect.clearAllStatusEffects())
                            .addEffect(ConsumeEffect.applyStatusEffects(List.of(speed), 0.5f))
                            .build());
            keeps(Material.APPLE, DataComponentTypes.CONSUMABLE,
                    Consumable.consumable()
                            .consumeSeconds(0.5f)
                            .animation(ItemUseAnimation.DRINK)
                            .addEffect(ConsumeEffect.teleportRandomlyEffect(8, true))
                            .addEffect(ConsumeEffect.playSoundConsumeEffect(Key.key("minecraft:block.bell.use")))
                            .build());
            keeps(Material.SHIELD, DataComponentTypes.BLOCKS_ATTACKS,
                    BlocksAttacks.blocksAttacks()
                            .blockDelaySeconds(1)
                            .addDamageReduction(DamageReduction.damageReduction().base(1).factor(0.5f).build())
                            .build());
            keeps(Material.WRITTEN_BOOK, DataComponentTypes.WRITTEN_BOOK_CONTENT,
                    WrittenBookContent.writtenBookContent("Title", "Author")
                            .addPage(Component.text("one"))
                            .addPage(Component.text("two"))
                            .generation(1)
                            .build());
            keeps(Material.PLAYER_HEAD, DataComponentTypes.PROFILE,
                    ResolvableProfile.resolvableProfile()
                            .uuid(new UUID(1, 2))
                            .name("Steve")
                            .addProperty(new ProfileProperty("textures", "abc"))
                            .build());
            keeps(Material.STONE, DataComponentTypes.TOOLTIP_DISPLAY,
                    TooltipDisplay.tooltipDisplay()
                            .hideTooltip(false)
                            .addHiddenComponents(DataComponentTypes.ENCHANTMENTS, DataComponentTypes.DAMAGE)
                            .build());
        }
    }

    @Test
    void componentsAndMetasAreTwoViewsOfTheSameItem() throws Exception {
        try (TestServer server = new TestServer()) {
            ItemStack potion = new ItemStack(Material.POTION);
            potion.setData(
                    DataComponentTypes.POTION_CONTENTS,
                    PotionContents.potionContents().potion(PotionType.SWIFTNESS).customColor(Color.RED).build());
            assertEquals(PotionType.SWIFTNESS, ((PotionMeta) potion.getItemMeta()).getBasePotionType());

            potion.editMeta(PotionMeta.class, meta -> meta.setColor(Color.BLUE));
            PotionContents contents = potion.getData(DataComponentTypes.POTION_CONTENTS);
            assertEquals(Color.BLUE, contents.customColor());
            assertEquals(PotionEffectType.SPEED, contents.allEffects().getFirst().getType());
        }
    }

    @Test
    void itemsHaveTheComponentsOfTheirType() throws Exception {
        try (TestServer server = new TestServer()) {
            ItemStack apple = new ItemStack(Material.APPLE);
            FoodProperties food = apple.getData(DataComponentTypes.FOOD);
            assertEquals(4, food.nutrition());
            assertTrue(apple.hasData(DataComponentTypes.CONSUMABLE));
            assertFalse(apple.isDataOverridden(DataComponentTypes.FOOD));
            assertFalse(apple.hasItemMeta());

            apple.unsetData(DataComponentTypes.FOOD);
            assertNull(apple.getData(DataComponentTypes.FOOD));
            assertFalse(apple.hasData(DataComponentTypes.FOOD));
            assertTrue(apple.isDataOverridden(DataComponentTypes.FOOD));
            ItemStack saved = FerriteItemNbt.decodeItemBase64(FerriteItemNbt.encodeItemBase64(apple), null, -1);
            assertFalse(saved.hasData(DataComponentTypes.FOOD));

            apple.resetData(DataComponentTypes.FOOD);
            assertEquals(food, apple.getData(DataComponentTypes.FOOD));
        }
    }

    @Test
    void buildersStartFromTheValueTheyAreMadeOf() throws Exception {
        try (TestServer server = new TestServer()) {
            Consumable first = Consumable.consumable().consumeSeconds(3).build();
            assertEquals(Key.key("minecraft:entity.generic.eat"), first.sound());
            Consumable second = first.toBuilder().hasConsumeParticles(false).build();
            assertEquals(3, second.consumeSeconds());
            assertNotEquals(first, second);
            assertEquals(first, second.toBuilder().hasConsumeParticles(true).build());
            assertEquals(1, ItemLore.lore(List.of(Component.text("a"))).styledLines().size());
        }
    }
}
