package dev.ferrite.api.item;

import static dev.ferrite.api.item.FerriteItemTree.flag;
import static dev.ferrite.api.item.FerriteItemTree.fromText;
import static dev.ferrite.api.item.FerriteItemTree.fromUuid;
import static dev.ferrite.api.item.FerriteItemTree.integer;
import static dev.ferrite.api.item.FerriteItemTree.list;
import static dev.ferrite.api.item.FerriteItemTree.map;
import static dev.ferrite.api.item.FerriteItemTree.raw;
import static dev.ferrite.api.item.FerriteItemTree.string;
import static dev.ferrite.api.item.FerriteItemTree.toText;
import static dev.ferrite.api.item.FerriteItemTree.toUuid;
import static dev.ferrite.api.item.FerriteItemTree.with;

import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import dev.ferrite.api.block.ItemTiles;
import dev.ferrite.api.entity.FerritePlayerProfile;
import io.papermc.paper.potion.SuspiciousEffectEntry;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.function.Supplier;
import net.kyori.adventure.inventory.Book;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.md_5.bungee.api.chat.BaseComponent;
import net.md_5.bungee.chat.ComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FireworkEffect;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.MusicInstrument;
import org.bukkit.NamespacedKey;
import org.bukkit.OfflinePlayer;
import org.bukkit.Registry;
import org.bukkit.block.banner.Pattern;
import org.bukkit.block.banner.PatternType;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.Axolotl;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.TropicalFish;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ArmorMeta;
import org.bukkit.inventory.meta.AxolotlBucketMeta;
import org.bukkit.inventory.meta.BannerMeta;
import org.bukkit.inventory.meta.BookMeta;
import org.bukkit.inventory.meta.BundleMeta;
import org.bukkit.inventory.meta.ColorableArmorMeta;
import org.bukkit.inventory.meta.CompassMeta;
import org.bukkit.inventory.meta.CrossbowMeta;
import org.bukkit.inventory.meta.EnchantmentStorageMeta;
import org.bukkit.inventory.meta.FireworkEffectMeta;
import org.bukkit.inventory.meta.FireworkMeta;
import org.bukkit.inventory.meta.KnowledgeBookMeta;
import org.bukkit.inventory.meta.LeatherArmorMeta;
import org.bukkit.inventory.meta.MapMeta;
import org.bukkit.inventory.meta.MusicInstrumentMeta;
import org.bukkit.inventory.meta.OminousBottleMeta;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.inventory.meta.ShieldMeta;
import org.bukkit.inventory.meta.SkullMeta;
import org.bukkit.inventory.meta.SpawnEggMeta;
import org.bukkit.inventory.meta.SuspiciousStewMeta;
import org.bukkit.inventory.meta.TropicalFishBucketMeta;
import org.bukkit.inventory.meta.WritableBookMeta;
import org.bukkit.inventory.meta.trim.ArmorTrim;
import org.bukkit.inventory.meta.trim.TrimMaterial;
import org.bukkit.inventory.meta.trim.TrimPattern;
import org.bukkit.map.MapView;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/**
 * The metas that belong to certain items, each a view of the components {@link FerriteItemMeta}
 * keeps in their saved form.
 */
public final class FerriteTypedMetas {

    private static final String DYED = "minecraft:dyed_color";
    private static final String TRIM = "minecraft:trim";

    private FerriteTypedMetas() {}

    /** An empty meta of the type that belongs to {@code material}. */
    public static FerriteItemMeta create(Material material) {
        return type(material).get();
    }

    /** {@code meta} itself, or its content in the type that belongs to {@code material}. */
    public static FerriteItemMeta fit(FerriteItemMeta meta, Material material) {
        FerriteItemMeta fitting = create(material);
        if (fitting.getClass() == meta.getClass() && !(fitting instanceof PlacedMeta)) {
            return meta.clone();
        }
        meta.copyTo(fitting);
        return fitting;
    }

    private static Supplier<FerriteItemMeta> type(Material material) {
        String name = material.name();
        switch (name) {
            case "PLAYER_HEAD", "CREEPER_HEAD", "DRAGON_HEAD", "PIGLIN_HEAD", "ZOMBIE_HEAD",
                    "SKELETON_SKULL", "WITHER_SKELETON_SKULL" -> {
                return Skull::new;
            }
            case "WRITABLE_BOOK" -> {
                return WritableBook::new;
            }
            case "WRITTEN_BOOK" -> {
                return WrittenBook::new;
            }
            case "POTION", "SPLASH_POTION", "LINGERING_POTION", "TIPPED_ARROW" -> {
                return Potion::new;
            }
            case "ENCHANTED_BOOK" -> {
                return EnchantedBook::new;
            }
            case "LEATHER_HELMET", "LEATHER_CHESTPLATE", "LEATHER_LEGGINGS", "LEATHER_BOOTS" -> {
                return LeatherArmor::new;
            }
            case "LEATHER_HORSE_ARMOR", "WOLF_ARMOR" -> {
                return Leather::new;
            }
            case "FIREWORK_ROCKET" -> {
                return Firework::new;
            }
            case "FIREWORK_STAR" -> {
                return FireworkStar::new;
            }
            case "SHIELD" -> {
                return Shield::new;
            }
            case "FILLED_MAP" -> {
                return FilledMap::new;
            }
            case "COMPASS" -> {
                return Compass::new;
            }
            case "CROSSBOW" -> {
                return Crossbow::new;
            }
            case "SUSPICIOUS_STEW" -> {
                return Stew::new;
            }
            case "TROPICAL_FISH_BUCKET" -> {
                return TropicalFishBucket::new;
            }
            case "AXOLOTL_BUCKET" -> {
                return AxolotlBucket::new;
            }
            case "KNOWLEDGE_BOOK" -> {
                return KnowledgeBook::new;
            }
            case "GOAT_HORN" -> {
                return Horn::new;
            }
            case "OMINOUS_BOTTLE" -> {
                return OminousBottle::new;
            }
            default -> {}
        }
        if (name.endsWith("_SPAWN_EGG")) {
            return SpawnEgg::new;
        }
        if (name.endsWith("BUNDLE")) {
            return Bundle::new;
        }
        if (name.endsWith("_BANNER") && !name.endsWith("_WALL_BANNER")) {
            return Banner::new;
        }
        if (name.endsWith("_HELMET")
                || name.endsWith("_CHESTPLATE")
                || name.endsWith("_LEGGINGS")
                || name.endsWith("_BOOTS")) {
            return Armor::new;
        }
        return ItemTiles.has(material) ? () -> new PlacedMeta(material) : FerriteItemMeta::new;
    }

