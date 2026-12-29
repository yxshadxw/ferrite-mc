package io.papermc.paper.command.brigadier.argument;

import com.google.common.collect.Range;
import com.mojang.brigadier.LiteralMessage;
import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.exceptions.SimpleCommandExceptionType;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import com.destroystokyo.paper.profile.PlayerProfile;
import dev.ferrite.api.server.FerriteSelector;
import io.papermc.paper.command.brigadier.CommandSourceStack;
import io.papermc.paper.command.brigadier.argument.position.ColumnBlockPosition;
import io.papermc.paper.command.brigadier.argument.position.ColumnFinePosition;
import io.papermc.paper.command.brigadier.argument.predicate.BlockInWorldPredicate;
import io.papermc.paper.command.brigadier.argument.predicate.ItemStackPredicate;
import io.papermc.paper.command.brigadier.argument.range.DoubleRangeProvider;
import io.papermc.paper.command.brigadier.argument.range.IntegerRangeProvider;
import io.papermc.paper.command.brigadier.argument.resolvers.AngleResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.BlockPositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.ColumnBlockPositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.ColumnFinePositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.FinePositionResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.PlayerProfileListResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.RotationResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.EntitySelectorArgumentResolver;
import io.papermc.paper.command.brigadier.argument.resolvers.selector.PlayerSelectorArgumentResolver;
import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.math.Position;
import io.papermc.paper.math.Rotation;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import java.util.ArrayList;
import java.util.Collection;
import java.util.EnumSet;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.function.Function;
import java.util.function.Supplier;
import net.kyori.adventure.chat.SignedMessage;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.format.Style;
import net.kyori.adventure.text.format.TextColor;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Axis;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.HeightMap;
import org.bukkit.Keyed;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.OfflinePlayer;
import org.bukkit.Registry;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.ItemStack;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;

/**
 * The arguments commands of plugins share with those of the game. They are read here, on the side
 * of the plugins, with the forms the game accepts.
 */
public final class FerriteArguments implements VanillaArgumentProvider {

    public FerriteArguments() {}

    @FunctionalInterface
    private interface Parser<T> {
        T parse(StringReader reader) throws CommandSyntaxException;
    }

    private record Argument<T>(Parser<T> parser, Supplier<? extends Collection<String>> known)
            implements ArgumentType<T> {

        @Override
        public T parse(StringReader reader) throws CommandSyntaxException {
            int start = reader.getCursor();
            try {
                return this.parser.parse(reader);
            } catch (IllegalArgumentException refused) {
                reader.setCursor(start);
                throw error(reader, refused.getMessage());
            }
        }

        @Override
        public <S> CompletableFuture<Suggestions> listSuggestions(
                CommandContext<S> context, SuggestionsBuilder builder) {
            String typed = builder.getRemainingLowerCase();
            for (String name : this.known.get()) {
                String lower = name.toLowerCase(Locale.ROOT);
                if (lower.startsWith(typed) || lower.startsWith("minecraft:" + typed)) {
                    builder.suggest(name);
                }
            }
            return builder.buildFuture();
        }
    }

    private static <T> ArgumentType<T> argument(Parser<T> parser) {
        return new Argument<>(parser, List::of);
    }

    private static <T> ArgumentType<T> argument(
            Supplier<? extends Collection<String>> known, Parser<T> parser) {
        return new Argument<>(parser, known);
    }

    private static CommandSyntaxException error(StringReader reader, String message) {
        return new SimpleCommandExceptionType(new LiteralMessage(String.valueOf(message)))
                .createWithContext(reader);
    }

    private static String word(StringReader reader) {
        int start = reader.getCursor();
        while (reader.canRead() && reader.peek() != ' ') {
            reader.skip();
        }
        return reader.getString().substring(start, reader.getCursor());
    }

    /** A name with components or properties, which may contain spaces in brackets and quotes. */
    private static String described(StringReader reader) {
        int start = reader.getCursor();
        int depth = 0;
        char quote = 0;
        while (reader.canRead()) {
            char c = reader.peek();
            if (quote != 0) {
                if (c == '\\' && reader.canRead(2)) {
                    reader.skip();
                } else if (c == quote) {
                    quote = 0;
                }
            } else if (c == '"' || c == '\'') {
                quote = c;
            } else if (c == '[' || c == '{') {
                depth++;
            } else if (c == ']' || c == '}') {
                depth--;
            } else if (c == ' ' && depth <= 0) {
                break;
            }
            reader.skip();
        }
        return reader.getString().substring(start, reader.getCursor());
    }

