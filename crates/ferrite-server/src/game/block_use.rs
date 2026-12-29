//! What the held item and the clicked block do to each other beyond the menus: the tools'
//! `minecraft:block_transformer` data, the redstone components set by hand, berries, sign dyes,
//! shelves, and the items that aim through the eyes (`Item.getPlayerPOVHitResult`): buckets,
//! bottles, boats and lily pads.

use ferrite_data::{blocks, tags};
use ferrite_entity::game_event::Event;
use ferrite_fluid::FluidKind;
use ferrite_item::ItemStack;
use ferrite_math::{AABB, Vec3};
use ferrite_nbt::Tag;
use ferrite_protocol::VarInt;
use ferrite_protocol::packets::play::{ServerboundUseItem, UseItemOn};
use ferrite_protocol::types::BlockPos;

use super::blocks::{
    block_name, broadcast_block_sound, broadcast_level_event, change, consume_slot, exchange_held,
    faces_front, property, short, state_at, use_fluid_block, water_bottle, wear_slot, with_props,
};
use super::region::Player;

/// The click being handled: the face and where on the block it hit.
#[derive(Clone, Copy, Debug)]
pub(super) struct Click {
    pub location: i64,
    pub face: i32,
    pub cursor: [f32; 3],
    pub at: std::time::Instant,
}

impl Click {
    pub(super) fn new(p: &UseItemOn) -> Self {
        Self {
            location: p.location,
            face: p.face.0,
            cursor: [p.cursor_x, p.cursor_y, p.cursor_z],
            at: std::time::Instant::now(),
        }
    }

    /// `SelectableSlotContainer.getHitSlot`: the slot of a front of `rows` by `columns`.
    pub(super) fn slot(&self, facing: &str, rows: i32, columns: i32) -> Option<usize> {
        let [x, y, z] = self.cursor;
        let along = match (facing, self.face) {
            ("north", 2) => 1.0 - x,
            ("south", 3) => x,
            ("west", 4) => z,
            ("east", 5) => 1.0 - z,
            _ => return None,
        };
        let section = |at: f32, of: i32| ((at * of as f32).floor() as i32).clamp(0, of - 1);
        usize::try_from(section(1.0 - y, rows) * columns + section(along, columns)).ok()
    }
}

impl Player {
    /// `ServerPlayerGameMode.useItemOn`: a sneaking player with something in a hand uses the
    /// item on the block instead of the block itself.
    pub(super) fn skips_block_use(&self) -> bool {
        self.sneaking
            && (!self.inventory.get(self.hand_slot(0)).is_empty()
                || !self.inventory.get(self.hand_slot(1)).is_empty())
    }
}

