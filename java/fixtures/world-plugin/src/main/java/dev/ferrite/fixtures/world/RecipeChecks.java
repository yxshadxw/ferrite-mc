package dev.ferrite.fixtures.world;

import static dev.ferrite.fixtures.world.WorldPlugin.same;
import static dev.ferrite.fixtures.world.WorldPlugin.yes;

import java.util.Iterator;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ComplexRecipe;
import org.bukkit.inventory.FurnaceRecipe;
import org.bukkit.inventory.ItemCraftResult;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.RecipeChoice;
import org.bukkit.inventory.ShapedRecipe;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.inventory.SmithingTransformRecipe;
import org.bukkit.inventory.SmithingTrimRecipe;
import org.bukkit.inventory.StonecuttingRecipe;

/** Recipes that plugins read, add, take away and hand out. */
final class RecipeChecks {
    private RecipeChecks() {}

    static void register(WorldPlugin plugin) {
        NamespacedKey relic = new NamespacedKey(plugin, "relic");
        NamespacedKey gold = new NamespacedKey(plugin, "gold");
        plugin.check("recipes-vanilla", () -> {
            ShapedRecipe table = (ShapedRecipe) recipe("crafting_table");
            same(Material.CRAFTING_TABLE, table.getResult().getType());
            same(List.of("##", "##"), List.of(table.getShape()));
            yes(table.getChoiceMap().get('#').test(new ItemStack(Material.CHERRY_PLANKS)), "any planks");
            FurnaceRecipe potato = (FurnaceRecipe) recipe("baked_potato");
            same(200, potato.getCookingTime());
            same(0.35f, potato.getExperience());
            same(2, recipe("andesite_slab_from_andesite_stonecutting").getResult().getAmount());
            yes(recipe("netherite_axe_smithing") instanceof SmithingTransformRecipe, "smithing");
            yes(recipe("bolt_armor_trim_smithing_template_smithing_trim") instanceof SmithingTrimRecipe, "trims");
            yes(recipe("repair_item") instanceof ComplexRecipe, "special ones");
            same(2, Bukkit.getRecipesFor(new ItemStack(Material.STICK)).size());
            int count = 0;
            for (Iterator<Recipe> all = Bukkit.recipeIterator(); all.hasNext(); all.next()) {
                count++;
            }
            yes(count > 1500, "only " + count);

            ItemStack[] grid = grid();
            grid[0] = new ItemStack(Material.HONEY_BOTTLE, 2);
            grid[1] = new ItemStack(Material.HONEY_BOTTLE);
            grid[3] = new ItemStack(Material.HONEY_BOTTLE);
            grid[4] = new ItemStack(Material.HONEY_BOTTLE);
            same("minecraft:honey_block", key(Bukkit.getCraftingRecipe(grid, world())));
            ItemCraftResult made = Bukkit.craftItemResult(grid, world());
            same(new ItemStack(Material.HONEY_BLOCK), made.getResult());
            same(new ItemStack(Material.HONEY_BOTTLE), made.getResultingMatrix()[0]);
            same(new ItemStack(Material.GLASS_BOTTLE), made.getResultingMatrix()[1]);
            same(List.of(new ItemStack(Material.GLASS_BOTTLE)), made.getOverflowItems());
            same(2, grid[0].getAmount());
        });
        plugin.check("recipes-add", () -> {
            ItemStack star = named(Material.NETHER_STAR, "Relic");
            // Rows and columns without anything in them do not count.
            yes(Bukkit.addRecipe(new ShapedRecipe(relic, star)
                    .shape("   ", " rs", "   ")
                    .setIngredient('r', new RecipeChoice.ExactChoice(rune()))
                    .setIngredient('s', Material.STONE)), "not added");
            yes(Bukkit.addRecipe(new FurnaceRecipe(gold, new ItemStack(Material.GOLD_NUGGET, 3), Material.DIRT, 1, 10)), "");
            Bukkit.addRecipe(new StonecuttingRecipe(
                    new NamespacedKey(plugin, "cut"), new ItemStack(Material.DIAMOND), Material.DIRT));
            try {
                Bukkit.addRecipe(new ShapelessRecipe(relic, star).addIngredient(Material.DIRT));
                yes(false, "added twice");
            } catch (IllegalStateException duplicate) {
                // As it should be.
            }
            yes(Bukkit.removeRecipe(NamespacedKey.minecraft("stick")), "nothing removed");
            yes(!Bukkit.removeRecipe(NamespacedKey.minecraft("stick")), "removed twice");
            // They work at once.
            same(relic.toString(), key(Bukkit.getCraftingRecipe(relicGrid(rune()), world())));
            same(null, Bukkit.getCraftingRecipe(relicGrid(new ItemStack(Material.STICK)), world()));
            same(star, Bukkit.craftItem(relicGrid(rune()), world()));
            same(null, Bukkit.getCraftingRecipe(planks(), world()));
            Player bot = Bukkit.getPlayer("Bot");
            yes(!bot.hasDiscoveredRecipe(relic), "known before");
            yes(bot.discoverRecipe(relic) && bot.hasDiscoveredRecipe(relic), "not learned");
            yes(!bot.discoverRecipe(relic), "learned twice");
            yes(!bot.discoverRecipe(NamespacedKey.minecraft("stick")), "a recipe that is gone");
        });
        plugin.check("recipes-kept", () -> {
            same(relic.toString(), key(Bukkit.getCraftingRecipe(relicGrid(rune()), world())));
            same(null, Bukkit.getCraftingRecipe(planks(), world()));
        });
        plugin.check("recipes-reset", () -> {
            Bukkit.resetRecipes();
            same(null, Bukkit.getRecipe(relic));
            same(null, Bukkit.getCraftingRecipe(relicGrid(rune()), world()));
            same("minecraft:stick", key(Bukkit.getCraftingRecipe(planks(), world())));
            Bukkit.clearRecipes();
            yes(!Bukkit.recipeIterator().hasNext(), "some are left");
            same(null, Bukkit.getCraftingRecipe(planks(), world()));
            Bukkit.resetRecipes();
        });
    }

    private static org.bukkit.World world() {
        return Bukkit.getWorlds().getFirst();
    }

    private static Recipe recipe(String name) {
        Recipe recipe = Bukkit.getRecipe(NamespacedKey.minecraft(name));
        yes(recipe != null, "no recipe " + name);
        return recipe;
    }

    private static String key(Recipe recipe) {
        return recipe == null ? null : ((Keyed) recipe).getKey().toString();
    }

    private static ItemStack rune() {
        return named(Material.STICK, "Rune");
    }

    private static ItemStack named(Material material, String name) {
        ItemStack item = new ItemStack(material);
        item.editMeta(meta -> meta.customName(Component.text(name)));
        return item;
    }

    private static ItemStack[] grid() {
        return new ItemStack[9];
    }

    private static ItemStack[] relicGrid(ItemStack rune) {
        ItemStack[] grid = grid();
        grid[6] = rune;
        grid[7] = new ItemStack(Material.STONE);
        return grid;
    }

    private static ItemStack[] planks() {
        ItemStack[] grid = grid();
        grid[1] = new ItemStack(Material.OAK_PLANKS);
        grid[4] = new ItemStack(Material.OAK_PLANKS);
        return grid;
    }
}