    private static String rest(StringReader reader) {
        String rest = reader.getRemaining();
        reader.setCursor(reader.getTotalLength());
        return rest;
    }

    private static boolean isIdPart(char c) {
        return c >= 'a' && c <= 'z' || c >= '0' && c <= '9' || "_.:/-".indexOf(c) >= 0;
    }

    private static NamespacedKey id(StringReader reader) throws CommandSyntaxException {
        int start = reader.getCursor();
        while (reader.canRead() && isIdPart(reader.peek())) {
            reader.skip();
        }
        String text = reader.getString().substring(start, reader.getCursor());
        NamespacedKey key = text.isEmpty() ? null : NamespacedKey.fromString(text);
        if (key == null) {
            reader.setCursor(start);
            throw error(reader, "Invalid ID");
        }
        return key;
    }

    /** A constant by the name commands write it with. */
    private static <E extends Enum<E>> ArgumentType<E> constant(
            Class<E> type, Function<E, String> name, String problem) {
        List<String> names = List.of(type.getEnumConstants()).stream().map(name).toList();
        return argument(() -> names, reader -> {
            String typed = word(reader);
            for (E constant : type.getEnumConstants()) {
                if (name.apply(constant).equals(typed)) {
                    return constant;
                }
            }
            throw new IllegalArgumentException(problem + " '" + typed + "'");
        });
    }

    private static String lower(Enum<?> constant) {
        return constant.name().toLowerCase(Locale.ROOT);
    }

    // Selectors.

    private static List<String> targets(boolean entities) {
        List<String> names = new ArrayList<>(List.of("@a", "@p", "@r", "@s"));
        if (entities) {
            names.addAll(List.of("@e", "@n"));
        }
        Bukkit.getOnlinePlayers().forEach(player -> names.add(player.getName()));
        return names;
    }

    private static FerriteSelector selector(StringReader reader, boolean many, boolean entities) {
        int start = reader.getCursor();
        int end = FerriteSelector.end(reader.getString(), start);
        FerriteSelector selector = FerriteSelector.parse(reader.getString().substring(start, end));
        if (!many && selector.many()) {
            throw new IllegalArgumentException(entities
                    ? "Only one entity is allowed, but the provided selector allows more than one"
                    : "Only one player is allowed, but the provided selector allows more than one");
        }
        if (!entities && selector.others()) {
            throw new IllegalArgumentException(
                    "Only players may be affected by this command, but the provided selector includes entities");
        }
        reader.setCursor(end);
        return selector;
    }

    private static List<Entity> select(FerriteSelector selector, CommandSourceStack source, String none)
            throws CommandSyntaxException {
        if (selector.searches()
                && !source.getSender().isOp()
                && !source.getSender().hasPermission("minecraft.command.selector")) {
            throw new SimpleCommandExceptionType(new LiteralMessage("Selector not allowed")).create();
        }
        Entity self = source.getExecutor() != null
                ? source.getExecutor()
                : source.getSender() instanceof Entity sender ? sender : null;
        List<Entity> found = selector.entities(self, source.getLocation());
        if (found.isEmpty()) {
            throw new SimpleCommandExceptionType(new LiteralMessage(none)).create();
        }
        return found;
    }

    private static ArgumentType<EntitySelectorArgumentResolver> entities(boolean many) {
        return argument(() -> targets(true), reader -> {
            FerriteSelector selector = selector(reader, many, true);
            return source -> select(selector, source, "No entity was found");
        });
    }

    private static ArgumentType<PlayerSelectorArgumentResolver> players(boolean many) {
        return argument(() -> targets(false), reader -> {
            FerriteSelector selector = selector(reader, many, false);
            return source -> {
                List<Player> players = new ArrayList<>();
                select(selector, source, "No player was found").forEach(found -> players.add((Player) found));
                return players;
            };
        });
    }

    @Override
    public ArgumentType<EntitySelectorArgumentResolver> entity() {
        return entities(false);
    }

    @Override
    public ArgumentType<PlayerSelectorArgumentResolver> player() {
        return players(false);
    }

    @Override
    public ArgumentType<EntitySelectorArgumentResolver> entities() {
        return entities(true);
    }