    private static NamespacedKey key(Object id) {
        return id instanceof String text ? NamespacedKey.fromString(text) : null;
    }

    private static Color color(Object value) {
        return value instanceof Integer rgb ? Color.fromRGB(rgb & 0xffffff) : null;
    }

    private static String name(Enum<?> value) {
        return value.name().toLowerCase(Locale.ROOT);
    }

    static DyeColor dye(Object name) {
        return name instanceof String text
                ? DyeColor.valueOf(text.toUpperCase(Locale.ROOT))
                : DyeColor.WHITE;
    }

    private static List<Object> items(List<ItemStack> items) {
        List<Object> trees = new ArrayList<>();
        for (ItemStack item : items) {
            trees.add(FerriteItemNbt.itemTree(item));
        }
        return trees;
    }

    private static List<ItemStack> items(Object trees) {
        List<ItemStack> items = new ArrayList<>();
        for (Object tree : list(trees)) {
            ItemStack item = FerriteItemNbt.treeItem(tree);
            if (item != null) {
                items.add(item);
            }
        }
        return items;
    }

    private static ArmorTrim trimOf(FerriteItemMeta meta) {
        Map<String, Object> trim = map(meta.component(TRIM));
        NamespacedKey material = key(trim.get("material"));
        NamespacedKey pattern = key(trim.get("pattern"));
        if (material == null || pattern == null) {
            return null;
        }
        TrimMaterial made = RegistryAccess.registryAccess().getRegistry(RegistryKey.TRIM_MATERIAL).get(material);
        TrimPattern shaped = RegistryAccess.registryAccess().getRegistry(RegistryKey.TRIM_PATTERN).get(pattern);
        return made == null || shaped == null ? null : new ArmorTrim(made, shaped);
    }

    private static void trimOf(FerriteItemMeta meta, ArmorTrim trim) {
        meta.component(
                TRIM,
                trim == null
                        ? null
                        : Map.of(
                                "material", trim.getMaterial().getKey().toString(),
                                "pattern", trim.getPattern().getKey().toString()));
    }

    /** Adds an effect the way the metas specify it; whether the list changed. */
    private static boolean addEffect(List<PotionEffect> effects, PotionEffect effect, boolean overwrite) {
        for (int index = 0; index < effects.size(); index++) {
            PotionEffect old = effects.get(index);
            if (old.getType().equals(effect.getType())) {
                if (!overwrite || old.equals(effect)) {
                    return false;
                }
                effects.set(index, effect);
                return true;
            }
        }
        effects.add(effect);
        return true;
    }

    static List<PotionEffect> effects(Object trees) {
        List<PotionEffect> effects = new ArrayList<>();
        for (Object one : list(trees)) {
            Map<String, Object> tree = map(one);
            PotionEffectType type = Registry.MOB_EFFECT.get(key(tree.get("id")));
            if (type != null) {
                boolean particles = flag(tree.get("show_particles"), true);
                effects.add(new PotionEffect(
                        type,
                        integer(tree.get("duration"), 0),
                        integer(tree.get("amplifier"), 0) & 0xff,
                        flag(tree.get("ambient"), false),
                        particles,
                        flag(tree.get("show_icon"), particles)));
            }
        }
        return effects;
    }

    static List<Object> tree(List<PotionEffect> effects) {
        List<Object> trees = new ArrayList<>();
        for (PotionEffect effect : effects) {
            Map<String, Object> tree = new LinkedHashMap<>();
            tree.put("id", effect.getType().getKey().toString());
            tree.put("amplifier", (byte) effect.getAmplifier());
            tree.put("duration", effect.getDuration());
            tree.put("ambient", (byte) (effect.isAmbient() ? 1 : 0));
            tree.put("show_particles", (byte) (effect.hasParticles() ? 1 : 0));
            tree.put("show_icon", (byte) (effect.hasIcon() ? 1 : 0));
            trees.add(tree);
        }
        return trees.isEmpty() ? null : trees;
    }

    static Object explosion(FireworkEffect effect) {
        Map<String, Object> tree = new LinkedHashMap<>();
        tree.put(
                "shape",
                switch (effect.getType()) {
                    case BALL -> "small_ball";
                    case BALL_LARGE -> "large_ball";
                    default -> name(effect.getType());
                });
        tree.put("colors", effect.getColors().stream().mapToInt(Color::asRGB).toArray());
        tree.put("fade_colors", effect.getFadeColors().stream().mapToInt(Color::asRGB).toArray());
        tree.put("has_trail", (byte) (effect.hasTrail() ? 1 : 0));
        tree.put("has_twinkle", (byte) (effect.hasFlicker() ? 1 : 0));
        return tree;
    }

    static FireworkEffect explosion(Object stored) {
        Map<String, Object> tree = map(stored);
        String shape = String.valueOf(tree.getOrDefault("shape", "small_ball"));
        FireworkEffect.Builder effect = FireworkEffect.builder()
                .with(
                        switch (shape) {
                            case "small_ball" -> FireworkEffect.Type.BALL;
                            case "large_ball" -> FireworkEffect.Type.BALL_LARGE;
                            default -> FireworkEffect.Type.valueOf(shape.toUpperCase(Locale.ROOT));
                        })
                .trail(flag(tree.get("has_trail"), false))
                .flicker(flag(tree.get("has_twinkle"), false));
        if (tree.get("colors") instanceof int[] colors && colors.length > 0) {
            for (int rgb : colors) {
                effect.withColor(Color.fromRGB(rgb & 0xffffff));
            }
        } else {
            effect.withColor(Color.BLACK);
        }
        if (tree.get("fade_colors") instanceof int[] fades) {
            for (int rgb : fades) {
                effect.withFade(Color.fromRGB(rgb & 0xffffff));
            }
        }
        return effect.build();
    }

