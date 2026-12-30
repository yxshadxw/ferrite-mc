//! What plugins see and change is the server's real world.

mod common;

use std::time::Duration;

use common::{Bot, Console};
use ferrite_protocol::{
    VarInt,
    packets::play::{
        ContainerClick, LastSeenUpdate, MovePosition, MoveRotation, PlayerAction, PlayerInput,
        PlayerLoaded, RenameItem, ServerboundAttack, ServerboundChat, ServerboundChatCommand,
        ServerboundClientCommand, ServerboundClientInfoPlay, ServerboundCommandSuggestion,
        ServerboundContainerClose, ServerboundCustomPayload, ServerboundEditBook,
        ServerboundInteract, ServerboundUseItem, SetHeldItem, UseItemOn,
    },
    types::BlockPos,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_read_and_write_the_real_world() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;

    for (dimension, at) in [
        ("overworld", "0 0"),
        ("overworld", "100 100"),
        ("the_nether", "40 40"),
        ("the_end", "0 0"),
    ] {
        let command = format!("execute in minecraft:{dimension} run forceload add {at}");
        console.run(&command, "to be force loaded").await;
        // Changing a block waits some seconds for the chunk, and a debug build may need longer.
        let at = at.replace(' ', " 120 ");
        let change = format!("execute in minecraft:{dimension} run setblock {at} minecraft:stone");
        while !console
            .run(&change, "at")
            .await
            .contains("Changed the block")
        {}
    }
    console
        .run(
            "setblock 5 80 5 minecraft:oak_log[axis=x]",
            "Changed the block",
        )
        .await;
    console
        .check_all(&[
            "worlds",
            "clock",
            "block-data",
            "read",
            "write",
            "chunk",
            "items",
            "blocks",
        ])
        .await;
    // The server agrees with what the plugin wrote.
    for (dimension, block) in [
        (
            "overworld",
            "100 70 100 minecraft:oak_stairs[facing=west,half=top,waterlogged=true]",
        ),
        ("the_nether", "40 100 40 minecraft:glowstone"),
        ("the_end", "0 200 0 minecraft:lantern[hanging=true]"),
    ] {
        console
            .run(
                &format!("execute in minecraft:{dimension} if block {block}"),
                "Test passed",
            )
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_use_what_is_in_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;
    console.run("forceload add 0 0", "to be force loaded").await;
    while !console
        .run("setblock 0 90 0 minecraft:stone", "at")
        .await
        .contains("Changed the block")
    {}
    console
        .check_all(&[
            "tile-chest",
            "tile-double",
            "tile-furnace",
            "tile-sign",
            "tile-others",
            "tile-item",
        ])
        .await;
    // The server has the same.
    for (x, path, answer) in [
        (1, "Items[0].id", "minecraft:apple"),
        (1, "Items[0].count", "3"),
        (3, "Items[0].id", "minecraft:dirt"),
        (7, "front_text.messages[0]", "Shop"),
        (9, "SpawnData.entity.id", "minecraft:cave_spider"),
        (13, "Items[0].id", "minecraft:emerald"),
    ] {
        let answered = console
            .run(
                &format!("data get block {x} 90 1 {path}"),
                "has the following block data",
            )
            .await;
        assert!(answered.contains(answer), "{path}: {answered}");
    }
}

/// Difficulty, game rules and the spawn are the server's, whoever changes them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_change_the_settings_of_a_world() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;
    console
        .check_all(&["settings-set", "settings-worlds"])
        .await;
    for (command, answer) in [
        ("difficulty", "Hard"),
        ("gamerule pvp", "false"),
        ("gamerule random_tick_speed", "7"),
        ("difficulty easy", "Easy"),
        ("gamerule pvp true", "true"),
        ("gamerule random_tick_speed 9", "9"),
        ("setworldspawn 1 102 3", "1, 102, 3"),
    ] {
        console.run(command, answer).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    console.check_all(&["settings-changed"]).await;
}

/// Plugins still have the worlds and the players while they stop, and what they change is saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_use_the_world_while_the_server_stops() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    bot.during(console.run("setblock 5 90 5 minecraft:sea_lantern", "Changed the block"))
        .await;
    console.run("stop", "goodbye SEA_LANTERN Bot 101.").await;
    console.ended().await;
    let mut console = Console::start(dir.path(), "world-plugin").await;
    // The chunk is there a moment after the server.
    while !console
        .run("execute if block 5 90 5 minecraft:glowstone", "Test")
        .await
        .contains("passed")
    {}
}

