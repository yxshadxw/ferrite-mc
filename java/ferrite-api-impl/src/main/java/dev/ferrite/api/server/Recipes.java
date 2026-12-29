package dev.ferrite.api.server;

import com.google.gson.Gson;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonPrimitive;
import dev.ferrite.api.FerriteRuntime;
import dev.ferrite.api.entity.FerriteEntity;
import dev.ferrite.api.inventory.Flushed;
import dev.ferrite.api.item.FerriteItemNbt;
import dev.ferrite.api.registry.VanillaData;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.inventory.BlastingRecipe;
import org.bukkit.inventory.CampfireRecipe;
import org.bukkit.inventory.ComplexRecipe;
import org.bukkit.inventory.CookingRecipe;
import org.bukkit.inventory.CraftingRecipe;
import org.bukkit.inventory.FurnaceRecipe;
import org.bukkit.inventory.ItemCraftResult;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.RecipeChoice;
import org.bukkit.inventory.ShapedRecipe;
import org.bukkit.inventory.ShapelessRecipe;
import org.bukkit.inventory.SmithingRecipe;
import org.bukkit.inventory.SmithingTransformRecipe;
import org.bukkit.inventory.SmithingTrimRecipe;
import org.bukkit.inventory.SmokingRecipe;
import org.bukkit.inventory.StonecuttingRecipe;
import org.bukkit.inventory.TransmuteRecipe;
import org.bukkit.inventory.meta.trim.TrimPattern;
import org.bukkit.inventory.recipe.CookingBookCategory;
import org.bukkit.inventory.recipe.CraftingBookCategory;

/**
 * The recipes of the server. Those of the data packs are asked for when a plugin first looks at
 * them; what plugins change goes to the server at the end of the call they do it in.
 */
public final class Recipes implements Flushed {

    private static final Gson GSON = new Gson();

    /** Recipe data the server understands beyond that of data packs. */
    private static final String EXACT = "ferrite:exact";

    private static final String RESULT = "ferrite:result";
    private static final String FRESH = "ferrite:fresh";

    private final FerriteRuntime runtime;

    /** What the data packs have, as files; {@code null} until a server was asked. */
    private Map<NamespacedKey, JsonObject> files;

    /** The recipes there are now. Those not looked at yet are {@code null}. */
    private final Map<NamespacedKey, Recipe> all = new LinkedHashMap<>();

    private JsonObject added = new JsonObject();
    private final Set<String> removed = new LinkedHashSet<>();
    private boolean reset;

    Recipes(FerriteRuntime runtime) {
        this.runtime = runtime;
    }

    /** Whether there is a server behind the API. */
    private boolean hosted() {
        return runtime.server().getWorlds().stream()
                .anyMatch(world -> world instanceof dev.ferrite.api.world.FerriteWorld own && own.hosted());
    }

    private Map<NamespacedKey, Recipe> known() {
        if (files == null && hosted()) {
            JsonElement answer = FerriteEntity.find("recipe.all", new JsonObject());
            if (answer instanceof JsonObject packs) {
                files = new LinkedHashMap<>();
                for (Map.Entry<String, JsonElement> file : packs.entrySet()) {
                    JsonObject recipe = file.getValue().getAsJsonObject();
                    NamespacedKey key = NamespacedKey.fromString(file.getKey());
                    if (key != null && !"brewing".equals(type(recipe))) {
                        files.put(key, recipe);
                    }
                }
                files.keySet().forEach(key -> all.putIfAbsent(key, null));
            }
        }
        return all;
    }

    synchronized Recipe get(NamespacedKey key) {
        if (key == null || !known().containsKey(key)) {
            return null;
        }
        Recipe recipe = all.get(key);
        if (recipe == null) {
            recipe = read(key, files.get(key));
            all.put(key, recipe);
        }
        return recipe;
    }

    synchronized boolean has(NamespacedKey key) {
        return key != null && known().containsKey(key);
    }

    synchronized List<Recipe> list() {
        return List.copyOf(known().keySet()).stream().map(this::get).toList();
    }

