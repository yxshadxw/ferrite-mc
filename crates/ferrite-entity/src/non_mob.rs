//! Remaining 26.3 non-mob entities: Display entities (`block_display`, `item_display`,
//! `text_display`), `interaction`, `mannequin`, `ominous_item_spawner`, `armor_stand`,
//! `item_frame`, `glow_item_frame`, and `painting`.

use crate::id::EntityKey;
use crate::store::{EntityData, EntityRecord, EntityStore, Flags};
use crate::{allocate_id, random_uuid};
use ferrite_math::Vec3;
use ferrite_protocol::packets::play::{ItemStack as WireItem, MetaValue};

/// All non-mob decorative/utility 26.3 entity types handled by this module.
pub const NON_MOB_TYPES: [&str; 13] = [
    "block_display",
    "item_display",
    "text_display",
    "interaction",
    "mannequin",
    "ominous_item_spawner",
    "armor_stand",
    "item_frame",
    "glow_item_frame",
    "painting",
    "leash_knot",
    "cushion",
    "marker",
];

fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Whether `name` is one of the supported non-mob decorative/display/interaction entity types.
pub fn is_non_mob_name(name: &str) -> bool {
    let short = bare(name);
    NON_MOB_TYPES.contains(&short)
}

/// Metadata index of `ItemFrame.DATA_ITEM` (index 9) and `DATA_ROTATION` (index 10).
pub const ITEM_FRAME_ITEM_INDEX: u8 = 9;
pub const ITEM_FRAME_ROTATION_INDEX: u8 = 10;

/// Initializes type-specific synched metadata defaults for a non-mob entity on `data`.
pub fn apply_metadata(data: &mut EntityData, short: &str) {
    // `HangingEntity` defaults to south. A painting facing up or down disconnects the client.
    if matches!(short, "item_frame" | "glow_item_frame" | "painting") {
        data.spawn_data = 3;
    }
    match short {
        "painting" => {
            data.metadata.define(9, MetaValue::PaintingVariant(0));
            data.metadata.clear_dirty();
        }
        "item_frame" | "glow_item_frame" => {
            data.metadata.define(
                ITEM_FRAME_ITEM_INDEX,
                MetaValue::ItemStack(WireItem::default()),
            );
            data.metadata
                .define(ITEM_FRAME_ROTATION_INDEX, MetaValue::Int(0));
            data.metadata.clear_dirty();
        }
        "interaction" => {
            // Interaction: index 8 = width (Float), 9 = height (Float), 10 = response (Boolean)
            data.metadata.define(8, MetaValue::Float(1.0));
            data.metadata.define(9, MetaValue::Float(1.0));
            data.metadata.define(10, MetaValue::Boolean(false));
            data.metadata.clear_dirty();
        }
        "armor_stand" => {
            // ArmorStand: index 15 = flags byte (0x01 small, 0x04 arms, 0x08 noBasePlate, 0x10 marker)
            data.metadata.define(15, MetaValue::Byte(0));
            for (index, (_, degrees)) in (ARMOR_STAND_POSE_INDEX..).zip(ARMOR_STAND_POSE) {
                data.metadata.define(index, MetaValue::Rotations(degrees));
            }
            data.metadata.clear_dirty();
        }
        "cushion" => {
            data.metadata
                .define(CUSHION_COLOR_INDEX, MetaValue::DyeColor(0));
            data.metadata.clear_dirty();
        }
        "block_display" | "item_display" | "text_display" => {
            define_display(data, short);
            data.metadata.clear_dirty();
        }
        _ => {}
    }
}

/// Metadata index of `Cushion.DATA_COLOR`.
pub const CUSHION_COLOR_INDEX: u8 = 8;

/// The first of the six pose rotations of an armor stand (`ArmorStand.DATA_HEAD_POSE`).
pub const ARMOR_STAND_POSE_INDEX: u8 = 16;
/// The parts of an armor stand in metadata order, with their save key and default degrees.
pub const ARMOR_STAND_POSE: [(&str, [f32; 3]); 6] = [
    ("Head", [0.0, 0.0, 0.0]),
    ("Body", [0.0, 0.0, 0.0]),
    ("LeftArm", [-10.0, 0.0, -10.0]),
    ("RightArm", [-15.0, 0.0, 10.0]),
    ("LeftLeg", [-1.0, 0.0, -1.0]),
    ("RightLeg", [1.0, 0.0, 1.0]),
];

