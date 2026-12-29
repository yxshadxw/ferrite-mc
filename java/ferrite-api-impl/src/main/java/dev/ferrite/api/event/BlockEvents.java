package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.api.block.FerriteBlockData;
import dev.ferrite.api.world.FerriteWorld;
import dev.ferrite.host.EventResult;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.ExplosionResult;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.Bisected;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.type.Bed;
import org.bukkit.block.data.type.Door;
import org.bukkit.block.sign.Side;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockDamageEvent;
import org.bukkit.event.block.BlockDropItemEvent;
import org.bukkit.event.block.BlockExplodeEvent;
import org.bukkit.event.block.BlockMultiPlaceEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.block.BlockRedstoneEvent;
import org.bukkit.event.block.SignChangeEvent;
import org.bukkit.event.entity.EntityExplodeEvent;
import org.bukkit.event.player.PlayerBucketEmptyEvent;
import org.bukkit.event.player.PlayerBucketFillEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/** Events about blocks. */
final class BlockEvents {
    private BlockEvents() {}

    static void register() {
        byPlayers();
        NaturalEvents.register();

        on("blocks_exploded", (runtime, data) -> {
            List<Block> before = data.blocks("blocks");
            List<Block> blocks = new ArrayList<>(before);
            float yields = (float) data.number("yield");
            ExplosionResult result = yields < 1 ? ExplosionResult.DESTROY_WITH_DECAY : ExplosionResult.DESTROY;
            Entity entity = data.described("entity");
            if (data.has("entity")) {
                EntityExplodeEvent event =
                        new EntityExplodeEvent(entity, data.location(""), blocks, yields, result);
                return Answer.to(event)
                        .blocks("blocks", before, blocks)
                        .value("yield", yields, event.getYield())
                        .done();
            }
            Block block = data.location("").getBlock();
            BlockExplodeEvent event =
                    new BlockExplodeEvent(block, block.getState(), blocks, yields, result);
            return Answer.to(event)
                    .blocks("blocks", before, blocks)
                    .value("yield", yields, event.getYield())
                    .done();
        }, BlockExplodeEvent.class, EntityExplodeEvent.class);
        on("block_redstone", (runtime, data) -> Answer.to(new BlockRedstoneEvent(
                        data.block(), data.whole("old_current"), data.whole("new_current")))
                .done(), BlockRedstoneEvent.class);
    }

    /** Where the other half of a bed or door that is about to be placed goes. */
    private static Block otherHalf(Block block) {
        return switch (block.getBlockData()) {
            case Bed bed -> block.getRelative(
                    bed.getPart() == Bed.Part.FOOT ? bed.getFacing() : bed.getFacing().getOppositeFace());
            case Door door -> block.getRelative(
                    door.getHalf() == Bisected.Half.BOTTOM ? BlockFace.UP : BlockFace.DOWN);
            default -> null;
        };
    }

    private static void byPlayers() {
        PlayerEvents.of("block_damage", (player, data) -> {
            BlockDamageEvent event = new BlockDamageEvent(
                    player,
                    data.block(),
                    data.face(),
                    player.getInventory().getItemInMainHand(),
                    data.flag("instant"));
            return Answer.to(event).value("instant", data.flag("instant"), event.getInstaBreak());
        }, BlockDamageEvent.class);

        PlayerEvents.of("block_break", (player, data) -> {
            FerriteWorld world = data.world();
            if (!world.hosted()) {
                world.blockStore().setData(
                        data.whole("x"), data.whole("y"), data.whole("z"), named(data.text("material")), false);
            }
            BlockBreakEvent event = new BlockBreakEvent(data.block(), player);
            int experience = data.whole("exp");
            event.setExpToDrop(experience);
            return Answer.to(event)
                    .value("exp", experience, event.getExpToDrop())
                    .value("drop_items", true, event.isDropItems());
        }, BlockBreakEvent.class);

        // The server asks before it places the block, but plugins expect to see it there.
        PlayerEvents.of("block_place", (player, data) -> {
            Block block = data.block();
            BlockState replaced = block.getState();
            try (var shown = data.world()
                    .blockStore()
                    .show(block.getX(), block.getY(), block.getZ(), placed(data))) {
                EquipmentSlot hand = data.hand();
                Block against = block.getRelative(data.face().getOppositeFace());
                ItemStack item = player.getInventory().getItem(hand);
                Block other = otherHalf(block);
                BlockPlaceEvent event = other == null
                        ? new BlockPlaceEvent(block, replaced, against, item, player, true, hand)
                        : new BlockMultiPlaceEvent(
                                List.of(replaced, other.getState()), against, item, player, true, hand);
                Answer answer = Answer.to(event);
                return answer.cancelled(answer.cancelled() || !event.canBuild());
            }
        }, BlockPlaceEvent.class);

        PlayerEvents.of("block_drop_item", (player, data) -> {
            Block block = data.block();
            BlockState state = FerriteBlockData.of(data.whole("state")).createBlockState()
                    .copy(block.getLocation());
            List<Item> items = new ArrayList<>();
            for (Entity entity : data.allComing("items")) {
                if (entity instanceof Item item) {
                    items.add(item);
                }
            }
            List<Item> left = new ArrayList<>(items);
            return Answer.to(new BlockDropItemEvent(block, state, player, left)).comeAll("items", items, left);
        }, BlockDropItemEvent.class);

        PlayerEvents.of("player_bucket", (player, data) -> {
            Block block = data.block();
            ItemStack bucket = data.item("bucket");
            EquipmentSlot hand = data.hand();
            Block clicked = block.getRelative(data.face().getOppositeFace());
            return Answer.to(data.flag("fills")
                    ? new PlayerBucketFillEvent(
                            player, block, block, data.face(), bucket.getType(), bucket, hand)
                    : new PlayerBucketEmptyEvent(
                            player, block, clicked, data.face(), bucket.getType(), bucket, hand));
        }, PlayerBucketFillEvent.class, PlayerBucketEmptyEvent.class);

        PlayerEvents.of("sign_change", (player, data) -> {
            List<Component> lines = new ArrayList<>();
            data.list("lines").forEach(line -> lines.add(Component.text(String.valueOf(line))));
            while (lines.size() < 4) {
                lines.add(Component.empty());
            }
            SignChangeEvent event = new SignChangeEvent(
                    data.block(), player, new ArrayList<>(lines), data.flag("front") ? Side.FRONT : Side.BACK);
            Answer answer = Answer.to(event);
            return lines.equals(event.lines())
                    ? answer
                    : answer.say("lines", event.lines().stream()
                            .map(line -> Answer.json(line == null ? Component.empty() : line))
                            .toList());
        }, SignChangeEvent.class);
    }

    private static BlockData placed(EventData data) {
        BlockData state = data.has("state") ? FerriteBlockData.of(data.whole("state")) : null;
        return state != null ? state : named(data.text("placed"));
    }

    static BlockData named(String material) {
        Material found = material == null ? null : Material.matchMaterial(material);
        return FerriteBlockData.of(found == null || !found.isBlock() ? Material.AIR : found);
    }
}