    Iterator<Recipe> iterator() {
        Iterator<Recipe> recipes = list().iterator();
        return new Iterator<>() {
            private Recipe last;

            @Override
            public boolean hasNext() {
                return recipes.hasNext();
            }

            @Override
            public Recipe next() {
                last = recipes.next();
                return last;
            }

            @Override
            public void remove() {
                if (last == null) {
                    throw new IllegalStateException("next() was not called");
                }
                Recipes.this.remove(((Keyed) last).getKey());
                last = null;
            }
        };
    }

    synchronized boolean add(Recipe recipe) {
        if (!(recipe instanceof Keyed keyed)) {
            return false;
        }
        NamespacedKey key = keyed.getKey();
        JsonObject file = write(recipe);
        if (file == null) {
            return false;
        }
        if (known().containsKey(key)) {
            throw new IllegalStateException("Duplicate recipe ignored with ID " + key);
        }
        all.put(key, recipe);
        removed.remove(key.toString());
        added.add(key.toString(), file);
        runtime.touched(this);
        return true;
    }

    synchronized boolean remove(NamespacedKey key) {
        if (!has(key)) {
            return false;
        }
        all.remove(key);
        added.remove(key.toString());
        removed.add(key.toString());
        runtime.touched(this);
        return true;
    }

    synchronized void clear() {
        for (NamespacedKey key : List.copyOf(known().keySet())) {
            remove(key);
        }
    }

    /** Back to the recipes of the data packs. */
    synchronized void reset() {
        all.clear();
        files = null;
        added = new JsonObject();
        removed.clear();
        reset = true;
        runtime.touched(this);
    }

    @Override
    public synchronized void flush() {
        if (!hosted() || added.isEmpty() && removed.isEmpty() && !reset) {
            return;
        }
        JsonObject change = new JsonObject();
        change.add("added", added);
        change.add("removed", GSON.toJsonTree(removed));
        change.addProperty("reset", reset);
        if (FerriteEntity.find("recipe.change", change) == null) {
            // The worlds are not there yet.
            runtime.touched(this);
            return;
        }
        added = new JsonObject();
        removed.clear();
        reset = false;
    }

    /** What a crafting grid makes: {@code id}, {@code result} and {@code kept}; {@code null} for nothing. */
    private JsonObject match(ItemStack[] matrix) {
        if (matrix.length != 4 && matrix.length != 9) {
            throw new IllegalArgumentException("a crafting grid has 4 or 9 slots, got " + matrix.length);
        }
        if (!hosted()) {
            return null;
        }
        runtime.flush();
        JsonArray grid = new JsonArray();
        for (ItemStack item : matrix) {
            grid.add(GSON.toJsonTree(FerriteItemNbt.toServer(item)));
        }
        JsonObject request = new JsonObject();
        request.add("grid", grid);
        return FerriteEntity.find("recipe.match", request) instanceof JsonObject made ? made : null;
    }

    Recipe crafted(ItemStack[] matrix) {
        JsonObject made = match(matrix);
        return made == null ? null : get(NamespacedKey.fromString(made.get("id").getAsString()));
    }

    /** Crafts once. */
    ItemCraftResult craft(ItemStack[] matrix) {
        JsonObject made = match(matrix);
        ItemStack result = made == null ? ItemStack.empty() : FerriteItemNbt.fromServer(made.get("result"));
        int kept = made == null || made.get("kept").isJsonNull() ? -1 : made.get("kept").getAsInt();
        ItemStack[] left = new ItemStack[matrix.length];
        List<ItemStack> overflow = new ArrayList<>();
        for (int cell = 0; cell < matrix.length; cell++) {
            ItemStack item = matrix[cell] == null ? ItemStack.empty() : matrix[cell].clone();
            left[cell] = item;
            if (made == null || item.isEmpty() || cell == kept) {
                continue;
            }
            Material remainder = item.getType().getCraftingRemainingItem();
            item.setAmount(item.getAmount() - 1);
            if (remainder == null) {
                continue;
            }
            ItemStack rest = new ItemStack(remainder);
            if (item.getAmount() <= 0) {
                left[cell] = rest;
            } else {
                overflow.add(rest);
            }
        }
        return new ItemCraftResult() {
            @Override
            public ItemStack getResult() {
                return result;
            }

            @Override
            public ItemStack[] getResultingMatrix() {
                return left;
            }

            @Override
            public List<ItemStack> getOverflowItems() {
                return overflow;
            }
        };
    }