/// Metadata indices of the `Display` entities.
pub mod display {
    pub const INTERPOLATION_START: u8 = 8;
    pub const INTERPOLATION_DURATION: u8 = 9;
    pub const TELEPORT_DURATION: u8 = 10;
    pub const TRANSLATION: u8 = 11;
    pub const SCALE: u8 = 12;
    pub const LEFT_ROTATION: u8 = 13;
    pub const RIGHT_ROTATION: u8 = 14;
    pub const BILLBOARD: u8 = 15;
    pub const BRIGHTNESS: u8 = 16;
    pub const VIEW_RANGE: u8 = 17;
    pub const SHADOW_RADIUS: u8 = 18;
    pub const SHADOW_STRENGTH: u8 = 19;
    pub const WIDTH: u8 = 20;
    pub const HEIGHT: u8 = 21;
    pub const GLOW_COLOR: u8 = 22;
    /// The block state, the item or the text, depending on the type.
    pub const CONTENT: u8 = 23;
    pub const ITEM_CONTEXT: u8 = 24;
    pub const LINE_WIDTH: u8 = 24;
    pub const BACKGROUND: u8 = 25;
    pub const TEXT_OPACITY: u8 = 26;
    pub const TEXT_FLAGS: u8 = 27;
}

fn define_display(data: &mut EntityData, short: &str) {
    use display::*;
    let meta = &mut data.metadata;
    for index in [
        INTERPOLATION_START,
        INTERPOLATION_DURATION,
        TELEPORT_DURATION,
    ] {
        meta.define(index, MetaValue::Int(0));
    }
    meta.define(TRANSLATION, MetaValue::Vector3([0.0; 3]));
    meta.define(SCALE, MetaValue::Vector3([1.0; 3]));
    for index in [LEFT_ROTATION, RIGHT_ROTATION] {
        meta.define(index, MetaValue::Quaternion([0.0, 0.0, 0.0, 1.0]));
    }
    meta.define(BILLBOARD, MetaValue::Byte(0));
    meta.define(BRIGHTNESS, MetaValue::Int(-1));
    for (index, default) in [
        (VIEW_RANGE, 1.0),
        (SHADOW_RADIUS, 0.0),
        (SHADOW_STRENGTH, 1.0),
        (WIDTH, 0.0),
        (HEIGHT, 0.0),
    ] {
        meta.define(index, MetaValue::Float(default));
    }
    meta.define(GLOW_COLOR, MetaValue::Int(-1));
    match short {
        "block_display" => meta.define(CONTENT, MetaValue::BlockState(0)),
        "item_display" => {
            meta.define(CONTENT, MetaValue::ItemStack(WireItem::default()));
            meta.define(ITEM_CONTEXT, MetaValue::Byte(0));
        }
        _ => {
            meta.define(
                CONTENT,
                MetaValue::Text(ferrite_protocol::types::NetworkText::Plain(String::new())),
            );
            meta.define(LINE_WIDTH, MetaValue::Int(200));
            meta.define(BACKGROUND, MetaValue::Int(0x4000_0000));
            meta.define(TEXT_OPACITY, MetaValue::Byte(-1));
            meta.define(TEXT_FLAGS, MetaValue::Byte(0));
        }
    }
}

/// Constructs a new non-mob 26.3 entity record at `pos` with its base metadata initialized.
pub fn new_non_mob(name: &str, pos: Vec3, yaw: f32) -> Option<EntityRecord> {
    let short = bare(name);
    if !NON_MOB_TYPES.contains(&short) {
        return None;
    }
    let props = ferrite_data::entity_props::by_name(short)?;
    let mut data = EntityData::new(
        allocate_id(),
        random_uuid(),
        props.id,
        f64::from(props.width),
        f64::from(props.height),
    );
    data.yaw = yaw;
    data.head_yaw = yaw;
    apply_metadata(&mut data, short);
    Some(EntityRecord {
        pos,
        vel: Vec3::ZERO,
        flags: Flags::default(),
        data,
    })
}

/// The item in an item frame with its components, empty when there is none.
pub fn framed_stack(data: &crate::store::EntityData) -> ferrite_item::ItemStack {
    let Some(MetaValue::ItemStack(plain)) = data.metadata.get(ITEM_FRAME_ITEM_INDEX) else {
        return ferrite_item::ItemStack::empty();
    };
    let Ok(item) = u16::try_from(plain.item_id) else {
        return ferrite_item::ItemStack::empty();
    };
    if plain.count <= 0 {
        return ferrite_item::ItemStack::empty();
    }
    let mut stack = ferrite_item::ItemStack::with_count(item, plain.count);
    if let Some(components) = &data.framed {
        stack.components = (**components).clone();
    }
    stack
}

/// Puts `stack` in an item frame, or empties the frame.
pub fn set_framed_stack(data: &mut crate::store::EntityData, stack: &ferrite_item::ItemStack) {
    data.framed = (!stack.is_empty() && !stack.components.is_empty())
        .then(|| Box::new(stack.components.clone()));
    let plain = if stack.is_empty() {
        WireItem::default()
    } else {
        crate::item::plain_stack(stack)
    };
    data.metadata
        .set(ITEM_FRAME_ITEM_INDEX, MetaValue::ItemStack(plain));
}