    @Override
    public ArgumentType<PlayerSelectorArgumentResolver> players() {
        return players(true);
    }

    @Override
    public ArgumentType<PlayerProfileListResolver> playerProfiles() {
        return argument(() -> targets(false), reader -> {
            if (reader.canRead() && reader.peek() == '@') {
                FerriteSelector selector = selector(reader, true, false);
                return source -> {
                    List<PlayerProfile> profiles = new ArrayList<>();
                    for (Entity found : select(selector, source, "No player was found")) {
                        profiles.add(((Player) found).getPlayerProfile());
                    }
                    return profiles;
                };
            }
            String name = word(reader);
            return source -> {
                OfflinePlayer known = Bukkit.getPlayerExact(name);
                if (known == null) {
                    known = Bukkit.getOfflinePlayerIfCached(name);
                }
                if (known == null) {
                    throw new SimpleCommandExceptionType(new LiteralMessage("That player does not exist"))
                            .create();
                }
                return List.of(known.getPlayerProfile());
            };
        });
    }

    // Positions.

    /** One number of a position: from the origin with {@code ~}, along the view with {@code ^}. */
    private record Coordinate(char relativeTo, double value) {

        static Coordinate read(StringReader reader, boolean center) throws CommandSyntaxException {
            char mark = reader.canRead() ? reader.peek() : ' ';
            if (mark == '~' || mark == '^') {
                reader.skip();
                boolean bare = !reader.canRead() || reader.peek() == ' ';
                return new Coordinate(mark, bare ? 0 : reader.readDouble());
            }
            int start = reader.getCursor();
            double value = reader.readDouble();
            boolean whole = !reader.getString().substring(start, reader.getCursor()).contains(".");
            return new Coordinate(' ', whole && center ? value + 0.5 : value);
        }

        static Coordinate[] read(StringReader reader, int count, int upright, boolean center)
                throws CommandSyntaxException {
            Coordinate[] all = new Coordinate[count];
            for (int index = 0; index < count; index++) {
                if (index > 0) {
                    reader.expect(' ');
                }
                all[index] = read(reader, center && index != upright);
            }
            long local = List.of(all).stream().filter(one -> one.relativeTo == '^').count();
            if (local != 0 && local != 3) {
                throw error(reader, "Cannot mix world & local coordinates (everything must either use ^ or not)");
            }
            return all;
        }

        double from(double origin) {
            return this.relativeTo == '~' ? origin + this.value : this.value;
        }
    }

    private static double[] resolve(Coordinate[] given, CommandSourceStack source) {
        Location from = source.getLocation();
        if (given.length == 3 && given[0].relativeTo == '^') {
            double yaw = Math.toRadians(from.getYaw() + 90);
            double pitch = Math.toRadians(-from.getPitch());
            double[] ahead = {Math.cos(yaw) * Math.cos(pitch), Math.sin(pitch), Math.sin(yaw) * Math.cos(pitch)};
            double up = pitch + Math.PI / 2;
            double[] above = {Math.cos(yaw) * Math.cos(up), Math.sin(up), Math.sin(yaw) * Math.cos(up)};
            double[] left = {
                -(ahead[1] * above[2] - ahead[2] * above[1]),
                -(ahead[2] * above[0] - ahead[0] * above[2]),
                -(ahead[0] * above[1] - ahead[1] * above[0])
            };
            double[] at = {from.getX(), from.getY(), from.getZ()};
            for (int axis = 0; axis < 3; axis++) {
                at[axis] += left[axis] * given[0].value
                        + above[axis] * given[1].value
                        + ahead[axis] * given[2].value;
            }
            return at;
        }
        return given.length == 3
                ? new double[] {
                    given[0].from(from.getX()), given[1].from(from.getY()), given[2].from(from.getZ())
                }
                : new double[] {given[0].from(from.getX()), given[1].from(from.getZ())};
    }

    private static final List<String> HERE = List.of("~", "~ ~", "~ ~ ~");

    @Override
    public ArgumentType<BlockPositionResolver> blockPosition() {
        return argument(() -> HERE, reader -> {
            Coordinate[] given = Coordinate.read(reader, 3, -1, false);
            return source -> {
                double[] at = resolve(given, source);
                return Position.block(floor(at[0]), floor(at[1]), floor(at[2]));
            };
        });
    }

