/// What a player's own state adds to mining a block (`Player.getDestroySpeed`).
#[derive(Clone, Copy, Debug)]
pub struct Mining {
    /// `mining_efficiency`: added for a tool that is fast on the block.
    pub efficiency: f32,
    /// `block_break_speed`.
    pub break_speed: f32,
    /// `submerged_mining_speed`, when the eyes are under water.
    pub submerged: Option<f32>,
    /// Amplifier of haste or conduit power, whichever is higher.
    pub haste: Option<i32>,
    /// Amplifier of mining fatigue.
    pub fatigue: Option<i32>,
    pub on_ground: bool,
}

/// `BlockState.getDestroyProgress`: how much of the block one tick of mining takes away. At 1
/// the block breaks at the first hit.
pub fn destroy_progress(
    state: u16,
    name: &str,
    tool: &ferrite_item::ItemStack,
    mining: &Mining,
) -> f32 {
    let props = ferrite_data::block_props::get(state);
    if props.hardness < 0.0 {
        return 0.0;
    }
    let mut speed = super::drops::tool_speed(tool, name);
    if speed > 1.0 {
        speed += mining.efficiency;
    }
    if let Some(amplifier) = mining.haste {
        speed *= 1.0 + (amplifier + 1) as f32 * 0.2;
    }
    if let Some(amplifier) = mining.fatigue {
        speed *= 0.3f64.powi(amplifier + 1) as f32;
    }
    speed *= mining.break_speed;
    if let Some(submerged) = mining.submerged {
        speed *= submerged;
    }
    if !mining.on_ground {
        speed /= 5.0;
    }
    let correct = !props.requires_correct_tool
        || (!tool.is_empty() && super::drops::tool_is_correct(tool, name));
    speed / props.hardness / if correct { 30.0 } else { 100.0 }
}

/// Whether a player in `gamemode` (0 survival .. 3 spectator) with command `permission` may break
/// the block `state`, before the break is applied: vanilla `ServerPlayerGameMode.destroyBlock`.
/// Air never breaks, spectators and adventure players cannot, an unbreakable block (bedrock,
/// barrier, ...) only breaks in creative, and game-master blocks need an operator.
pub fn may_break(gamemode: i32, permission: u8, state: u32) -> bool {
    let Ok(state) = u16::try_from(state) else {
        return false;
    };
    if usize::from(state) >= ferrite_data::blocks::STATE_COUNT {
        return false;
    }
    let props = ferrite_data::block_props::get(state);
    if props.is_air {
        return false;
    }
    match gamemode {
        0 => {
            if props.hardness < 0.0 {
                return false;
            }
        }
        1 => {}
        _ => return false,
    }
    let game_master = ferrite_data::blocks::state(state).is_some_and(|(name, _)| {
        super::command_block::Mode::of_block(name).is_some()
            || matches!(
                name,
                "minecraft:structure_block"
                    | "minecraft:jigsaw"
                    | "minecraft:test_block"
                    | "minecraft:test_instance_block"
            )
    });
    !game_master || permission >= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(name: &str) -> u32 {
        u32::from(ferrite_data::blocks::default_state(name).unwrap())
    }
    #[test]
    fn break_rules_follow_hardness_mode_and_permission() {
        let (air, stone, bedrock) = (id("air"), id("stone"), id("bedrock"));
        // Air has nothing to break, in any mode.
        for mode in 0..=3 {
            assert!(!may_break(mode, 4, air), "air in mode {mode}");
        }
        assert!(may_break(0, 0, stone));
        assert!(may_break(1, 0, stone));
        assert!(!may_break(2, 4, stone), "adventure players cannot break");
        assert!(!may_break(3, 4, stone), "spectators cannot break");
        // Bedrock only gives way to creative.
        assert!(!may_break(0, 4, bedrock));
        assert!(may_break(1, 0, bedrock));
        // Game-master blocks need an operator even in creative.
        let command = id("command_block");
        assert!(!may_break(1, 0, command));
        assert!(may_break(1, 2, command));
        assert!(!may_break(0, 4, id("barrier")));
        // A state number outside the table is never a break.
        assert!(!may_break(1, 4, u32::MAX));
    }

    #[test]
    fn tool_less_stone_and_log_axis() {
        let stone = ferrite_data::blocks::default_state("stone").unwrap();
        // By hand 1.5 * 100 ticks, with a wooden pickaxe 1.5 * 30 / 2, in the air five times that.
        let mut mining = Mining {
            efficiency: 0.0,
            break_speed: 1.0,
            submerged: None,
            haste: None,
            fatigue: None,
            on_ground: true,
        };
        let ticks = |tool: &str, mining: &Mining| {
            let tool = ferrite_item::ItemStack::from_name(tool).unwrap_or_default();
            1.0 / destroy_progress(stone, "minecraft:stone", &tool, mining)
        };
        assert_eq!(ticks("minecraft:air", &mining).round(), 150.0);
        assert_eq!(ticks("minecraft:wooden_pickaxe", &mining), 22.5);
        assert_eq!(ticks("minecraft:wooden_shovel", &mining).round(), 150.0);
        mining.on_ground = false;
        assert!((ticks("minecraft:wooden_pickaxe", &mining) - 112.5).abs() < 0.01);
        mining.on_ground = true;
        // Efficiency V and haste II break stone with a diamond pickaxe at the first hit.
        mining.efficiency = 26.0;
        mining.haste = Some(1);
        assert!(ticks("minecraft:diamond_pickaxe", &mining) < 1.0);
        mining.haste = None;
        mining.fatigue = Some(0);
        assert!((ticks("minecraft:diamond_pickaxe", &mining) - 45.0 / 34.0 / 0.3).abs() < 0.01);
        let bedrock = ferrite_data::blocks::default_state("bedrock").unwrap();
        let hand = ferrite_item::ItemStack::empty();
        assert_eq!(
            destroy_progress(bedrock, "minecraft:bedrock", &hand, &mining),
            0.0
        );
    }
}
