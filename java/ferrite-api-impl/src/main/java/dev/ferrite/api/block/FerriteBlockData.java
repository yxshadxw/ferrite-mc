package dev.ferrite.api.block;

import dev.ferrite.api.internal.Unsupported;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.BitSet;
import java.util.Collection;
import java.util.Collections;
import java.util.Comparator;
import java.util.EnumSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import org.bukkit.Axis;
import org.bukkit.Color;
import org.bukkit.Instrument;
import org.bukkit.Material;
import org.bukkit.Note;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockSupport;
import org.bukkit.block.PistonMoveReaction;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.type.MossyCarpet;
import org.bukkit.block.data.type.RedstoneWire;
import org.bukkit.block.data.type.Wall;
import org.bukkit.block.structure.Mirror;
import org.bukkit.block.structure.StructureRotation;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.BoundingBox;
import org.bukkit.util.VoxelShape;

/**
 * The state of a block. The API has an interface for each kind of block, whose getters and setters
 * are named after the block's properties, so one handler answers for all of them.
 */
public final class FerriteBlockData implements InvocationHandler {

    private static final List<BlockFace> ROTATIONS = List.of(
            BlockFace.SOUTH, BlockFace.SOUTH_SOUTH_WEST, BlockFace.SOUTH_WEST, BlockFace.WEST_SOUTH_WEST,
            BlockFace.WEST, BlockFace.WEST_NORTH_WEST, BlockFace.NORTH_WEST, BlockFace.NORTH_NORTH_WEST,
            BlockFace.NORTH, BlockFace.NORTH_NORTH_EAST, BlockFace.NORTH_EAST, BlockFace.EAST_NORTH_EAST,
            BlockFace.EAST, BlockFace.EAST_SOUTH_EAST, BlockFace.SOUTH_EAST, BlockFace.SOUTH_SOUTH_EAST);

    /** The instruments whose name in the API is not the one in the game. */
    private static final List<List<String>> INSTRUMENTS = List.of(
            List.of("harp", "PIANO"), List.of("basedrum", "BASS_DRUM"), List.of("snare", "SNARE_DRUM"),
            List.of("hat", "STICKS"), List.of("bass", "BASS_GUITAR"));

    private static final List<String> SIDES = List.of("north", "east", "south", "west");
    private static final List<String> FACES = List.of("north", "east", "south", "west", "up", "down");

    private final BlockStates.Kind kind;
    private final int[] values;
    /** The properties a text named, or {@code null} when the data does not come from a text. */
    private BitSet named;

    private FerriteBlockData(BlockStates.Kind kind, int[] values, BitSet named) {
        this.kind = kind;
        this.values = values;
        this.named = named;
    }

    /** The state a block of this material has when nothing says otherwise. */
    public static BlockData of(Material material) {
        BlockStates.Kind kind = BlockStates.of(material);
        return new FerriteBlockData(kind, kind.values(kind.initial), null).proxy();
    }

    /** The data of a state of the server, or {@code null} for a number that is none. */
    public static BlockData of(int state) {
        BlockStates.Kind kind = BlockStates.of(state);
        return kind == null ? null : new FerriteBlockData(kind, kind.values(state), null).proxy();
    }

    /** The server's number for the data, or -1 when the server does not know it. */
    public static int state(BlockData data) {
        FerriteBlockData own = own(data);
        return own == null ? BlockStates.initial(data.getMaterial()) : own.state();
    }

    /** Reads {@code minecraft:block[property=value]}, or only the brackets when the block is given. */
    public static BlockData parse(Material material, String text) {
        String wanted = text == null ? "" : text.trim();
        int bracket = wanted.indexOf('[');
        String name = bracket < 0 ? wanted : wanted.substring(0, bracket).trim();
        Material block = material;
        if (material == null) {
            block = Material.matchMaterial(name);
            if (block == null || !block.isBlock()) {
                throw new IllegalArgumentException("Could not parse data: " + text);
            }
        } else if (!name.isEmpty()) {
            throw new IllegalArgumentException("Could not parse data: " + text);
        }
        BlockStates.Kind kind = BlockStates.of(block);
        int[] values = kind.values(kind.initial);
        BitSet named = new BitSet();
        if (bracket >= 0) {
            if (!wanted.endsWith("]")) {
                throw new IllegalArgumentException("Could not parse data: " + text);
            }
            String inside = wanted.substring(bracket + 1, wanted.length() - 1).trim();
            for (String part : inside.isEmpty() ? new String[0] : inside.split(",", -1)) {
                int equals = part.indexOf('=');
                String property = equals < 0 ? part.trim() : part.substring(0, equals).trim();
                int at = kind.property(property);
                if (at < 0 && kind.initial < 0) {
                    continue;
                }
                int value = at < 0 || equals < 0
                        ? -1
                        : kind.properties.get(at).indexOf(part.substring(equals + 1).trim());
                if (value < 0 || named.get(at)) {
                    throw new IllegalArgumentException("Could not parse data: " + text);
                }
                values[at] = value;
                named.set(at);
            }
        }
        return new FerriteBlockData(kind, values, named).proxy();
    }