    /** SkullMeta. */
    static final class Skull extends FerriteItemMeta implements SkullMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Skull();
        }

        @Override
        public Skull clone() {
            return (Skull) super.clone();
        }

        private static final String PROFILE = "minecraft:profile";
        private static final String SOUND = "minecraft:note_block_sound";

        @Override
        public String getOwner() {
            PlayerProfile profile = getPlayerProfile();
            return profile == null ? null : profile.getName();
        }

        @Override
        public boolean hasOwner() {
            return component(PROFILE) != null;
        }

        @Override
        public boolean setOwner(String owner) {
            component(PROFILE, owner == null ? null : Map.of("name", owner));
            return true;
        }

        @Override
        public void setPlayerProfile(PlayerProfile profile) {
            if (profile == null) {
                component(PROFILE, null);
                return;
            }
            Map<String, Object> tree = new LinkedHashMap<>();
            if (profile.getName() != null && !profile.getName().isEmpty()) {
                tree.put("name", profile.getName());
            }
            if (profile.getId() != null) {
                tree.put("id", fromUuid(profile.getId()));
            }
            List<Object> properties = new ArrayList<>();
            for (ProfileProperty property : profile.getProperties()) {
                Map<String, Object> one = new LinkedHashMap<>();
                one.put("name", property.getName());
                one.put("value", property.getValue());
                if (property.getSignature() != null) {
                    one.put("signature", property.getSignature());
                }
                properties.add(one);
            }
            if (!properties.isEmpty()) {
                tree.put("properties", properties);
            }
            component(PROFILE, tree);
        }

        @Override
        public PlayerProfile getPlayerProfile() {
            Object stored = component(PROFILE);
            if (stored == null) {
                return null;
            }
            Map<String, Object> tree = stored instanceof String name ? Map.of("name", name) : map(stored);
            FerritePlayerProfile profile =
                    new FerritePlayerProfile(toUuid(tree.get("id")), string(tree.get("name")));
            for (Object one : list(tree.get("properties"))) {
                Map<String, Object> property = map(one);
                profile.setProperty(new ProfileProperty(
                        string(property.get("name")),
                        string(property.get("value")),
                        string(property.get("signature"))));
            }
            return profile;
        }

        @Override
        public OfflinePlayer getOwningPlayer() {
            PlayerProfile profile = getPlayerProfile();
            if (profile == null) {
                return null;
            }
            if (profile.getId() != null) {
                return Bukkit.getOfflinePlayer(profile.getId());
            }
            return profile.getName() == null ? null : Bukkit.getOfflinePlayer(profile.getName());
        }

        @Override
        public boolean setOwningPlayer(OfflinePlayer owner) {
            setPlayerProfile(
                    owner == null ? null : new FerritePlayerProfile(owner.getUniqueId(), owner.getName()));
            return true;
        }

        @Override
        @SuppressWarnings("deprecation")
        public org.bukkit.profile.PlayerProfile getOwnerProfile() {
            return getPlayerProfile();
        }

        @Override
        @SuppressWarnings("deprecation")
        public void setOwnerProfile(org.bukkit.profile.PlayerProfile profile) {
            if (profile == null || profile instanceof PlayerProfile) {
                setPlayerProfile((PlayerProfile) profile);
            } else {
                setPlayerProfile(new FerritePlayerProfile(profile.getUniqueId(), profile.getName()));
            }
        }

        @Override
        public void setNoteBlockSound(NamespacedKey sound) {
            component(SOUND, sound == null ? null : sound.toString());
        }

        @Override
        public NamespacedKey getNoteBlockSound() {
            return key(component(SOUND));
        }
    }

    /** WritableBookMeta. */
    static final class WritableBook extends WrittenBook {
        @Override
        protected FerriteItemMeta fresh() {
            return new WritableBook();
        }

        @Override
        public WritableBook clone() {
            return (WritableBook) super.clone();
        }

        static final String CONTENT = "minecraft:writable_book_content";

        /** Only pages: a book nobody signed has no title and no author. */
        @Override
        Object part(String name) {
            return "pages".equals(name) ? texts() : null;
        }

        @Override
        void part(String name, Object value) {
            if ("pages".equals(name)) {
                texts(new ArrayList<>(list(value)));
            }
        }

        @Override
        public boolean setTitle(String title) {
            return false;
        }

        @Override
        public BookMeta pages(List<Component> pages) {
            setPages(pages.stream().map(WrittenBook::legacy).toList());
            return this;
        }

        private List<Object> texts() {
            return new ArrayList<>(list(map(component(CONTENT)).get("pages")));
        }

        /** The server wants all pages in the same form. */
        private void texts(List<Object> pages) {
            List<Object> all = new ArrayList<>();
            for (Object page : pages) {
                all.add(page instanceof Map<?, ?> ? page : Map.of("raw", page));
            }
            component(CONTENT, all.isEmpty() ? null : Map.of("pages", all));
        }

        @Override
        public boolean hasPages() {
            return getPageCount() != 0;
        }

        @Override
        public int getPageCount() {
            return texts().size();
        }

        @Override
        public String getPage(int page) {
            return String.valueOf(raw(texts().get(page - 1)));
        }

        @Override
        public void setPage(int page, String data) {
            List<Object> pages = texts();
            pages.set(page - 1, Map.of("raw", data == null ? "" : data));
            texts(pages);
        }

        @Override
        public List<String> getPages() {
            return texts().stream().map(page -> String.valueOf(raw(page))).toList();
        }

        @Override
        public void setPages(List<String> pages) {
            texts(List.of());
            addPage(pages.toArray(String[]::new));
        }

        @Override
        public void setPages(String... pages) {
            setPages(List.of(pages));
        }

        @Override
        public void addPage(String... added) {
            List<Object> pages = texts();
            for (String page : added) {
                pages.add(Map.of("raw", page == null ? "" : page));
            }
            texts(pages);
        }

        @Override
        public Book asBook() {
            return Book.book(
                    Component.empty(),
                    Component.empty(),
                    getPages().stream().map(page -> (Component) Component.text(page)).toList());
        }
    }

    /** BookMeta. */
    static class WrittenBook extends FerriteItemMeta implements BookMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new WrittenBook();
        }

        @Override
        public WrittenBook clone() {
            return (WrittenBook) super.clone();
        }

        private static final String CONTENT = "minecraft:written_book_content";

        Object part(String name) {
            return map(component(CONTENT)).get(name);
        }

        void part(String name, Object value) {
            component(CONTENT, with(map(component(CONTENT)), name, value));
        }

        static String legacy(Component text) {
            return LegacyComponentSerializer.legacySection().serialize(text);
        }

        private static Component modern(String text) {
            return LegacyComponentSerializer.legacySection().deserialize(text == null ? "" : text);
        }

        @Override
        public boolean hasTitle() {
            return part("title") != null;
        }

        @Override
        public String getTitle() {
            return string(raw(part("title")));
        }

        @Override
        public boolean setTitle(String title) {
            if (title != null && title.length() > 32) {
                return false;
            }
            part("title", title == null ? null : Map.of("raw", title));
            return true;
        }

        @Override
        public boolean hasAuthor() {
            return part("author") != null;
        }

        @Override
        public String getAuthor() {
            return string(part("author"));
        }

        @Override
        public void setAuthor(String author) {
            part("author", author);
        }

        @Override
        public boolean hasGeneration() {
            return part("generation") != null;
        }

        @Override
        public Generation getGeneration() {
            return hasGeneration() ? Generation.values()[integer(part("generation"), 0)] : null;
        }

        @Override
        public void setGeneration(Generation generation) {
            part("generation", generation == null ? null : generation.ordinal());
        }

        @Override
        public Component title() {
            return hasTitle() ? modern(getTitle()) : null;
        }

        @Override
        public BookMeta title(Component title) {
            setTitle(title == null ? null : legacy(title));
            return this;
        }

        @Override
        public Component author() {
            return hasAuthor() ? modern(getAuthor()) : null;
        }

        @Override
        public BookMeta author(Component author) {
            setAuthor(author == null ? null : legacy(author));
            return this;
        }

        @Override
        public boolean hasPages() {
            return getPageCount() != 0;
        }

        @Override
        public int getPageCount() {
            return list(part("pages")).size();
        }

        @Override
        public Component page(int page) {
            return toText(raw(list(part("pages")).get(page - 1)));
        }

        @Override
        public void page(int page, Component data) {
            List<Component> pages = new ArrayList<>(pages());
            pages.set(page - 1, data == null ? Component.empty() : data);
            pages(pages);
        }

        @Override
        public List<Component> pages() {
            return list(part("pages")).stream().map(page -> toText(raw(page))).toList();
        }

        @Override
        public BookMeta pages(List<Component> pages) {
            List<Object> trees = new ArrayList<>();
            for (Component page : pages) {
                trees.add(Map.of("raw", fromText(page)));
            }
            part("pages", trees.isEmpty() ? null : trees);
            return this;
        }

        @Override
        public void addPages(Component... added) {
            List<Component> pages = new ArrayList<>(pages());
            pages.addAll(List.of(added));
            pages(pages);
        }

        @Override
        public String getPage(int page) {
            return legacy(page(page));
        }

        @Override
        public void setPage(int page, String data) {
            page(page, modern(data));
        }

        @Override
        public List<String> getPages() {
            return pages().stream().map(WrittenBook::legacy).toList();
        }

        @Override
        public void setPages(List<String> pages) {
            pages(pages.stream().map(WrittenBook::modern).toList());
        }

        @Override
        public void setPages(String... pages) {
            setPages(List.of(pages));
        }

        @Override
        public void addPage(String... pages) {
            for (String page : pages) {
                addPages(modern(page));
            }
        }

        @Override
        public Book asBook() {
            return Book.book(
                    hasTitle() ? title() : Component.empty(),
                    hasAuthor() ? author() : Component.empty(),
                    pages());
        }

        @Override
        @SuppressWarnings("deprecation")
        public Spigot spigot() {
            return new Spigot() {
                private static BaseComponent[] bungee(Component text) {
                    return ComponentSerializer.parse(GsonComponentSerializer.gson().serialize(text));
                }

                private static Component adventure(BaseComponent... text) {
                    return GsonComponentSerializer.gson().deserialize(ComponentSerializer.toString(text));
                }

                @Override
                public BaseComponent[] getPage(int page) {
                    return bungee(page(page));
                }

                @Override
                public void setPage(int page, BaseComponent... data) {
                    page(page, adventure(data));
                }

                @Override
                public List<BaseComponent[]> getPages() {
                    return pages().stream().map(page -> bungee(page)).toList();
                }

                @Override
                public void setPages(List<BaseComponent[]> pages) {
                    pages(pages.stream().map(page -> adventure(page)).toList());
                }

                @Override
                public void setPages(BaseComponent[]... pages) {
                    setPages(List.of(pages));
                }

                @Override
                public void addPage(BaseComponent[]... pages) {
                    for (BaseComponent[] page : pages) {
                        addPages(adventure(page));
                    }
                }
            };
        }
    }

    /** PotionMeta. */
    static final class Potion extends FerriteItemMeta implements PotionMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Potion();
        }

        @Override
        public Potion clone() {
            return (Potion) super.clone();
        }

        private static final String CONTENTS = "minecraft:potion_contents";

        private Object part(String name) {
            Object contents = component(CONTENTS);
            // A bare name is short for a base potion alone.
            return contents instanceof String base
                    ? "potion".equals(name) ? base : null
                    : map(contents).get(name);
        }

        private void part(String name, Object value) {
            Object contents = component(CONTENTS);
            Map<String, Object> parts =
                    contents instanceof String base ? Map.of("potion", base) : map(contents);
            component(CONTENTS, with(parts, name, value));
        }

        @Override
        @SuppressWarnings({"deprecation", "removal"})
        public void setBasePotionData(org.bukkit.potion.PotionData data) {
            if (data == null) {
                setBasePotionType(null);
                return;
            }
            String prefix = data.isExtended() ? "LONG_" : data.isUpgraded() ? "STRONG_" : "";
            setBasePotionType(PotionType.valueOf(prefix + data.getType().name()));
        }

        @Override
        @SuppressWarnings({"deprecation", "removal"})
        public org.bukkit.potion.PotionData getBasePotionData() {
            PotionType type = getBasePotionType();
            if (type == null) {
                return null;
            }
            String name = type.name();
            boolean extended = name.startsWith("LONG_");
            boolean upgraded = name.startsWith("STRONG_");
            return new org.bukkit.potion.PotionData(
                    PotionType.valueOf(extended ? name.substring(5) : upgraded ? name.substring(7) : name),
                    extended,
                    upgraded);
        }

        @Override
        public void setBasePotionType(PotionType type) {
            part("potion", type == null ? null : type.getKey().toString());
        }

        @Override
        public PotionType getBasePotionType() {
            NamespacedKey key = key(part("potion"));
            for (PotionType type : PotionType.values()) {
                if (type.getKey().equals(key)) {
                    return type;
                }
            }
            return null;
        }

        @Override
        public boolean hasBasePotionType() {
            return getBasePotionType() != null;
        }

        @Override
        public boolean hasCustomEffects() {
            return !getCustomEffects().isEmpty();
        }

        @Override
        public List<PotionEffect> getCustomEffects() {
            return effects(part("custom_effects"));
        }

        @Override
        public List<PotionEffect> getAllEffects() {
            List<PotionEffect> all = new ArrayList<>();
            if (hasBasePotionType()) {
                all.addAll(getBasePotionType().getPotionEffects());
            }
            all.addAll(getCustomEffects());
            return List.copyOf(all);
        }

        @Override
        public boolean addCustomEffect(PotionEffect effect, boolean overwrite) {
            List<PotionEffect> effects = new ArrayList<>(getCustomEffects());
            if (!addEffect(effects, effect, overwrite)) {
                return false;
            }
            part("custom_effects", tree(effects));
            return true;
        }

        @Override
        public boolean removeCustomEffect(PotionEffectType type) {
            List<PotionEffect> effects = new ArrayList<>(getCustomEffects());
            boolean removed = effects.removeIf(effect -> effect.getType().equals(type));
            part("custom_effects", tree(effects));
            return removed;
        }

        @Override
        public boolean hasCustomEffect(PotionEffectType type) {
            return getCustomEffects().stream().anyMatch(effect -> effect.getType().equals(type));
        }

        @Override
        public boolean setMainEffect(PotionEffectType type) {
            List<PotionEffect> effects = new ArrayList<>(getCustomEffects());
            for (int index = 1; index < effects.size(); index++) {
                if (effects.get(index).getType().equals(type)) {
                    effects.addFirst(effects.remove(index));
                    part("custom_effects", tree(effects));
                    return true;
                }
            }
            return false;
        }

        @Override
        public boolean clearCustomEffects() {
            boolean had = hasCustomEffects();
            part("custom_effects", null);
            return had;
        }

        @Override
        public boolean hasColor() {
            return part("custom_color") != null;
        }

        @Override
        public Color getColor() {
            return color(part("custom_color"));
        }

        @Override
        public void setColor(Color color) {
            part("custom_color", color == null ? null : color.asRGB());
        }

        @Override
        public Color computeEffectiveColor() {
            if (hasColor()) {
                return getColor();
            }
            int red = 0;
            int green = 0;
            int blue = 0;
            int parts = 0;
            for (PotionEffect effect : getAllEffects()) {
                if (effect.hasParticles()) {
                    int weight = effect.getAmplifier() + 1;
                    Color color = effect.getType().getColor();
                    red += color.getRed() * weight;
                    green += color.getGreen() * weight;
                    blue += color.getBlue() * weight;
                    parts += weight;
                }
            }
            return parts == 0
                    ? Color.fromRGB(0x385DC6)
                    : Color.fromRGB(red / parts, green / parts, blue / parts);
        }

        @Override
        public boolean hasCustomPotionName() {
            return part("custom_name") != null;
        }

        @Override
        public String getCustomPotionName() {
            return string(part("custom_name"));
        }

        @Override
        public void setCustomPotionName(String name) {
            part("custom_name", name);
        }

        @Override
        public boolean hasCustomName() {
            return super.hasCustomName();
        }
    }

    /** EnchantmentStorageMeta. */
    static final class EnchantedBook extends FerriteItemMeta implements EnchantmentStorageMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new EnchantedBook();
        }

        @Override
        public EnchantedBook clone() {
            return (EnchantedBook) super.clone();
        }

        private static final String STORED = "minecraft:stored_enchantments";

        @Override
        public boolean hasStoredEnchants() {
            return !map(component(STORED)).isEmpty();
        }

        @Override
        public boolean hasStoredEnchant(Enchantment enchantment) {
            return map(component(STORED)).containsKey(enchantment.getKey().toString());
        }

        @Override
        public int getStoredEnchantLevel(Enchantment enchantment) {
            return integer(map(component(STORED)).get(enchantment.getKey().toString()), 0);
        }

        @Override
        public Map<Enchantment, Integer> getStoredEnchants() {
            Map<Enchantment, Integer> stored = new LinkedHashMap<>();
            map(component(STORED)).forEach((name, level) -> {
                Enchantment enchantment = Registry.ENCHANTMENT.get(key(name));
                if (enchantment != null) {
                    stored.put(enchantment, integer(level, 0));
                }
            });
            return Map.copyOf(stored);
        }

        @Override
        public boolean addStoredEnchant(Enchantment enchantment, int level, boolean ignoreRestrictions) {
            boolean allowed = ignoreRestrictions
                    || level >= enchantment.getStartLevel() && level <= enchantment.getMaxLevel();
            if (!allowed || getStoredEnchantLevel(enchantment) == level) {
                return false;
            }
            component(STORED, with(map(component(STORED)), enchantment.getKey().toString(), level));
            return true;
        }

        @Override
        public boolean removeStoredEnchant(Enchantment enchantment) {
            boolean had = hasStoredEnchant(enchantment);
            component(STORED, with(map(component(STORED)), enchantment.getKey().toString(), null));
            return had;
        }

        @Override
        public boolean hasConflictingStoredEnchant(Enchantment enchantment) {
            return getStoredEnchants().keySet().stream()
                    .anyMatch(other -> !other.equals(enchantment) && other.conflictsWith(enchantment));
        }
    }

    /** ArmorMeta. */
    static final class Armor extends FerriteItemMeta implements ArmorMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Armor();
        }

        @Override
        public Armor clone() {
            return (Armor) super.clone();
        }

        @Override
        public boolean hasTrim() {
            return trimOf(this) != null;
        }

        @Override
        public void setTrim(ArmorTrim trim) {
            trimOf(this, trim);
        }

        @Override
        public ArmorTrim getTrim() {
            return trimOf(this);
        }
    }

    /** LeatherArmorMeta. */
    static class Leather extends FerriteItemMeta implements LeatherArmorMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Leather();
        }

        @Override
        public Leather clone() {
            return (Leather) super.clone();
        }

        @Override
        public Color getColor() {
            Color dyed = color(component(DYED));
            return dyed == null ? Bukkit.getItemFactory().getDefaultLeatherColor() : dyed;
        }

        @Override
        public void setColor(Color color) {
            component(DYED, color == null ? null : color.asRGB());
        }

        @Override
        public boolean isDyed() {
            return component(DYED) != null;
        }
    }

    /** ColorableArmorMeta. */
    static final class LeatherArmor extends Leather implements ColorableArmorMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new LeatherArmor();
        }

        @Override
        public LeatherArmor clone() {
            return (LeatherArmor) super.clone();
        }

        @Override
        public boolean hasTrim() {
            return trimOf(this) != null;
        }

        @Override
        public void setTrim(ArmorTrim trim) {
            trimOf(this, trim);
        }

        @Override
        public ArmorTrim getTrim() {
            return trimOf(this);
        }
    }

    /** FireworkMeta. */
    static final class Firework extends FerriteItemMeta implements FireworkMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Firework();
        }

        @Override
        public Firework clone() {
            return (Firework) super.clone();
        }

        private static final String FIREWORKS = "minecraft:fireworks";

        private void effects(List<FireworkEffect> effects) {
            component(
                    FIREWORKS,
                    with(
                            map(component(FIREWORKS)),
                            "explosions",
                            effects.isEmpty()
                                    ? null
                                    : effects.stream().map(FerriteTypedMetas::explosion).toList()));
        }

        @Override
        public void addEffect(FireworkEffect effect) {
            addEffects(effect);
        }

        @Override
        public void addEffects(FireworkEffect... effects) {
            addEffects(List.of(effects));
        }

        @Override
        public void addEffects(Iterable<FireworkEffect> added) {
            List<FireworkEffect> effects = new ArrayList<>(getEffects());
            added.forEach(effects::add);
            effects(effects);
        }

        @Override
        public List<FireworkEffect> getEffects() {
            return list(map(component(FIREWORKS)).get("explosions")).stream()
                    .map(FerriteTypedMetas::explosion)
                    .toList();
        }

        @Override
        public int getEffectsSize() {
            return list(map(component(FIREWORKS)).get("explosions")).size();
        }

        @Override
        public void removeEffect(int index) {
            List<FireworkEffect> effects = new ArrayList<>(getEffects());
            effects.remove(index);
            effects(effects);
        }

        @Override
        public void clearEffects() {
            effects(List.of());
        }

        @Override
        public boolean hasEffects() {
            return getEffectsSize() != 0;
        }

        @Override
        public boolean hasPower() {
            return map(component(FIREWORKS)).get("flight_duration") != null;
        }

        @Override
        public int getPower() {
            return integer(map(component(FIREWORKS)).get("flight_duration"), 1);
        }

        @Override
        public void setPower(int power) {
            if (power < 0 || power > 255) {
                throw new IllegalArgumentException("power must be 0 to 255, was " + power);
            }
            component(
                    FIREWORKS, with(map(component(FIREWORKS)), "flight_duration", (byte) power));
        }
    }

    /** FireworkEffectMeta. */
    static final class FireworkStar extends FerriteItemMeta implements FireworkEffectMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new FireworkStar();
        }

        @Override
        public FireworkStar clone() {
            return (FireworkStar) super.clone();
        }

        private static final String EXPLOSION = "minecraft:firework_explosion";

        @Override
        public void setEffect(FireworkEffect effect) {
            component(EXPLOSION, effect == null ? null : explosion(effect));
        }

        @Override
        public boolean hasEffect() {
            return component(EXPLOSION) != null;
        }

        @Override
        public FireworkEffect getEffect() {
            return hasEffect() ? explosion(component(EXPLOSION)) : null;
        }
    }

    /** BannerMeta. */
    static class Banner extends FerriteItemMeta implements BannerMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Banner();
        }

        @Override
        public Banner clone() {
            return (Banner) super.clone();
        }

        private static final String PATTERNS = "minecraft:banner_patterns";

        @Override
        public List<Pattern> getPatterns() {
            List<Pattern> patterns = new ArrayList<>();
            for (Object one : list(component(PATTERNS))) {
                PatternType type = Registry.BANNER_PATTERN.get(key(map(one).get("pattern")));
                if (type != null) {
                    patterns.add(new Pattern(dye(map(one).get("color")), type));
                }
            }
            return patterns;
        }

        @Override
        public void setPatterns(List<Pattern> patterns) {
            List<Object> trees = new ArrayList<>();
            for (Pattern pattern : patterns) {
                trees.add(Map.of(
                        "pattern", pattern.getPattern().getKey().toString(),
                        "color", name(pattern.getColor())));
            }
            component(PATTERNS, trees.isEmpty() ? null : trees);
        }

        @Override
        public void addPattern(Pattern pattern) {
            List<Pattern> patterns = getPatterns();
            patterns.add(pattern);
            setPatterns(patterns);
        }

        @Override
        public Pattern getPattern(int index) {
            return getPatterns().get(index);
        }

        @Override
        public Pattern removePattern(int index) {
            List<Pattern> patterns = getPatterns();
            Pattern removed = patterns.remove(index);
            setPatterns(patterns);
            return removed;
        }

        @Override
        public void setPattern(int index, Pattern pattern) {
            List<Pattern> patterns = getPatterns();
            patterns.set(index, pattern);
            setPatterns(patterns);
        }

        @Override
        public int numberOfPatterns() {
            return list(component(PATTERNS)).size();
        }
    }

    /** ShieldMeta. */
    static final class Shield extends Banner implements ShieldMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Shield();
        }

        @Override
        public Shield clone() {
            return (Shield) super.clone();
        }

        @Override
        public DyeColor getBaseColor() {
            return component("minecraft:base_color") == null ? null : dye(component("minecraft:base_color"));
        }

        @Override
        public void setBaseColor(DyeColor color) {
            component("minecraft:base_color", color == null ? null : name(color));
        }
    }

    /** MapMeta. */
    static final class FilledMap extends FerriteItemMeta implements MapMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new FilledMap();
        }

        @Override
        public FilledMap clone() {
            return (FilledMap) super.clone();
        }

        private static final String ID = "minecraft:map_id";
        private static final String COLOR = "minecraft:map_color";

        @Override
        public boolean hasMapId() {
            return component(ID) != null;
        }

        @Override
        public int getMapId() {
            return integer(component(ID), 0);
        }

        @Override
        public void setMapId(int id) {
            component(ID, id);
        }

        @Override
        @SuppressWarnings("deprecation")
        public boolean hasMapView() {
            return getMapView() != null;
        }

        @Override
        @SuppressWarnings("deprecation")
        public MapView getMapView() {
            return hasMapId() ? Bukkit.getMap(getMapId()) : null;
        }

        @Override
        public void setMapView(MapView map) {
            component(ID, map == null ? null : map.getId());
        }

        @Override
        public boolean isScaling() {
            return false;
        }

        @Override
        public void setScaling(boolean scaling) {
            // Only a map being crafted scales; a finished one has no such state.
        }

        @Override
        public boolean hasColor() {
            return component(COLOR) != null;
        }

        @Override
        public Color getColor() {
            return color(component(COLOR));
        }

        @Override
        public void setColor(Color color) {
            component(COLOR, color == null ? null : color.asRGB());
        }
    }

    /** CompassMeta. */
    static final class Compass extends FerriteItemMeta implements CompassMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Compass();
        }

        @Override
        public Compass clone() {
            return (Compass) super.clone();
        }

        private static final String TRACKER = "minecraft:lodestone_tracker";

        @Override
        public boolean hasLodestone() {
            return map(component(TRACKER)).containsKey("target");
        }

        @Override
        public Location getLodestone() {
            Map<String, Object> target = map(map(component(TRACKER)).get("target"));
            NamespacedKey dimension = key(target.get("dimension"));
            return dimension != null && target.get("pos") instanceof int[] at && at.length == 3
                    ? new Location(Bukkit.getWorld(dimension), at[0], at[1], at[2])
                    : null;
        }

        @Override
        public void setLodestone(Location lodestone) {
            Map<String, Object> target = lodestone == null
                    ? null
                    : Map.of(
                            "dimension", lodestone.getWorld().getKey().toString(),
                            "pos",
                                    new int[] {
                                        lodestone.getBlockX(), lodestone.getBlockY(), lodestone.getBlockZ()
                                    });
            Map<String, Object> tracker = with(map(component(TRACKER)), "target", target);
            component(TRACKER, tracker == null ? Map.of() : tracker);
        }

        @Override
        public boolean isLodestoneTracked() {
            return flag(map(component(TRACKER)).get("tracked"), true);
        }

        @Override
        public void setLodestoneTracked(boolean tracked) {
            component(TRACKER, with(map(component(TRACKER)), "tracked", (byte) (tracked ? 1 : 0)));
        }

        @Override
        public boolean isLodestoneCompass() {
            return component(TRACKER) != null;
        }

        @Override
        public void clearLodestone() {
            component(TRACKER, null);
        }
    }

    /** CrossbowMeta. */
    static final class Crossbow extends FerriteItemMeta implements CrossbowMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Crossbow();
        }

        @Override
        public Crossbow clone() {
            return (Crossbow) super.clone();
        }

        @Override
        public boolean hasChargedProjectiles() {
            return !list(component("minecraft:charged_projectiles")).isEmpty();
        }

        @Override
        public List<ItemStack> getChargedProjectiles() {
            return items(component("minecraft:charged_projectiles"));
        }

        @Override
        public void setChargedProjectiles(List<ItemStack> items) {
            component("minecraft:charged_projectiles", items == null || items.isEmpty() ? null : items(items));
        }

        @Override
        public void addChargedProjectile(ItemStack item) {
            List<ItemStack> items = new ArrayList<>(getChargedProjectiles());
            items.add(item);
            setChargedProjectiles(items);
        }
    }

    /** BundleMeta. */
    static final class Bundle extends FerriteItemMeta implements BundleMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Bundle();
        }

        @Override
        public Bundle clone() {
            return (Bundle) super.clone();
        }

        @Override
        public boolean hasItems() {
            return !list(component("minecraft:bundle_contents")).isEmpty();
        }

        @Override
        public List<ItemStack> getItems() {
            return items(component("minecraft:bundle_contents"));
        }

        @Override
        public void setItems(List<ItemStack> items) {
            component("minecraft:bundle_contents", items == null || items.isEmpty() ? null : items(items));
        }

        @Override
        public void addItem(ItemStack item) {
            List<ItemStack> items = new ArrayList<>(getItems());
            items.add(item);
            setItems(items);
        }
    }

    /** SuspiciousStewMeta. */
    static final class Stew extends FerriteItemMeta implements SuspiciousStewMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Stew();
        }

        @Override
        public Stew clone() {
            return (Stew) super.clone();
        }

        private static final String EFFECTS = "minecraft:suspicious_stew_effects";

        private void store(List<PotionEffect> effects) {
            List<Object> trees = new ArrayList<>();
            for (PotionEffect effect : effects) {
                trees.add(Map.of(
                        "id", effect.getType().getKey().toString(), "duration", effect.getDuration()));
            }
            component(EFFECTS, trees.isEmpty() ? null : trees);
        }

        @Override
        public boolean hasCustomEffects() {
            return !getCustomEffects().isEmpty();
        }

        @Override
        public List<PotionEffect> getCustomEffects() {
            List<PotionEffect> effects = new ArrayList<>();
            for (Object one : list(component(EFFECTS))) {
                PotionEffectType type = Registry.MOB_EFFECT.get(key(map(one).get("id")));
                if (type != null) {
                    effects.add(new PotionEffect(type, integer(map(one).get("duration"), 160), 0));
                }
            }
            return effects;
        }

        @Override
        public boolean addCustomEffect(PotionEffect effect, boolean overwrite) {
            List<PotionEffect> effects = getCustomEffects();
            boolean added = addEffect(effects, effect, overwrite);
            store(effects);
            return added;
        }

        @Override
        public boolean addCustomEffect(SuspiciousEffectEntry entry, boolean overwrite) {
            return addCustomEffect(new PotionEffect(entry.effect(), entry.duration(), 0), overwrite);
        }

        @Override
        public boolean removeCustomEffect(PotionEffectType type) {
            List<PotionEffect> effects = getCustomEffects();
            boolean removed = effects.removeIf(effect -> effect.getType().equals(type));
            store(effects);
            return removed;
        }

        @Override
        public boolean hasCustomEffect(PotionEffectType type) {
            return getCustomEffects().stream().anyMatch(effect -> effect.getType().equals(type));
        }

        @Override
        public boolean clearCustomEffects() {
            boolean had = hasCustomEffects();
            component(EFFECTS, null);
            return had;
        }
    }

    /** TropicalFishBucketMeta. */
    static final class TropicalFishBucket extends FerriteItemMeta implements TropicalFishBucketMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new TropicalFishBucket();
        }

        @Override
        public TropicalFishBucket clone() {
            return (TropicalFishBucket) super.clone();
        }

        private static final String PATTERN = "minecraft:tropical_fish/pattern";
        private static final String BODY = "minecraft:tropical_fish/base_color";
        private static final String COLOR = "minecraft:tropical_fish/pattern_color";

        @Override
        public DyeColor getPatternColor() {
            return dye(component(COLOR));
        }

        @Override
        public void setPatternColor(DyeColor color) {
            component(COLOR, name(color));
        }

        @Override
        public DyeColor getBodyColor() {
            return dye(component(BODY));
        }

        @Override
        public void setBodyColor(DyeColor color) {
            component(BODY, name(color));
        }

        @Override
        public TropicalFish.Pattern getPattern() {
            String name = string(component(PATTERN));
            return name == null
                    ? TropicalFish.Pattern.KOB
                    : TropicalFish.Pattern.valueOf(name.toUpperCase(Locale.ROOT));
        }

        @Override
        public void setPattern(TropicalFish.Pattern pattern) {
            component(PATTERN, name(pattern));
        }

        @Override
        public boolean hasPattern() {
            return component(PATTERN) != null;
        }

        @Override
        public boolean hasBodyColor() {
            return component(BODY) != null;
        }

        @Override
        public boolean hasPatternColor() {
            return component(COLOR) != null;
        }

        @Override
        public boolean hasVariant() {
            return hasPattern() || hasBodyColor() || hasPatternColor();
        }
    }

    /** AxolotlBucketMeta. */
    static final class AxolotlBucket extends FerriteItemMeta implements AxolotlBucketMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new AxolotlBucket();
        }

        @Override
        public AxolotlBucket clone() {
            return (AxolotlBucket) super.clone();
        }

        private static final String VARIANT = "minecraft:axolotl/variant";

        @Override
        public Axolotl.Variant getVariant() {
            String name = string(component(VARIANT));
            return name == null
                    ? Axolotl.Variant.LUCY
                    : Axolotl.Variant.valueOf(name.toUpperCase(Locale.ROOT));
        }

        @Override
        public void setVariant(Axolotl.Variant variant) {
            component(VARIANT, name(variant));
        }

        @Override
        public boolean hasVariant() {
            return component(VARIANT) != null;
        }
    }

    /** KnowledgeBookMeta. */
    static final class KnowledgeBook extends FerriteItemMeta implements KnowledgeBookMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new KnowledgeBook();
        }

        @Override
        public KnowledgeBook clone() {
            return (KnowledgeBook) super.clone();
        }

        private static final String RECIPES = "minecraft:recipes";

        @Override
        public boolean hasRecipes() {
            return !getRecipes().isEmpty();
        }

        @Override
        public List<NamespacedKey> getRecipes() {
            return list(component(RECIPES)).stream().map(FerriteTypedMetas::key).toList();
        }

        @Override
        public void setRecipes(List<NamespacedKey> recipes) {
            component(
                    RECIPES,
                    recipes == null || recipes.isEmpty()
                            ? null
                            : recipes.stream().map(NamespacedKey::toString).toList());
        }

        @Override
        public void addRecipe(NamespacedKey... added) {
            List<NamespacedKey> recipes = new ArrayList<>(getRecipes());
            recipes.addAll(List.of(added));
            setRecipes(recipes);
        }
    }

    /** MusicInstrumentMeta. */
    static final class Horn extends FerriteItemMeta implements MusicInstrumentMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new Horn();
        }

        @Override
        public Horn clone() {
            return (Horn) super.clone();
        }

        private static final String INSTRUMENT = "minecraft:instrument";

        @Override
        public void setInstrument(MusicInstrument instrument) {
            component(INSTRUMENT, instrument == null ? null : instrument.getKey().toString());
        }

        @Override
        public MusicInstrument getInstrument() {
            NamespacedKey key = key(component(INSTRUMENT));
            return key == null ? null : Registry.INSTRUMENT.get(key);
        }
    }

    /** OminousBottleMeta. */
    static final class OminousBottle extends FerriteItemMeta implements OminousBottleMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new OminousBottle();
        }

        @Override
        public OminousBottle clone() {
            return (OminousBottle) super.clone();
        }

        private static final String AMPLIFIER = "minecraft:ominous_bottle_amplifier";

        @Override
        public boolean hasAmplifier() {
            return component(AMPLIFIER) != null;
        }

        @Override
        public int getAmplifier() {
            return integer(component(AMPLIFIER), 0);
        }

        @Override
        public void setAmplifier(int amplifier) {
            if (amplifier < 0 || amplifier > 4) {
                throw new IllegalArgumentException("amplifier must be 0 to 4, was " + amplifier);
            }
            component(AMPLIFIER, amplifier);
        }
    }

    /** SpawnEggMeta. */
    static final class SpawnEgg extends FerriteItemMeta implements SpawnEggMeta {
        @Override
        protected FerriteItemMeta fresh() {
            return new SpawnEgg();
        }

        @Override
        public SpawnEgg clone() {
            return (SpawnEgg) super.clone();
        }

        private static final String ENTITY = "minecraft:entity_data";

        @Override
        @SuppressWarnings("deprecation")
        public EntityType getSpawnedType() {
            throw new UnsupportedOperationException("a spawn egg's own type is that of the item");
        }

        @Override
        @SuppressWarnings("deprecation")
        public void setSpawnedType(EntityType type) {
            throw new UnsupportedOperationException("a spawn egg's own type is that of the item");
        }

        @Override
        public EntitySnapshot getSpawnedEntity() {
            return null;
        }

        @Override
        public void setSpawnedEntity(EntitySnapshot snapshot) {
            setCustomSpawnedType(snapshot.getEntityType());
        }

        @Override
        public EntityType getCustomSpawnedType() {
            NamespacedKey key = key(map(component(ENTITY)).get("id"));
            return key == null ? null : Registry.ENTITY_TYPE.get(key);
        }

        @Override
        public void setCustomSpawnedType(EntityType type) {
            component(
                    ENTITY,
                    with(map(component(ENTITY)), "id", type == null ? null : type.getKey().toString()));
        }
    }
}
