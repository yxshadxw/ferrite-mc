package dev.ferrite.api.server;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import java.util.function.Predicate;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;

/**
 * A player name, an entity's id, or {@code @a}, {@code @e}, {@code @n}, {@code @p}, {@code @r} and
 * {@code @s} with their options. Options that need saved data ({@code nbt}, {@code scores},
 * {@code advancements}, {@code predicate}) are refused.
 */
public final class FerriteSelector {

    private final String name;
    private final char kind;
    private final List<Predicate<Entity>> filters = new ArrayList<>();
    private double nearest;
    private double farthest = Double.POSITIVE_INFINITY;
    private int limit;
    private String sort;
    private boolean onlyPlayers;

    private FerriteSelector(String name, char kind) {
        this.name = name;
        this.kind = kind;
        this.limit = kind == 'p' || kind == 'r' || kind == 'n' || kind == 's' ? 1 : Integer.MAX_VALUE;
        this.sort = kind == 'p' || kind == 'n' ? "nearest" : kind == 'r' ? "random" : "arbitrary";
        this.onlyPlayers = kind == 'a' || kind == 'p' || kind == 'r';
    }

    /** Where a selector that starts at {@code from} ends. */
    public static int end(String text, int from) {
        int at = from;
        if (text.startsWith("@", from) && text.startsWith("[", from + 2)) {
            boolean quoted = false;
            int depth = 0;
            for (at = from + 2; at < text.length(); at++) {
                char c = text.charAt(at);
                if (c == '"') {
                    quoted = !quoted;
                } else if (!quoted && (c == '[' || c == '{')) {
                    depth++;
                } else if (!quoted && (c == ']' || c == '}') && --depth == 0) {
                    return at + 1;
                }
            }
            return at;
        }
        while (at < text.length() && text.charAt(at) != ' ') {
            at++;
        }
        return at;
    }

    public static FerriteSelector parse(String input) {
        String text = input.trim();
        if (text.isEmpty()) {
            throw new IllegalArgumentException("Invalid name or UUID");
        }
        if (text.charAt(0) != '@') {
            return new FerriteSelector(text, ' ');
        }
        if (text.length() < 2 || "aenprs".indexOf(text.charAt(1)) < 0) {
            throw new IllegalArgumentException("Unknown selector type '" + text + "'");
        }
        FerriteSelector selector = new FerriteSelector(null, text.charAt(1));
        String options = text.substring(2);
        if (!options.isEmpty()) {
            if (!options.startsWith("[") || !options.endsWith("]")) {
                throw new IllegalArgumentException("Expected end of options in '" + text + "'");
            }
            for (String option : split(options.substring(1, options.length() - 1))) {
                int equals = option.indexOf('=');
                if (equals < 0) {
                    throw new IllegalArgumentException("Expected value for option '" + option + "'");
                }
                selector.option(option.substring(0, equals).trim(), option.substring(equals + 1).trim());
            }
        }
        return selector;
    }

    /** Whether this looks entities up by what they are, rather than naming one. */
    public boolean searches() {
        return this.name == null;
    }

    private static List<String> split(String options) {
        List<String> parts = new ArrayList<>();
        boolean quoted = false;
        int start = 0;
        for (int at = 0; at <= options.length(); at++) {
            if (at == options.length() || options.charAt(at) == ',' && !quoted) {
                if (!options.substring(start, at).isBlank()) {
                    parts.add(options.substring(start, at));
                }
                start = at + 1;
            } else if (options.charAt(at) == '"') {
                quoted = !quoted;
            }
        }
        return parts;
    }