/// `BlockBehaviour.useItemOn` and `useWithoutItem` of the blocks that need no menu.
pub(super) fn on_block(
    player: &mut Player,
    pos: [i32; 3],
    state: u16,
    slot: usize,
    main_hand: bool,
) -> bool {
    let Some(block) = block_name(state).map(short) else {
        return false;
    };
    let held = player.inventory.get(slot).clone();
    let item = held.name().map(short).unwrap_or("");
    match block {
        "pumpkin" if item == "shears" => return carve(player, pos, slot),
        "campfire" | "soul_campfire"
            if tags::contains("item", "douses_campfires", &format!("minecraft:{item}"))
                && property(state, "lit") == Some("true") =>
        {
            let Some(out) = with_props(state, &[("lit", "false")]) else {
                return false;
            };
            broadcast_level_event(player, pos, 1009, 0);
            change(player, pos, out);
            wear_slot(player, slot);
            return true;
        }
        _ => {}
    }
    if super::blocks::is_sign(state) && dye_sign(player, pos, state, slot, item) {
        return true;
    }
    if block.ends_with("_shelf") {
        return main_hand && use_shelf(player, pos, state, slot);
    }
    if block.ends_with("redstone_ore") {
        if property(state, "lit") == Some("false")
            && let Some(lit) = with_props(state, &[("lit", "true")])
        {
            change(player, pos, lit);
        }
        // Blocks are placed against it; anything else ends here.
        return blocks::default_state(item).is_none() || item.is_empty();
    }
    if !main_hand {
        return false;
    }
    match block {
        "repeater" => {
            let delay = match property(state, "delay") {
                Some("1") => "2",
                Some("2") => "3",
                Some("3") => "4",
                _ => "1",
            };
            cycle(player, pos, state, "delay", delay)
        }
        "comparator" => {
            let subtract = property(state, "mode") == Some("compare");
            let mode = if subtract { "subtract" } else { "compare" };
            super::blocks::broadcast_block_sound_to_others(
                player,
                pos,
                "minecraft:block.comparator.click",
                0.3,
                if subtract { 0.55 } else { 0.5 },
            );
            cycle(player, pos, state, "mode", mode)
        }
        "daylight_detector" => {
            let inverted = property(state, "inverted") == Some("true");
            let next = if inverted { "false" } else { "true" };
            cycle(player, pos, state, "inverted", next)
        }
        "redstone_wire" => {
            let Some(next) = player.source.as_ref().and_then(|source| {
                super::redstone::toggle_wire(state, pos, |at| {
                    source
                        .block(at[0], at[1], at[2])
                        .and_then(|state| u16::try_from(state).ok())
                })
            }) else {
                return false;
            };
            change(player, pos, next)
        }
        "sweet_berry_bush" => {
            let age = property(state, "age")
                .and_then(|age| age.parse().ok())
                .unwrap_or(0);
            // Bone meal grows a bush that is not full yet.
            if age < 2 || (age == 2 && item == "bone_meal") {
                return false;
            }
            let count = 1 + player.rng.next_int(2) + i32::from(age == 3);
            drop_item(player, pos, "minecraft:sweet_berries", count);
            let pitch = 0.8 + player.rng.next_f32() * 0.4;
            broadcast_block_sound(
                player,
                pos,
                "minecraft:block.sweet_berry_bush.pick_berries",
                1.0,
                pitch,
            );
            cycle(player, pos, state, "age", "1")
        }
        "cave_vines" | "cave_vines_plant" => {
            if property(state, "berries") != Some("true") {
                return false;
            }
            drop_item(player, pos, "minecraft:glow_berries", 1);
            let pitch = 0.8 + player.rng.next_f32() * 0.4;
            broadcast_block_sound(
                player,
                pos,
                "minecraft:block.cave_vines.pick_berries",
                1.0,
                pitch,
            );
            cycle(player, pos, state, "berries", "false")
        }
        "dragon_egg" => teleport_egg(player, pos, state),
        _ if block.ends_with("copper_golem_statue") => {
            if item.ends_with("_axe") {
                return false;
            }
            let pose = match property(state, "copper_golem_pose") {
                Some("standing") => "sitting",
                Some("sitting") => "running",
                Some("running") => "star",
                _ => "standing",
            };
            broadcast_block_sound(
                player,
                pos,
                "minecraft:entity.copper_golem.become_statue",
                1.0,
                1.0,
            );
            cycle(player, pos, state, "copper_golem_pose", pose)
        }
        _ => false,
    }
}

