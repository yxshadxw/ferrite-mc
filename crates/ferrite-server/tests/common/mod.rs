//! A real server process with the Java plugin host, and a bot that joins it.

// Each test binary uses its own part of this.
#![allow(dead_code)]

use ferrite_protocol::{
    Decode, FrameDecoder, FrameEncoder, Packet, VarInt, encode_packet,
    packets::{
        configuration::{
            AcknowledgeFinishConfiguration, ClientInformation, ClientboundKnownPacks,
            ServerboundKnownPacks,
        },
        handshake::{Intent, Intention},
        login::{LoginAcknowledged, LoginStart},
        play::{
            ChunkBatchReceived, ClientKeepAlive, ClientboundContainerClose, ConfirmTeleport,
            ContainerContent, ContainerSlot, PlayKeepAlive, PositionSync, SetCursorItem,
        },
    },
};
use std::{
    io::{BufRead, BufReader, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

pub const CHUNK_DATA: i32 = 46;

pub struct Bot {
    pub stream: TcpStream,
    pub encoder: FrameEncoder,
    pub decoder: FrameDecoder,
    pub inventory: Vec<ferrite_item::ItemStack>,
    /// The open window, and which of its slots is where the crafting grid's first would be.
    pub window: (i32, i32),
    /// All slots of the open window, and what the cursor holds.
    pub shown: Vec<ferrite_item::ItemStack>,
    pub cursor: ferrite_item::ItemStack,
    /// The packets [`Bot::during`] read, as far as they are text.
    pub seen: Vec<String>,
}

impl Bot {
    pub async fn send<P: Packet>(&mut self, packet: &P) {
        let mut body = Vec::new();
        encode_packet(packet, &mut body);
        let mut wire = Vec::new();
        self.encoder.encode(&body, &mut wire);
        self.stream.write_all(&wire).await.unwrap();
    }

    pub async fn read(&mut self) -> Vec<u8> {
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                if let Some(frame) = self.decoder.next_frame().unwrap() {
                    return frame;
                }
                let mut bytes = [0u8; 8192];
                let n = self.stream.read(&mut bytes).await.unwrap();
                assert!(n > 0, "server closed the connection");
                self.decoder.feed(&bytes[..n]);
            }
        })
        .await
        .expect("timed out waiting for a packet")
    }

    pub async fn join(addr: SocketAddr, name: &str) -> Self {
        let mut bot = Self {
            stream: TcpStream::connect(addr).await.unwrap(),
            encoder: FrameEncoder::default(),
            decoder: FrameDecoder::default(),
            inventory: vec![ferrite_item::ItemStack::empty(); 46],
            window: (0, 0),
            shown: Vec::new(),
            cursor: ferrite_item::ItemStack::empty(),
            seen: Vec::new(),
        };
        bot.send(&Intention {
            protocol_version: ferrite_protocol::PROTOCOL_VERSION,
            server_address: "localhost".into(),
            server_port: addr.port(),
            intent: Intent::Login,
        })
        .await;
        bot.send(&LoginStart {
            name: name.into(),
            uuid: ferrite_net::offline_uuid(name),
        })
        .await;
        let set_compression = bot.read().await;
        assert_eq!(
            VarInt::decode(&mut set_compression.as_slice()).unwrap().0,
            3
        );
        bot.encoder.set_compression(Some(256), 6);
        bot.decoder.set_compression(Some(256));
        let login_finished = bot.read().await;
        assert_eq!(VarInt::decode(&mut login_finished.as_slice()).unwrap().0, 2);
        bot.send(&LoginAcknowledged).await;
        bot.send(&ClientInformation {
            locale: "en_us".into(),
            view_distance: 2,
            chat_mode: VarInt(0),
            chat_colors: true,
            skin_parts: 0x7f,
            main_hand: VarInt(1),
            text_filtering: false,
            server_listing: true,
            particle_status: VarInt(0),
        })
        .await;
        loop {
            let frame = bot.read().await;
            let mut body = frame.as_slice();
            let id = VarInt::decode(&mut body).unwrap().0;
            if id == ClientboundKnownPacks::ID {
                let packs = ClientboundKnownPacks::decode(&mut body).unwrap();
                bot.send(&ServerboundKnownPacks { packs: packs.packs })
                    .await;
            }
            if id == 3 {
                break;
            }
        }
        bot.send(&AcknowledgeFinishConfiguration).await;
        bot
    }

    /// Answers what the server sends for as long as `work` takes.
    pub async fn during<T>(&mut self, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        loop {
            let frame = tokio::select! {
                biased;
                done = &mut work => return done,
                frame = self.read() => frame,
            };
            self.answer(&frame).await;
        }
    }

    /// Reads until a packet has `needle` in it, and returns that packet as text.
    pub async fn until_reads(&mut self, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let frame = self.read().await;
            let text = String::from_utf8_lossy(&frame).into_owned();
            if text.contains(needle) {
                return text;
            }
            self.answer(&frame).await;
        }
        panic!("nothing with '{needle}' came");
    }

    async fn answer(&mut self, frame: &[u8]) {
        let mut body = frame;
        let id = VarInt::decode(&mut body).unwrap().0;
        match id {
            PositionSync::ID => {
                let sync = PositionSync::decode(&mut body).unwrap();
                self.send(&ConfirmTeleport {
                    id: sync.teleport_id,
                    x: sync.x,
                    y: sync.y,
                    z: sync.z,
                    yaw: sync.yaw,
                    pitch: sync.pitch,
                })
                .await;
            }
            11 => {
                self.send(&ChunkBatchReceived {
                    chunks_per_tick: 64.0,
                })
                .await;
            }
            PlayKeepAlive::ID => {
                let keepalive = PlayKeepAlive::decode(&mut body).unwrap();
                self.send(&ClientKeepAlive { id: keepalive.id }).await;
            }
            _ => {
                self.seen.push(String::from_utf8_lossy(frame).into_owned());
                self.record_inventory_packet(id, body);
            }
        }
    }

    pub fn record_inventory_packet(&mut self, id: i32, mut body: &[u8]) {
        if id == ContainerContent::<ferrite_item::ItemStack>::ID {
            let content = ContainerContent::<ferrite_item::ItemStack>::decode(&mut body)
                .expect("decode ContainerContent");
            // Every other window ends with the 36 slots of the player, which the client keeps when
            // the window closes.
            let own = content.window.0 == 0;
            let first = if own {
                0
            } else {
                content.slots.len() as i32 - 45
            };
            self.window = (content.window.0, first);
            self.shown.clone_from(&content.slots);
            self.cursor = content.carried;
            for (idx, stack) in content.slots.into_iter().enumerate() {
                self.show(idx as i32 - first, own, stack);
            }
        } else if id == ContainerSlot::<ferrite_item::ItemStack>::ID {
            let slot = ContainerSlot::<ferrite_item::ItemStack>::decode(&mut body)
                .expect("decode ContainerSlot");
            let own = slot.window.0 == 0;
            if slot.window.0 == self.window.0
                && let Some(shown) = self.shown.get_mut(slot.slot as usize)
            {
                shown.clone_from(&slot.item);
            }
            if own || slot.window.0 == self.window.0 {
                let first = if own { 0 } else { self.window.1 };
                self.show(i32::from(slot.slot) - first, own, slot.item);
            }
        } else if id == SetCursorItem::<ferrite_item::ItemStack>::ID {
            self.cursor = SetCursorItem::<ferrite_item::ItemStack>::decode(&mut body)
                .expect("decode SetCursorItem")
                .item;
        } else if id == ClientboundContainerClose::ID {
            self.window = (0, 0);
            self.shown.clear();
            self.cursor = ferrite_item::ItemStack::empty();
        }
    }

    /// Reads until `wanted` is what the client shows.
    pub async fn until_shows(&mut self, what: &str, wanted: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !wanted(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(frame) = tokio::time::timeout(left, self.read()).await else {
                panic!(
                    "never shown: {what}; window {:?}, cursor {:?}, slots {:?}",
                    self.window,
                    self.cursor,
                    self.shown
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| !item.is_empty())
                        .collect::<Vec<_>>()
                );
            };
            self.answer(&frame).await;
        }
    }

    fn show(&mut self, slot: i32, own: bool, item: ferrite_item::ItemStack) {
        if (if own { 0 } else { 9 }..45).contains(&slot) || (own && slot == 45) {
            self.inventory[slot as usize] = item;
        }
    }

    pub fn has_typical_inventory(&self) -> bool {
        let hand = &self.inventory[36];
        let emerald = &self.inventory[37];
        let gold = &self.inventory[38];
        hand.name() == Some("minecraft:diamond_sword")
            && hand.count == 1
            && hand
                .components
                .get(ferrite_item::component_ids::CUSTOM_NAME)
                .is_some()
            && hand.components.get(ferrite_item::component_ids::DAMAGE)
                == Some(&ferrite_item::Component::Damage(4))
            && hand
                .components
                .get(ferrite_item::component_ids::CUSTOM_DATA)
                .is_some()
            && emerald.name() == Some("minecraft:emerald")
            && emerald.count == 3
            && gold.name() == Some("minecraft:gold_ingot")
            && gold.count == 2
    }

    pub async fn await_inventory_sync(&mut self, timeout: Duration) {
        if self.has_typical_inventory() {
            return;
        }
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let Ok(frame) = tokio::time::timeout(remaining, self.read()).await else {
                break;
            };
            let mut body = frame.as_slice();
            let id = VarInt::decode(&mut body).unwrap().0;
            match id {
                11 => {
                    self.send(&ChunkBatchReceived {
                        chunks_per_tick: 64.0,
                    })
                    .await;
                }
                45 => {
                    let keepalive = PlayKeepAlive::decode(&mut body).unwrap();
                    self.send(&ClientKeepAlive { id: keepalive.id }).await;
                }
                _ => self.record_inventory_packet(id, body),
            }
            if self.has_typical_inventory() {
                return;
            }
        }
        panic!(
            "timed out waiting for server->client inventory sync; bot hotbar=[{:?}, {:?}, {:?}]",
            self.inventory[36], self.inventory[37], self.inventory[38]
        );
    }

    pub async fn until_spawned(&mut self, chunks: usize) -> (f64, f64, f64) {
        let mut synced = None;
        let mut seen = 0usize;
        while synced.is_none() || seen < chunks {
            let frame = self.read().await;
            let mut body = frame.as_slice();
            let id = VarInt::decode(&mut body).unwrap().0;
            match id {
                73 => {
                    let sync = PositionSync::decode(&mut body).unwrap();
                    self.send(&ConfirmTeleport {
                        id: sync.teleport_id,
                        x: sync.x,
                        y: sync.y,
                        z: sync.z,
                        yaw: sync.yaw,
                        pitch: sync.pitch,
                    })
                    .await;
                    synced = Some((sync.x, sync.y, sync.z));
                }
                11 => {
                    self.send(&ChunkBatchReceived {
                        chunks_per_tick: 64.0,
                    })
                    .await;
                }
                45 => {
                    let keepalive = PlayKeepAlive::decode(&mut body).unwrap();
                    self.send(&ClientKeepAlive { id: keepalive.id }).await;
                }
                CHUNK_DATA => seen += 1,
                _ => {
                    self.seen.push(String::from_utf8_lossy(&frame).into_owned());
                    self.record_inventory_packet(id, body);
                }
            }
        }
        synced.expect("spawn position")
    }
}

pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub struct Server(pub Child);
impl Drop for Server {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

pub fn find_jar(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with(prefix)
            && name.ends_with(".jar")
            && !name.contains("-sources")
            && !name.contains("-javadoc")
            // The fixture also builds a paper-plugin.yml descriptor variant.
            // This acceptance test needs the plugin.yml artifact (commands and
            // permissions), and the two jars can be written in either order.
            && !name.contains("-paper")
        {
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(t, _)| modified > *t) {
                best = Some((modified, path));
            }
        }
    }
    best.map(|(_, path)| path)
}

pub fn ensure_java_artifacts(root: &Path) -> (PathBuf, Vec<PathBuf>, PathBuf, PathBuf) {
    let java_dir = root.join("java");
    let classpath_file = java_dir.join("ferrite-api-impl/build/paper-api-classpath.txt");

    let need_build = find_jar(&java_dir.join("ferrite-host/build/libs"), "ferrite-host").is_none()
        || find_jar(
            &java_dir.join("ferrite-api-impl/build/libs"),
            "ferrite-api-impl",
        )
        .is_none()
        || find_jar(&java_dir.join("ferrite-nms/build/libs"), "ferrite-nms").is_none()
        || find_jar(
            &java_dir.join("fixtures/typical-plugin/build/libs"),
            "typical-plugin",
        )
        .is_none()
        || find_jar(
            &java_dir.join("fixtures/nms-plugin/build/libs"),
            "nms-plugin",
        )
        .is_none()
        || find_jar(
            &java_dir.join("fixtures/world-plugin/build/libs"),
            "world-plugin",
        )
        .is_none()
        || !classpath_file.is_file();

    if need_build {
        let gradlew = if cfg!(windows) {
            java_dir.join("gradlew.bat")
        } else {
            java_dir.join("gradlew")
        };
        let status = Command::new(gradlew)
            .args([
                ":ferrite-host:jar",
                ":ferrite-api-impl:jar",
                ":ferrite-api-impl:printApiClasspath",
                ":ferrite-nms:jar",
                ":fixtures:typical-plugin:jar",
                ":fixtures:nms-plugin:jar",
                ":fixtures:world-plugin:jar",
                "--no-daemon",
            ])
            .current_dir(&java_dir)
            .status()
            .expect("running gradlew to build Plugin B jars");
        assert!(status.success(), "gradlew failed with {status}");
    }

    let host_jar =
        find_jar(&java_dir.join("ferrite-host/build/libs"), "ferrite-host").expect("host jar");
    let api_impl_jar = find_jar(
        &java_dir.join("ferrite-api-impl/build/libs"),
        "ferrite-api-impl",
    )
    .expect("api-impl jar");
    let nms_jar =
        find_jar(&java_dir.join("ferrite-nms/build/libs"), "ferrite-nms").expect("nms core jar");
    let typical_jar = find_jar(
        &java_dir.join("fixtures/typical-plugin/build/libs"),
        "typical-plugin",
    )
    .expect("typical-plugin jar");
    let nms_plugin_jar = find_jar(
        &java_dir.join("fixtures/nms-plugin/build/libs"),
        "nms-plugin",
    )
    .expect("nms-plugin jar");

    let sep = if cfg!(windows) { ';' } else { ':' };
    let api_deps = std::fs::read_to_string(&classpath_file)
        .expect("reading paper-api-classpath.txt")
        .split(sep)
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();

    // Order matters: ferrite-api-impl shadows org.bukkit.inventory.ItemStack ahead of paper-api.
    let mut runtime_classpath = vec![api_impl_jar, nms_jar];
    runtime_classpath.extend(api_deps);

    (host_jar, runtime_classpath, typical_jar, nms_plugin_jar)
}