/// Vanilla `ItemFrame.interact`: inserts 1 item when empty (returning `Some(true)` to consume
/// 1 held item), or rotates an existing framed item 0..=7 (returning `Some(false)`).
pub fn interact_item_frame(
    store: &mut EntityStore,
    key: EntityKey,
    held: &ferrite_item::ItemStack,
) -> Option<bool> {
    let data = store.data_mut(key)?;
    let kind_key = bare(ferrite_data::entity_props::get(data.kind).key);
    if !matches!(kind_key, "item_frame" | "glow_item_frame") {
        return None;
    }
    let current_empty = match data.metadata.get(ITEM_FRAME_ITEM_INDEX) {
        Some(MetaValue::ItemStack(s)) => s.count <= 0,
        _ => true,
    };
    if current_empty {
        if held.is_empty() {
            return Some(false);
        }
        set_framed_stack(data, &held.copy_with_count(1));
        data.metadata
            .set(ITEM_FRAME_ROTATION_INDEX, MetaValue::Int(0));
        Some(true)
    } else {
        let rot = match data.metadata.get(ITEM_FRAME_ROTATION_INDEX) {
            Some(MetaValue::Int(r)) => *r,
            _ => 0,
        };
        data.metadata
            .set(ITEM_FRAME_ROTATION_INDEX, MetaValue::Int((rot + 1) % 8));
        Some(false)
    }
}

/// Returns the armor-stand equipment slot index (`0=feet, 1=legs, 2=chest, 3=head, 4=mainhand`)
/// appropriate for `stack`, mirroring vanilla `ArmorStand.getEquipmentSlotForItem`.
pub fn armor_stand_slot_for_item(stack: &ferrite_item::ItemStack) -> usize {
    match stack.name() {
        Some(n) if n.ends_with("_boots") => 0,
        Some(n) if n.ends_with("_leggings") => 1,
        Some(n) if n.ends_with("_chestplate") || n == "minecraft:elytra" => 2,
        Some(n)
            if n.ends_with("_helmet")
                || n.ends_with("_head")
                || n.ends_with("_skull")
                || n == "minecraft:carved_pumpkin"
                || n == "minecraft:turtle_helmet" =>
        {
            3
        }
        _ => 4,
    }
}

/// Swaps `held` with the matching equipment slot on an armor stand's 5-slot array
/// `[feet, legs, chest, head, mainhand]`. Returns the item to hand back to the player.
pub fn interact_armor_stand(
    slots: &mut [ferrite_item::ItemStack; 5],
    held: &ferrite_item::ItemStack,
) -> (ferrite_item::ItemStack, bool) {
    if held.is_empty() {
        for slot in [3, 2, 1, 0, 4] {
            if !slots[slot].is_empty() {
                let taken = std::mem::replace(&mut slots[slot], ferrite_item::ItemStack::empty());
                return (taken, false);
            }
        }
        return (ferrite_item::ItemStack::empty(), false);
    }
    let idx = armor_stand_slot_for_item(held);
    let mut placed = held.clone();
    placed.count = 1;
    let prev = std::mem::replace(&mut slots[idx], placed);
    (prev, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ten_non_mob_entity_types_spawn_and_item_frame_interacts() {
        let mut store = EntityStore::default();
        for name in NON_MOB_TYPES {
            let rec = new_non_mob(name, Vec3::new(0.5, 64.0, 0.5), 0.0)
                .unwrap_or_else(|| panic!("non-mob {name} must construct"));
            assert_eq!(
                bare(ferrite_data::entity_props::get(rec.data.kind).key),
                name
            );
            store.insert(rec);
        }
        let frame_key = store
            .keys()
            .iter()
            .copied()
            .find(|&k| {
                store.data(k).is_some_and(|d| {
                    bare(ferrite_data::entity_props::get(d.kind).key) == "item_frame"
                })
            })
            .unwrap();
        let apple = ferrite_item::ItemStack::from_name("minecraft:apple").unwrap();
        assert_eq!(
            interact_item_frame(&mut store, frame_key, &apple),
            Some(true)
        );
        assert_eq!(
            interact_item_frame(&mut store, frame_key, &apple),
            Some(false)
        );
        assert_eq!(
            store
                .data(frame_key)
                .unwrap()
                .metadata
                .get(ITEM_FRAME_ROTATION_INDEX),
            Some(&MetaValue::Int(1))
        );

        let mut stand = std::array::from_fn(|_| ferrite_item::ItemStack::empty());
        let helm = ferrite_item::ItemStack::from_name("minecraft:diamond_helmet").unwrap();
        let (prev, consumed) = interact_armor_stand(&mut stand, &helm);
        assert!(prev.is_empty());
        assert!(consumed);
        assert_eq!(stand[3].name(), Some("minecraft:diamond_helmet"));
        let (taken, consumed2) =
            interact_armor_stand(&mut stand, &ferrite_item::ItemStack::empty());
        assert!(!consumed2);
        assert_eq!(taken.name(), Some("minecraft:diamond_helmet"));
        assert!(stand[3].is_empty());
    }
}