/// `Item.useOn` of the tools and of the items that change the block they are used on.
pub(super) fn item_on(player: &mut Player, pos: [i32; 3], state: u16, slot: usize) -> bool {
    let Some(block) = block_name(state).map(short) else {
        return false;
    };
    let held = player.inventory.get(slot).clone();
    let Some(item) = held.name().map(short) else {
        return false;
    };
    let face = player.look.clicked.map_or(1, |click| click.face);
    match item {
        "flint_and_steel" | "fire_charge" => {
            // `CampfireBlock.canLight`, `CandleBlock.canLight`, `CandleCakeBlock.canLight`.
            let lightable = matches!(block, "campfire" | "soul_campfire")
                || block == "candle"
                || block.ends_with("_candle")
                || block.ends_with("candle_cake");
            if !lightable
                || property(state, "lit") != Some("false")
                || property(state, "waterlogged") == Some("true")
            {
                return false;
            }
            if !cycle(player, pos, state, "lit", "true") {
                return false;
            }
            if item == "fire_charge" {
                consume_slot(player, slot);
            } else {
                wear_slot(player, slot);
            }
            true
        }
        "potion" => {
            // `PotionItem.useOn`: a water bottle turns dirt into mud.
            let water = matches!(
                held.effective_component(ferrite_item::component_ids::POTION_CONTENTS),
                Some(ferrite_item::Component::PotionContents(contents))
                    if contents.potion.as_deref() == Some("minecraft:water")
            );
            if face == 0
                || !water
                || !tags::contains(
                    "block",
                    "convertible_to_mud",
                    block_name(state).unwrap_or(""),
                )
            {
                return false;
            }
            let Some(mud) = blocks::default_state("mud") else {
                return false;
            };
            if !change(player, pos, mud) {
                return false;
            }
            broadcast_block_sound(player, pos, "minecraft:entity.generic.splash", 1.0, 1.0);
            for _ in 0..5 {
                let at = [
                    f64::from(pos[0]) + player.rng.next_f64(),
                    f64::from(pos[1] + 1),
                    f64::from(pos[2]) + player.rng.next_f64(),
                ];
                particles(player, "minecraft:splash", at, [0.0; 3], 1.0, 1);
            }
            exchange_held(player, pos, slot, "minecraft:glass_bottle");
            true
        }
        _ if item.ends_with("_hoe") || item.ends_with("_shovel") => {
            let name = block_name(state).unwrap_or("");
            let open = || {
                state_at(player, [pos[0], pos[1] + 1, pos[2]])
                    .is_none_or(|above| ferrite_data::block_props::get(above).is_air)
            };
            let next = if item.ends_with("_hoe") {
                match block {
                    "rooted_dirt" => "dirt",
                    "coarse_dirt" if face != 0 && open() => "dirt",
                    _ if face != 0
                        && tags::contains("block", "turns_into_farmland", name)
                        && open() =>
                    {
                        "farmland"
                    }
                    _ => return false,
                }
            } else if face != 0 && tags::contains("block", "turns_into_dirt_path", name) && open() {
                "dirt_path"
            } else {
                return false;
            };
            let Some(next) = blocks::default_state(next) else {
                return false;
            };
            if !change(player, pos, next) {
                return false;
            }
            if block == "rooted_dirt" {
                drop_item(player, front(pos, face), "minecraft:hanging_roots", 1);
            }
            wear_slot(player, slot);
            true
        }
        _ => false,
    }
}

/// Writes one property of a block.
fn cycle(player: &mut Player, pos: [i32; 3], state: u16, key: &str, value: &str) -> bool {
    with_props(state, &[(key, value)]).is_some_and(|next| change(player, pos, next))
}

/// The cell in front of a clicked face.
fn front(pos: [i32; 3], face: i32) -> [i32; 3] {
    let (dx, dy, dz) = usize::try_from(face)
        .ok()
        .and_then(|face| ferrite_math::Direction::ALL.get(face))
        .map_or((0, 0, 0), |face| face.step());
    [pos[0] + dx, pos[1] + dy, pos[2] + dz]
}

/// `Block.popResource`.
fn drop_item(player: &mut Player, pos: [i32; 3], item: &str, count: i32) {
    if let Some(stack) = ItemStack::from_name(item) {
        player
            .menus
            .popped
            .push((pos, stack.copy_with_count(count)));
    }
}

/// `PumpkinBlock.useItemOn`: shears carve the clicked side.
fn carve(player: &mut Player, pos: [i32; 3], slot: usize) -> bool {
    let facing = match player.look.clicked.map_or(1, |click| click.face) {
        2 => "north",
        3 => "south",
        4 => "west",
        5 => "east",
        // The top and bottom carve the side towards the player.
        _ => match (player.yaw / 90.0).round().rem_euclid(4.0) as i32 {
            0 => "north",
            1 => "east",
            2 => "south",
            _ => "west",
        },
    };
    let Some(carved) = blocks::state_id("carved_pumpkin", &[("facing", facing)]) else {
        return false;
    };
    if !change(player, pos, carved) {
        return false;
    }
    let side = match facing {
        "north" => 2,
        "south" => 3,
        "west" => 4,
        _ => 5,
    };
    broadcast_block_sound(player, pos, "minecraft:block.pumpkin.carve", 1.0, 1.0);
    drop_item(player, front(pos, side), "minecraft:pumpkin_seeds", 4);
    wear_slot(player, slot);
    true
}

