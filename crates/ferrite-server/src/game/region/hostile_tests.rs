//! Players who send what no real client sends: packets out of order, extreme numbers, slots that
//! do not exist, windows that are closed. Nothing of it may stop the region, make items out of
//! nothing or give a player what the server did not.
//!
//! The sequences are random but repeat for a seed. `FERRITE_HOSTILE_SEEDS=2000 cargo test -p
//! ferrite-server --lib hostile` runs more of them than the few of the normal suite, and
//! `FERRITE_HOSTILE_FIRST` says where to start.
use super::sculk_tests::{quiet_place, state_of};
use super::tests::{loaded_source, test_player};
use super::{Command, Region};
use ferrite_entity::Rng;
use ferrite_item::{HashedSlot, ItemStack};
use ferrite_nbt::{Compound, List, Tag};
use ferrite_net::game::{ServerboundPlay, decode_play};
use ferrite_protocol::{
    Encode, VarInt,
    packets::play::{ContainerClick, PlaceRecipe, PlayerAction, UseItemOn},
    types::BlockPos,
};
use uuid::Uuid;

const PLAYERS: [Uuid; 2] = [Uuid::from_u128(0xBAD1), Uuid::from_u128(0xBAD2)];

/// Nothing makes these from something else, or something else from them. One stacks to 64, one
/// to 16, one not at all, and one carries others.
const COUNTED: [(&str, i32); 3] = [
    ("minecraft:nether_star", 64),
    ("minecraft:ender_pearl", 16),
    ("minecraft:music_disc_13", 1),
];

const BLOCKS: [([i32; 3], &str); 12] = [
    ([6, 64, 6], "chest"),
    ([7, 64, 6], "barrel"),
    ([8, 64, 6], "furnace"),
    ([9, 64, 6], "shulker_box"),
    ([10, 64, 6], "hopper"),
    ([6, 64, 10], "crafting_table"),
    ([7, 64, 10], "anvil"),
    ([8, 64, 10], "dropper"),
    ([9, 64, 10], "crafter"),
    ([10, 64, 10], "beacon"),
    ([6, 64, 8], "grindstone"),
    ([10, 64, 8], "brewing_stand"),
];

fn below(rng: &mut Rng, limit: usize) -> usize {
    (rng.next_f64() * limit as f64) as usize
}

fn pick<T: Copy>(rng: &mut Rng, from: &[T]) -> T {
    from[below(rng, from.len())]
}

fn block(rng: &mut Rng) -> i64 {
    let [x, y, z] = if below(rng, 8) == 0 {
        [
            pick(rng, &[i32::MIN, -30_000_001, 0, 8, i32::MAX]),
            pick(rng, &[-2048, -65, -64, 64, 319, 320, 2047]),
            pick(rng, &[i32::MIN, 0, 8, 30_000_001, i32::MAX]),
        ]
    } else {
        pick(rng, &BLOCKS).0
    };
    BlockPos { x, y, z }.pack()
}

