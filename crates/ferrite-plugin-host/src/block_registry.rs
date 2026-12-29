//! The block states, as the plugin API needs them once at its start.

use ferrite_data::block_props::{self, FluidKind};
use ferrite_data::piston_props::PushReaction;
use ferrite_data::{blocks, piston_props};
use serde_json::{Value, json};

/// Every block in the order of its state ids: name, first state id, default state id, and its
/// properties with their values. The state id of a combination is the first id plus the mixed-radix
/// number of the values' positions, where the last property counts fastest.
pub(crate) fn blocks_json() -> Value {
    let mut list = Vec::new();
    let mut first = 0u16;
    while let Some((name, _)) = blocks::state(first) {
        let next = (first..)
            .find(|&id| blocks::state(id).is_none_or(|(other, _)| other != name))
            .expect("state ids end before u16 does");
        list.push(json!([
            name,
            first,
            blocks::default_state(name).unwrap_or(first),
            properties(first, next),
        ]));
        first = next;
    }
    Value::Array(list)
}

/// The properties of the block with the ids `first..next`, the slowest one first.
fn properties(first: u16, next: u16) -> Vec<(&'static str, Vec<&'static str>)> {
    let value = |id: u16, name: &str| {
        let (_, all) = blocks::state(id)?;
        all.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    };
    let (_, all) = blocks::state(first).unwrap_or_default();
    let mut found: Vec<_> = all
        .iter()
        .map(|(name, start)| {
            let stride = (first..next)
                .position(|id| value(id, name) != Some(start))
                .unwrap_or(1);
            let mut values = Vec::new();
            for id in (first..next).step_by(stride) {
                let value = value(id, name).unwrap_or_default();
                if values.contains(&value) {
                    break;
                }
                values.push(value);
            }
            (stride, *name, values)
        })
        .collect();
    found.sort_by_key(|(stride, ..)| std::cmp::Reverse(*stride));
    found
        .into_iter()
        .map(|(_, name, values)| (name, values))
        .collect()
}

/// What the plugin API can ask about one state.
pub(crate) fn state_json(state: u32) -> Option<Value> {
    let state = u16::try_from(state).ok()?;
    let (name, _) = blocks::state(state)?;
    let props = block_props::get(state);
    let info = block_props::block_info(name);
    Some(json!({
        "light": props.light_emission,
        "opacity": props.light_opacity,
        "map_color": props.map_color,
        "occluding": props.is_redstone_conductor && props.can_occlude,
        "solid": props.blocks_motion,
        "hardness": props.hardness,
        "requires_tool": props.requires_correct_tool,
        "replaceable": props.replaceable,
        "ticks_randomly": props.randomly_ticking,
        "water": props.fluid.is_some_and(|(kind, ..)| {
            matches!(kind, FluidKind::Water | FluidKind::FlowingWater)
        }),
        "resistance": info.map_or(0.0, |info| info.explosion_resistance),
        "item": info.and_then(|info| info.item),
        "piston": match piston_props::get(state).reaction {
            PushReaction::PushPull => "MOVE",
            PushReaction::PushOnly => "PUSH_ONLY",
            PushReaction::Destroy => "BREAK",
            PushReaction::Immovable => "BLOCK",
            PushReaction::IgnoreEntity => "IGNORE",
        },
        "boxes": block_props::collision_shape(state),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_is_where_the_table_says() {
        let table = blocks_json();
        let mut states = 0;
        for block in table.as_array().unwrap() {
            let first = block[1].as_u64().unwrap();
            let name = block[0].as_str().unwrap();
            let props = block[3].as_array().unwrap();
            let count: usize = props
                .iter()
                .map(|p| p[1].as_array().unwrap().len())
                .product();
            for index in 0..count {
                let mut rest = index;
                let mut wanted = Vec::new();
                for prop in props.iter().rev() {
                    let values = prop[1].as_array().unwrap();
                    wanted.push((
                        prop[0].as_str().unwrap(),
                        values[rest % values.len()].as_str().unwrap(),
                    ));
                    rest /= values.len();
                }
                let id = u16::try_from(first).unwrap() + u16::try_from(index).unwrap();
                assert_eq!(
                    blocks::state_id(name, &wanted),
                    Some(id),
                    "{name} {wanted:?}"
                );
                states += 1;
            }
        }
        assert_eq!(states, blocks::STATE_COUNT);
    }

    #[test]
    fn a_state_tells_what_vanilla_says_about_it() {
        let stone = state_json(u32::from(blocks::default_state("stone").unwrap())).unwrap();
        assert_eq!(stone["hardness"], 1.5);
        assert_eq!(stone["occluding"], true);
        assert_eq!(stone["piston"], "MOVE");
        assert!(state_json(u32::MAX).is_none());
    }
}