/// `DragonEggBlock.teleport`: up to a thousand tries for free air on top of something.
pub(super) fn teleport_egg(player: &mut Player, pos: [i32; 3], state: u16) -> bool {
    for _ in 0..1000 {
        let mut roll = |bound| player.rng.next_int(bound) - player.rng.next_int(bound);
        let to = [pos[0] + roll(16), pos[1] + roll(8), pos[2] + roll(16)];
        let air =
            |at| state_at(player, at).map(|state| ferrite_data::block_props::get(state).is_air);
        if air(to) != Some(true) || air([to[0], to[1] - 1, to[2]]) != Some(false) {
            continue;
        }
        let (dx, dy, dz) = (to[0] - pos[0], to[1] - pos[1], to[2] - pos[2]);
        let packed = (dx + 16) << 16 | (dy + 8) << 8 | (dz + 16);
        broadcast_level_event(player, pos, 2015, packed);
        if change(player, to, state) {
            change(player, pos, 0);
        }
        break;
    }
    true
}

/// `SignBlock.useItemOn` with a `SignApplicator`: dyes, ink sacs and honeycomb.
fn dye_sign(player: &mut Player, pos: [i32; 3], state: u16, slot: usize, item: &str) -> bool {
    let color = item.strip_suffix("_dye");
    if color.is_none() && !matches!(item, "glow_ink_sac" | "ink_sac" | "honeycomb") {
        return false;
    }
    if super::blocks::is_waxed(player, pos) {
        return false;
    }
    let front = faces_front(state, pos, player.pos);
    let Some(source) = player.source.clone() else {
        return false;
    };
    let written = source
        .block_entity(pos[0], pos[1], pos[2])
        .and_then(|entity| super::blocks::sign_messages(&entity, front))
        .is_some_and(|lines| lines.iter().any(|line| !line.is_empty()));
    if item != "honeycomb" && !written {
        return false;
    }
    super::block_entities_extra::ensure_by_block(
        source.as_ref(),
        pos,
        block_name(state).unwrap_or("minecraft:oak_sign"),
    );
    let side = if front { "front_text" } else { "back_text" };
    let applied = source.update_block_entity(pos[0], pos[1], pos[2], |entity| {
        let Some(entity) = entity.as_mut() else {
            return (false, false);
        };
        if item == "honeycomb" {
            entity.data.insert("is_waxed".into(), Tag::Byte(1));
            return (true, true);
        }
        let Some(Tag::Compound(text)) = entity.data.get_mut(side) else {
            return (false, false);
        };
        let glows = matches!(text.get("has_glowing_text"), Some(Tag::Byte(1)));
        match color {
            Some(color) => {
                if matches!(text.get("color"), Some(Tag::String(old)) if old == color) {
                    return (false, false);
                }
                text.insert("color".into(), Tag::String(color.to_owned()));
            }
            None => {
                let glow = item == "glow_ink_sac";
                if glows == glow {
                    return (false, false);
                }
                text.insert("has_glowing_text".into(), Tag::Byte(i8::from(glow)));
            }
        }
        (true, true)
    });
    if !matches!(applied, Ok(true)) {
        return false;
    }
    let sound = match item {
        "honeycomb" => {
            broadcast_level_event(player, pos, 3003, 0);
            "minecraft:item.honeycomb.wax_on"
        }
        "glow_ink_sac" => "minecraft:item.glow_ink_sac.use",
        "ink_sac" => "minecraft:item.ink_sac.use",
        _ => "minecraft:item.dye.use",
    };
    broadcast_block_sound(player, pos, sound, 1.0, 1.0);
    consume_slot(player, slot);
    player.sync_block_entity(pos);
    true
}

