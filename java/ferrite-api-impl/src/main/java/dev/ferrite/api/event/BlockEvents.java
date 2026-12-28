package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.answer;
import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.api.block.FerriteBlockData;
import dev.ferrite.api.entity.FerritePlayer;
import dev.ferrite.api.world.FerriteWorld;
import dev.ferrite.host.EventResult;
import org.bukkit.Material;
import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.inventory.EquipmentSlot;

/** Events about blocks. */
final class BlockEvents {
    private BlockEvents() {}

    static void register() {
        on("block_break", (runtime, data) -> {
            FerritePlayer player = data.player();
            if (player == null) {
                return EventResult.pass();
            }
            FerriteWorld world = data.world();
            if (!world.hosted()) {
                world.blockStore().setData(
                        data.whole("x"), data.whole("y"), data.whole("z"), named(data.text("material")), false);
            }
            return answer(new BlockBreakEvent(data.block(), player));
        }, BlockBreakEvent.class);

        // The server asks before it places the block, but plugins expect to see it there.
        on("block_place", (runtime, data) -> {
            FerritePlayer player = data.player();
            if (player == null) {
                return EventResult.pass();
            }
            Block block = data.block();
            BlockState replaced = block.getState();
            try (var shown = data.world()
                    .blockStore()
                    .show(block.getX(), block.getY(), block.getZ(), placed(data))) {
                EquipmentSlot hand = data.flag("off_hand") ? EquipmentSlot.OFF_HAND : EquipmentSlot.HAND;
                return answer(new BlockPlaceEvent(
                        block,
                        replaced,
                        block.getRelative(data.face().getOppositeFace()),
                        player.getInventory().getItem(hand),
                        player,
                        true,
                        hand));
            }
        }, BlockPlaceEvent.class);
    }

    private static BlockData placed(EventData data) {
        BlockData state = data.has("state") ? FerriteBlockData.of(data.whole("state")) : null;
        return state != null ? state : named(data.text("placed"));
    }

    static BlockData named(String material) {
        Material found = material == null ? null : Material.matchMaterial(material);
        return FerriteBlockData.of(found == null ? Material.AIR : found);
    }
}