    private void option(String option, String given) {
        boolean not = given.startsWith("!");
        String value = (not ? given.substring(1).trim() : given).replace("\"", "");
        Predicate<Entity> filter =
                switch (option) {
                    case "type" -> {
                        NamespacedKey type = NamespacedKey.fromString(value);
                        yield entity -> entity.getType().getKey().equals(type);
                    }
                    case "name" -> entity -> value.equals(entity.getName());
                    case "tag" -> entity -> value.isEmpty()
                            ? entity.getScoreboardTags().isEmpty()
                            : entity.getScoreboardTags().contains(value);
                    case "team" -> entity -> {
                        var team = Bukkit.getScoreboardManager()
                                .getMainScoreboard()
                                .getEntryTeam(
                                        entity instanceof Player player
                                                ? player.getName()
                                                : entity.getUniqueId().toString());
                        return value.isEmpty() ? team == null : team != null && value.equals(team.getName());
                    };
                    case "gamemode" -> entity -> entity instanceof Player player
                            && player.getGameMode().name().equals(value.toUpperCase(Locale.ROOT));
                    case "level" -> {
                        double[] range = range(value);
                        yield entity -> entity instanceof Player player
                                && player.getLevel() >= range[0]
                                && player.getLevel() <= range[1];
                    }
                    case "distance" -> {
                        double[] range = range(value);
                        this.nearest = Math.max(0, range[0]);
                        this.farthest = range[1];
                        yield null;
                    }
                    case "limit" -> {
                        this.limit = Integer.parseInt(value);
                        if (this.limit < 1) {
                            throw new IllegalArgumentException("Limit must be at least 1");
                        }
                        yield null;
                    }
                    case "sort" -> {
                        if (!List.of("nearest", "furthest", "random", "arbitrary").contains(value)) {
                            throw new IllegalArgumentException("Invalid or unknown sort type '" + value + "'");
                        }
                        this.sort = value;
                        yield null;
                    }
                    default -> throw new IllegalArgumentException(
                            "Unsupported selector option '" + option + "'");
                };
        if (filter != null) {
            this.filters.add(not ? filter.negate() : filter);
        }
    }

    private static double[] range(String text) {
        int dots = text.indexOf("..");
        if (dots < 0) {
            double exactly = Double.parseDouble(text);
            return new double[] {exactly, exactly};
        }
        String low = text.substring(0, dots);
        String high = text.substring(dots + 2);
        return new double[] {
            low.isEmpty() ? Double.NEGATIVE_INFINITY : Double.parseDouble(low),
            high.isEmpty() ? Double.POSITIVE_INFINITY : Double.parseDouble(high)
        };
    }

    /** Whether it can find more than one entity. */
    public boolean many() {
        return this.name == null && this.limit > 1;
    }

    /** Whether it can find entities that are not players. */
    public boolean others() {
        return this.name == null ? !this.onlyPlayers && this.kind != 's' : isId(this.name);
    }

    private static boolean isId(String text) {
        return text.length() == 36 && text.charAt(8) == '-';
    }

    public List<Entity> entities(CommandSender sender) {
        Location from = sender instanceof Entity entity
                ? entity.getLocation()
                : sender instanceof org.bukkit.command.BlockCommandSender block
                        ? block.getBlock().getLocation()
                        : null;
        return entities(sender instanceof Entity entity ? entity : null, from);
    }

    /** What it selects for {@code self} who stands at {@code from}; both may be missing. */
    public List<Entity> entities(Entity self, Location from) {
        if (this.name != null) {
            Entity found = isId(this.name)
                    ? Bukkit.getEntity(UUID.fromString(this.name))
                    : Bukkit.getPlayerExact(this.name);
            return found == null ? List.of() : List.of(found);
        }
        LinkedHashSet<Entity> all = new LinkedHashSet<>();
        if (this.kind == 's') {
            if (self != null) {
                all.add(self);
            }
        } else {
            all.addAll(Bukkit.getOnlinePlayers());
            if (!this.onlyPlayers) {
                boolean near = from != null && this.farthest != Double.POSITIVE_INFINITY;
                for (World world : near ? List.of(from.getWorld()) : Bukkit.getWorlds()) {
                    all.addAll(world.getEntities());
                }
            }
        }
        List<Entity> found = new ArrayList<>();
        for (Entity entity : all) {
            if ((this.kind == 's' || !(entity instanceof LivingEntity living) || !living.isDead())
                    && inReach(entity, from)
                    && this.filters.stream().allMatch(filter -> filter.test(entity))) {
                found.add(entity);
            }
        }
        Comparator<Entity> distance = Comparator.comparingDouble(entity -> distance(entity, from));
        switch (this.sort) {
            case "nearest" -> found.sort(distance);
            case "furthest" -> found.sort(distance.reversed());
            case "random" -> Collections.shuffle(found);
            default -> {}
        }
        return List.copyOf(found.subList(0, Math.min(this.limit, found.size())));
    }

    private boolean inReach(Entity entity, Location from) {
        if (this.nearest <= 0 && this.farthest == Double.POSITIVE_INFINITY) {
            return true;
        }
        double distance = distance(entity, from);
        return distance >= this.nearest && distance <= this.farthest && distance != Double.MAX_VALUE;
    }

    /** The distance, or the greatest number when the two are not in one world. */
    private static double distance(Entity entity, Location from) {
        Location at = entity.getLocation();
        return from == null || from.getWorld() == null || !from.getWorld().equals(at.getWorld())
                ? Double.MAX_VALUE
                : from.distance(at);
    }
}