/// `ShelfBlock.useItemOn`: the held stack swaps with the clicked third of the front; a row of
/// powered shelves swaps with the last slots of the hotbar.
fn use_shelf(player: &mut Player, pos: [i32; 3], state: u16, slot: usize) -> bool {
    let facing = property(state, "facing").unwrap_or("north");
    let Some(third) = player
        .look
        .clicked
        .and_then(|click| click.slot(facing, 1, 3))
    else {
        return false;
    };
    let Some(source) = player.source.clone() else {
        return false;
    };
    if property(state, "powered") == Some("true") {
        // `swapHotbar`: the whole row swaps with as many slots at the end of the hotbar.
        let row = super::redstone::shelf::row(&|at| state_at(player, at), pos);
        let first = 9 - 3 * row.len().min(3);
        let mut swapped = false;
        for (index, &at) in row.iter().enumerate() {
            let mut items = super::block_container::load_slots(&source, at, 3);
            let mut touched = false;
            for (slot, item) in items.iter_mut().enumerate() {
                let from = first + index * 3 + slot;
                let stack = player.inventory.get(from).clone();
                touched |= !stack.is_empty() || !item.is_empty();
                player.inventory.set(from, std::mem::replace(item, stack));
            }
            if touched {
                swapped = true;
                super::block_container::store_slots(&source, at, "minecraft:shelf", &items);
                player.sync_block_entity(at);
                player.changed_blocks.push(at);
            }
        }
        if swapped {
            broadcast_block_sound(player, pos, "minecraft:block.shelf.multi_swap", 1.0, 1.0);
        }
        return true;
    }
    let mut items = super::block_container::load_slots(&source, pos, 3);
    let sound = {
        let held = player.inventory.get(slot).clone();
        let taken = std::mem::replace(&mut items[third], held.clone());
        if held.is_empty() && taken.is_empty() {
            return false;
        }
        // Creative players keep what they put on an empty place.
        if !(player.gamemode == 1 && taken.is_empty()) {
            player.inventory.set(slot, taken.clone());
        }
        match (held.is_empty(), taken.is_empty()) {
            (true, _) => "minecraft:block.shelf.take_item",
            (_, false) => "minecraft:block.shelf.single_swap",
            _ => "minecraft:block.shelf.place_item",
        }
    };
    super::block_container::store_slots(&source, pos, "minecraft:shelf", &items);
    broadcast_block_sound(player, pos, sound, 1.0, 1.0);
    player.sync_block_entity(pos);
    player.changed_blocks.push(pos);
    true
}

/// `ServerLevel.sendParticles` of a plain particle to everyone around the player.
pub(super) fn particles(
    player: &Player,
    particle: &str,
    at: [f64; 3],
    spread: [f32; 3],
    speed: f32,
    count: i32,
) {
    let Some(id) = ferrite_data::registries::id("minecraft:particle_type", particle) else {
        return;
    };
    let packet = ferrite_net::game::packet(&ferrite_protocol::packets::play::LevelParticles {
        particle: ferrite_protocol::types::ParticleOptions::new(id),
        long_distance: false,
        always_show: false,
        x: at[0],
        y: at[1],
        z: at[2],
        velocity_x: spread[0],
        velocity_y: spread[1],
        velocity_z: spread[2],
        speed,
        speed_y: speed,
        speed_z: speed,
        count: VarInt(count),
        randomization: VarInt(0),
    });
    let _ = player.outbound.send(packet.clone());
    player.broadcast_chunk_others(packet);
}

/// Which fluids stop the look ray (`ClipContext.Fluid`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fluids {
    None,
    Sources,
    Any,
}

/// The first block the player looks at (`Item.getPlayerPOVHitResult`).
struct Aim {
    pos: [i32; 3],
    face: i32,
    location: Vec3,
}

impl Player {
    /// Whether the player looks at a block within reach.
    pub(super) fn faces_block(&self) -> bool {
        self.aim(self.yaw, self.pitch, Fluids::None).is_some()
    }

    /// Whether an empty bucket takes something out of the block.
    fn fills_bucket(&self, state: u16) -> bool {
        ferrite_fluid::fluid_state(u32::from(state)).kind != FluidKind::Empty
            || block_name(state) == Some("minecraft:powder_snow")
    }

    fn aim(&self, yaw: f32, pitch: f32, fluids: Fluids) -> Option<Aim> {
        // The click on the block behind the same button press says exactly what was hit.
        if let Some(click) = self.look.clicked
            && click.at.elapsed() < std::time::Duration::from_millis(100)
        {
            let at = BlockPos::unpack(click.location);
            let pos = [at.x, at.y, at.z];
            let fluid = state_at(self, pos).is_some_and(|state| {
                ferrite_fluid::fluid_state(u32::from(state)).kind != FluidKind::Empty
            });
            if fluids == Fluids::None || fluid {
                return Some(Aim {
                    pos,
                    face: click.face,
                    location: Vec3::new(
                        f64::from(at.x) + f64::from(click.cursor[0]),
                        f64::from(at.y) + f64::from(click.cursor[1]),
                        f64::from(at.z) + f64::from(click.cursor[2]),
                    ),
                });
            }
        }
        let source = self.source.as_ref()?;
        let eye = Vec3::new(self.pos[0], self.pos[1] + self.eye_height(), self.pos[2]);
        let (sin_yaw, cos_yaw) = f64::from(yaw).to_radians().sin_cos();
        let (sin_pitch, cos_pitch) = f64::from(pitch).to_radians().sin_cos();
        let look = Vec3::new(-sin_yaw * cos_pitch, -sin_pitch, cos_yaw * cos_pitch);
        let range = self.attribute("block_interaction_range");
        let hit = ferrite_math::raycast_shapes(eye, look, range, |at| {
            source
                .block(at.x, at.y, at.z)
                .and_then(|state| u16::try_from(state).ok())
                .map(|state| aim_shape(state, fluids))
                .unwrap_or_default()
        })?;
        Some(Aim {
            pos: [hit.pos.x, hit.pos.y, hit.pos.z],
            face: ferrite_math::Direction::ALL
                .iter()
                .position(|face| *face == hit.face)
                .map_or(1, |face| face as i32),
            location: hit.location,
        })
    }