    private static int floor(double value) {
        return (int) Math.floor(value);
    }

    @Override
    public ArgumentType<ColumnBlockPositionResolver> columnBlockPosition() {
        return argument(() -> HERE, reader -> {
            Coordinate[] given = Coordinate.read(reader, 2, -1, false);
            return source -> {
                double[] at = resolve(given, source);
                record Column(int blockX, int blockZ) implements ColumnBlockPosition {}
                return new Column(floor(at[0]), floor(at[1]));
            };
        });
    }

    @Override
    public ArgumentType<FinePositionResolver> finePosition(boolean centerIntegers) {
        return argument(() -> HERE, reader -> {
            Coordinate[] given = Coordinate.read(reader, 3, 1, centerIntegers);
            return source -> {
                double[] at = resolve(given, source);
                return Position.fine(at[0], at[1], at[2]);
            };
        });
    }

    @Override
    public ArgumentType<ColumnFinePositionResolver> columnFinePosition(boolean centerIntegers) {
        return argument(() -> HERE, reader -> {
            Coordinate[] given = Coordinate.read(reader, 2, -1, centerIntegers);
            return source -> {
                double[] at = resolve(given, source);
                record Column(double x, double z) implements ColumnFinePosition {}
                return new Column(at[0], at[1]);
            };
        });
    }

    @Override
    public ArgumentType<RotationResolver> rotation() {
        return argument(() -> HERE, reader -> {
            Coordinate[] given = Coordinate.read(reader, 2, -1, false);
            return source -> Rotation.rotation(
                    (float) given[0].from(source.getLocation().getYaw()),
                    (float) given[1].from(source.getLocation().getPitch()));
        });
    }

    @Override
    public ArgumentType<AngleResolver> angle() {
        return argument(() -> List.of("~"), reader -> {
            Coordinate given = Coordinate.read(reader, false);
            return source -> Location.normalizeYaw((float) given.from(source.getLocation().getYaw()));
        });
    }

    private static final class Axes extends java.util.AbstractSet<Axis> implements AxisSet {
        private final EnumSet<Axis> axes = EnumSet.noneOf(Axis.class);

        @Override
        public java.util.Iterator<Axis> iterator() {
            return java.util.Collections.unmodifiableSet(this.axes).iterator();
        }

        @Override
        public int size() {
            return this.axes.size();
        }
    }

    @Override
    public ArgumentType<AxisSet> axes() {
        return argument(() -> List.of("xyz"), reader -> {
            Axes set = new Axes();
            for (char axis : word(reader).toCharArray()) {
                if (axis < 'x' || axis > 'z' || !set.axes.add(Axis.values()[axis - 'x'])) {
                    throw new IllegalArgumentException(
                            "Invalid swizzle, expected combination of 'x', 'y' and 'z'");
                }
            }
            return set;
        });
    }

    // Blocks and items.

    private static List<String> materials(boolean blocks) {
        List<String> names = new ArrayList<>();
        for (Material material : Material.values()) {
            if (!material.isLegacy() && (blocks ? material.isBlock() : material.isItem())) {
                names.add(material.getKey().toString());
            }
        }
        return names;
    }

    @Override
    public ArgumentType<BlockState> blockState() {
        return argument(
                () -> materials(true), reader -> Bukkit.createBlockData(described(reader)).createBlockState());
    }

    @Override
    public ArgumentType<BlockInWorldPredicate> blockInWorldPredicate() {
        return argument(() -> materials(true), reader -> {
            String wanted = described(reader);
            BlockData data = wanted.startsWith("#") ? null : Bukkit.createBlockData(wanted);
            org.bukkit.Tag<Material> tag = data != null
                    ? null
                    : Bukkit.getTag(
                            org.bukkit.Tag.REGISTRY_BLOCKS,
                            NamespacedKey.fromString(wanted.substring(1)),
                            Material.class);
            if (data == null && tag == null) {
                throw new IllegalArgumentException("Unknown block tag '" + wanted.substring(1) + "'");
            }
            return new BlockInWorldPredicate() {
                @Override
                public Result testBlock(Block block, boolean loadChunk) {
                    if (!loadChunk && !block.getWorld().isChunkLoaded(block.getX() >> 4, block.getZ() >> 4)) {
                        return Result.UNLOADED_CHUNK;
                    }
                    boolean same = tag != null ? tag.isTagged(block.getType()) : block.getBlockData().matches(data);
                    return same ? Result.TRUE : Result.FALSE;
                }
            };
        });
    }