    private static String type(JsonObject file) {
        String type = file.get("type").getAsString();
        return type.startsWith("minecraft:") ? type.substring(10) : type;
    }

    private static String text(JsonObject file, String name) {
        return file.has(name) ? file.get(name).getAsString() : "";
    }

    /** The recipe a file of a data pack describes. */
    private static Recipe read(NamespacedKey key, JsonObject file) {
        ItemStack result = file.get("result") instanceof JsonObject made && made.has("id")
                ? item(made)
                : ItemStack.empty();
        Recipe recipe =
                switch (type(file)) {
                    case "crafting_shaped" -> {
                        ShapedRecipe shaped = new ShapedRecipe(key, result);
                        List<String> rows = new ArrayList<>();
                        file.getAsJsonArray("pattern").forEach(row -> rows.add(row.getAsString()));
                        shaped.shape(rows.toArray(String[]::new));
                        file.getAsJsonObject("key")
                                .entrySet()
                                .forEach(one -> shaped.setIngredient(one.getKey().charAt(0), choice(one.getValue())));
                        yield shaped;
                    }
                    case "crafting_shapeless" -> {
                        ShapelessRecipe shapeless = new ShapelessRecipe(key, result);
                        file.getAsJsonArray("ingredients").forEach(one -> shapeless.addIngredient(choice(one)));
                        yield shapeless;
                    }
                    case "crafting_transmute" -> result.isEmpty()
                            ? new Special(key, result)
                            : new TransmuteRecipe(
                                    key, result.getType(), choice(file.get("input")), choice(file.get("material")));
                    case "smelting" -> new FurnaceRecipe(
                            key, result, choice(file.get("ingredient")), experience(file), time(file, 200));
                    case "blasting" -> new BlastingRecipe(
                            key, result, choice(file.get("ingredient")), experience(file), time(file, 100));
                    case "smoking" -> new SmokingRecipe(
                            key, result, choice(file.get("ingredient")), experience(file), time(file, 100));
                    case "campfire_cooking" -> new CampfireRecipe(
                            key, result, choice(file.get("ingredient")), experience(file), time(file, 100));
                    case "stonecutting" -> new StonecuttingRecipe(key, result, choice(file.get("ingredient")));
                    case "smithing_transform" -> new SmithingTransformRecipe(
                            key,
                            result,
                            choice(file.get("template")),
                            choice(file.get("base")),
                            choice(file.get("addition")));
                    case "smithing_trim" -> new SmithingTrimRecipe(
                            key,
                            choice(file.get("template")),
                            choice(file.get("base")),
                            choice(file.get("addition")),
                            pattern(text(file, "pattern")));
                    default -> new Special(key, result);
                };
        String category = text(file, "category").toUpperCase(Locale.ROOT);
        if (recipe instanceof CraftingRecipe crafting) {
            crafting.setGroup(text(file, "group"));
            crafting.setCategory(category.isEmpty() ? CraftingBookCategory.MISC : CraftingBookCategory.valueOf(category));
        } else if (recipe instanceof CookingRecipe<?> cooking) {
            cooking.setGroup(text(file, "group"));
            cooking.setCategory(category.isEmpty() ? CookingBookCategory.MISC : CookingBookCategory.valueOf(category));
        } else if (recipe instanceof StonecuttingRecipe cutting) {
            cutting.setGroup(text(file, "group"));
        }
        return recipe;
    }

    private static ItemStack item(JsonObject made) {
        JsonObject whole = made.deepCopy();
        if (!whole.has("count")) {
            whole.addProperty("count", 1);
        }
        return FerriteItemNbt.decodeItemJson(whole);
    }

    private static float experience(JsonObject file) {
        return file.has("experience") ? file.get("experience").getAsFloat() : 0;
    }