    /// `Item.use` of the items that aim by themselves. Clients send it after the click on the
    /// block behind did nothing. Returns whether the held item is one of them.
    pub(super) fn use_aimed(&mut self, p: &ServerboundUseItem) -> bool {
        if !(0..=1).contains(&p.hand.0) || self.survival.dead || self.gamemode == 3 {
            return false;
        }
        let slot = self.hand_slot(p.hand.0);
        let held = self.inventory.get(slot).clone();
        let Some(item) = held.name() else {
            return false;
        };
        let boat = short(item);
        if ferrite_entity::vehicle::is_boat_name(boat) {
            if let Some(aim) = self.aim(p.yaw, p.pitch, Fluids::Any)
                && self.boat_fits(aim.location)
            {
                self.menus.vehicles.push((
                    boat.to_owned(),
                    [aim.location.x, aim.location.y, aim.location.z],
                    p.yaw,
                    held,
                ));
                consume_slot(self, slot);
                self.swing_arm(p.hand.0 == 1, None, false);
            }
            return true;
        }
        if item == "minecraft:glass_bottle" && self.look.breath_near && self.gamemode != 3 {
            // `BottleItem.use`: the breath of the dragon goes first.
            let at = [self.pos[0], self.pos[1], self.pos[2]];
            super::blocks::turn_bottle_into(
                self,
                at.map(|axis| axis.floor() as i32),
                slot,
                ItemStack::from_name("minecraft:dragon_breath").expect("vanilla dragon breath"),
            );
            self.menus.bottled_breath += 1;
            self.swing_arm(p.hand.0 == 1, None, false);
            return true;
        }
        let fills = matches!(item, "minecraft:water_bucket" | "minecraft:lava_bucket")
            || ferrite_entity::bucket::mob_in(item).is_some();
        let floats = matches!(item, "minecraft:lily_pad" | "minecraft:frogspawn");
        if let Some(kind) = super::region::spawn_egg_kind(Some(item)) {
            // `SpawnEggItem.use`: only into the liquid the player looks at.
            if self.gamemode != 2
                && let Some(aim) = self.aim(p.yaw, p.pitch, Fluids::Sources)
                && matches!(
                    state_at(self, aim.pos).and_then(block_name),
                    Some("minecraft:water" | "minecraft:lava")
                )
            {
                self.use_spawn_egg(kind, aim.pos, f64::from(aim.pos[1]), slot);
                self.swing_arm(p.hand.0 == 1, None, false);
            }
            return true;
        }
        if !fills && !floats && !matches!(item, "minecraft:bucket" | "minecraft:glass_bottle") {
            return false;
        }
        // Adventure players do not change the world.
        if self.gamemode == 2 {
            return true;
        }
        let fluids = if fills { Fluids::None } else { Fluids::Sources };
        let Some(aim) = self.aim(p.yaw, p.pitch, fluids) else {
            return true;
        };
        let location = BlockPos::new(aim.pos[0], aim.pos[1], aim.pos[2]).pack();
        let on = UseItemOn {
            hand: p.hand,
            location,
            face: VarInt(if floats { 1 } else { aim.face }),
            cursor_x: (aim.location.x - f64::from(aim.pos[0])).clamp(0.0, 1.0) as f32,
            cursor_y: (aim.location.y - f64::from(aim.pos[1])).clamp(0.0, 1.0) as f32,
            cursor_z: (aim.location.z - f64::from(aim.pos[2])).clamp(0.0, 1.0) as f32,
            inside: false,
            world_border_hit: false,
            sequence: p.sequence,
        };
        let Some(state) = state_at(self, aim.pos) else {
            return true;
        };
        let before = self.use_mark(&on);
        let used = if item == "minecraft:glass_bottle" {
            // `BottleItem.use`: water, flowing or not, fills the bottle and stays.
            if ferrite_fluid::fluid_state(u32::from(state)).kind != FluidKind::Water {
                return true;
            }
            super::blocks::broadcast_block_sound_to_others(
                self,
                aim.pos,
                "minecraft:item.bottle.fill",
                1.0,
                1.0,
            );
            water_bottle(self, aim.pos, slot);
            true
        } else if fills {
            if self.empty_bucket(aim.pos, aim.face, slot) {
                self.swing_arm(p.hand.0 == 1, None, false);
            }
            for at in [aim.pos, front(aim.pos, aim.face)] {
                self.send_block_snapshot(BlockPos::new(at[0], at[1], at[2]).pack());
            }
            return true;
        } else if floats {
            let above = [aim.pos[0], aim.pos[1] + 1, aim.pos[2]];
            if ferrite_fluid::fluid_state(u32::from(state)).kind == FluidKind::Water {
                let above = BlockPos::new(above[0], above[1], above[2]).pack();
                self.place(
                    &UseItemOn {
                        location: above,
                        ..on.clone()
                    },
                    true,
                );
            }
            false
        } else if self.fills_bucket(state) && !self.may_use_bucket(true, aim.pos, aim.face, slot) {
            self.sync_containers();
            false
        } else {
            use_fluid_block(self, aim.pos, state, slot)
        };
        self.after_use_on(&on, &before, used);
        for at in [aim.pos, front(aim.pos, on.face.0)] {
            self.send_block_snapshot(BlockPos::new(at[0], at[1], at[2]).pack());
        }
        true
    }