    @Override
    public ArgumentType<ItemStack> itemStack() {
        return argument(
                () -> materials(false), reader -> Bukkit.getItemFactory().createItemStack(described(reader)));
    }

    @Override
    public ArgumentType<ItemStackPredicate> itemStackPredicate() {
        return argument(() -> materials(false), reader -> {
            String wanted = described(reader);
            if (wanted.equals("*")) {
                return stack -> true;
            }
            if (wanted.startsWith("#")) {
                org.bukkit.Tag<Material> tag = Bukkit.getTag(
                        org.bukkit.Tag.REGISTRY_ITEMS, NamespacedKey.fromString(wanted.substring(1)), Material.class);
                if (tag == null) {
                    throw new IllegalArgumentException("Unknown item tag '" + wanted.substring(1) + "'");
                }
                return stack -> tag.isTagged(stack.getType());
            }
            ItemStack like = Bukkit.getItemFactory().createItemStack(wanted);
            return stack -> stack.getType() == like.getType()
                    && like.getDataTypes().stream()
                            .allMatch(type -> !(type
                                            instanceof io.papermc.paper.datacomponent.DataComponentType.Valued<?> valued)
                                    ? stack.hasData(type)
                                    : java.util.Objects.equals(stack.getData(valued), like.getData(valued)));
        });
    }

    // Text.

    @Override
    public ArgumentType<NamedTextColor> namedColor() {
        return argument(() -> NamedTextColor.NAMES.keys(), reader -> {
            String name = word(reader);
            NamedTextColor color = NamedTextColor.NAMES.value(name);
            if (color == null) {
                throw new IllegalArgumentException("Unknown color '" + name + "'");
            }
            return color;
        });
    }

    @Override
    public ArgumentType<TextColor> hexColor() {
        return argument(reader -> {
            String hex = word(reader);
            if (hex.length() != 3 && hex.length() != 6) {
                throw new IllegalArgumentException("Invalid hex color code '" + hex + "'");
            }
            String full = hex.length() == 6 ? hex : hex.replaceAll("(.)", "$1$1");
            return TextColor.color(Integer.parseInt(full, 16));
        });
    }

    @Override
    public ArgumentType<Component> component() {
        return argument(reader -> {
            String json = described(reader);
            try {
                return GsonComponentSerializer.gson().deserialize(json);
            } catch (RuntimeException malformed) {
                throw new IllegalArgumentException("Invalid chat component: " + malformed.getMessage());
            }
        });
    }

    @Override
    public ArgumentType<Style> style() {
        return argument(reader -> {
            String json = described(reader);
            try {
                return GsonComponentSerializer.gson().serializer().fromJson(json, Style.class);
            } catch (RuntimeException malformed) {
                throw new IllegalArgumentException("Invalid style: " + malformed.getMessage());
            }
        });
    }

    @Override
    public ArgumentType<SignedMessageResolver> signedMessage() {
        return argument(reader -> {
            String content = rest(reader);
            return new SignedMessageResolver() {
                @Override
                public String content() {
                    return content;
                }

                @Override
                public CompletableFuture<SignedMessage> resolveSignedMessage(
                        String argument, CommandContext<CommandSourceStack> context) {
                    return CompletableFuture.completedFuture(
                            SignedMessage.system(content, Component.text(content)));
                }
            };
        });
    }

    // Names.

    @Override
    public ArgumentType<DisplaySlot> scoreboardDisplaySlot() {
        return constant(DisplaySlot.class, DisplaySlot::getId, "Unknown display slot");
    }

    @Override
    public ArgumentType<NamespacedKey> namespacedKey() {
        return argument(FerriteArguments::id);
    }

    @Override
    public ArgumentType<Key> key() {
        return argument(FerriteArguments::id);
    }

    private record Integers(Range<Integer> range) implements IntegerRangeProvider {}

    private record Doubles(Range<Double> range) implements DoubleRangeProvider {}