pub fn spawn_log_collector<R: std::io::Read + Send + 'static>(
    reader: R,
    sink: Arc<Mutex<Vec<String>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        // Java logs dates in the system's own encoding (CP949 on Korean Windows), so a line need
        // not be UTF-8.
        for line in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            sink.lock().unwrap().push(line.trim_end().to_owned());
        }
    })
}

pub fn await_log_line(
    path: &Path,
    needle: &str,
    timeout: Duration,
    logs: &Arc<Mutex<Vec<String>>>,
) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(contents) = std::fs::read_to_string(path)
            && contents.contains(needle)
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let contents = std::fs::read_to_string(path).unwrap_or_default();
    let server_logs = logs.lock().unwrap().join("\n");
    panic!(
        "timed out waiting for '{needle}' in {}\n--- typical.log ---\n{contents}\n--- server logs ---\n{server_logs}",
        path.display()
    );
}

pub fn toml_string(path: &Path) -> String {
    serde_json::to_string(&path.to_string_lossy().into_owned()).unwrap()
}

/// A server whose console the test writes to and whose log it reads.
pub struct Console {
    pub server: Server,
    pub addr: SocketAddr,
    pub logs: Arc<Mutex<Vec<String>>>,
    stdin: std::process::ChildStdin,
}

impl Console {
    /// Starts a server in `dir` with one plugin, and waits until it takes connections.
    pub async fn start(dir: &Path, plugin: &str) -> Self {
        let root = workspace_root();
        let (host_jar, classpath, _, _) = ensure_java_artifacts(&root);
        let jar = find_jar(
            &root.join(format!("java/fixtures/{plugin}/build/libs")),
            plugin,
        )
        .expect("the fixture's jar");
        let plugins = dir.join("plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::copy(jar, plugins.join(format!("{plugin}.jar"))).unwrap();
        let port = free_port();
        let classpath: Vec<String> = classpath.iter().map(|path| toml_string(path)).collect();
        let config = format!(
            "bind-address = \"127.0.0.1:{port}\"\nonline-mode = false\n\
             generator = \"superflat\"\ngamemode = \"survival\"\nview-distance = 2\n\
             [plugins]\nenabled = true\nauto-convert-native = false\ndir = {}\ndata-dir = {}\n\
             host-jar = {}\nruntime-classpath = [{}]\n\
             api-impl-class = \"dev.ferrite.api.FerriteHostApi\"\n\
             start-timeout-ms = 60000\ncall-timeout-ms = 15000\n",
            toml_string(&plugins),
            toml_string(&dir.join("plugin-data")),
            toml_string(&host_jar),
            classpath.join(", "),
        );
        std::fs::write(dir.join("ferrite.toml"), config).unwrap();
        std::fs::write(dir.join("eula.txt"), "eula=true\n").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_ferrite-server"))
            .arg("--headless")
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawning ferrite-server");
        let logs = Arc::new(Mutex::new(Vec::new()));
        spawn_log_collector(child.stdout.take().unwrap(), Arc::clone(&logs));
        spawn_log_collector(child.stderr.take().unwrap(), Arc::clone(&logs));
        let stdin = child.stdin.take().unwrap();
        let mut console = Self {
            server: Server(child),
            addr: ([127, 0, 0, 1], port).into(),
            logs,
            stdin,
        };
        let deadline = Instant::now() + Duration::from_secs(120);
        while TcpStream::connect(console.addr).await.is_err() {
            let ended = console.server.0.try_wait().unwrap();
            assert!(ended.is_none(), "the server ended\n{}", console.log());
            assert!(Instant::now() < deadline, "the server never listened");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        console
    }

    /// Waits until the server has ended by itself.
    pub async fn ended(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.server.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "still running\n{}", self.log());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub fn log(&self) -> String {
        self.logs.lock().unwrap().join("\n")
    }

    /// Runs a command and waits for a line with `needle` that comes after it.
    pub async fn run(&mut self, command: &str, needle: &str) -> String {
        let from = self.logs.lock().unwrap().len();
        writeln!(self.stdin, "{command}").unwrap();
        self.stdin.flush().unwrap();
        self.wait_from(from, needle).await
    }

    /// Where the log is now, for [`Self::wait_from`].
    pub fn mark(&self) -> usize {
        self.logs.lock().unwrap().len()
    }

    /// Waits for a line with `needle` among those from number `from` on.
    pub async fn wait_from(&self, from: usize, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let found = {
                let lines = self.logs.lock().unwrap();
                lines[from..]
                    .iter()
                    .find(|line| line.contains(needle))
                    .cloned()
            };
            if let Some(line) = found {
                // It may come before the region of a player or a block has done its part.
                tokio::time::sleep(Duration::from_millis(150)).await;
                return line;
            }
            assert!(
                Instant::now() < deadline,
                "nothing said '{needle}'\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Runs checks of the fixture and fails with what those say that do not pass.
    pub async fn check_all(&mut self, names: &[&str]) {
        let mut failed = Vec::new();
        for name in names {
            failed.extend(self.check(name).await);
        }
        assert!(failed.is_empty(), "{}\n{}", self.log(), failed.join("\n"));
    }

    /// Runs a check of the fixture and returns what it says when it does not pass.
    pub async fn check(&mut self, name: &str) -> Option<String> {
        let line = self
            .run(&format!("check {name}"), &format!("check {name}: "))
            .await;
        (!line.ends_with(": ok")).then_some(line)
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("{}", self.log());
        }
    }
}