    /// `BucketItem.use` with a full bucket aimed at `clicked`: a block that holds water takes it,
    /// anything else gets the fluid in front of it.
    pub(super) fn empty_bucket(&mut self, clicked: [i32; 3], face: i32, slot: usize) -> bool {
        let held = self.inventory.get(slot).clone();
        let Some(item) = held.name() else {
            return false;
        };
        let water = item != "minecraft:lava_bucket";
        let mob = ferrite_entity::bucket::mob_in(item);
        let beside = front(clicked, face);
        let holds = |state| super::blocks::property(state, "waterlogged").is_some();
        let Some(state) = state_at(self, clicked) else {
            return false;
        };
        let plant = matches!(
            block_name(state).map(short),
            Some("kelp" | "kelp_plant" | "seagrass" | "tall_seagrass")
        );
        let aimed = if water && (holds(state) || plant) {
            clicked
        } else {
            beside
        };
        // `emptyContents`: sneaking players and full blocks send the fluid to the side.
        let mut target = None;
        for (at, direct) in [(aimed, true), (beside, false)] {
            let Some(old) = state_at(self, at) else {
                break;
            };
            let air = ferrite_data::block_props::get(old).is_air;
            let takes =
                super::blocks::washes_away(old) || water && super::blocks::can_waterlog(old);
            if air || takes && !(direct && self.sneaking) {
                target = Some((at, old));
                break;
            }
        }
        let Some((at, old)) = target else {
            return false;
        };
        let fluid = if water && holds(old) {
            super::blocks::with_props(old, &[("waterlogged", "true")])
        } else {
            ferrite_data::blocks::default_state(if water { "water" } else { "lava" })
        };
        let Some(fluid) = fluid else {
            return false;
        };
        if !self.may_use_bucket(false, at, face, slot) {
            self.sync_containers();
            return false;
        }
        if water && self.dimension.shape() == super::Dimension::Nether {
            // `WATER_EVAPORATES`: nothing but steam, though a mob still comes out.
            let pitch = 2.6 + (self.rng.next_f32() - self.rng.next_f32()) * 0.8;
            super::blocks::broadcast_block_sound_to_others(
                self,
                at,
                "minecraft:block.fire.extinguish",
                0.5,
                pitch,
            );
            for _ in 0..8 {
                let spot = at.map(|at| f64::from(at) + self.rng.next_f64());
                particles(self, "minecraft:large_smoke", spot, [0.0; 3], 0.0, 1);
            }
        } else {
            let kind = ferrite_fluid::fluid_state(u32::from(old)).kind;
            let washed = !(water && holds(old))
                && !ferrite_data::block_props::get(old).is_air
                && !matches!(
                    block_name(old).map(short),
                    Some("water" | "lava" | "bubble_column")
                );
            if washed {
                // `Level.destroyBlock` with drops, before the fluid takes its place.
                broadcast_level_event(self, at, 2001, i32::from(old));
                self.menus.washed.push((at, old));
            }
            if !change(self, at, fluid) && kind == FluidKind::Empty {
                return false;
            }
            let sound = match item {
                "minecraft:axolotl_bucket" => "minecraft:item.bucket.empty_axolotl",
                "minecraft:tadpole_bucket" => "minecraft:item.bucket.empty_tadpole",
                "minecraft:water_bucket" => "minecraft:item.bucket.empty",
                "minecraft:lava_bucket" => "minecraft:item.bucket.empty_lava",
                _ => "minecraft:item.bucket.empty_fish",
            };
            super::blocks::broadcast_block_sound_to_others(self, at, sound, 1.0, 1.0);
            if mob.is_none() {
                self.post_at(Event::FluidPlace, at, None);
            }
        }
        if let Some(kind) = mob {
            self.post_at(Event::EntityPlace, aimed, None);
            // `checkExtraContent` lets the mob out where the bucket was aimed.
            let at = [
                f64::from(aimed[0]) + 0.5,
                f64::from(aimed[1]),
                f64::from(aimed[2]) + 0.5,
            ];
            self.menus.released.push((kind, at, held.clone()));
        }
        super::blocks::empty_bucket_in_hand(self, at, slot, held.count);
        self.send_block_snapshot(BlockPos::new(at[0], at[1], at[2]).pack());
        true
    }

