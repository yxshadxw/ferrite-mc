//! End-to-end production server-process acceptance test for Plugin B.
//!
//! Starts the real `ferrite-server` binary with `[plugins] enabled = true`, loads both
//! `typical-plugin` and `nms-plugin` into the same embedded JVM via `FerriteHostApi`, drives a
//! protocol bot through join, block break/interact, command dispatch, scheduler ticks, and quit,
//! and verifies clean shutdown and plugin disablement.

mod common;

use common::*;
use ferrite_protocol::{
    Decode, Packet, VarInt,
    packets::play::{
        CustomPayload, MoveRotation, PlayerAction, ServerboundCustomPayload, UseItemOn,
    },
    types::BlockPos,
};
use std::{
    io::Write,
    net::SocketAddr,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::net::TcpStream;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shipped_ferrite_server_runs_typical_and_nms_fixtures_end_to_end() {
    let root = workspace_root();
    let (host_jar, runtime_classpath, typical_jar, nms_plugin_jar) = ensure_java_artifacts(&root);

    let dir = tempfile::tempdir().expect("temp server dir");
    let plugins_dir = dir.path().join("plugins");
    let data_dir = dir.path().join("plugin-data");
    std::fs::create_dir_all(&plugins_dir).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::copy(&typical_jar, plugins_dir.join("typical-plugin.jar")).unwrap();
    std::fs::copy(&nms_plugin_jar, plugins_dir.join("nms-plugin.jar")).unwrap();

    let port = free_port();
    let runtime_entries = runtime_classpath
        .iter()
        .map(|p| toml_string(p))
        .collect::<Vec<_>>()
        .join(",\n  ");
    let config = format!(
        "bind-address = \"127.0.0.1:{port}\"\n\
         online-mode = false\n\
         generator = \"superflat\"\n\
         gamemode = \"creative\"\n\
         view-distance = 2\n\
         \n\
         [plugins]\n\
         enabled = true\n\
         auto-convert-native = false\n\
         dir = {plugins}\n\
         data-dir = {data}\n\
         host-jar = {host}\n\
         runtime-classpath = [\n  {runtime_entries}\n]\n\
         api-impl-class = \"dev.ferrite.api.FerriteHostApi\"\n\
         start-timeout-ms = 60000\n\
         call-timeout-ms = 15000\n",
        plugins = toml_string(&plugins_dir),
        data = toml_string(&data_dir),
        host = toml_string(&host_jar),
    );
    std::fs::write(dir.path().join("ferrite.toml"), config).unwrap();
    std::fs::write(dir.path().join("eula.txt"), "eula=true\n").unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ferrite-server"));
    cmd.arg("--headless")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let vanilla_generated = root.join("vanilla").join("26.3").join("generated");
    if vanilla_generated.is_dir() {
        cmd.env(
            "JAVA_TOOL_OPTIONS",
            format!(
                "-Dferrite.vanilla.generated={}",
                vanilla_generated.display()
            ),
        );
    }
    let mut child = cmd.spawn().expect("spawning ferrite-server");

    let logs = Arc::new(Mutex::new(Vec::new()));
    let stdout_handle = spawn_log_collector(child.stdout.take().unwrap(), Arc::clone(&logs));
    let stderr_handle = spawn_log_collector(child.stderr.take().unwrap(), Arc::clone(&logs));
    let mut stdin = child.stdin.take().unwrap();
    let mut server = Server(child);

    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let deadline = Instant::now() + Duration::from_secs(120);
    let stream = loop {
        if let Ok(stream) = TcpStream::connect(addr).await {
            break stream;
        }
        if let Some(status) = server.0.try_wait().unwrap() {
            let _ = stdout_handle.join();
            let _ = stderr_handle.join();
            panic!(
                "ferrite-server exited early with {status}\n{}",
                logs.lock().unwrap().join("\n")
            );
        }
        assert!(Instant::now() < deadline, "server never listened");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    drop(stream);

    let typical_log = data_dir.join("TypicalFixture").join("typical.log");
    await_log_line(
        &typical_log,
        "lifecycle:onEnable:done",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "item:unbreakable=true",
        Duration::from_secs(5),
        &logs,
    );
    await_log_line(
        &typical_log,
        "item:flags=[HIDE_UNBREAKABLE]",
        Duration::from_secs(5),
        &logs,
    );
    await_log_line(
        &typical_log,
        "item:pdc=pdc-value",
        Duration::from_secs(5),
        &logs,
    );

    let nms_log = data_dir.join("FerriteNmsFixture").join("acceptance.log");
    await_log_line(&nms_log, "nms-enable:ok", Duration::from_secs(15), &logs);

    let mut bot = Bot::join(addr, "AcceptanceBot").await;
    let (sx, sy, sz) = tokio::time::timeout(Duration::from_secs(60), bot.until_spawned(9))
        .await
        .expect("bot spawned with chunks");

    await_log_line(
        &typical_log,
        "join:lowest:AcceptanceBot",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &nms_log,
        "nms-join:AcceptanceBot:equip=minecraft:diamond_sword,minecraft:iron_helmet:name=AcceptanceGuard:pose=STANDING",
        Duration::from_secs(15),
        &logs,
    );

    // Summon a non-player entity near the bot, query its UUID, and verify entity.state_get via NMS.
    writeln!(
        stdin,
        "/summon minecraft:pig {} {} {}",
        sx.floor() as i32,
        sy.floor() as i32 + 1,
        sz.floor() as i32
    )
    .unwrap();
    stdin.flush().unwrap();
    std::thread::sleep(Duration::from_millis(250));
    writeln!(
        stdin,
        "/data get entity @e[type=minecraft:pig,limit=1] UUID"
    )
    .unwrap();
    stdin.flush().unwrap();
    let pig_uuid = {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let found = {
                let snapshot = logs.lock().unwrap();
                snapshot.iter().rev().find_map(|line| {
                    let start = line.find("[I;")?;
                    let end = line[start..].find(']')?;
                    let inner = &line[start + 3..start + end];
                    let parts: Vec<i32> = inner
                        .split(',')
                        .filter_map(|s| s.trim().parse::<i32>().ok())
                        .collect();
                    if parts.len() == 4 {
                        let mut bytes = [0u8; 16];
                        for (i, part) in parts.iter().enumerate() {
                            bytes[i * 4..(i + 1) * 4].copy_from_slice(&part.to_be_bytes());
                        }
                        Some(uuid::Uuid::from_bytes(bytes))
                    } else {
                        None
                    }
                })
            };
            if let Some(id) = found {
                break id;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for pig UUID in server logs:\n{}",
                logs.lock().unwrap().join("\n")
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    writeln!(stdin, "/nms-entity {pig_uuid}").unwrap();
    stdin.flush().unwrap();
    await_log_line(
        &nms_log,
        "nms-entity:ok:type=minecraft:pig",
        Duration::from_secs(15),
        &logs,
    );
    writeln!(stdin, "/ferrite-world").unwrap();
    stdin.flush().unwrap();
    await_log_line(
        &typical_log,
        "world-bulk:chunksLoaded=true:hasPlayer=true:hasPig=true:livingHasPig=true:nearbyHasPig=true",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "entity-equipment:playerMainHand=DIAMOND_SWORD:pigHelmet=GOLDEN_HELMET:pigHelmetName=Pig Helm:pigHelmetDrop=0.5:pigSaddle=SADDLE:pigMainHand=IRON_SWORD",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "inventory:main-hand=Inventory Blade:lore=[inv lore]:damage=4:pdc=77",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "inventory:copy-isolated=true",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "inventory:add-remove=addOverflow=0:removeOverflow=0:remaining=3",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "gui:rollback=true:committed=true:reopen-closed=true",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "world-reads:loaded=true:inUse=true:seeing=true:entity=true:living=true:nearby=true:biome=minecraft:plains",
        Duration::from_secs(15),
        &logs,
    );
    bot.await_inventory_sync(Duration::from_secs(15)).await;

    // Dispatch a plugin command through the server console.
    writeln!(stdin, "/ferrite-hello Bob").unwrap();
    stdin.flush().unwrap();
    await_log_line(
        &typical_log,
        "command:executed:label=ferrite-hello:sender=CONSOLE:args=Bob",
        Duration::from_secs(15),
        &logs,
    );

    // Look straight down at the block under the bot's feet, then break and interact.
    bot.send(&MoveRotation {
        yaw: 0.0,
        pitch: 90.0,
        flags: 1,
    })
    .await;
    let bx = sx.floor() as i32;
    let by = sy.floor() as i32 - 1;
    let bz = sz.floor() as i32;
    bot.send(&PlayerAction {
        status: VarInt(0),
        location: BlockPos::new(bx, by, bz).pack(),
        face: 1,
        sequence: VarInt(1),
    })
    .await;
    bot.send(&UseItemOn {
        hand: VarInt(0),
        location: BlockPos::new(bx, by - 1, bz).pack(),
        face: VarInt(1),
        cursor_x: 0.5,
        cursor_y: 1.0,
        cursor_z: 0.5,
        inside: false,
        world_border_hit: false,
        sequence: VarInt(2),
    })
    .await;

    await_log_line(
        &typical_log,
        "interact:seen:LEFT_CLICK_BLOCK",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "break:allowed:",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "interact:seen:RIGHT_CLICK_BLOCK",
        Duration::from_secs(15),
        &logs,
    );

    // Now that the region has processed the bot's MoveRotation (yaw=0.0, pitch=90.0), wait one
    // coordinator tick for Signal::Update to refresh WorldStateProvider, then verify NMS reads
    // the updated live server state via player.state_get.
    std::thread::sleep(Duration::from_millis(100));
    writeln!(stdin, "/nms-player AcceptanceBot").unwrap();
    stdin.flush().unwrap();
    await_log_line(
        &nms_log,
        "nms-player:ok:AcceptanceBot:mode=CREATIVE:health=20.0:yaw=0.0:pitch=90.0",
        Duration::from_secs(15),
        &logs,
    );

    // Verify sync repeating, sync delayed, and async scheduler tasks all run.
    await_log_line(
        &typical_log,
        "scheduler:sync-repeat:1",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "scheduler:sync-repeat:2",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "scheduler:sync-delayed",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "scheduler:async:thread=",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "folia:region=ok:owned=true",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "folia:global=ok:global=true",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "folia:async=ok:thread=",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &typical_log,
        "folia:entity=ok",
        Duration::from_secs(15),
        &logs,
    );

    // Verify bidirectional plugin messaging (Play ServerboundCustomPayload -> Bukkit Messenger
    // -> Player#sendPluginMessage & Server#sendPluginMessage -> Play Clientbound CustomPayload),
    // plus rejection of unregistered channels and oversized inbound payloads.
    await_log_line(
        &typical_log,
        "plugin-msg:unregistered-rejected=true",
        Duration::from_secs(15),
        &logs,
    );
    bot.send(&ServerboundCustomPayload {
        channel: "ferrite:unknown".into(),
        data: ferrite_protocol::codec::RestBytes(b"ignored".to_vec()),
    })
    .await;
    bot.send(&ServerboundCustomPayload {
        channel: "ferrite:echo".into(),
        data: ferrite_protocol::codec::RestBytes(vec![0x41; 32_768]),
    })
    .await;
    bot.send(&ServerboundCustomPayload {
        channel: "ferrite:echo".into(),
        data: ferrite_protocol::codec::RestBytes(b"ping-plugin-msg".to_vec()),
    })
    .await;
    await_log_line(
        &typical_log,
        "plugin-msg:in=ferrite:echo:player=AcceptanceBot:text=ping-plugin-msg",
        Duration::from_secs(15),
        &logs,
    );
    let echo_payload = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let frame = bot.read().await;
            let mut body = frame.as_slice();
            let id = VarInt::decode(&mut body).unwrap().0;
            if id == CustomPayload::ID {
                let payload = CustomPayload::decode(&mut body).unwrap();
                if payload.channel == "ferrite:echo" {
                    return payload.data.0;
                }
            }
        }
    })
    .await
    .expect("timed out waiting for player#sendPluginMessage echo CustomPayload");
    assert_eq!(echo_payload, b"echo:ping-plugin-msg");

    bot.send(&ServerboundCustomPayload {
        channel: "ferrite:echo".into(),
        data: ferrite_protocol::codec::RestBytes(b"server-broadcast".to_vec()),
    })
    .await;
    let server_payload = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let frame = bot.read().await;
            let mut body = frame.as_slice();
            let id = VarInt::decode(&mut body).unwrap().0;
            if id == CustomPayload::ID {
                let payload = CustomPayload::decode(&mut body).unwrap();
                if payload.channel == "ferrite:echo" {
                    return payload.data.0;
                }
            }
        }
    })
    .await
    .expect("timed out waiting for Server#sendPluginMessage CustomPayload");
    assert_eq!(server_payload, b"server:pong");

    let typical_contents = std::fs::read_to_string(&typical_log).unwrap_or_default();
    assert!(
        !typical_contents.contains("ferrite:unknown"),
        "unregistered channel should have been rejected"
    );
    assert!(
        !typical_contents.contains("AAAA"),
        "oversized inbound payload (>32767 bytes) should have been rejected"
    );

    // Disconnect the bot and verify player_quit fires.
    drop(bot);
    await_log_line(
        &typical_log,
        "quit:AcceptanceBot",
        Duration::from_secs(15),
        &logs,
    );
    await_log_line(
        &nms_log,
        "nms-quit:AcceptanceBot",
        Duration::from_secs(15),
        &logs,
    );

    // Cleanly stop the server and verify both plugins disabled and cleaned up.
    writeln!(stdin, "/stop").unwrap();
    stdin.flush().unwrap();
    drop(stdin);

    let stop_deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        if let Some(status) = server.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < stop_deadline, "server did not stop");
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = stdout_handle.join();
    let _ = stderr_handle.join();

    let server_output = logs.lock().unwrap().join("\n");
    assert!(
        status.success(),
        "ferrite-server exited with {status}\n{server_output}"
    );
    await_log_line(
        &typical_log,
        "lifecycle:onDisable:syncRuns=",
        Duration::from_secs(1),
        &logs,
    );
    await_log_line(&nms_log, "nms-disable:ok", Duration::from_secs(1), &logs);

    assert!(
        server_output.contains("TypicalFixture") && server_output.contains("FerriteNmsFixture"),
        "expected both plugins in server logs:\n{server_output}"
    );
    assert!(
        server_output.contains("Ferrite NMS fixture: ok"),
        "expected NMS fixture ok in server logs:\n{server_output}"
    );
    assert!(
        server_output.contains("Ferrite NMS fixture disabled; last result: ok"),
        "expected NMS fixture clean disable in server logs:\n{server_output}"
    );
    assert!(
        server_output.contains("plugins disabled"),
        "expected clean plugin shutdown log:\n{server_output}"
    );
}