/// A server with a bot on a stone platform at y 100.
async fn with_bot(dir: &std::path::Path) -> (Console, Bot) {
    let mut console = Console::start(dir, "world-plugin").await;
    console.run("forceload add 0 0", "to be force loaded").await;
    while !console
        .run("fill 0 100 0 15 100 15 minecraft:stone", "")
        .await
        .contains("filled")
    {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let mut bot = Bot::join(console.addr, "Bot").await;
    bot.until_spawned(1).await;
    bot.send(&PlayerLoaded).await;
    bot.during(console.run("tp Bot 8.5 101 8.5", "Teleported"))
        .await;
    (console, bot)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_see_and_change_real_entities() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;
    console.run("forceload add 0 0", "to be force loaded").await;
    while !console
        .run("fill 0 100 0 15 100 15 minecraft:stone", "")
        .await
        .contains("filled")
    {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    console.run("gamerule spawn_mobs false", "spawn_mobs").await;
    let passed = |test: &str| format!("execute if entity @e[{test}]");
    console.check_all(&["spawn"]).await;
    console
        .run(
            &passed("type=zombie,name=Guard,nbt={equipment:{head:{id:\"minecraft:golden_helmet\"}},BukkitValues:{\"worldfixture:post\":7}}"),
            "Test passed",
        )
        .await;
    console
        .run(
            "summon minecraft:pig 6.5 101 6.5 {NoAI:1b,CustomName:\"Target\"}",
            "Summoned",
        )
        .await;
    console.check_all(&["find", "change"]).await;
    console
        .run(
            &passed("type=pig,name=Changed,nbt={Health:3.0f,Glowing:1b}"),
            "Test passed",
        )
        .await;
    console.check_all(&["ride", "remove"]).await;
    console
        .run("execute if entity @e[type=pig]", "Test failed")
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_see_and_change_the_real_player() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    let work = async {
        console.run("xp set Bot 12 levels", "Set").await;
        tokio::time::sleep(Duration::from_secs(4)).await;
        console.run("damage Bot 5", "Applied").await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        console.check_all(&["player-read", "player-write"]).await;
        console
            .run(
                "execute if entity @a[nbt={foodLevel:11,XpLevel:3}]",
                "Test passed",
            )
            .await;
        console
            .run(
                "item replace entity Bot hotbar.0 with minecraft:diamond_sword[enchantments={\"minecraft:sharpness\":4}]",
                "Replaced",
            )
            .await;
        console
            .run(
                "item replace entity Bot hotbar.1 with minecraft:bread 9",
                "Replaced",
            )
            .await;
        console
            .check_all(&["inventory-read", "inventory-write"])
            .await;
        console
            .run("data get entity Bot Inventory", "has the following")
            .await;
        for item in [
            "{Slot:0b,id:\"minecraft:diamond_sword\",components:{\"minecraft:enchantments\":{\"minecraft:sharpness\":4}}}",
            "{Slot:1b,id:\"minecraft:bread\",count:7}",
            "{Slot:2b,id:\"minecraft:emerald\",count:2,components:{\"minecraft:custom_name\":\"Coin\"}}",
        ] {
            console
                .run(
                    &format!("execute if entity @a[nbt={{Inventory:[{item}]}}]"),
                    "Test passed",
                )
                .await;
        }
    };
    bot.during(work).await;
    assert!(
        bot.seen
            .iter()
            .any(|packet| packet.contains("hello from the plugin")),
        "the message did not arrive"
    );
}

/// What a client sends to start or finish mining, to drop its item, or to swap its hands.
fn action(status: i32, at: [i32; 3]) -> PlayerAction {
    PlayerAction {
        status: VarInt(status),
        location: BlockPos::new(at[0], at[1], at[2]).pack(),
        face: 1,
        sequence: VarInt(1),
    }
}

fn use_on(at: [i32; 3]) -> UseItemOn {
    UseItemOn {
        hand: VarInt(0),
        location: BlockPos::new(at[0], at[1], at[2]).pack(),
        face: VarInt(1),
        cursor_x: 0.5,
        cursor_y: 1.0,
        cursor_z: 0.5,
        inside: false,
        world_border_hit: false,
        sequence: VarInt(2),
    }
}

fn chat(message: &str) -> ServerboundChat {
    ServerboundChat {
        message: message.to_owned(),
        timestamp: 0,
        salt: 0,
        signature: None,
        last_seen: LastSeenUpdate {
            offset: VarInt(0),
            acknowledged: [0; 3],
            checksum: 0,
        },
    }
}

/// The bot does something, and the plugin says it heard of it.
async fn heard<P: ferrite_protocol::Packet>(
    console: &Console,
    bot: &mut Bot,
    packet: P,
    event: &str,
) {
    let from = console.logs.lock().unwrap().len();
    bot.send(&packet).await;
    bot.during(console.wait_from(from, &format!("heard {event}.")))
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_cancel_and_change_what_players_do() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    says!("gamerule spawn_mobs false", "spawn_mobs");
    says!("check listen", "check listen: ok");
    // The bot has just come in, and nothing can hurt or move it yet.
    bot.during(tokio::time::sleep(Duration::from_secs(4))).await;
    let hold =
        |item: &str| format!("item replace entity Bot weapon.mainhand with minecraft:{item}");

    // Dropping: kept, changed, let through.
    for (item, event, on_the_ground) in [
        ("dirt", "PlayerDropItemEvent DIRT 1", None),
        (
            "stone",
            "PlayerDropItemEvent STONE 1",
            Some("diamond\",count:2"),
        ),
        ("apple", "PlayerDropItemEvent APPLE 1", Some("apple\"")),
    ] {
        says!("kill @e[type=item]", "");
        says!(&hold(item), "Replaced");
        heard(&console, &mut bot, action(5, [0; 3]), event).await;
        match on_the_ground {
            Some(item) => says!(
                &format!("execute if entity @e[type=item,nbt={{Item:{{id:\"minecraft:{item}}}}}]"),
                "Test passed"
            ),
            None => {
                says!("execute if entity @e[type=item]", "Test failed");
                says!(
                    "execute if items entity Bot weapon.mainhand minecraft:dirt",
                    "Test passed"
                )
            }
        };
    }

    // Swapping hands, with another item in place of the empty one.
    says!(&hold("stick"), "Replaced");
    heard(
        &console,
        &mut bot,
        action(7, [0; 3]),
        "PlayerSwapHandItemsEvent AIR STICK",
    )
    .await;
    says!(
        "execute if items entity Bot weapon.offhand minecraft:shield",
        "Test passed"
    );

    // The hotbar: slot 8 is refused.
    heard(
        &console,
        &mut bot,
        SetHeldItem { slot: 3 },
        "PlayerItemHeldEvent 0 3",
    )
    .await;
    heard(
        &console,
        &mut bot,
        SetHeldItem { slot: 8 },
        "PlayerItemHeldEvent 3 8",
    )
    .await;
    says!(
        "execute if entity @a[nbt={SelectedItemSlot:3}]",
        "Test passed"
    );
    heard(
        &console,
        &mut bot,
        SetHeldItem { slot: 0 },
        "PlayerItemHeldEvent 3 0",
    )
    .await;

    // Breaking: refused, without items, with other items.
    for (block, event, left) in [
        (
            "slime_block",
            "BlockBreakEvent SLIME_BLOCK 0",
            "slime_block",
        ),
        ("honey_block", "BlockBreakEvent HONEY_BLOCK 0", "air"),
        (
            "redstone_wire",
            "BlockDropItemEvent REDSTONE_WIRE REDSTONE 1",
            "air",
        ),
    ] {
        says!("kill @e[type=item]", "");
        says!(
            &format!("setblock 8 101 10 minecraft:{block}"),
            "Changed the block"
        );
        heard(&console, &mut bot, action(0, [8, 101, 10]), event).await;
        says!(
            &format!("execute if block 8 101 10 minecraft:{left}"),
            "Test passed"
        );
        if block == "redstone_wire" {
            says!(
                "execute if entity @e[type=item,nbt={Item:{id:\"minecraft:gold_nugget\",count:5}}]",
                "Test passed"
            );
        } else {
            says!("execute if entity @e[type=item]", "Test failed");
        }
    }
    says!("setblock 8 101 10 minecraft:air", "");

    // Placing, and a lever nobody may pull.
    says!(&hold("sponge 5"), "Replaced");
    heard(
        &console,
        &mut bot,
        use_on([9, 100, 9]),
        "BlockPlaceEvent SPONGE AIR",
    )
    .await;
    says!("execute if block 9 101 9 minecraft:air", "Test passed");
    says!(&hold("dirt 5"), "Replaced");
    heard(
        &console,
        &mut bot,
        use_on([9, 100, 9]),
        "BlockPlaceEvent DIRT AIR",
    )
    .await;
    says!("execute if block 9 101 9 minecraft:dirt", "Test passed");
    says!(&hold("air"), "Replaced");
    says!(
        "setblock 7 101 9 minecraft:lever[face=floor]",
        "Changed the block"
    );
    heard(
        &console,
        &mut bot,
        use_on([7, 101, 9]),
        "PlayerInteractEvent RIGHT_CLICK_BLOCK LEVER AIR",
    )
    .await;
    says!(
        "execute if block 7 101 9 minecraft:lever[powered=false]",
        "Test passed"
    );

    // Moving, up to where the plugin draws the line.
    heard(
        &console,
        &mut bot,
        PlayerInput { flags: 32 },
        "PlayerToggleSneakEvent true",
    )
    .await;
    heard(
        &console,
        &mut bot,
        PlayerInput { flags: 0 },
        "PlayerToggleSneakEvent false",
    )
    .await;
    let step = |x: f64| MovePosition {
        x,
        y: 101.0,
        z: 8.5,
        flags: 1,
    };
    for x in [9.5, 10.5] {
        let event = format!("PlayerMoveEvent {} 101 8", x as i32);
        heard(&console, &mut bot, step(x), &event).await;
    }
    heard(&console, &mut bot, step(11.2), "PlayerMoveEvent 11 101 8").await;
    says!(
        "execute if entity @a[x=10,y=101,z=8,dx=0,dy=0,dz=0]",
        "Test passed"
    );
    says!(
        "tp Bot 8.5 150 8.5",
        "heard PlayerTeleportEvent COMMAND 150."
    );
    says!(
        "execute if entity @a[x=10,y=101,z=8,dx=0,dy=0,dz=0]",
        "Test passed"
    );
    says!(
        "tp Bot 1.5 160 1.5",
        "heard PlayerTeleportEvent COMMAND 160."
    );
    bot.during(tokio::time::sleep(Duration::from_millis(300)))
        .await;
    says!(
        "execute if entity @a[x=8,y=101,z=8,dx=0,dy=0,dz=0]",
        "Test passed"
    );

    // Talking.
    heard(
        &console,
        &mut bot,
        chat("secret plan"),
        "AsyncChatEvent secret plan",
    )
    .await;
    heard(
        &console,
        &mut bot,
        chat("loud words"),
        "AsyncChatEvent loud words",
    )
    .await;
    heard(
        &console,
        &mut bot,
        chat("fancy hat"),
        "AsyncChatEvent fancy hat",
    )
    .await;
    heard(
        &console,
        &mut bot,
        ServerboundChatCommand {
            command: "shortcut".into(),
        },
        "PlayerCommandPreprocessEvent /shortcut",
    )
    .await;
    bot.during(console.wait_from(0, "check shortcut: ok")).await;
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    let saw = |text: &str| bot.seen.iter().any(|packet| packet.contains(text));
    assert!(!saw("secret plan"), "a cancelled message went out");
    assert!(saw("LOUD WORDS"), "a changed message did not go out");
    assert!(saw("[Fan] "), "the format of the plugin is missing");

    says!(
        "gamemode adventure Bot",
        "heard PlayerGameModeChangeEvent ADVENTURE COMMAND."
    );
    says!(
        "gamemode survival Bot",
        "heard PlayerGameModeChangeEvent SURVIVAL COMMAND."
    );

    // Dying with everything kept, and coming back where the plugin says.
    says!(&hold("golden_apple 6"), "Replaced");
    says!("damage Bot 1000", "heard PlayerDeathEvent ");
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    assert!(
        bot.seen
            .iter()
            .any(|packet| packet.contains("The bot is no more")),
        "the death message did not arrive"
    );
    heard(
        &console,
        &mut bot,
        ServerboundClientCommand { action: VarInt(0) },
        "PlayerRespawnEvent false",
    )
    .await;
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    says!(
        "execute if entity @a[x=2,y=101,z=2,dx=0,dy=0,dz=0]",
        "Test passed"
    );
    says!(
        "execute if entity @a[nbt={Inventory:[{id:\"minecraft:golden_apple\",count:6}]}]",
        "Test passed"
    );
}

/// The network id of the one entity of a type, which the bot attacks by.
async fn attack(console: &mut Console, bot: &mut Bot, kind: &str) -> ServerboundAttack {
    let said = bot
        .during(console.run(&format!("check id-{kind}"), &format!("id of {kind}: ")))
        .await;
    let (_, id) = said.rsplit_once(&format!("id of {kind}: ")).unwrap();
    let id: String = id.chars().take_while(char::is_ascii_digit).collect();
    ServerboundAttack {
        entity_id: VarInt(id.parse().unwrap()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_hits_deaths_and_explosions() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    says!("gamerule spawn_mobs false", "spawn_mobs");
    // The player stays hurt until the check below, however slow the machine.
    says!(
        "gamerule natural_health_regeneration false",
        "natural_health_regeneration"
    );
    says!("check combat", "check combat: ok");
    bot.during(tokio::time::sleep(Duration::from_secs(4))).await;

    // A changed and a refused hit.
    for (kind, health) in [("cow", "7.0f"), ("pig", "10.0f")] {
        says!(
            &format!("summon {kind} 8.5 101 10.5 {{NoAI:1b}}"),
            "Summoned"
        );
        let hit = attack(&mut console, &mut bot, kind).await;
        let event = format!(
            "EntityDamageByEntityEvent {} ENTITY_ATTACK PLAYER/PLAYER",
            kind.to_uppercase()
        );
        heard(&console, &mut bot, hit, &event).await;
        // The hit lands once the plugin has answered.
        bot.during(tokio::time::sleep(Duration::from_millis(500)))
            .await;
        says!(
            &format!("data get entity @e[type={kind},limit=1] Health"),
            &format!("data: {health}")
        );
        says!(&format!("kill @e[type={kind}]"), "Killed");
    }

    // Other drops, and a death that does not happen.
    says!("summon sheep 8.5 101 10.5 {NoAI:1b}", "Summoned");
    says!(
        "damage @e[type=sheep,limit=1] 100 minecraft:player_attack by Bot",
        "heard EntityDeathEvent SHEEP WHITE_WOOL Bot."
    );
    says!(
        "execute if entity @e[type=item,nbt={Item:{id:\"minecraft:diamond\",count:3}}]",
        "Test passed"
    );
    says!(
        "execute if entity @e[type=item,nbt={Item:{id:\"minecraft:white_wool\"}}]",
        "Test failed"
    );
    says!("summon chicken 8.5 101 10.5 {NoAI:1b}", "Summoned");
    says!(
        "damage @e[type=chicken,limit=1] 100 minecraft:generic",
        "heard EntityDeathEvent CHICKEN"
    );
    says!(
        "execute if entity @e[type=chicken,nbt={Health:2.0f}]",
        "Test passed"
    );
    says!("kill @e[type=!player]", "Killed");

    // Falling hurts without anybody to blame, and a mob is named when it hits a player.
    says!(
        "summon cow 4.5 112 4.5",
        "heard EntityDamageEvent COW FALL -."
    );
    says!("kill @e[type=!player]", "Killed");
    says!("time set 18000", "");
    says!(
        "summon zombie 8.5 101 9.5",
        "heard EntityDamageByEntityEvent PLAYER ENTITY_ATTACK ZOMBIE/ZOMBIE."
    );
    // The hit lands once the plugin has answered.
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    says!("kill @e[type=!player]", "Killed");
    says!("execute if entity @a[nbt={Health:20.0f}]", "Test failed");

    // The glass stays, and nothing drops. What the mobs before left behind has to go first.
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    says!("kill @e[type=item]", "");
    says!("fill 2 101 2 5 101 5 minecraft:glass", "filled");
    says!("setblock 3 102 3 minecraft:dirt", "Changed the block");
    says!(
        "summon tnt 4.5 102 4.5 {fuse:1}",
        "heard EntityExplodeEvent TNT 1"
    );
    says!("execute if block 3 102 3 minecraft:air", "Test passed");
    says!("execute if block 4 101 4 minecraft:glass", "Test passed");
    says!("execute if entity @e[type=item]", "Test failed");
    says!("check explode", "heard BlockExplodeEvent 1");
    says!("execute if block 4 101 4 minecraft:glass", "Test passed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_what_blocks_do_by_themselves() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    macro_rules! sets {
        ($($block:expr),* $(,)?) => {
            $(says!(&format!("setblock {}", $block), "Changed the block");)*
        };
    }
    says!("gamerule spawn_mobs false", "spawn_mobs");
    says!("gamerule random_tick_speed 0", "random_tick_speed");
    says!("time set 6000", "");
    says!("check nature", "check nature: ok");

    // Over gold a plugin keeps everything as it is, over diamond it makes something else of it.
    sets!(
        "1 100 1 gold_block",
        "1 101 1 oak_leaves[distance=7,persistent=false]",
        "3 101 1 oak_leaves[distance=7,persistent=false]",
        "5 100 1 diamond_block",
        "5 101 1 soul_sand",
        "5 102 1 nether_wart",
        "7 100 1 gold_block",
        "7 101 1 soul_sand",
        "7 102 1 nether_wart",
        "9 101 1 grass_block",
        "9 102 1 stone",
        "12 101 1 grass_block",
        "13 101 1 dirt",
    );
    let from = console.mark();
    says!("gamerule random_tick_speed 1000", "random_tick_speed");
    for event in [
        "LeavesDecayEvent OAK_LEAVES.",
        "BlockGrowEvent NETHER_WART NETHER_WART.",
        "BlockFadeEvent GRASS_BLOCK DIRT.",
        "BlockSpreadEvent GRASS_BLOCK GRASS_BLOCK.",
    ] {
        bot.during(console.wait_from(from, &format!("heard {event}")))
            .await;
    }
    bot.during(tokio::time::sleep(Duration::from_secs(3))).await;
    says!("gamerule random_tick_speed 0", "random_tick_speed");
    for block in [
        "1 101 1 oak_leaves",
        "3 101 1 air",
        "5 102 1 emerald_block",
        "7 102 1 nether_wart[age=0]",
        "9 101 1 dirt",
        "13 101 1 grass_block",
    ] {
        says!(&format!("execute if block {block}"), "Test passed");
    }

    // Lava and water, and water that may flow to one side only.
    sets!("1 100 5 diamond_block", "1 101 5 lava");
    says!(
        "setblock 2 101 5 water",
        "heard BlockFormEvent LAVA OBSIDIAN."
    );
    says!("execute if block 1 101 5 emerald_block", "Test passed");
    says!("setblock 2 101 5 air", "Changed the block");
    sets!("7 100 8 gold_block");
    says!(
        "setblock 8 101 8 water",
        "heard BlockFromToEvent WATER EAST."
    );
    says!("execute if block 9 101 8 water", "Test passed");
    says!("execute if block 7 101 8 air", "Test passed");
    says!("setblock 8 101 8 air", "Changed the block");
    bot.during(tokio::time::sleep(Duration::from_secs(4))).await;

    // Pistons.
    sets!(
        "1 101 14 sticky_piston[facing=east]",
        "2 101 14 dirt",
        "1 100 12 gold_block",
        "1 101 12 piston[facing=east]",
        "2 101 12 dirt",
    );
    for (command, event, block) in [
        (
            "setblock 1 102 14 redstone_block",
            "BlockPistonExtendEvent true EAST 1.",
            "3 101 14 dirt",
        ),
        (
            "setblock 1 102 14 air",
            "BlockPistonRetractEvent true WEST 1.",
            "2 101 14 dirt",
        ),
        (
            "setblock 1 102 12 redstone_block",
            "BlockPistonExtendEvent false EAST 1.",
            "2 101 12 dirt",
        ),
    ] {
        says!(command, &format!("heard {event}"));
        bot.during(tokio::time::sleep(Duration::from_millis(500)))
            .await;
        says!(&format!("execute if block {block}"), "Test passed");
    }

    // Dispensers.
    for (x, floor) in [(6, "gold_block"), (9, "diamond_block")] {
        let item = "{Items:[{Slot:0b,id:\"minecraft:stone\",count:1}]}";
        sets!(
            format!("{x} 100 14 {floor}"),
            format!("{x} 101 14 dispenser[facing=up]{item}"),
        );
        says!(
            &format!("setblock {} 101 14 redstone_block", x + 1),
            "heard BlockDispenseEvent STONE."
        );
    }
    let item = |item: &str| format!("execute if entity @e[type=item,nbt={{Item:{{{item}}}}}]");
    says!(&item("id:\"minecraft:emerald\",count:2"), "Test passed");
    says!(&item("id:\"minecraft:stone\""), "Test failed");
    says!(
        "execute if block 6 101 14 dispenser{Items:[{id:\"minecraft:stone\"}]}",
        "Test passed"
    );

    says!(
        "item replace entity @a weapon.mainhand with flint_and_steel",
        "Replaced"
    );
    // Fire that spreads but burns nothing.
    sets!(
        "10 101 10 white_wool",
        "11 102 10 white_wool",
        "9 102 10 white_wool",
        "10 104 10 white_wool"
    );
    // Whether it spreads is up to chance, so give it many tries.
    says!("tick rate 200", "200");
    let from = console.mark();
    let lights = "BlockIgniteEvent FLINT_AND_STEEL Bot";
    heard(&console, &mut bot, use_on([10, 101, 10]), lights).await;
    says!("execute if block 10 102 10 fire", "Test passed");
    for event in [
        "BlockIgniteEvent SPREAD -.",
        "BlockBurnEvent WHITE_WOOL FIRE.",
    ] {
        bot.during(console.wait_from(from, &format!("heard {event}")))
            .await;
    }
    says!("execute if block 10 101 10 white_wool", "Test passed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_what_entities_do() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    let item = |item: &str| format!("execute if entity @e[type=item,nbt={{Item:{{{item}}}}}]");
    says!("gamerule spawn_mobs false", "spawn_mobs");
    says!("time set 18000", "");
    says!("check motion", "check motion: ok");

    // Items that break out of a block: one becomes another, one does not come at all.
    for (block, item) in [("chest", "CHEST"), ("cobblestone", "COBBLESTONE")] {
        says!(&format!("setblock 2 102 2 {block}"), "Changed the block");
        says!(
            "setblock 2 102 2 air destroy",
            &format!("heard ItemSpawnEvent {item}.")
        );
    }
    says!(&item("id:\"minecraft:diamond\",count:5"), "Test passed");
    says!(&item("id:\"minecraft:cobblestone\""), "Test failed");
    says!("kill @e[type=item]", "Killed");

    // Picking up.
    says!(
        "summon item 8.5 101 8.5 {Item:{id:\"minecraft:dirt\",count:3}}",
        "heard EntityPickupItemEvent PLAYER DIRT 0."
    );
    says!(&item("id:\"minecraft:dirt\",count:3"), "Test passed");
    says!("kill @e[type=item]", "Killed");
    says!(
        "summon item 8.5 101 8.5 {Item:{id:\"minecraft:clay\",count:3}}",
        "heard EntityPickupItemEvent PLAYER CLAY 0."
    );
    says!(&item("id:\"minecraft:clay\""), "Test failed");
    says!("clear @a clay", "Removed 3");

    // Thrown things.
    let throw = |yaw: f32, pitch: f32| ServerboundUseItem {
        hand: VarInt(0),
        sequence: VarInt(3),
        yaw,
        pitch,
    };
    for (thing, event) in [
        ("egg", "ProjectileLaunchEvent EGG PLAYER"),
        ("snowball", "ProjectileLaunchEvent SNOWBALL PLAYER"),
    ] {
        says!(
            &format!("item replace entity @a weapon.mainhand with {thing} 4"),
            "Replaced"
        );
        heard(&console, &mut bot, throw(0.0, 0.0), event).await;
    }
    says!("execute if entity @e[type=egg]", "Test failed");
    bot.during(tokio::time::sleep(Duration::from_secs(1))).await;
    bot.send(&MoveRotation {
        yaw: 0.0,
        pitch: 90.0,
        flags: 1,
    })
    .await;
    let hits = "ProjectileHitEvent SNOWBALL - STONE/UP";
    heard(&console, &mut bot, throw(0.0, 90.0), hits).await;

    // An arrow flies through the pig and hits the cow behind it.
    says!("summon pig 2.5 101 4.5 {NoAI:1b}", "Summoned");
    says!("summon cow 4.5 101 4.5 {NoAI:1b}", "Summoned");
    let from = console.mark();
    says!(
        "summon arrow 0.5 101.5 4.5 {Motion:[1.5d,0.0d,0.0d]}",
        "Summoned"
    );
    for event in [
        "ProjectileHitEvent ARROW PIG -.",
        "ProjectileHitEvent ARROW COW -.",
    ] {
        bot.during(console.wait_from(from, &format!("heard {event}")))
            .await;
    }
    says!(
        "execute if entity @e[type=pig,nbt={Health:10.0f}]",
        "Test passed"
    );
    // The event comes before the harm it announces.
    let mut unhurt = true;
    for _ in 0..40 {
        let said = says!("execute if entity @e[type=cow,nbt={Health:10.0f}]", "Test ");
        unhurt = said.contains("Test passed");
        if !unhurt {
            break;
        }
    }
    assert!(!unhurt, "the arrow does not hurt the cow");

    // A potion that only one of them gets.
    says!(
        "summon splash_potion 3.5 103 4.5 {Item:{id:\"minecraft:splash_potion\",count:1,components:{\"minecraft:potion_contents\":{potion:\"minecraft:poison\"}}}}",
        "heard PotionSplashEvent COW,PIG 1."
    );
    says!(
        "execute if entity @e[type=pig,nbt={active_effects:[{id:\"minecraft:poison\"}]}]",
        "Test passed"
    );
    says!(
        "execute if entity @e[type=cow,nbt={active_effects:[{id:\"minecraft:poison\"}]}]",
        "Test failed"
    );
    says!("kill @e[type=!player]", "Killed");

    // Targets. The husk stands beside the player and leaves them alone.
    says!(
        "summon husk 8.5 101 9.5",
        "heard EntityTargetLivingEntityEvent HUSK PLAYER CLOSEST_PLAYER."
    );
    bot.during(tokio::time::sleep(Duration::from_secs(3))).await;
    says!("execute if entity @a[nbt={Health:20.0f}]", "Test passed");
    says!("kill @e[type=!player]", "Killed");
    says!(
        "summon skeleton 8.5 101 14.5",
        "heard EntityShootBowEvent SKELETON BOW ARROW."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_who_comes_and_what_they_read() {
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    let shown = |text: &String| text.contains("teammsg") && text.contains("check");
    assert!(bot.seen.iter().any(shown), "the plugin's command is shown");
    says!("check sessions", "check sessions: ok");
    says!("whitelist add Late", "Added");
    says!("whitelist on", "now turned on");

    // Who is not let in reads why.
    for (name, why) in [
        ("Stranger", "Nobody knows you"),
        ("Unlisted", "multiplayer.disconnect.not_whitelisted"),
        ("Late", "Too late"),
    ] {
        bot.during(async {
            let mut other = Bot::join(console.addr, name).await;
            other.until_reads(why).await;
        })
        .await;
    }
    for refused in ["Look, ", "Gone is "] {
        assert!(!bot.seen.iter().any(|text| text.contains(refused)));
    }

    // A plugin lets this one in despite the whitelist, and says it its own way.
    let from = console.mark();
    let mut guest = bot
        .during(async {
            let mut guest = Bot::join(console.addr, "Guest").await;
            let commands = guest.until_reads("teammsg").await;
            assert!(!commands.contains("check"), "a hidden command was sent");
            guest.send(&PlayerLoaded).await;
            guest
        })
        .await;
    bot.during(guest.during(tokio::time::sleep(Duration::from_millis(500))))
        .await;
    assert!(bot.seen.iter().any(|text| text.contains("Look, Guest")));
    assert!(!bot.seen.iter().any(|text| text.contains("player.joined")));
    console
        .wait_from(
            from,
            "heard AsyncPlayerPreLoginEvent Guest 127.0.0.1 false.",
        )
        .await;
    console
        .wait_from(from, "heard PlayerLoginEvent Guest KICK_WHITELIST.")
        .await;
    console
        .wait_from(from, "heard PlayerJoinEvent Guest localhost.")
        .await;

    // Completing the arguments of a plugin's command.
    for (typed, found) in [("/check a b", "two-2"), ("/check fast", "faster")] {
        guest
            .send(&ServerboundCommandSuggestion {
                id: VarInt(5),
                command: typed.to_owned(),
            })
            .await;
        let answer = bot.during(guest.until_reads(found)).await;
        assert_eq!(answer.contains("one-Guest"), found == "two-2");
    }
    guest
        .send(&ServerboundCommandSuggestion {
            id: VarInt(77),
            command: "/check none".to_owned(),
        })
        .await;
    bot.during(guest.during(tokio::time::sleep(Duration::from_secs(1))))
        .await;
    assert!(!guest.seen.iter().any(|text| text.contains("one-Guest")));

    guest
        .send(&ServerboundCustomPayload {
            channel: "minecraft:register".to_owned(),
            data: ferrite_protocol::codec::RestBytes(b"some:one\0some:two".to_vec()),
        })
        .await;
    let heard = "heard PlayerRegisterChannelEvent some:two 2.";
    bot.during(guest.during(console.wait_from(from, heard)))
        .await;

    macro_rules! both {
        ($command:expr, $answer:expr) => {
            bot.during(guest.during(console.run($command, $answer)))
                .await
        };
    }
    both!(
        "execute in minecraft:the_nether run tp Guest 0 120 0",
        "heard PlayerChangedWorldEvent world world_nether."
    );
    both!("weather rain", "heard WeatherChangeEvent world true.");
    both!("check dry", "check dry: ok");

    both!(
        "kick Guest Not really",
        "heard PlayerKickEvent Guest Not really KICKED."
    );
    both!("execute if entity Guest", "Test passed");
    let from = console.mark();
    says!(
        "check kick",
        "heard PlayerKickEvent Guest Out with you PLUGIN."
    );
    bot.during(guest.until_reads("Changed: Out with you")).await;
    bot.during(console.wait_from(from, "heard PlayerQuitEvent Guest KICKED."))
        .await;
    bot.during(tokio::time::sleep(Duration::from_millis(500)))
        .await;
    assert!(bot.seen.iter().any(|text| text.contains("Gone is Guest")));
}

/// What a client sends when the player clicks into the open window.
fn click(bot: &Bot, slot: i16, button: i8, input: i32) -> ContainerClick<ferrite_item::HashedSlot> {
    ContainerClick {
        window: VarInt(bot.window.0),
        state: VarInt(0),
        slot,
        button,
        input: VarInt(input),
        changed: Vec::new(),
        carried: None,
    }
}

/// The name an item was given, as text.
fn is(item: &ferrite_item::ItemStack, kind: &str, count: i32, name: Option<&str>) -> bool {
    let given = item
        .components
        .get(ferrite_item::component_ids::CUSTOM_NAME);
    item.name() == Some(&format!("minecraft:{kind}"))
        && item.count == count
        && match name {
            Some(name) => format!("{given:?}").contains(name),
            None => given.is_none(),
        }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_add_and_remove_recipes() {
    const PICKUP: i32 = 0;
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    macro_rules! clicks {
        ($slot:expr, $button:expr) => {{
            let packet = click(&bot, $slot, $button, PICKUP);
            bot.send(&packet).await;
        }};
    }
    says!("check recipes-vanilla", "check recipes-vanilla: ok");
    says!("check recipes-add", "check recipes-add: ok");
    says!("recipe take Bot worldfixture:relic", "Took 1");
    // Data packs that are read again leave them alone.
    says!("reload", "Reloading");
    bot.during(tokio::time::sleep(Duration::from_secs(3))).await;
    says!("check recipes-kept", "check recipes-kept: ok");

    // A player crafts with the right item, and not with one that only looks like it.
    says!(
        "item replace entity Bot hotbar.0 with minecraft:stick[custom_name=\"Rune\"]",
        "Replaced"
    );
    says!(
        "item replace entity Bot hotbar.1 with minecraft:stone 2",
        "Replaced"
    );
    says!(
        "item replace entity Bot hotbar.2 with minecraft:stick",
        "Replaced"
    );
    says!("check workbench", "check workbench: ok");
    bot.until_shows("the crafting table", |bot| bot.shown.len() == 46)
        .await;
    clicks!(38, 0);
    clicks!(6, 1);
    clicks!(38, 0);
    clicks!(39, 0);
    clicks!(5, 0);
    bot.until_shows("the plain stick", |bot| is(&bot.shown[5], "stick", 1, None))
        .await;
    assert!(bot.shown[0].is_empty(), "{:?}", bot.shown[0]);
    clicks!(37, 0);
    clicks!(5, 0);
    bot.until_shows("the relic", |bot| {
        is(&bot.shown[0], "nether_star", 1, Some("Relic"))
    })
    .await;
    clicks!(39, 0);
    clicks!(0, 0);
    bot.until_shows("the crafted relic", |bot| {
        is(&bot.cursor, "nether_star", 1, Some("Relic")) && bot.shown[5].is_empty()
    })
    .await;

    says!(
        "setblock 3 101 3 minecraft:furnace{Items:[{Slot:0b,id:\"minecraft:dirt\",count:1},{Slot:1b,id:\"minecraft:coal\",count:1}]}",
        "Changed the block"
    );
    bot.during(tokio::time::sleep(Duration::from_secs(2))).await;
    says!(
        "execute if items block 3 101 3 container.2 minecraft:gold_nugget[count=3]",
        "Test passed"
    );
    says!("check recipes-reset", "check recipes-reset: ok");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_show_windows_and_decide_about_clicks() {
    const PICKUP: i32 = 0;
    const SHIFT: i32 = 1;
    const DRAG: i32 = 5;
    let dir = tempfile::tempdir().unwrap();
    let (mut console, mut bot) = with_bot(dir.path()).await;
    macro_rules! says {
        ($command:expr, $answer:expr) => {
            bot.during(console.run($command, $answer)).await
        };
    }
    // Clicks, and the plugin hears `$event`.
    macro_rules! clicks {
        ($slot:expr, $button:expr, $input:expr, $event:expr) => {{
            let packet = click(&bot, $slot, $button, $input);
            heard(&console, &mut bot, packet, $event).await;
        }};
    }
    macro_rules! drags {
        ($slots:expr, $event:expr) => {{
            let start = click(&bot, -999, 0, DRAG);
            bot.send(&start).await;
            for slot in $slots {
                let over = click(&bot, slot, 1, DRAG);
                bot.send(&over).await;
            }
            let end = click(&bot, -999, 2, DRAG);
            heard(&console, &mut bot, end, $event).await;
        }};
    }
    macro_rules! closes {
        ($event:expr) => {{
            let close = ServerboundContainerClose {
                window: VarInt(bot.window.0),
            };
            heard(&console, &mut bot, close, $event).await;
            bot.window = (0, 0);
            bot.shown.clear();
        }};
    }
    says!("gamerule spawn_mobs false", "spawn_mobs");
    says!("check windows", "check windows: ok");
    bot.during(tokio::time::sleep(Duration::from_secs(4))).await;

    // A window with named items, which the player can only change where the plugin lets them.
    says!("check shop", "check shop: ok");
    bot.until_shows("the shop", |bot| {
        bot.shown.len() == 63
            && is(&bot.shown[0], "diamond", 5, None)
            && is(&bot.shown[11], "barrier", 1, Some("Not for sale"))
    })
    .await;
    assert!(bot.seen.iter().any(|packet| packet.contains("The Shop")));
    clicks!(
        11,
        0,
        PICKUP,
        "InventoryClickEvent CHEST 11 11 CONTAINER LEFT PICKUP_ALL 1xNot_for_sale -"
    );
    clicks!(
        0,
        1,
        PICKUP,
        "InventoryClickEvent CHEST 0 0 CONTAINER RIGHT PICKUP_HALF 5xDIAMOND -"
    );
    bot.until_shows("half of the diamonds", |bot| {
        is(&bot.cursor, "diamond", 3, None)
            && is(&bot.shown[0], "diamond", 2, None)
            && is(&bot.shown[11], "barrier", 1, Some("Not for sale"))
    })
    .await;
    drags!([1, 2, 3], "InventoryDragEvent EVEN 3 3xDIAMOND -");
    bot.until_shows("one diamond each", |bot| {
        bot.cursor.is_empty() && (1..4).all(|slot| is(&bot.shown[slot], "diamond", 1, None))
    })
    .await;
    clicks!(
        0,
        0,
        PICKUP,
        "InventoryClickEvent CHEST 0 0 CONTAINER LEFT PICKUP_ALL 2xDIAMOND -"
    );
    drags!([7, 8], "InventoryDragEvent EVEN 2 2xDIAMOND -");
    clicks!(
        0,
        0,
        PICKUP,
        "InventoryClickEvent CHEST 0 0 CONTAINER LEFT PLACE_ALL - 2xDIAMOND"
    );
    clicks!(
        1,
        0,
        SHIFT,
        "InventoryClickEvent CHEST 1 1 CONTAINER SHIFT_LEFT MOVE_TO_OTHER_INVENTORY 1xDIAMOND -"
    );
    bot.until_shows("the moved diamond", |bot| {
        bot.shown[1].is_empty()
            && is(&bot.shown[0], "diamond", 2, None)
            && bot.shown[7].is_empty()
            && bot.shown[8].is_empty()
            && bot.shown[27..]
                .iter()
                .any(|item| is(item, "diamond", 1, None))
    })
    .await;

    // The plugin changes the window and the cursor itself, in the click and later.
    clicks!(
        12,
        0,
        PICKUP,
        "InventoryClickEvent CHEST 12 12 CONTAINER LEFT NOTHING - -"
    );
    bot.until_shows("the bought emerald", |bot| {
        is(&bot.shown[13], "emerald", 1, None) && is(&bot.cursor, "apple", 1, None)
    })
    .await;
    says!("check shop-later", "check shop-later: ok");
    bot.until_shows("the restocked clocks", |bot| {
        is(&bot.shown[20], "clock", 3, Some("Restocked")) && is(&bot.cursor, "apple", 1, None)
    })
    .await;
    bot.until_shows("the new title", |bot| {
        bot.seen
            .iter()
            .any(|packet| packet.contains("Closing soon"))
    })
    .await;
    clicks!(26, 0, PICKUP, "InventoryCloseEvent CHEST PLUGIN 2xDIAMOND");
    bot.until_shows("no window", |bot| bot.window.0 == 0).await;
    says!("check shop-closed", "check shop-closed: ok");
    says!(
        "execute if items entity Bot container.* minecraft:apple",
        "Test passed"
    );

    // Why a window closes.
    says!("check shop", "check shop: ok");
    bot.until_shows("the shop again", |bot| bot.shown.len() == 63)
        .await;
    closes!("InventoryCloseEvent CHEST PLAYER 5xDIAMOND");
    says!("check shop", "check shop: ok");
    bot.until_shows("the shop once more", |bot| bot.shown.len() == 63)
        .await;

    // A crafting table that crafts, with a result the plugin changes and once refuses.
    says!(
        "item replace entity Bot hotbar.0 with minecraft:oak_planks 2",
        "Replaced"
    );
    let from = console.mark();
    says!("check workbench", "check workbench: ok");
    console
        .wait_from(from, "heard InventoryCloseEvent CHEST OPEN_NEW 5xDIAMOND.")
        .await;
    bot.until_shows("the crafting table", |bot| bot.shown.len() == 46)
        .await;
    clicks!(
        37,
        0,
        PICKUP,
        "InventoryClickEvent WORKBENCH 37 0 QUICKBAR LEFT PICKUP_ALL 2xOAK_PLANKS -"
    );
    clicks!(
        1,
        1,
        PICKUP,
        "InventoryClickEvent WORKBENCH 1 1 CRAFTING RIGHT PLACE_ONE - 2xOAK_PLANKS"
    );
    clicks!(4, 0, PICKUP, "PrepareItemCraftEvent minecraft:stick");
    bot.until_shows("the changed result", |bot| {
        is(&bot.shown[0], "stick", 1, Some("Magic wand"))
    })
    .await;
    clicks!(
        0,
        1,
        PICKUP,
        "CraftItemEvent recipe minecraft:stick 1xMagic_wand"
    );
    clicks!(
        0,
        0,
        PICKUP,
        "CraftItemEvent recipe minecraft:stick 1xMagic_wand"
    );
    bot.until_shows("the crafted wand", |bot| {
        is(&bot.cursor, "stick", 1, Some("Magic wand"))
            && bot.shown[1].is_empty()
            && bot.shown[4].is_empty()
    })
    .await;
    closes!("InventoryCloseEvent WORKBENCH PLAYER -");

    // An anvil whose result the plugin names.
    says!("experience add Bot 5 levels", "Gave 5");
    says!("check anvil", "check anvil: ok");
    bot.until_shows("the sword in the anvil", |bot| {
        bot.shown.len() == 39 && is(&bot.shown[0], "iron_sword", 1, None)
    })
    .await;
    heard(
        &console,
        &mut bot,
        RenameItem {
            name: "Edge".to_owned(),
        },
        "PrepareAnvilEvent Edge 1xEdge",
    )
    .await;
    bot.until_shows("the forged sword", |bot| {
        is(&bot.shown[2], "iron_sword", 1, Some("Forged Edge"))
    })
    .await;
    clicks!(
        2,
        0,
        PICKUP,
        "InventoryClickEvent ANVIL 2 2 RESULT LEFT PICKUP_ALL 1xForged_Edge -"
    );
    bot.until_shows("the taken sword", |bot| {
        is(&bot.cursor, "iron_sword", 1, Some("Forged Edge")) && bot.shown[0].is_empty()
    })
    .await;
    closes!("InventoryCloseEvent ANVIL PLAYER -");

    // The player's ender chest.
    says!("check ender", "check ender: ok");
    bot.until_shows("the ender chest", |bot| {
        bot.shown.len() == 63 && is(&bot.shown[0], "blaze_rod", 7, None)
    })
    .await;
    clicks!(
        0,
        0,
        SHIFT,
        "InventoryClickEvent ENDER_CHEST 0 0 CONTAINER SHIFT_LEFT MOVE_TO_OTHER_INVENTORY 7xBLAZE_ROD -"
    );
    closes!("InventoryCloseEvent ENDER_CHEST PLAYER -");
    says!("check ender-left", "check ender-left: ok");

    // Blocks of the world: one is refused, one gets another title.
    says!("setblock 7 101 9 minecraft:hopper", "Changed the block");
    says!("setblock 9 101 9 minecraft:chest", "Changed the block");
    says!(
        "item replace block 9 101 9 container.4 with minecraft:bread 2",
        "Replaced"
    );
    heard(
        &console,
        &mut bot,
        use_on([7, 101, 9]),
        "InventoryOpenEvent HOPPER Item Hopper",
    )
    .await;
    heard(
        &console,
        &mut bot,
        use_on([9, 101, 9]),
        "InventoryOpenEvent CHEST Chest",
    )
    .await;
    bot.until_shows("the chest", |bot| {
        bot.shown.len() == 63 && is(&bot.shown[4], "bread", 2, None)
    })
    .await;
    assert!(bot.seen.iter().any(|packet| packet.contains("Bread chest")));
    says!("check chest", "check chest: ok");
    bot.until_shows("the cookies", |bot| is(&bot.shown[5], "cookie", 8, None))
        .await;
    says!(
        "execute if items block 9 101 9 container.5 minecraft:cookie",
        "Test passed"
    );
    let from = console.mark();
    says!("check close", "check close: ok");
    bot.during(console.wait_from(from, "heard InventoryCloseEvent CHEST PLUGIN -."))
        .await;
    bot.until_shows("no window", |bot| bot.window.0 == 0).await;
}

/// A server with the listeners of the plugin, and a player in it.
struct Scene {
    console: Console,
    bot: Bot,
}

impl Scene {
    async fn new(dir: &std::path::Path) -> Self {
        let (console, bot) = with_bot(dir).await;
        let mut scene = Self { console, bot };
        scene.says("gamerule spawn_mobs false", "spawn_mobs").await;
        scene.says("check things", "check things: ok").await;
        scene
    }

    async fn says(&mut self, command: &str, answer: &str) -> String {
        let said = Box::pin(self.console.run(command, answer));
        self.bot.during(said).await
    }

    async fn gives(&mut self, item: &str) {
        let command = format!("item replace entity Bot weapon.mainhand with {item}");
        self.says(&command, "Replaced").await;
    }

    async fn passes(&mut self, condition: &str) {
        self.says(&format!("execute if {condition}"), "Test passed")
            .await;
    }

    /// The same for something that takes the server a few ticks.
    async fn turns(&mut self, condition: &str) {
        for _ in 0..40 {
            let said = self.says(&format!("execute if {condition}"), "Test ").await;
            if said.contains("Test passed") {
                return;
            }
        }
        panic!("never came true: {condition}");
    }

    async fn fails(&mut self, condition: &str) {
        self.says(&format!("execute if {condition}"), "Test failed")
            .await;
    }

    /// The bot does something, and the plugin says it heard of it.
    async fn hears<P: ferrite_protocol::Packet>(&mut self, packet: P, event: &str) {
        heard(&self.console, &mut self.bot, packet, event).await;
    }

    async fn id_of(&mut self, kind: &str) -> VarInt {
        let start = format!("id of {kind}: ");
        let said = self.says("check ids", &start).await;
        let (_, id) = said.rsplit_once(&start).unwrap();
        let id: String = id.chars().take_while(char::is_ascii_digit).collect();
        VarInt(id.parse().unwrap())
    }

    /// A click with the main hand on an entity.
    async fn click_on(&mut self, kind: &str) -> ServerboundInteract {
        ServerboundInteract {
            entity_id: self.id_of(kind).await,
            hand: VarInt(0),
            location: ferrite_protocol::types::LpVec3::ZERO,
            using_secondary_action: false,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_plates_and_hoppers() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    scene.says("check refuse", "check refuse: ok").await;

    // Plates, which go down for a player and a pig unless a plugin minds.
    scene
        .says(
            "setblock 8 101 8 stone_pressure_plate",
            "heard PlayerInteractEvent PHYSICAL STONE_PRESSURE_PLATE.",
        )
        .await;
    scene
        .passes("block 8 101 8 stone_pressure_plate[powered=false]")
        .await;
    scene
        .says("setblock 2 101 2 stone_pressure_plate", "Changed the block")
        .await;
    scene
        .says(
            "summon pig 2.5 101 2.5 {NoAI:1b}",
            "heard EntityInteractEvent PIG STONE_PRESSURE_PLATE.",
        )
        .await;
    scene
        .passes("block 2 101 2 stone_pressure_plate[powered=false]")
        .await;
    scene.says("check allow", "check allow: ok").await;
    scene
        .passes("block 8 101 8 stone_pressure_plate[powered=true]")
        .await;
    scene
        .passes("block 2 101 2 stone_pressure_plate[powered=true]")
        .await;
    scene.says("fill 0 101 0 15 101 15 air", "filled").await;
    scene.says("kill @e[type=pig]", "Killed").await;

    // Hoppers between two chests: kept, changed and let through.
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says("setblock 1 101 1 chest", "Changed the block")
        .await;
    scene
        .says("setblock 1 102 1 hopper", "Changed the block")
        .await;
    scene
        .says(
            "setblock 1 103 1 chest{Items:[{Slot:0b,id:\"minecraft:dirt\",count:2}]}",
            "heard InventoryMoveItemEvent CHEST HOPPER DIRT HOPPER.",
        )
        .await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(2)))
        .await;
    scene
        .passes("items block 1 103 1 container.0 dirt[count=2]")
        .await;
    scene
        .says(
            "item replace block 1 103 1 container.0 with stone 2",
            "heard InventoryMoveItemEvent CHEST HOPPER STONE HOPPER.",
        )
        .await;
    scene
        .says(
            "check allow",
            "heard InventoryMoveItemEvent HOPPER CHEST DIAMOND HOPPER.",
        )
        .await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(2)))
        .await;
    scene
        .passes("items block 1 101 1 container.0 diamond[count=2]")
        .await;
    scene.fails("items block 1 103 1 container.0 *").await;
    scene
        .says("setblock 1 103 1 air", "Changed the block")
        .await;

    // What lies on a hopper.
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says(
            "summon item 1.5 103 1.5 {Item:{id:\"minecraft:apple\",count:3}}",
            "heard InventoryPickupItemEvent HOPPER APPLE.",
        )
        .await;
    scene.passes("entity @e[type=item]").await;
    scene.says("check allow", "check allow: ok").await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(2)))
        .await;
    scene
        .fails("entity @e[type=item,nbt={Item:{id:\"minecraft:apple\"}}]")
        .await;
    scene.says("fill 1 101 1 1 102 1 air", "filled").await;
    scene.says("kill @e[type=item]", "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_fishing() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // Fishing: the cast, the bite and the catch.
    let using = |yaw: f32, pitch: f32| ServerboundUseItem {
        hand: VarInt(0),
        sequence: VarInt(3),
        yaw,
        pitch,
    };
    scene.says("fill 6 98 9 10 98 14 stone", "filled").await;
    scene.says("fill 6 99 9 10 100 14 water", "filled").await;
    scene.gives("fishing_rod[enchantments={lure:3}]").await;
    scene.says("check refuse", "check refuse: ok").await;
    scene.says("tp Bot 8.5 101 8.5 0 50", "Teleported").await;
    let cast = "PlayerFishEvent FISHING - false";
    scene.hears(using(0.0, 50.0), cast).await;
    scene.fails("entity @e[type=fishing_bobber]").await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(using(0.0, 50.0), cast).await;
    // A fish holds on for one to two seconds (`FishingHook.nibble`). A busy machine can miss one,
    // and the same bobber gets another bite then.
    let bites = "heard PlayerFishEvent BITE - false.";
    let mut caught = false;
    for _ in 0..5 {
        let from = scene.console.mark();
        for _ in 0..1800 {
            let logs = scene.console.logs.lock().unwrap()[from..].to_vec();
            if logs.iter().any(|line| line.contains(bites)) {
                break;
            }
            let moment = tokio::time::sleep(Duration::from_millis(50));
            scene.bot.during(moment).await;
        }
        scene.bot.during(scene.console.wait_from(from, bites)).await;
        scene.says("check refuse", "check refuse: ok").await;
        let from = scene.console.mark();
        scene.bot.send(&using(0.0, 50.0)).await;
        let reeled = scene.console.wait_from(from, "heard PlayerFishEvent ");
        let said = scene.bot.during(reeled).await;
        if said.contains("PlayerFishEvent CAUGHT_FISH + true.") {
            caught = true;
            break;
        }
        scene.says("check allow", "check allow: ok").await;
    }
    assert!(caught, "no bite was reeled in\n{}", scene.console.log());
    scene.passes("entity @e[type=fishing_bobber]").await;
    scene.says("check allow", "check allow: ok").await;
    // The fish may have let go by now.
    let from = scene.console.mark();
    scene.bot.send(&using(0.0, 50.0)).await;
    let reeled = scene.console.wait_from(from, "heard PlayerFishEvent ");
    scene.bot.during(reeled).await;
    scene.turns("entity @a[name=Bot]").await;
    scene.fails("entity @e[type=fishing_bobber]").await;
    scene.says("kill @e[type=!player]", "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_what_hangs_and_stands() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // A painting and an item frame on a wall.
    scene
        .says("setblock 8 102 11 stone", "Changed the block")
        .await;
    let hang = |at: [i32; 3]| UseItemOn {
        face: VarInt(2),
        cursor_z: 0.0,
        ..use_on(at)
    };
    scene.says("check refuse", "check refuse: ok").await;
    scene.gives("item_frame 2").await;
    let placed = "HangingPlaceEvent ITEM_FRAME STONE NORTH";
    scene.hears(hang([8, 102, 11]), placed).await;
    scene.fails("entity @e[type=item_frame]").await;
    scene
        .passes("items entity Bot weapon.mainhand item_frame[count=2]")
        .await;
    scene.gives("painting").await;
    let placed = "HangingPlaceEvent PAINTING STONE NORTH";
    scene.hears(hang([8, 102, 11]), placed).await;
    scene.fails("entity @e[type=painting]").await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(hang([8, 102, 11]), placed).await;
    scene.passes("entity @e[type=painting]").await;
    scene.says("check refuse", "check refuse: ok").await;
    let entity_id = scene.id_of("painting").await;
    scene
        .hears(
            ServerboundAttack { entity_id },
            "HangingBreakByEntityEvent PAINTING ENTITY PLAYER",
        )
        .await;
    scene.passes("entity @e[type=painting]").await;
    scene.says("check allow", "check allow: ok").await;
    scene
        .says(
            "setblock 8 102 11 air",
            "heard HangingBreakEvent PAINTING PHYSICS -.",
        )
        .await;
    scene.fails("entity @e[type=painting]").await;

    // An armor stand and a boat.
    scene.says("check refuse", "check refuse: ok").await;
    scene.gives("armor_stand").await;
    let placed = "EntityPlaceEvent ARMOR_STAND STONE UP";
    scene.hears(use_on([6, 100, 6]), placed).await;
    scene.fails("entity @e[type=armor_stand]").await;
    scene
        .passes("items entity Bot weapon.mainhand armor_stand")
        .await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(use_on([6, 100, 6]), placed).await;
    scene.passes("entity @e[type=armor_stand]").await;
    scene.says("kill @e[type=!player]", "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_vehicles() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // A cart that takes more damage than it was dealt.
    scene.says("check refuse", "check refuse: ok").await;
    scene.gives("air").await;
    scene.says("summon minecart 8.5 101 10.5", "Summoned").await;
    let entity_id = scene.id_of("minecart").await;
    let hit = "VehicleDamageEvent MINECART PLAYER 1.0";
    scene.hears(ServerboundAttack { entity_id }, hit).await;
    scene.passes("entity @e[type=minecart]").await;
    scene.says("check allow", "check allow: ok").await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(1)))
        .await;
    let gone = "VehicleDestroyEvent MINECART PLAYER";
    scene.hears(ServerboundAttack { entity_id }, gone).await;
    scene.fails("entity @e[type=minecart]").await;

    // Riding a pig, and getting off again.
    scene.says("check refuse", "check refuse: ok").await;
    scene.says(
        "summon pig 8.5 101 10.5 {NoAI:1b,equipment:{saddle:{id:\"minecraft:saddle\",count:1}}}",
        "Summoned"
    ).await;
    let click = scene.click_on("pig").await;
    let mounts = "EntityMountEvent PLAYER PIG";
    scene.hears(click, mounts).await;
    let click = scene.click_on("pig").await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(click, "VehicleEnterEvent PIG").await;
    scene.says("check refuse", "check refuse: ok").await;
    let leaves = "EntityDismountEvent PLAYER PIG";
    scene.hears(PlayerInput { flags: 0x20 }, leaves).await;
    scene.bot.send(&PlayerInput { flags: 0 }).await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(PlayerInput { flags: 0x20 }, leaves).await;
    scene.bot.send(&PlayerInput { flags: 0 }).await;
    scene.says("kill @e[type=!player]", "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_chunks_and_portals() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // Chunks and what is in them.
    scene
        .says("forceload add 1600 1600", "heard ChunkLoadEvent 100 100.")
        .await;
    scene
        .says(
            "summon cow 1605 200 1605 {NoAI:1b,NoGravity:1b,PersistenceRequired:1b}",
            "Summoned",
        )
        .await;
    scene
        .says(
            "forceload remove 1600 1600",
            "heard EntitiesUnloadEvent 100 100 [COW].",
        )
        .await;
    scene
        .says(
            "forceload add 1600 1600",
            "heard EntitiesLoadEvent 100 100 [COW].",
        )
        .await;

    // A portal: lit, entered and built on the other side, each refused first.
    scene
        .says("fill 10 100 2 13 104 2 obsidian", "filled")
        .await;
    scene.says("fill 11 101 2 12 103 2 air", "filled").await;
    scene.says("tp Bot 11.5 101 4.5", "Teleported").await;
    scene.gives("flint_and_steel").await;
    scene.says("check refuse", "check refuse: ok").await;
    let lit = "PortalCreateEvent FIRE NORMAL 6 PLAYER";
    scene.hears(use_on([11, 100, 2]), lit).await;
    scene.fails("block 11 101 2 nether_portal").await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(use_on([11, 100, 2]), lit).await;
    scene.passes("block 11 101 2 nether_portal").await;
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says(
            "gamerule players_nether_portal_default_delay 1",
            "players_nether_portal_default_delay",
        )
        .await;
    scene
        .says(
            "tp Bot 11.5 101 2.5",
            "heard PlayerPortalEvent NETHER_PORTAL NETHER 16.",
        )
        .await;
    scene.says("check allow", "check allow: ok").await;
    scene.says("tp Bot 11.5 101 6.5", "Teleported").await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(17)))
        .await;
    let from = scene.console.mark();
    scene.says("tp Bot 11.5 101 2.5", "Teleported").await;
    for event in [
        "PlayerPortalEvent NETHER_PORTAL NETHER 16.",
        "PortalCreateEvent NETHER_PAIR NETHER 6 PLAYER.",
        "PlayerChangedWorldEvent world.",
    ] {
        scene
            .bot
            .during(scene.console.wait_from(from, &format!("heard {event}")))
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_growth_and_golems() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    scene
        .says("gamerule random_tick_speed 0", "random_tick_speed")
        .await;
    scene.says("check refuse", "check refuse: ok").await;

    // Bone meal: refused, let through, with something else in place of what grew.
    scene.says("fill 6 100 6 7 100 6 farmland", "filled").await;
    scene
        .says("setblock 6 101 6 wheat", "Changed the block")
        .await;
    scene
        .says("setblock 7 101 6 carrots", "Changed the block")
        .await;
    scene.gives("bone_meal 5").await;
    let grows = "BlockFertilizeEvent WHEAT Bot 1";
    scene.hears(use_on([6, 101, 6]), grows).await;
    scene.passes("block 6 101 6 wheat[age=0]").await;
    scene
        .passes("items entity Bot weapon.mainhand bone_meal[count=5]")
        .await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(use_on([6, 101, 6]), grows).await;
    scene.fails("block 6 101 6 wheat[age=0]").await;
    let grows = "BlockFertilizeEvent CARROTS Bot 1";
    scene.hears(use_on([7, 101, 6]), grows).await;
    scene.passes("block 7 101 6 glowstone").await;
    scene.says("fill 0 100 0 15 100 15 stone", "filled").await;
    scene.says("fill 0 101 0 15 101 15 air", "filled").await;

    // Two blocks at once.
    scene.gives("oak_door").await;
    let placed = "BlockMultiPlaceEvent OAK_DOOR [101, 102]";
    scene.hears(use_on([6, 100, 6]), placed).await;
    scene.turns("block 6 101 6 oak_door").await;
    scene
        .says("setblock 6 101 6 air", "Changed the block")
        .await;

    // A snow golem leaves no snow, and then some.
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says(
            "summon snow_golem 4.5 101 4.5",
            "heard EntityBlockFormEvent SNOW_GOLEM SNOW.",
        )
        .await;
    scene.fails("block 4 101 4 snow").await;
    scene.gives("shears").await;
    scene
        .says("tp @e[type=snow_golem] 8.5 101 9.5", "Teleported")
        .await;
    let click = scene.click_on("snow_golem").await;
    let shears = "PlayerShearEntityEvent SNOW_GOLEM SHEARS";
    scene.hears(click, shears).await;
    scene
        .passes("entity @e[type=snow_golem,nbt={Pumpkin:1b}]")
        .await;
    let click = scene.click_on("snow_golem").await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(click, shears).await;
    scene
        .fails("entity @e[type=snow_golem,nbt={Pumpkin:1b}]")
        .await;
    scene.says("kill @e[type=!player]", "Killed").await;
    scene.says("fill 0 101 0 15 101 15 air", "").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // A slime that falls apart into a single one, and a piglin that stays what it is at first.
    scene
        .says("summon slime 4.5 101 4.5 {Size:3,NoAI:1b}", "Summoned")
        .await;
    scene
        .says(
            "kill @e[type=slime]",
            "heard EntityTransformEvent SLIME SLIME SPLIT.",
        )
        .await;
    scene
        .says(
            "execute if entity @e[type=slime,name=new]",
            "Test passed. Count: 1",
        )
        .await;
    scene.says("kill @e[type=slime]", "Killed").await;
    scene.says("kill @e[type=!player]", "").await;
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says(
            "summon piglin 4.5 101 4.5 {TimeInOverworld:290}",
            "heard EntityTransformEvent PIGLIN ZOMBIFIED_PIGLIN PIGLIN_ZOMBIFIED.",
        )
        .await;
    scene.passes("entity @e[type=piglin]").await;
    scene.says("kill @e[type=piglin]", "Killed").await;
    scene.says("check allow", "check allow: ok").await;
    scene
        .says(
            "summon piglin 4.5 101 4.5 {TimeInOverworld:290}",
            "heard EntityTransformEvent PIGLIN ZOMBIFIED_PIGLIN PIGLIN_ZOMBIFIED.",
        )
        .await;
    scene
        .passes("entity @e[type=zombified_piglin,name=new]")
        .await;
    scene.says("kill @e[type=!player]", "Killed").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_lost_things_and_clouds() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // Items and arrows that lie around.
    scene.says("check refuse", "check refuse: ok").await;
    let old = "summon item 2.5 101 13.5 {Age:5990s,Item:{id:\"minecraft:clay\",count:1}}";
    scene.says(old, "heard ItemDespawnEvent CLAY.").await;
    scene.passes("entity @e[type=item]").await;
    scene.says("kill @e[type=item]", "Killed").await;
    scene.says("check allow", "check allow: ok").await;
    scene.says(old, "heard ItemDespawnEvent CLAY.").await;
    scene.fails("entity @e[type=item]").await;
    scene.says("check refuse", "check refuse: ok").await;
    scene
        .says(
            "summon arrow 8.5 101.2 9.6 {pickup:1b,item:{id:\"minecraft:arrow\",count:1}}",
            "heard PlayerPickupArrowEvent ARROW ARROW.",
        )
        .await;
    scene.passes("entity @e[type=arrow]").await;
    scene.says("check allow", "check allow: ok").await;
    scene.passes("items entity Bot container.* arrow").await;
    scene.fails("entity @e[type=arrow]").await;

    // A potion that would leave a cloud.
    let potion = "summon lingering_potion 3.5 103 4.5 {Item:{id:\"minecraft:lingering_potion\",count:1,components:{\"minecraft:potion_contents\":{potion:\"minecraft:poison\"}}}}";
    let splash = "heard LingeringPotionSplashEvent LINGERING_POTION AREA_EFFECT_CLOUD.";
    scene.says("check refuse", "check refuse: ok").await;
    scene.says(potion, splash).await;
    scene.fails("entity @e[type=area_effect_cloud]").await;
    scene.says("check allow", "check allow: ok").await;
    scene.says(potion, splash).await;
    scene.passes("entity @e[type=area_effect_cloud]").await;
    scene.says("kill @e[type=!player]", "Killed").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_books_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // Books.
    let book = |title: Option<&str>| ServerboundEditBook {
        slot: VarInt(0),
        pages: vec!["first".into()],
        title: title.map(str::to_owned),
    };
    scene
        .says(
            "item replace entity Bot hotbar.0 with writable_book",
            "Replaced",
        )
        .await;
    scene.says("check refuse", "check refuse: ok").await;
    let edits = "PlayerEditBookEvent 0 0 first false";
    scene.hears(book(None), edits).await;
    scene
        .passes("items entity Bot hotbar.0 writable_book[writable_book_content={pages:[]}]")
        .await;
    scene.says("check allow", "check allow: ok").await;
    scene.hears(book(None), edits).await;
    scene.passes(
        "items entity Bot hotbar.0 writable_book[writable_book_content={pages:[\"first\",\"the end\"]}]"
    ).await;
    let edits = "PlayerEditBookEvent 0 2 first true";
    scene.hears(book(Some("Tales")), edits).await;
    scene.passes("items entity Bot hotbar.0 written_book").await;

    // What the client is set to.
    let from = scene.console.mark();
    scene
        .bot
        .send(&ServerboundClientInfoPlay {
            locale: "ko_kr".into(),
            view_distance: 8,
            chat_mode: VarInt(0),
            chat_colors: true,
            skin_parts: 0x7f,
            main_hand: VarInt(0),
            text_filtering: false,
            allow_listing: true,
            particle_status: VarInt(0),
        })
        .await;
    for event in [
        "PlayerChangedMainHandEvent RIGHT LEFT.",
        "PlayerLocaleChangeEvent en_us ko_kr.",
    ] {
        scene
            .bot
            .during(scene.console.wait_from(from, &format!("heard {event}")))
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_about_commands_and_rescue() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new(dir.path()).await;
    // Commands of the scene.console.
    scene.says("nonsense", "check shortcut: ok").await;
    scene.says("check refuse", "check refuse: ok").await;
    let from = scene.console.mark();
    scene
        .says(
            "forbidden words",
            "heard ServerCommandEvent forbidden words.",
        )
        .await;
    scene.says("check allow", "check allow: ok").await;
    assert!(
        !scene.console.logs.lock().unwrap()[from..]
            .iter()
            .any(|line| line.contains("Unknown")),
        "the command never ran"
    );

    scene
        .says(
            "advancement grant Bot only minecraft:story/root",
            "heard PlayerAdvancementDoneEvent minecraft:story/root.",
        )
        .await;

    // Death passes by, with a totem and without.
    scene.says("clear Bot", "").await;
    scene.gives("totem_of_undying").await;
    scene
        .says(
            "damage Bot 100 minecraft:generic",
            "heard EntityResurrectEvent PLAYER HAND false.",
        )
        .await;
    scene
        .fails("items entity Bot weapon.mainhand totem_of_undying")
        .await;
    scene
        .bot
        .during(tokio::time::sleep(Duration::from_secs(1)))
        .await;
    scene
        .says(
            "damage Bot 100 minecraft:generic",
            "heard EntityResurrectEvent PLAYER null true.",
        )
        .await;
    scene.fails("entity @a[nbt={Health:0.0f}]").await;

    // Someone who comes in somewhere else.
    scene
        .bot
        .during(async {
            let mut other = Bot::join(scene.console.addr, "Other").await;
            other.until_spawned(1).await;
            other
                .during(tokio::time::sleep(Duration::from_secs(1)))
                .await;
            other
                .during(scene.console.run(
                    "execute if entity @a[name=Other,x=3.5,y=101,z=12.5,distance=..1]",
                    "Test passed",
                ))
                .await;
        })
        .await;
}

/// Two parts of the world far enough from each other for a region each.
async fn two_regions(dir: &std::path::Path) -> Scene {
    let mut scene = Scene::new(dir).await;
    scene.says("forceload add 2048 0", "force").await;
    let mut there = false;
    for _ in 0..40 {
        let said = scene.says("execute if loaded 2056 140 8", "Test ").await;
        if said.contains("Test passed") {
            there = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(there, "the far chunk did not load");
    scene
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_run_on_the_regions_of_their_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = two_regions(dir.path()).await;
    for check in ["apart", "entity", "none", "rate"] {
        let check = format!("check regions_{check}");
        scene.says(&check, &format!("{check}: ok")).await;
    }
    scene.passes("block 8 140 8 gold_block").await;
    scene.passes("block 2056 140 8 gold_block").await;
}