    /// `Level.noCollision` for a new boat at `at`.
    fn boat_fits(&self, at: Vec3) -> bool {
        let Some(source) = self.source.as_ref() else {
            return false;
        };
        let half = 1.375 / 2.0 - 1.0e-7;
        let boat = AABB::new(
            at.x - half,
            at.y + 1.0e-7,
            at.z - half,
            at.x + half,
            at.y + 0.5625,
            at.z + half,
        );
        let cells = |min: f64, max: f64| min.floor() as i32..=max.floor() as i32;
        cells(boat.min.x, boat.max.x).all(|x| {
            cells(boat.min.y - 1.0, boat.max.y).all(|y| {
                cells(boat.min.z, boat.max.z).all(|z| {
                    let Some(state) = source
                        .block(x, y, z)
                        .and_then(|state| u16::try_from(state).ok())
                    else {
                        return false;
                    };
                    let offset = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
                    ferrite_data::block_props::collision_shape(state)
                        .iter()
                        .all(|b| {
                            !boat.intersects(
                                AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]).move_by(offset),
                            )
                        })
                })
            })
        })
    }
}

/// The boxes the look ray hits in a block: its outline and, as asked, its fluid.
fn aim_shape(state: u16, fluids: Fluids) -> Vec<AABB> {
    let fluid = ferrite_fluid::fluid_state(u32::from(state));
    let name = block_name(state).map_or("", short);
    let props = ferrite_data::block_props::get(state);
    let mut boxes: Vec<AABB> = ferrite_data::block_props::collision_shape(state)
        .iter()
        .map(|b| AABB::new(b[0], b[1], b[2], b[3], b[4], b[5]))
        .collect();
    if name == "powder_snow" {
        boxes = vec![AABB::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0)];
    } else if boxes.is_empty()
        && !props.is_air
        && !matches!(name, "water" | "lava" | "bubble_column" | "light")
    {
        // Plants, torches, rails and the like have an outline but no collision.
        let flat = name.ends_with("rail") || name.ends_with("_pressure_plate");
        boxes.push(if flat || name == "redstone_wire" {
            AABB::new(0.0, 0.0, 0.0, 1.0, 0.125, 1.0)
        } else {
            AABB::new(0.1, 0.0, 0.1, 0.9, 0.8, 0.9)
        });
    }
    let stops = match fluids {
        Fluids::None => false,
        Fluids::Sources => fluid.source,
        Fluids::Any => true,
    };
    if stops && fluid.kind != FluidKind::Empty {
        boxes.push(AABB::new(0.0, 0.0, 0.0, 1.0, 8.0 / 9.0, 1.0));
    }
    boxes
}