    private static int time(JsonObject file, int otherwise) {
        return file.has("cookingtime") ? file.get("cookingtime").getAsInt() : otherwise;
    }

    private static TrimPattern pattern(String id) {
        NamespacedKey key = NamespacedKey.fromString(id);
        return key == null ? null : Registry.TRIM_PATTERN.get(key);
    }

    private static RecipeChoice choice(JsonElement ingredient) {
        if (ingredient == null) {
            return RecipeChoice.empty();
        }
        JsonArray names = ingredient instanceof JsonArray several ? several : new JsonArray();
        if (ingredient instanceof JsonPrimitive one) {
            names.add(one);
        }
        List<Material> materials = new ArrayList<>();
        for (String id : new java.util.TreeSet<>(VanillaData.get().resolveItemSelectors(names))) {
            Material material = Material.matchMaterial(id);
            if (material != null) {
                materials.add(material);
            }
        }
        return materials.isEmpty() ? RecipeChoice.empty() : new RecipeChoice.MaterialChoice(materials);
    }

    /** The recipe as a file; {@code null} for one that is not crafted from items. */
    private static JsonObject write(Recipe recipe) {
        JsonObject file = new JsonObject();
        JsonObject exact = new JsonObject();
        switch (recipe) {
            case ShapedRecipe shaped -> {
                file.addProperty("type", "minecraft:crafting_shaped");
                writeShape(shaped, file, exact);
            }
            case ShapelessRecipe shapeless -> {
                file.addProperty("type", "minecraft:crafting_shapeless");
                JsonArray ingredients = new JsonArray();
                for (RecipeChoice choice : shapeless.getChoiceList()) {
                    ingredients.add(names(choice, String.valueOf(ingredients.size()), exact));
                }
                if (ingredients.isEmpty()) {
                    throw new IllegalArgumentException("the recipe " + shapeless.getKey() + " has no ingredients");
                }
                file.add("ingredients", ingredients);
            }
            case TransmuteRecipe transmute -> {
                file.addProperty("type", "minecraft:crafting_transmute");
                file.add("input", names(transmute.getInput(), "input", exact));
                file.add("material", names(transmute.getMaterial(), "material", exact));
            }
            case CookingRecipe<?> cooking -> {
                file.addProperty(
                        "type",
                        switch (cooking) {
                            case BlastingRecipe blasting -> "minecraft:blasting";
                            case SmokingRecipe smoking -> "minecraft:smoking";
                            case CampfireRecipe campfire -> "minecraft:campfire_cooking";
                            default -> "minecraft:smelting";
                        });
                file.add("ingredient", names(cooking.getInputChoice(), "ingredient", exact));
                file.addProperty("experience", cooking.getExperience());
                file.addProperty("cookingtime", cooking.getCookingTime());
                file.addProperty("group", cooking.getGroup());
                file.addProperty("category", cooking.getCategory().name().toLowerCase(Locale.ROOT));
            }
            case StonecuttingRecipe cutting -> {
                file.addProperty("type", "minecraft:stonecutting");
                file.add("ingredient", names(cutting.getInputChoice(), "ingredient", exact));
                file.addProperty("group", cutting.getGroup());
            }
            case SmithingTrimRecipe trim -> {
                file.addProperty("type", "minecraft:smithing_trim");
                writeSmithing(trim, trim.getTemplate(), file, exact);
                NamespacedKey pattern = Registry.TRIM_PATTERN.getKey(trim.getTrimPattern());
                file.addProperty("pattern", String.valueOf(pattern));
            }
            case SmithingTransformRecipe transform -> {
                file.addProperty("type", "minecraft:smithing_transform");
                writeSmithing(transform, transform.getTemplate(), file, exact);
                if (!transform.willCopyDataComponents()) {
                    file.addProperty(FRESH, true);
                }
            }
            case ComplexRecipe complex -> throw new UnsupportedOperationException("Cannot add custom complex recipe");
            default -> {
                return null;
            }
        }
        if (recipe instanceof CraftingRecipe crafting) {
            file.addProperty("group", crafting.getGroup());
            file.addProperty("category", crafting.getCategory().name().toLowerCase(Locale.ROOT));
        }
        if (!(recipe instanceof SmithingTrimRecipe)) {
            ItemStack result = recipe.getResult();
            file.add("result", FerriteItemNbt.encodeItemJson(result));
            if (result.hasItemMeta()) {
                file.add(RESULT, GSON.toJsonTree(FerriteItemNbt.toServer(result)));
            }
        }
        if (!exact.isEmpty()) {
            file.add(EXACT, exact);
        }
        return file;
    }