    private static <N extends Comparable<N>> Range<N> range(String text, Function<String, N> number) {
        int dots = text.indexOf("..");
        String low = dots < 0 ? text : text.substring(0, dots);
        String high = dots < 0 ? text : text.substring(dots + 2);
        if (low.isEmpty() && high.isEmpty()) {
            throw new IllegalArgumentException("Expected value or range of values");
        }
        if (low.isEmpty()) {
            return Range.atMost(number.apply(high));
        }
        if (high.isEmpty()) {
            return Range.atLeast(number.apply(low));
        }
        if (number.apply(low).compareTo(number.apply(high)) > 0) {
            throw new IllegalArgumentException("Min cannot be bigger than max");
        }
        return Range.closed(number.apply(low), number.apply(high));
    }

    @Override
    public ArgumentType<IntegerRangeProvider> integerRange() {
        return argument(reader -> new Integers(range(word(reader), Integer::valueOf)));
    }

    @Override
    public ArgumentType<DoubleRangeProvider> doubleRange() {
        return argument(reader -> new Doubles(range(word(reader), Double::valueOf)));
    }

    @Override
    public ArgumentType<World> world() {
        return argument(
                () -> Bukkit.getWorlds().stream().map(world -> world.getKey().toString()).toList(), reader -> {
                    NamespacedKey key = id(reader);
                    World world = Bukkit.getWorld(key);
                    if (world == null) {
                        throw new IllegalArgumentException("Unknown dimension '" + key + "'");
                    }
                    return world;
                });
    }

    @Override
    public ArgumentType<GameMode> gameMode() {
        return constant(GameMode.class, FerriteArguments::lower, "Unknown game mode");
    }

    @Override
    public ArgumentType<HeightMap> heightMap() {
        return constant(HeightMap.class, FerriteArguments::lower, "Unknown heightmap");
    }

    @Override
    public ArgumentType<UUID> uuid() {
        return argument(reader -> {
            String text = word(reader);
            try {
                return UUID.fromString(text);
            } catch (IllegalArgumentException malformed) {
                throw new IllegalArgumentException("Invalid UUID");
            }
        });
    }

    @Override
    public ArgumentType<Criteria> objectiveCriteria() {
        return argument(
                () -> List.of("dummy", "trigger", "deathCount", "playerKillCount", "totalKillCount", "health"),
                reader -> Bukkit.getScoreboardCriteria(word(reader)));
    }

    @Override
    public ArgumentType<LookAnchor> entityAnchor() {
        return constant(LookAnchor.class, FerriteArguments::lower, "Invalid entity anchor position");
    }

    @Override
    public ArgumentType<Integer> time(int minimum) {
        return argument(() -> List.of("1d", "1s", "1t"), reader -> {
            float amount = reader.readFloat();
            String unit = word(reader);
            int ticks = Math.round(amount
                    * switch (unit) {
                        case "d" -> 24000;
                        case "s" -> 20;
                        case "t", "" -> 1;
                        default -> throw new IllegalArgumentException("Invalid unit");
                    });
            if (ticks < minimum) {
                throw new IllegalArgumentException(
                        "The tick count must not be less than " + minimum + ", found " + ticks);
            }
            return ticks;
        });
    }

    @Override
    public ArgumentType<Mirror> templateMirror() {
        return constant(Mirror.class, FerriteArguments::lower, "Unknown mirror");
    }

    @Override
    public ArgumentType<StructureRotation> templateRotation() {
        return constant(
                StructureRotation.class,
                rotation -> switch (rotation) {
                    case CLOCKWISE_180 -> "180";
                    case COUNTERCLOCKWISE_90 -> "counterclockwise_90";
                    default -> lower(rotation);
                },
                "Unknown rotation");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static Registry<Keyed> registry(RegistryKey<?> key) {
        return RegistryAccess.registryAccess().getRegistry((RegistryKey) key);
    }

    private static List<String> names(RegistryKey<?> key) {
        return registry(key).stream().map(entry -> entry.getKey().toString()).toList();
    }

    @Override
    public <T> ArgumentType<TypedKey<T>> resourceKey(RegistryKey<T> registry) {
        return argument(() -> names(registry), reader -> TypedKey.create(registry, id(reader)));
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T> ArgumentType<T> resource(RegistryKey<T> registry) {
        return argument(() -> names(registry), reader -> {
            NamespacedKey key = id(reader);
            Keyed found = registry(registry).get(key);
            if (found == null) {
                throw new IllegalArgumentException(
                        "Can't find element '" + key + "' of type '" + registry.key().asString() + "'");
            }
            return (T) found;
        });
    }
}