/// A packet with any id, its fields made of numbers that tend to be forgotten.
fn any_packet(rng: &mut Rng) -> Option<ServerboundPlay> {
    let mut bytes = Vec::new();
    VarInt(below(rng, 70) as i32).encode(&mut bytes);
    for _ in 0..below(rng, 12) {
        match below(rng, 9) {
            0 => VarInt(below(rng, 10) as i32).encode(&mut bytes),
            1 => VarInt(pick(rng, &[-1, i32::MIN, i32::MAX, 900, 901, 255])).encode(&mut bytes),
            2 => block(rng).encode(&mut bytes),
            3 => pick(
                rng,
                &[
                    8.5,
                    64.0,
                    -0.0,
                    3.0e7,
                    f64::MAX,
                    f64::NAN,
                    f64::NEG_INFINITY,
                    1e-300,
                ],
            )
            .encode(&mut bytes),
            4 => pick(rng, &[0.0, 1.0, -1.0, f32::MAX, f32::NAN, f32::INFINITY]).encode(&mut bytes),
            5 => bytes.push(below(rng, 256) as u8),
            6 => pick(
                rng,
                &[
                    "",
                    "minecraft:stone",
                    "a:b",
                    "/",
                    "\u{0}",
                    "\u{fffd}\u{1f600}",
                ],
            )
            .to_owned()
            .encode(&mut bytes),
            7 => pick(rng, &[i16::MIN, -999, -1, 0, 36, 45, 90, i16::MAX]).encode(&mut bytes),
            _ => bytes.extend([0; 4]),
        }
    }
    let packet = decode_play(&bytes).ok().flatten()?;
    // A position that is no number ends the connection, and with it the test.
    let ends = match &packet {
        ServerboundPlay::Position(p) => [p.x, p.y, p.z].iter().any(|v| v.is_nan()),
        ServerboundPlay::PositionRotation(p) => {
            [p.x, p.y, p.z].iter().any(|v| v.is_nan()) || !(p.yaw + p.pitch).is_finite()
        }
        ServerboundPlay::Rotation(p) => !p.yaw.is_finite() || !p.pitch.is_finite(),
        ServerboundPlay::MoveVehicle(p) => {
            [p.x, p.y, p.z].iter().any(|v| v.is_nan()) || !(p.yaw + p.pitch).is_finite()
        }
        _ => false,
    };
    (!ends).then_some(packet)
}

fn packet(rng: &mut Rng, region: &Region, who: Uuid) -> Option<ServerboundPlay> {
    let player = &region.players[&who];
    Some(match below(rng, 12) {
        0..=5 => {
            let menu = player
                .menus
                .open
                .as_ref()
                .unwrap_or(&player.menus.inventory);
            let input = below(rng, 7) as i32;
            ServerboundPlay::ContainerClick(ContainerClick::<HashedSlot> {
                window: VarInt(if below(rng, 20) == 0 {
                    pick(rng, &[0, -1, 1, 100, i32::MAX])
                } else {
                    menu.container_id()
                }),
                state: VarInt(if below(rng, 3) == 0 {
                    -1
                } else {
                    menu.state_id()
                }),
                slot: match below(rng, 12) {
                    0 => pick(rng, &[i16::MIN, -999, -2, -1, i16::MAX]),
                    1 => -999,
                    _ => below(rng, menu.len() + 2) as i16,
                },
                button: if input == 5 {
                    // A drag: its state and which button.
                    (below(rng, 4) | below(rng, 4) << 2) as i8
                } else {
                    pick(rng, &[0, 0, 0, 1, 1, 2, 8, 40, 41, -1, i8::MIN, i8::MAX])
                },
                input: VarInt(input),
                changed: Vec::new(),
                carried: None,
            })
        }
        6 | 7 => ServerboundPlay::UseItemOn(UseItemOn {
            hand: VarInt(below(rng, 3) as i32),
            location: block(rng),
            face: VarInt(pick(rng, &[0, 1, 2, 3, 4, 5, 6, -1])),
            cursor_x: pick(rng, &[0.5, 0.0, 1.0, 2.0, f32::NAN]),
            cursor_y: pick(rng, &[0.5, 0.9, -1.0, f32::INFINITY]),
            cursor_z: 0.5,
            inside: false,
            world_border_hit: false,
            sequence: VarInt(pick(rng, &[0, 1, 2, i32::MAX])),
        }),
        8 => ServerboundPlay::PlayerAction(PlayerAction {
            status: VarInt(below(rng, 9) as i32),
            location: block(rng),
            face: pick(rng, &[0, 1, 5, 6, -1]),
            sequence: VarInt(1),
        }),
        9 => {
            let menu = player
                .menus
                .open
                .as_ref()
                .unwrap_or(&player.menus.inventory);
            ServerboundPlay::ContainerClose(menu.container_id())
        }
        10 if below(rng, 4) == 0 => ServerboundPlay::PlaceRecipe(PlaceRecipe {
            window: VarInt(0),
            display_id: VarInt(below(rng, 2000) as i32),
            use_max: below(rng, 2) == 0,
        }),
        _ => return any_packet(rng),
    })
}