    private static void writeSmithing(SmithingRecipe recipe, RecipeChoice template, JsonObject file, JsonObject exact) {
        Map<String, RecipeChoice> parts = new LinkedHashMap<>();
        parts.put("template", template);
        parts.put("base", recipe.getBase());
        parts.put("addition", recipe.getAddition());
        parts.forEach((name, choice) -> {
            if (!nothing(choice)) {
                file.add(name, names(choice, name, exact));
            }
        });
    }

    /** The pattern without empty rows and columns around it. */
    private static void writeShape(ShapedRecipe recipe, JsonObject file, JsonObject exact) {
        String[] shape = recipe.getShape();
        Map<Character, RecipeChoice> choices = new TreeMap<>(recipe.getChoiceMap());
        choices.values().removeIf(Recipes::nothing);
        int top = shape.length;
        int bottom = -1;
        int left = Integer.MAX_VALUE;
        int right = -1;
        for (int row = 0; row < shape.length; row++) {
            for (int column = 0; column < shape[row].length(); column++) {
                if (choices.containsKey(shape[row].charAt(column))) {
                    top = Math.min(top, row);
                    bottom = row;
                    left = Math.min(left, column);
                    right = Math.max(right, column);
                }
            }
        }
        if (bottom < 0) {
            throw new IllegalArgumentException("the recipe " + recipe.getKey() + " has no ingredients");
        }
        // A pattern may use any letter but the space, which means nothing there.
        Map<Character, Character> letters = new LinkedHashMap<>();
        JsonArray pattern = new JsonArray();
        for (int row = top; row <= bottom; row++) {
            StringBuilder line = new StringBuilder();
            for (int column = left; column <= right; column++) {
                char letter = column < shape[row].length() ? shape[row].charAt(column) : ' ';
                line.append(
                        choices.containsKey(letter)
                                ? letters.computeIfAbsent(letter, none -> (char) ('A' + letters.size()))
                                : ' ');
            }
            pattern.add(line.toString());
        }
        file.add("pattern", pattern);
        JsonObject key = new JsonObject();
        letters.forEach((letter, name) -> key.add(name.toString(), names(choices.get(letter), name.toString(), exact)));
        file.add("key", key);
    }

    private static boolean nothing(RecipeChoice choice) {
        return choice == null || choice == RecipeChoice.empty();
    }

    /** The items a choice takes; those it takes only as they are go into {@code exact}. */
    private static JsonArray names(RecipeChoice choice, String name, JsonObject exact) {
        Collection<String> ids = new LinkedHashSet<>();
        switch (choice) {
            case RecipeChoice.MaterialChoice materials -> materials
                    .getChoices()
                    .forEach(material -> ids.add(material.getKey().toString()));
            case RecipeChoice.ItemTypeChoice types -> types.itemTypes()
                    .forEach(type -> ids.add(type.key().asString()));
            case RecipeChoice.ExactChoice stacks -> {
                JsonArray wanted = new JsonArray();
                for (ItemStack stack : stacks.getChoices()) {
                    ids.add(stack.getType().getKey().toString());
                    wanted.add(GSON.toJsonTree(FerriteItemNbt.toServer(stack)));
                }
                exact.add(name, wanted);
            }
            case null -> throw new IllegalArgumentException("a recipe has no " + name);
            default -> ids.add(choice.getItemStack().getType().getKey().toString());
        }
        JsonArray all = new JsonArray();
        ids.forEach(all::add);
        return all;
    }

    /** A recipe whose result depends on more than its ingredients. */
    private record Special(NamespacedKey getKey, ItemStack getResult) implements ComplexRecipe {}
}
