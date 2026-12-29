package dev.ferrite.api.event;

import static dev.ferrite.api.event.FerriteEvents.on;

import dev.ferrite.api.block.FerriteBlockData;
import java.util.ArrayList;
import java.util.List;
import java.util.function.BiFunction;
import org.bukkit.TreeType;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockState;
import org.bukkit.event.Event;
import org.bukkit.event.block.BlockBurnEvent;
import org.bukkit.event.block.BlockDispenseEvent;
import org.bukkit.event.block.BlockFadeEvent;
import org.bukkit.event.block.BlockFormEvent;
import org.bukkit.event.block.BlockFromToEvent;
import org.bukkit.event.block.BlockGrowEvent;
import org.bukkit.event.block.BlockIgniteEvent;
import org.bukkit.event.block.BlockIgniteEvent.IgniteCause;
import org.bukkit.event.block.BlockPistonEvent;
import org.bukkit.event.block.BlockPistonExtendEvent;
import org.bukkit.event.block.BlockPistonRetractEvent;
import org.bukkit.event.block.BlockSpreadEvent;
import org.bukkit.event.block.LeavesDecayEvent;
import org.bukkit.event.world.StructureGrowEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.Vector;

/** Events about what blocks do by themselves. */
final class NaturalEvents {
    private NaturalEvents() {}

    static void register() {
        turns("block_grow", BlockGrowEvent::new, BlockGrowEvent.class);
        turns("block_form", BlockFormEvent::new, BlockFormEvent.class);
        turns("block_fade", BlockFadeEvent::new, BlockFadeEvent.class);
        on("block_spread", (runtime, data) -> {
            Block block = data.block();
            BlockState state = state(block, data.whole("state"));
            return turned(new BlockSpreadEvent(block, data.at("from"), state), state, data);
        }, BlockSpreadEvent.class);
        on("leaves_decay", (runtime, data) -> Answer.to(new LeavesDecayEvent(data.block())).done(),
                LeavesDecayEvent.class);
        on("block_burn", (runtime, data) ->
                Answer.to(new BlockBurnEvent(data.block(), data.at("from"))).done(), BlockBurnEvent.class);
        on("block_ignite", (runtime, data) -> Answer.to(new BlockIgniteEvent(
                        data.block(),
                        data.constant("cause", IgniteCause.class, IgniteCause.SPREAD),
                        data.described("by"),
                        data.at("from")))
                .done(), BlockIgniteEvent.class);
        on("block_from_to", (runtime, data) -> {
            Block block = data.block();
            BlockFace face = block.getFace(data.at("to"));
            return Answer.to(new BlockFromToEvent(block, face)).done();
        }, BlockFromToEvent.class);
        piston("piston_extend", BlockPistonExtendEvent::new, BlockPistonExtendEvent.class);
        piston("piston_retract", BlockPistonRetractEvent::new, BlockPistonRetractEvent.class);
        on("block_dispense", (runtime, data) -> {
            ItemStack item = data.item("item");
            BlockDispenseEvent event = new BlockDispenseEvent(data.block(), item.clone(), new Vector());
            return Answer.to(event).item("item", item, event.getItem()).done();
        }, BlockDispenseEvent.class);
        on("structure_grow", (runtime, data) -> {
            List<BlockState> before = states(data);
            List<Object> planned = describe(before);
            List<BlockState> blocks = new ArrayList<>(before);
            StructureGrowEvent event = new StructureGrowEvent(
                    data.block().getLocation(), tree(data.text("sapling"), data.flag("large")), false, null, blocks);
            return Answer.to(event).value("blocks", planned, describe(blocks)).done();
        }, StructureGrowEvent.class);
    }

    /** The blocks that are about to change, as they will be. */
    static List<BlockState> states(EventData data) {
        List<BlockState> states = new ArrayList<>();
        for (Object described : data.list("blocks")) {
            List<?> block = (List<?>) described;
            states.add(state(
                    data.world().getBlockAt(whole(block, 0), whole(block, 1), whole(block, 2)),
                    whole(block, 3)));
        }
        return states;
    }

    private static int whole(List<?> list, int at) {
        return ((Number) list.get(at)).intValue();
    }

    static List<Object> describe(List<BlockState> blocks) {
        List<Object> places = new ArrayList<>();
        for (BlockState block : blocks) {
            places.add(List.of(
                    block.getX(), block.getY(), block.getZ(), FerriteBlockData.state(block.getBlockData())));
        }
        return places;
    }

    static BlockState state(Block block, int state) {
        return FerriteBlockData.of(state).createBlockState().copy(block.getLocation());
    }

    static dev.ferrite.host.EventResult turned(Event event, BlockState state, EventData data) {
        int before = data.whole("state");
        Answer answer = Answer.to(event);
        return answer.value("state", before, FerriteBlockData.state(state.getBlockData())).done();
    }

    private static void turns(
            String name, BiFunction<Block, BlockState, Event> event, Class<? extends Event> type) {
        on(name, (runtime, data) -> {
            BlockState state = state(data.block(), data.whole("state"));
            return turned(event.apply(data.block(), state), state, data);
        }, type);
    }

    private interface Piston {
        BlockPistonEvent event(Block piston, List<Block> blocks, BlockFace direction);
    }

    private static void piston(String name, Piston piston, Class<? extends Event> type) {
        on(name, (runtime, data) -> Answer.to(
                        piston.event(data.block(), data.blocks("blocks"), data.face()))
                .done(), type);
    }

    private static TreeType tree(String sapling, boolean large) {
        String name = sapling == null ? "" : sapling.substring(sapling.indexOf(':') + 1);
        return switch (name) {
            case "spruce_sapling" -> large ? TreeType.MEGA_REDWOOD : TreeType.REDWOOD;
            case "birch_sapling" -> TreeType.BIRCH;
            case "jungle_sapling" -> large ? TreeType.JUNGLE : TreeType.SMALL_JUNGLE;
            case "acacia_sapling" -> TreeType.ACACIA;
            case "dark_oak_sapling" -> TreeType.DARK_OAK;
            case "cherry_sapling" -> TreeType.CHERRY;
            case "pale_oak_sapling" -> TreeType.PALE_OAK;
            case "mangrove_propagule" -> TreeType.MANGROVE;
            case "azalea", "flowering_azalea" -> TreeType.AZALEA;
            default -> TreeType.TREE;
        };
    }
}