/// How many of each counted item an NBT value holds, however deep.
fn count_tag(tag: &Tag, found: &mut [i32; 3]) {
    match tag {
        Tag::Compound(compound) => count_compound(compound, found),
        Tag::List(List::Compound(all)) => all.iter().for_each(|one| count_compound(one, found)),
        _ => {}
    }
}
fn count_compound(compound: &Compound, found: &mut [i32; 3]) {
    if let Some(Tag::String(id)) = compound.get("id")
        && let Some(which) = COUNTED.iter().position(|(name, _)| name == id)
    {
        found[which] += match compound.get("count") {
            Some(Tag::Int(count)) => *count,
            _ => 1,
        };
    }
    compound.iter().for_each(|(_, tag)| count_tag(tag, found));
}

/// Every counted item there is: with the players, in blocks and on the ground. Their menus are
/// closed, so no stack is in two places.
fn count(region: &Region, source: &super::super::anvil::AnvilChunkSource) -> [i32; 3] {
    let mut found = [0; 3];
    let mut stack = |stack: &ItemStack| {
        if let Some(nbt) = super::super::item_keep::to_nbt_keeping_item(stack) {
            count_compound(&nbt, &mut found);
        }
    };
    for player in region.players.values() {
        assert!(player.menus.open.is_none());
        player.inventory.slots().iter().for_each(&mut stack);
        player.menus.inventory.grid().iter().for_each(&mut stack);
        stack(player.menus.inventory.carried());
        player.menus.thrown.iter().for_each(&mut stack);
    }
    for key in region.entities.keys() {
        if let Some(data) = region.entities.data(*key)
            && data.item.is_some()
        {
            stack(&ferrite_entity::item::full_stack(data));
        }
    }
    for (_, entity) in source.block_entities() {
        count_compound(&entity.data, &mut found);
    }
    found
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hostile_players_neither_stop_a_region_nor_make_items() {
    let setting = |name: &str, default: u64| {
        std::env::var(name).map_or(default, |value| value.parse().unwrap())
    };
    let first = setting("FERRITE_HOSTILE_FIRST", 0);
    let mut opened = std::collections::BTreeMap::new();
    for seed in first..first + setting("FERRITE_HOSTILE_SEEDS", 12) {
        run(seed, &mut opened).await;
    }
    println!("windows seen: {opened:?}");
    assert!(opened.len() >= BLOCKS.len() / 2, "windows seen: {opened:?}");
}

async fn run(seed: u64, opened: &mut std::collections::BTreeMap<String, u32>) {
    let mut rng = Rng::new(seed);
    let source = loaded_source().await;
    let blocks = BLOCKS.map(|(at, name)| (at, state_of(name, &[])));
    let (mut region, ctx) = quiet_place(&source, &blocks);
    for (index, who) in PLAYERS.into_iter().enumerate() {
        let at = [7.5 + index as f64, 64.0, 8.5];
        let mut player = test_player(who, 900 + index as i32, at, 0, &ctx);
        player.source = Some(source.clone());
        player.look.loading = 0;
        for slot in 0..18 {
            let (name, most) = pick(&mut rng, &COUNTED);
            let mut stack = ItemStack::from_name(name).unwrap();
            stack.count = 1 + below(&mut rng, most as usize) as i32;
            player.inventory.set(slot, stack);
        }
        let bundle = ItemStack::from_name("minecraft:bundle").unwrap();
        player.inventory.set(20, bundle);
        region.players.insert(who, player);
    }
    region.tick(&ctx);
    let mut owned = count(&region, &source);
    assert!(owned.iter().all(|&count| count > 0), "{owned:?}");
    let mut sent = Vec::new();
    for round in 0..12 {
        for _ in 0..6 {
            for who in PLAYERS {
                for _ in 0..below(&mut rng, 14) {
                    let Some(packet) = packet(&mut rng, &region, who) else {
                        continue;
                    };
                    sent.push(format!("{who:.4} {packet:?}"));
                    let mailbox = region.players[&who].mailbox.clone();
                    mailbox.lock().unwrap().push_back(Command::Input(packet));
                    // Some packets one tick, some a tick each.
                    if below(&mut rng, 3) == 0 {
                        region.tick(&ctx);
                    }
                }
            }
            region.tick(&ctx);
            for menu in region
                .players
                .values()
                .filter_map(|p| p.menus.open.as_ref())
            {
                *opened.entry(format!("{:?}", menu.kind())).or_default() += 1;
            }
            assert_eq!(region.players.len(), PLAYERS.len(), "seed {seed}");
        }
        for who in PLAYERS {
            let player = region.players.get_mut(&who).unwrap();
            player.close_container("PLAYER");
            assert_eq!((player.gamemode, player.permission), (0, 0), "seed {seed}");
            assert!(player.pos.iter().all(|at| at.is_finite()), "seed {seed}");
        }
        region.tick(&ctx);
        let now = count(&region, &source);
        for (which, (name, _)) in COUNTED.iter().enumerate() {
            assert!(
                now[which] <= owned[which],
                "seed {seed}, round {round}: {} {name} became {}\n{}",
                owned[which],
                now[which],
                sent.join("\n")
            );
        }
        owned = now;
        sent.clear();
    }
}

/// A plugin that forbids every drag.
struct NoDrags;
impl crate::game::plugin_types::ServerHooks for NoDrags {
    fn listens(&self, event: &str) -> bool {
        event == "inventory_drag"
    }
    fn ask(
        &self,
        _: &'static str,
        _: serde_json::Value,
    ) -> Result<crate::game::plugin_types::EventAnswer, crate::game::plugin_types::Error> {
        Ok(crate::game::plugin_types::EventAnswer {
            cancelled: true,
            ..Default::default()
        })
    }
}

/// What a player drops while dragging stays dropped when a plugin forbids the drag.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forbidden_drag_brings_nothing_back() {
    let source = loaded_source().await;
    let (_, ctx) = quiet_place(&source, &[]);
    let mut player = test_player(PLAYERS[0], 900, [8.5, 64.0, 8.5], 0, &ctx);
    player.plugins = Some(std::sync::Arc::new(NoDrags));
    let star = |count| {
        let mut stack = ItemStack::from_name("minecraft:nether_star").unwrap();
        stack.count = count;
        stack
    };
    player.inventory.set(0, star(5));
    player.menus.inventory.set_carried(star(8));
    let drag = |player: &mut super::Player, slot: i16, button: i8| {
        player.handle_container_click(ContainerClick {
            window: VarInt(0),
            state: VarInt(player.menus.inventory.state_id()),
            slot,
            button,
            input: VarInt(5),
            changed: Vec::new(),
            carried: None,
        });
    };
    drag(&mut player, -999, 0);
    drag(&mut player, 10, 1);
    drag(&mut player, 11, 1);
    player.drop_selected(true);
    drag(&mut player, -999, 2);
    assert_eq!(player.menus.thrown, [star(5)]);
    assert_eq!(player.menus.inventory.carried(), &star(8));
    assert!(player.inventory.slots().iter().all(ItemStack::is_empty));
    // The next click is an ordinary one.
    player.handle_container_click(ContainerClick {
        window: VarInt(0),
        state: VarInt(player.menus.inventory.state_id()),
        slot: 10,
        button: 0,
        input: VarInt(0),
        changed: Vec::new(),
        carried: None,
    });
    assert!(player.menus.inventory.carried().is_empty());
}