    private static FerriteBlockData own(Object data) {
        return data != null
                        && Proxy.isProxyClass(data.getClass())
                        && Proxy.getInvocationHandler(data) instanceof FerriteBlockData own
                ? own
                : null;
    }

    private BlockData proxy() {
        Class<?> type = this.kind.material.data;
        if (type == null || !type.isInterface() || !BlockData.class.isAssignableFrom(type)) {
            type = BlockData.class;
        }
        return (BlockData) Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] {type}, this);
    }

    private int state() {
        return this.kind.initial < 0 ? -1 : this.kind.state(this.values);
    }

    @Override
    public Object invoke(Object proxy, Method method, Object[] arguments) throws Throwable {
        Object[] given = arguments == null ? new Object[0] : arguments;
        String name = method.getName();
        switch (name) {
            case "getMaterial":
                return this.kind.material;
            case "getAsString":
                return text(given.length == 1 && (Boolean) given[0]);
            case "toString":
                return "CraftBlockData{" + text(false) + "}";
            case "hashCode":
                return this.kind.key.hashCode() * 31 + Arrays.hashCode(this.values);
            case "equals":
                return same(own(given[0]));
            case "matches":
                return matches(own(given[0]));
            case "merge":
                return merge(own(given[0]));
            case "clone":
                return copy().proxy();
            case "copyTo":
                copyTo(own(given[0]));
                return null;
            case "createBlockState":
                return FerriteBlockState.unplaced((BlockData) proxy);
            case "rotate":
                rotate((StructureRotation) given[0]);
                return null;
            case "mirror":
                mirror((Mirror) given[0]);
                return null;
            default:
                break;
        }
        if (method.getDeclaringClass() == BlockData.class) {
            return physics(proxy, method, given);
        }
        if (method.isDefault() && !name.equals("isActive") && !name.equals("setActive")) {
            return InvocationHandler.invokeDefault(proxy, method, given);
        }
        return property(proxy, method, given);
    }

    // ---- the state as a whole

    private FerriteBlockData copy() {
        return new FerriteBlockData(
                this.kind, this.values.clone(), this.named == null ? null : (BitSet) this.named.clone());
    }

    private boolean same(FerriteBlockData other) {
        return other != null
                && other.kind.material == this.kind.material
                && Arrays.equals(other.values, this.values);
    }

    /** Whether this has everything the other one asks for; a text only asks for what it named. */
    private boolean matches(FerriteBlockData other) {
        if (other == null || other.kind.material != this.kind.material) {
            return false;
        }
        for (int at = 0; at < this.values.length; at++) {
            if (this.values[at] != other.values[at] && (other.named == null || other.named.get(at))) {
                return false;
            }
        }
        return true;
    }

    private BlockData merge(FerriteBlockData other) {
        if (other == null || other.named == null) {
            throw new IllegalArgumentException("Data not created via string parsing");
        }
        if (other.kind.material != this.kind.material) {
            throw new IllegalArgumentException(
                    "States have different types (got " + text(false) + ", expected " + other.text(false) + ")");
        }
        FerriteBlockData merged = copy();
        merged.named = null;
        other.named.stream().forEach(at -> merged.values[at] = other.values[at]);
        return merged.proxy();
    }

    private void copyTo(FerriteBlockData other) {
        if (other == null) {
            return;
        }
        for (int at = 0; at < this.values.length; at++) {
            BlockStates.Property property = this.kind.properties.get(at);
            int there = other.kind.property(property.name());
            int value = there < 0
                    ? -1
                    : other.kind.properties.get(there).indexOf(property.values().get(this.values[at]));
            if (value >= 0) {
                other.values[there] = value;
                other.named = null;
            }
        }
    }

    private String text(boolean onlyNamed) {
        List<String> parts = new ArrayList<>();
        for (int at = 0; at < this.values.length; at++) {
            if (!onlyNamed || this.named == null || this.named.get(at)) {
                BlockStates.Property property = this.kind.properties.get(at);
                parts.add(property.name() + "=" + property.values().get(this.values[at]));
            }
        }
        parts.sort(Comparator.comparing(part -> part.substring(0, part.indexOf('='))));
        return parts.isEmpty() ? this.kind.key : this.kind.key + "[" + String.join(",", parts) + "]";
    }

    // ---- single properties

    private boolean has(String property) {
        return this.kind.property(property) >= 0;
    }

    private BlockStates.Property known(String property) {
        int at = this.kind.property(property);
        if (at < 0) {
            throw new IllegalStateException("The " + property + " property is not present on " + this.kind.key);
        }
        return this.kind.properties.get(at);
    }

    private String get(String property) {
        return known(property).values().get(this.values[this.kind.property(property)]);
    }

    private void set(String property, String value) {
        int index = known(property).indexOf(value);
        if (index < 0) {
            throw new IllegalArgumentException(
                    "Cannot set property " + property + " to " + value + " on " + this.kind.key);
        }
        this.values[this.kind.property(property)] = index;
        this.named = null;
    }

    private Object property(Object proxy, Method method, Object[] given) {
        String name = method.getName();
        switch (name) {
            case "getFaces", "getAllowedFaces":
                return faces(name, proxy);
            case "hasFace":
                return has(lower(given[0])) && get(lower(given[0])).equals("true");
            case "getFace", "getHeight":
                return constant(method.getReturnType(), get(lower(given[0])));
            case "setFace", "setHeight":
                set(lower(given[0]), lower(given[1]));
                return null;
            case "getAxes":
                return all(Axis.class, "axis");
            case "getShapes":
                return all(org.bukkit.block.data.Rail.Shape.class, "shape");
            case "getVerticalDirections":
                return all(BlockFace.class, "vertical_direction");
            case "hasBottle":
                return get("has_bottle_" + given[0]).equals("true");
            case "setBottle":
                set("has_bottle_" + given[0], lower(given[1]));
                return null;
            case "getBottles":
                return numbered("has_bottle_", "");
            case "getMaximumBottles":
                return count("has_bottle_", "");
            case "isSlotOccupied":
                return get("slot_" + given[0] + "_occupied").equals("true");
            case "setSlotOccupied":
                set("slot_" + given[0] + "_occupied", lower(given[1]));
                return null;
            case "getOccupiedSlots":
                return numbered("slot_", "_occupied");
            case "getMaximumOccupiedSlots":
                return count("slot_", "_occupied");
            case "isActive":
                return !get("creaking_heart_state").equals("uprooted");
            case "setActive":
                set("creaking_heart_state", (Boolean) given[0] ? "awake" : "uprooted");
                return null;
            default:
                break;
        }
        if (name.startsWith("getMaximum")) {
            List<String> values = known(snake(name.substring(10))).values();
            return Integer.parseInt(values.get(values.size() - 1));
        }
        if (name.startsWith("getMinimum")) {
            return Integer.parseInt(known(snake(name.substring(10))).values().get(0));
        }
        boolean writes = name.startsWith("set");
        String property = snake(name.substring(name.startsWith("is") ? 2 : 3));
        if (property.equals("attached_face")) {
            property = "face";
        } else if (!has(property) && has("has_" + property)) {
            property = "has_" + property;
        }
        if (writes) {
            set(property, written(property, given[0]));
            return null;
        }
        return read(property, method.getReturnType());
    }

    private Object read(String property, Class<?> type) {
        String value = get(property);
        if (type == boolean.class) {
            return value.equals("true");
        }
        if (type == int.class) {
            return Integer.parseInt(value);
        }
        if (type == Note.class) {
            return new Note(Integer.parseInt(value));
        }
        if (type == Instrument.class) {
            for (List<String> names : INSTRUMENTS) {
                if (names.get(0).equals(value)) {
                    return Instrument.valueOf(names.get(1));
                }
            }
            return Instrument.valueOf(value.toUpperCase(Locale.ROOT));
        }
        if (property.equals("rotation")) {
            return ROTATIONS.get(Integer.parseInt(value));
        }
        return constant(type, half(value));
    }

    private String written(String property, Object value) {
        java.util.Objects.requireNonNull(value, property);
        if (value instanceof Note note) {
            return String.valueOf(note.getId());
        }
        if (value instanceof Instrument instrument) {
            for (List<String> names : INSTRUMENTS) {
                if (names.get(1).equals(instrument.name())) {
                    return names.get(0);
                }
            }
        }
        if (property.equals("rotation")) {
            return String.valueOf(ROTATIONS.indexOf((BlockFace) value));
        }
        String text = lower(value);
        if (property.equals("half") && !known(property).values().contains(text)) {
            return text.equals("top") ? "upper" : "lower";
        }
        return text;
    }

    /** Doors and tall plants say upper and lower where the API says top and bottom. */
    private static String half(String value) {
        return switch (value) {
            case "upper" -> "top";
            case "lower" -> "bottom";
            default -> value;
        };
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static Object constant(Class<?> type, String value) {
        return Enum.valueOf((Class<? extends Enum>) type, value.toUpperCase(Locale.ROOT));
    }

    private Set<BlockFace> faces(String name, Object proxy) {
        boolean sided = proxy instanceof RedstoneWire || proxy instanceof Wall || proxy instanceof MossyCarpet;
        if (!sided && has("facing")) {
            return all(BlockFace.class, "facing");
        }
        Set<BlockFace> faces = EnumSet.noneOf(BlockFace.class);
        for (String face : FACES) {
            if (has(face) && (name.equals("getAllowedFaces") || get(face).equals("true"))) {
                faces.add(BlockFace.valueOf(face.toUpperCase(Locale.ROOT)));
            }
        }
        return Collections.unmodifiableSet(faces);
    }

    private <E extends Enum<E>> Set<E> all(Class<E> type, String property) {
        Set<E> all = EnumSet.noneOf(type);
        for (String value : known(property).values()) {
            all.add(type.cast(constant(type, value)));
        }
        return Collections.unmodifiableSet(all);
    }

    private Set<Integer> numbered(String before, String after) {
        Set<Integer> set = new LinkedHashSet<>();
        for (int at = 0; has(before + at + after); at++) {
            if (get(before + at + after).equals("true")) {
                set.add(at);
            }
        }
        return Collections.unmodifiableSet(set);
    }

    private int count(String before, String after) {
        int count = 0;
        while (has(before + count + after)) {
            count++;
        }
        return count;
    }

    private static String lower(Object value) {
        return (value instanceof Enum<?> constant ? constant.name() : String.valueOf(value))
                .toLowerCase(Locale.ROOT);
    }

    private static String snake(String camel) {
        StringBuilder out = new StringBuilder();
        for (int at = 0; at < camel.length(); at++) {
            char letter = camel.charAt(at);
            if (Character.isUpperCase(letter) && at > 0) {
                out.append('_');
            }
            out.append(Character.toLowerCase(letter));
        }
        return out.toString();
    }

    // ---- turning

    private void rotate(StructureRotation rotation) {
        int quarters = switch (rotation) {
            case NONE -> 0;
            case CLOCKWISE_90 -> 1;
            case CLOCKWISE_180 -> 2;
            case COUNTERCLOCKWISE_90 -> 3;
        };
        if (quarters == 0) {
            return;
        }
        turn(side -> {
            int at = SIDES.indexOf(side);
            return at < 0 ? side : SIDES.get((at + quarters) % 4);
        });
        if (quarters != 2 && has("axis") && !get("axis").equals("y")) {
            set("axis", get("axis").equals("x") ? "z" : "x");
        }
        if (has("rotation")) {
            set("rotation", String.valueOf((Integer.parseInt(get("rotation")) + quarters * 4) % 16));
        }
    }

    private void mirror(Mirror mirror) {
        if (mirror == Mirror.NONE) {
            return;
        }
        boolean northSouth = mirror == Mirror.LEFT_RIGHT;
        String before = has("facing") ? get("facing") : "";
        turn(side -> switch (side) {
            case "north" -> northSouth ? "south" : side;
            case "south" -> northSouth ? "north" : side;
            case "east" -> northSouth ? side : "west";
            case "west" -> northSouth ? side : "east";
            default -> side;
        });
        if (has("rotation")) {
            int rotation = Integer.parseInt(get("rotation"));
            set("rotation", String.valueOf(((northSouth ? 8 : 16) - rotation + 16) % 16));
        }
        if (has("hinge")) {
            set("hinge", get("hinge").equals("left") ? "right" : "left");
        }
        if (has("shape") && has("facing") && !get("facing").equals(before)) {
            String shape = get("shape");
            set("shape", shape.endsWith("_left")
                    ? shape.replace("_left", "_right")
                    : shape.replace("_right", "_left"));
        }
    }

    /** Moves everything that names a side to where that side goes. */
    private void turn(java.util.function.UnaryOperator<String> side) {
        FerriteBlockData before = copy();
        for (String from : SIDES) {
            if (has(from) && has(side.apply(from))) {
                set(side.apply(from), before.get(from));
            }
        }
        for (String property : List.of("facing", "orientation", "shape")) {
            if (!has(property)) {
                continue;
            }
            String[] words = get(property).split("_");
            for (int at = 0; at < words.length; at++) {
                words[at] = side.apply(words[at]);
            }
            String turned = String.join("_", words);
            if (!known(property).values().contains(turned) && words.length == 2) {
                turned = words[1] + "_" + words[0];
            }
            if (known(property).values().contains(turned)) {
                set(property, turned);
            }
        }
    }

    // ---- what the server knows about the state

    private Object physics(Object proxy, Method method, Object[] given) throws Throwable {
        BlockStates.Physics physics = BlockStates.physics(state());
        Material material = this.kind.material;
        switch (method.getName()) {
            case "getSoundGroup":
                return FerriteBlock.soundGroup(material);
            case "getLightEmission":
                return physics == null ? 0 : physics.light();
            case "isOccluding":
                return physics == null ? FerriteBlock.isOccludingMaterial(material) : physics.occluding();
            case "requiresCorrectToolForDrops":
                return physics != null && physics.requiresTool();
            case "isPreferredTool":
                return FerriteBlock.isValidTool(material, (ItemStack) given[0]);
            case "getPistonMoveReaction":
                return pistonReaction(physics, material);
            case "getMapColor":
                return Color.fromRGB(physics == null ? 0 : physics.mapColor());
            case "getPlacementMaterial":
                Material item = physics == null ? material : physics.item() == null
                        ? Material.AIR
                        : Material.matchMaterial(physics.item());
                return item == null || !item.isItem() ? Material.AIR : item;
            case "isRandomlyTicked":
                return physics != null && physics.ticksRandomly();
            case "isReplaceable":
                return physics == null ? material.isAir() : physics.replaceable();
            case "getCollisionShape":
                return shape(boxes(physics, material));
            case "isFaceSturdy":
                return sturdy(boxes(physics, material), (BlockFace) given[0], (BlockSupport) given[1]);
            case "getDestroySpeed":
                return FerriteBlock.toolSpeed(material, (ItemStack) given[0]);
            default:
                if (method.isDefault()) {
                    return InvocationHandler.invokeDefault(proxy, method, given);
                }
                throw Unsupported.exception("BlockData#" + method.getName());
        }
    }

    static PistonMoveReaction pistonReaction(BlockStates.Physics physics, Material material) {
        return physics == null
                ? FerriteBlock.pistonReaction(material)
                : PistonMoveReaction.valueOf(physics.piston().toUpperCase(Locale.ROOT));
    }

    static List<BoundingBox> boxes(BlockStates.Physics physics, Material material) {
        if (physics == null) {
            return FerriteBlock.isSolidMaterial(material) ? List.of(new BoundingBox(0, 0, 0, 1, 1, 1)) : List.of();
        }
        List<BoundingBox> boxes = new ArrayList<>();
        for (double[] box : physics.boxes()) {
            boxes.add(new BoundingBox(box[0], box[1], box[2], box[3], box[4], box[5]));
        }
        return boxes;
    }

    static VoxelShape shape(List<BoundingBox> boxes) {
        return new VoxelShape() {
            @Override
            public Collection<BoundingBox> getBoundingBoxes() {
                return Collections.unmodifiableList(boxes);
            }

            @Override
            public boolean overlaps(BoundingBox other) {
                java.util.Objects.requireNonNull(other, "other");
                return boxes.stream().anyMatch(box -> box.overlaps(other));
            }
        };
    }

    /** Whether the boxes cover what a support needs on a side, looked at in sixteenths. */
    private static boolean sturdy(List<BoundingBox> boxes, BlockFace face, BlockSupport support) {
        for (int across = 0; across < 16; across++) {
            for (int along = 0; along < 16; along++) {
                boolean middle = across >= 7 && across < 9 && along >= 7 && along < 9;
                boolean inside = across >= 2 && across < 14 && along >= 2 && along < 14;
                boolean needed = switch (support) {
                    case FULL -> true;
                    case CENTER -> middle;
                    case RIGID -> !inside;
                };
                if (needed && !covers(boxes, face, (across + 0.5) / 16, (along + 0.5) / 16)) {
                    return false;
                }
            }
        }
        return true;
    }

    private static boolean covers(List<BoundingBox> boxes, BlockFace face, double across, double along) {
        double edge = 1.0e-4;
        double x = face.getModX() == 0 ? across : face.getModX() > 0 ? 1 - edge : edge;
        double y = face.getModY() == 0 ? along : face.getModY() > 0 ? 1 - edge : edge;
        double z = face.getModZ() == 0
                ? (face.getModX() == 0 ? along : across)
                : face.getModZ() > 0 ? 1 - edge : edge;
        for (BoundingBox box : boxes) {
            if (box.contains(x, y, z)) {
                return true;
            }
        }
        return false;
    }
}
