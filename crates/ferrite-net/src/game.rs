use ferrite_protocol::{
    Decode, DecodeError, Packet, VarInt, encode_packet,
    packets::{login::Property, play::*},
};
use parking_lot::Mutex;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::sync::Notify;
use uuid::Uuid;
/// Messages decoded from a play connection, with no world state in the transport.
#[derive(Debug, Clone)]
pub enum ServerboundPlay {
    ConfigurationAcknowledged(ConfigurationAcknowledged),
    DebugSubscriptionRequest(DebugSubscriptionRequest),
    EntityTagQuery(EntityTagQuery),
    JigsawGenerate(JigsawGenerate),
    SeenAdvancements(SeenAdvancements),
    SetCommandMinecart(SetCommandMinecart),
    SetStructureBlock(Box<SetStructureBlock>),
    SetTestBlock(SetTestBlock),
    SpectatorAction(SpectatorAction),
    TestInstanceBlockAction(Box<TestInstanceBlockAction>),
    CustomClickAction(Box<CustomClickAction>),
    PlayerAction(PlayerAction),
    UseItemOn(UseItemOn),
    PlayerCommand(ServerboundPlayerCommand),
    /// Vanilla `ServerboundPlayerInputPacket`: the movement keys currently held.
    PlayerInput(PlayerInput),
    /// Vanilla `ServerboundMoveVehiclePacket`: the vehicle a rider steers moved.
    MoveVehicle(ferrite_protocol::packets::play::ServerboundMoveVehicle),
    /// Vanilla `ServerboundResourcePackPacket`: how the client is doing with a pushed pack.
    ResourcePackResponse(ResourcePackResponse),
    /// Vanilla `ServerboundCookieResponsePacket`: the answer to a cookie request.
    CookieResponse(CookieResponse),
    /// Vanilla `ServerboundCustomPayloadPacket`: a custom channel payload from the client.
    CustomPayload(ServerboundCustomPayload),
    SignUpdate(SignUpdate),
    SetHeldItem(SetHeldItem),
    CreativeSlot(CreativeSlot<ferrite_item::ItemStack>),
    ContainerClick(ContainerClick<ferrite_item::HashedSlot>),
    ContainerClose(i32),
    /// Vanilla `ServerboundContainerButtonClickPacket` (enchant choice, stonecutter recipe).
    ContainerButtonClick(ContainerButtonClick),
    /// Vanilla `ServerboundRenameItemPacket` (anvil).
    RenameItem(RenameItem),
    /// Vanilla `ServerboundPlaceRecipePacket`: fill the crafting grid from the recipe book.
    PlaceRecipe(ferrite_protocol::packets::play::PlaceRecipe),
    /// Vanilla `ServerboundSetBeaconPacket`: the two effects chosen in a beacon screen.
    SetBeacon(SetBeacon),
    /// Vanilla `ServerboundSelectTradePacket`: the offer picked in a merchant screen.
    SelectTrade(SelectTrade),
    Position(MovePosition),
    PositionRotation(MovePositionRotation),
    Rotation(MoveRotation),
    Flags(MoveFlags),
    Confirm(ConfirmTeleport),
    Loaded,
    ChunkBatchReceived(f32),
    /// Boxed: `ServerboundChat` carries the 256-byte signature, which would otherwise dominate
    /// every `GameMessage::Input`.
    Chat(Box<ServerboundChat>),
    ChatAck(ServerboundChatAck),
    ChatCommand(ServerboundChatCommand),
    ChatCommandSigned(ServerboundChatCommandSigned),
    ChatSessionUpdate(ServerboundChatSessionUpdate),
    /// Vanilla `ServerboundClientCommandPacket`: 0 respawns, 1 requests stats.
    ClientCommand(ferrite_protocol::packets::play::ServerboundClientCommand),
    /// Vanilla `ServerboundUseItemPacket`: right-click in the air (eating, throwing, ...).
    UseItem(Box<ferrite_protocol::packets::play::ServerboundUseItem>),
    /// Vanilla `ServerboundAttackPacket`: left-click on an entity.
    Attack(ferrite_protocol::packets::play::ServerboundAttack),
    BlockEntityTagQuery(BlockEntityTagQuery),
    /// Vanilla `ServerboundInteractPacket`: use or attack an entity at a point in its box.
    Interact(ferrite_protocol::packets::play::ServerboundInteract),
    /// Vanilla `ServerboundSetCommandBlockPacket`: a command block editor's changes.
    SetCommandBlock(ferrite_protocol::packets::play::SetCommandBlock),
    /// Vanilla `ServerboundRecipeBookChangeSettingsPacket`: book type (0 crafting, 1 furnace,
    /// 2 blast furnace, 3 smoker), open, filtering.
    RecipeBookSettings {
        book: i32,
        open: bool,
        filtering: bool,
    },
    /// Vanilla `ServerboundRecipeBookSeenRecipePacket` (id 48): the player looked at the recipe
    /// with this display id, which ends its "new" highlight.
    RecipeSeen {
        display: i32,
    },
    /// Vanilla `ServerboundPunchPacket` (id 46): client arm swing.
    Punch,
    /// Vanilla `ServerboundClientTickEndPacket` (id 13): end of client tick boundary.
    ClientTickEnd,
    /// Vanilla `ServerboundPlayerAbilitiesPacket` (id 40): client flying flag toggle.
    PlayerAbilities(ServerboundPlayerAbilities),
    /// Vanilla `ServerboundChangeGameModePacket` (id 5): quick game mode switcher.
    ChangeGameMode(ServerboundChangeGameMode),
    /// Vanilla `ServerboundPickItemFromBlockPacket` (id 36): Creative pick-block.
    PickItemFromBlock(ServerboundPickItemFromBlock),
    /// Vanilla `ServerboundPickItemFromEntityPacket` (id 37): Creative pick-entity.
    PickItemFromEntity(ServerboundPickItemFromEntity),
    /// Vanilla `ServerboundSelectBundleItemPacket` (id 3): selected item inside a bundle.
    BundleItemSelected(ServerboundBundleItemSelected),
    /// Vanilla `ServerboundEditBookPacket` (id 24): edited or signed writable book.
    EditBook(Box<ServerboundEditBook>),
    /// Vanilla `ServerboundClientInformationPacket` (id 14, play state): updated settings.
    ClientInfo(Box<ServerboundClientInfoPlay>),
    /// Vanilla `ServerboundSetJigsawBlockPacket` (id 59): creative jigsaw configuration.
    SetJigsawBlock(Box<ServerboundSetJigsawBlock>),
    /// Vanilla `ServerboundChangeDifficultyPacket` (id 4).
    ChangeDifficulty(ServerboundChangeDifficulty),
    /// Vanilla `ServerboundCommandSuggestionPacket` (id 15): tab-completion request.
    CommandSuggestion(ServerboundCommandSuggestion),
    /// Vanilla `ServerboundContainerSlotStateChangedPacket` (id 20): crafter slot toggle.
    ContainerSlotStateChanged(ServerboundContainerSlotStateChanged),
    /// Vanilla `ServerboundLockDifficultyPacket` (id 29).
    LockDifficulty(ServerboundLockDifficulty),
    /// Vanilla `ServerboundPaddleBoatPacket` (id 35).
    PaddleBoat(ServerboundPaddleBoat),
    /// Vanilla `ServerboundTeleportToEntityPacket` (id 64): spectator teleport.
    TeleportToEntity(ServerboundTeleportToEntity),
    /// Vanilla `ServerboundPingRequestPacket` (id 38).
    PingRequest(PlayPingRequest),
    /// Vanilla `ServerboundPongPacket` (id 45).
    Pong(ServerboundPong),
    /// Vanilla `ServerboundSetGameRulePacket` (id 58).
    SetGameRule(SetGameRule),
}
/// `(id, name, spawn, seed)` of the opened world; the seed is the effective one, which for an
/// existing world is the seed stored on disk rather than the requested one.
pub type RuntimeWorldCreateResult = Result<(Uuid, String, [i32; 3], i64, String), String>;

/// How many packets of one connection wait for the world loop at most. A normal client sends
/// about 45 a second; the connection is not read further until there is room again.
pub const MAX_WAITING_INPUT: usize = 512;

/// A place in the queue of the world loop; dropping it makes room for the next packet of that
/// connection. The default takes none, for what the server sends itself.
#[derive(Debug, Default)]
pub struct Place(#[allow(dead_code)] Option<tokio::sync::OwnedSemaphorePermit>);
impl From<tokio::sync::OwnedSemaphorePermit> for Place {
    fn from(permit: tokio::sync::OwnedSemaphorePermit) -> Self {
        Self(Some(permit))
    }
}

pub enum GameMessage {
    Joined {
        session: u64,
        uuid: Uuid,
        name: String,
        properties: Vec<Property>,
        /// The forwarded address behind a proxy, otherwise the peer's address.
        address: Option<std::net::IpAddr>,
        dimension_type: i32,
        biome: i32,
        view_distance: u8,
        online_mode: bool,
        /// Whether the client must prove chat messages with profile-key signatures
        /// (`enforce-secure-profile` on an authenticated server).
        secure_chat: bool,
        /// The registry id of `minecraft:chat` in the synchronized `chat_type` registry.
        chat_type: i32,
        /// Client chat visibility: 0 = shown, 1 = commands only, 2 = hidden.
        chat_visibility: u8,
        max_players: u32,
        outbound: OutboundSender,
    },
    Input {
        session: u64,
        uuid: Uuid,
        packet: ServerboundPlay,
        /// Given back when the world loop has taken the packet.
        place: Place,
    },
    Left {
        session: u64,
        uuid: Uuid,
    },
    /// The world loop has queued a command job for itself.
    Unattended,
    Console {
        command: String,
        /// Whether someone typed it at the console or sent it over the remote console.
        typed: bool,
        complete: tokio::sync::oneshot::Sender<Result<bool, String>>,
    },
    CreateRuntimeWorld {
        name: String,
        dimension: String,
        spawn: [i32; 3],
        seed: i64,
        complete: tokio::sync::oneshot::Sender<RuntimeWorldCreateResult>,
    },
    UnloadRuntimeWorld {
        id: Uuid,
        save: bool,
        complete: tokio::sync::oneshot::Sender<Result<bool, String>>,
    },
    Shutdown {
        complete: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
}
/// A packet is already encoded (or `Arc`-shared when one encoding goes to many players);
/// compression and encryption happen later, in the connection's writer task.
/// Pre-encoded and pre-compressed wire frame shared across multi-viewer broadcasts so `N`
/// recipients reuse one zlib compression pass instead of re-compressing per socket.
#[derive(Debug, Clone)]
pub struct SharedFrame {
    /// The uncompressed body. A chunk keeps only `framed`, see [`shared_frame_only`].
    raw: Option<Arc<[u8]>>,
    raw_len: usize,
    pub framed: Arc<[u8]>,
    pub threshold: Option<usize>,
    pub level: u32,
    pub skip_incompressible: bool,
}

impl SharedFrame {
    /// The uncompressed packet body, unpacked from the frame when only that was kept.
    pub fn raw(&self) -> Arc<[u8]> {
        if let Some(raw) = &self.raw {
            return Arc::clone(raw);
        }
        let mut decoder = ferrite_protocol::FrameDecoder::default();
        decoder.set_compression(self.threshold);
        decoder.feed(&self.framed);
        match decoder.next_frame_ref() {
            Ok(Some(body)) => Arc::from(body),
            // Unreachable: the frame comes from our own encoder.
            _ => Arc::default(),
        }
    }

    /// Length of [`Self::raw`], without unpacking anything.
    pub fn raw_len(&self) -> usize {
        self.raw_len
    }
}

#[derive(Debug, Clone)]
pub enum Outbound {
    Packet(Arc<[u8]>),
    /// Several encoded packets queued as one channel message. The tracker produces a batch per
    /// viewer, so a crowded region does not pay one channel send per entity per player.
    Batch(Vec<Arc<[u8]>>),
    /// Shared read-only batch of encoded packets fanned out to many viewers without cloning the
    /// inner `Arc<[u8]>` slice per recipient.
    SharedPacketBatch(Arc<[Arc<[u8]>]>),
    /// Wire-framed & compressed once for broadcast fan-out; connections matching `(threshold,
    /// level, skip_incompressible)` write `framed` directly without re-running `libdeflate`.
    SharedFrame(Arc<SharedFrame>),
    /// Multiple pre-compressed [`SharedFrame`]s queued as one channel message.
    /// [PATCH NOTE] Eliminates per-target `Budget` atomic `fetch_add` and `mpsc` heap-node pushes
    /// during crowded fan-out (e.g. 800-bot `GlobalRegion::tick` drops ~400k sends/tick to 800/tick).
    SharedBatch(Vec<Arc<SharedFrame>>),
    /// Pre-framed wire bytes already concatenated for the server's compression config.
    /// Eliminates per-frame `Arc<SharedFrame>` atomic refcount contention across worker threads
    /// during crowded fan-out and lets the writer flush the entire batch in one slice copy.
    FramedBytes(Vec<u8>),
    /// Zero-copy shared pre-framed wire bytes for crowded broadcast fan-out.
    SharedFramedBytes(Arc<[u8]>),
    /// Multiple zero-copy shared pre-framed wire byte chunks queued as one channel message,
    /// avoiding O(chunks x viewers) outbound mutex locks during multi-chunk fluid/block flushes.
    SharedFramedBatch(Vec<Arc<[u8]>>),
    /// Zero-copy shared pre-framed wire bytes with one excluded subslice (`bytes[..skip_start]`
    /// followed by `bytes[skip_start + skip_len..]`), so a moving observer in a dense cluster
    /// can receive everyone else's pre-framed updates without copying or allocating.
    SharedFramedExclude {
        bytes: Arc<[u8]>,
        skip_start: u32,
        skip_len: u32,
    },
    Disconnect(String),
    /// Sentinel queued when the byte budget overflows, so the writer wakes on the queue itself
    /// instead of a second `watch` channel (and its per-wait waker registration).
    Overflow,
}
impl Outbound {
    /// Returns the uncompressed packet body bytes regardless of whether this message carries a
    /// pre-compressed wire frame. A batch has no single body, so it returns `None`, and so does a
    /// chunk, whose body is not kept.
    pub fn raw_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Packet(body) => Some(body),
            Self::Batch(_) | Self::SharedPacketBatch(_) => None,
            Self::SharedFrame(shared) => shared.raw.as_deref(),
            Self::SharedBatch(_) => None,
            Self::FramedBytes(_)
            | Self::SharedFramedBytes(_)
            | Self::SharedFramedBatch(_)
            | Self::SharedFramedExclude { .. } => None,
            Self::Disconnect(_) | Self::Overflow => None,
        }
    }
}
thread_local! {
    static PACKET_SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn encode_packet_arc<P: Packet>(p: &P) -> Arc<[u8]> {
    PACKET_SCRATCH.with(|cell| {
        if let Ok(mut bytes) = cell.try_borrow_mut() {
            bytes.clear();
            encode_packet(p, &mut bytes);
            Arc::from(bytes.as_slice())
        } else {
            let mut bytes = Vec::new();
            encode_packet(p, &mut bytes);
            bytes.into()
        }
    })
}

pub fn packet<P: Packet>(p: &P) -> Outbound {
    Outbound::Packet(encode_packet_arc(p))
}
/// Encodes and compresses `raw` once with `encoder` into an `Arc<SharedFrame>`.
pub fn shared_frame_arc(
    encoder: &ferrite_protocol::FrameEncoder,
    raw: Arc<[u8]>,
) -> Arc<SharedFrame> {
    let frame = frame_of(encoder, &raw);
    Arc::new(SharedFrame {
        raw: Some(raw),
        ..frame
    })
}
/// [`shared_frame_arc`] without a copy of the body, for packets that are kept for long: every
/// connection of the server sends the frame as it is.
pub fn shared_frame_only(encoder: &ferrite_protocol::FrameEncoder, raw: &[u8]) -> Arc<SharedFrame> {
    Arc::new(frame_of(encoder, raw))
}
fn frame_of(encoder: &ferrite_protocol::FrameEncoder, raw: &[u8]) -> SharedFrame {
    let (threshold, level, skip_incompressible) = encoder.compression_config();
    SharedFrame {
        raw: None,
        raw_len: raw.len(),
        framed: encoder.encode_to_arc(raw),
        threshold,
        level,
        skip_incompressible,
    }
}
/// Encodes and compresses `raw` once with `encoder` into an [`Outbound::SharedFrame`].
pub fn shared_frame(encoder: &ferrite_protocol::FrameEncoder, raw: Arc<[u8]>) -> Outbound {
    Outbound::SharedFrame(shared_frame_arc(encoder, raw))
}
/// Encodes and compresses packet `p` once with `encoder` for multi-viewer fan-out.
pub fn shared_packet<P: Packet>(encoder: &ferrite_protocol::FrameEncoder, p: &P) -> Outbound {
    shared_frame(encoder, encode_packet_arc(p))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// The connection's byte budget is exhausted; the client is being disconnected.
    Full,
    /// The writer task has already stopped.
    Closed,
}
/// Consumer wait state, kept under the queue lock so producers decide about a wake-up with the
/// same lock hold that pushed their message (no fences needed, no lost wake-ups).
const CONSUMER_RUNNING: u8 = 0;
/// Parked until any message arrives.
const CONSUMER_WAIT_ANY: u8 = 1;
/// Parked inside the batching linger: only a disconnect, an overflow or a closed queue wakes it;
/// ordinary packets are collected when the linger ends, so a burst costs no wake-ups at all.
const CONSUMER_WAIT_URGENT: u8 = 2;

#[derive(Debug)]
struct Inner {
    queue: Vec<Outbound>,
    /// Bytes pushed since the consumer last drained the queue. Accounted under the same lock as
    /// the push, so `send` needs no separate atomic read-modify-write for the budget.
    bytes: usize,
    receiver_alive: bool,
    wait: u8,
}

type CookieWaiter = tokio::sync::oneshot::Sender<Option<Vec<u8>>>;

/// Queue shared by every [`OutboundSender`] clone of one connection and its receiver.
/// The producer hot fields (`limit`, mutex, flags) share one cache line, separate from
/// `notify` and `senders`, so a `send` touches as few remote cache lines as possible.
#[derive(Debug)]
#[repr(C, align(64))]
struct Chan {
    limit: usize,
    inner: Mutex<Inner>,
    overflow: AtomicBool,
    has_items: AtomicBool,
    notify: Notify,
    senders: AtomicUsize,
    /// Number of the tags the client has, see [`crate::registry::set_tags`].
    tags: std::sync::atomic::AtomicU64,
    reconfigure: AtomicBool,
    cookies: Mutex<std::collections::BTreeMap<String, CookieWaiter>>,
}
impl Chan {
    #[inline]
    fn lock(&self) -> parking_lot::MutexGuard<'_, Inner> {
        self.inner.lock()
    }
}
thread_local! {
    /// The writers this thread owes a wake-up, while a [`WakeBatch`] is open on it.
    static OWED_WAKES: std::cell::RefCell<Option<Vec<Arc<Chan>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Holds back the writer wake-ups of this thread's sends until it is dropped.
///
/// A tick thread is outside the runtime, so each wake-up from it goes through the runtime's
/// shared queue: a lock and often a system call for every player, in every tick. The batch wakes
/// them all from one task instead. Packets are queued as usual and keep their order.
///
/// A batch opened while this thread already holds one leaves the wake-ups to the outer one.
#[must_use]
pub struct WakeBatch {
    /// `None` in a nested batch.
    runtime: Option<tokio::runtime::Handle>,
}

impl WakeBatch {
    pub fn new(runtime: tokio::runtime::Handle) -> Self {
        let outer = OWED_WAKES.with_borrow_mut(|owed| {
            let outer = owed.is_none();
            owed.get_or_insert_default();
            outer
        });
        Self {
            runtime: outer.then_some(runtime),
        }
    }
}

impl Drop for WakeBatch {
    fn drop(&mut self) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        let owed = OWED_WAKES.with_borrow_mut(Option::take).unwrap_or_default();
        if !owed.is_empty() {
            drop(runtime.spawn(async move {
                for chan in owed {
                    chan.notify.notify_one();
                }
            }));
        }
    }
}

/// Wakes the writer of `chan`, or leaves that to the open [`WakeBatch`].
fn wake_writer(chan: &Arc<Chan>) {
    let held = OWED_WAKES.with_borrow_mut(|owed| {
        owed.as_mut()
            .map(|owed| owed.push(Arc::clone(chan)))
            .is_some()
    });
    if !held {
        chan.notify.notify_one();
    }
}

/// Per-connection outbound queue. `send` never blocks: ticks push bytes and move on, and a
/// client that stops reading gets its queue capped instead of growing without bound.
#[derive(Debug)]
pub struct OutboundSender {
    chan: Arc<Chan>,
}
impl Clone for OutboundSender {
    fn clone(&self) -> Self {
        self.chan.senders.fetch_add(1, Ordering::Relaxed);
        Self {
            chan: Arc::clone(&self.chan),
        }
    }
}
impl Drop for OutboundSender {
    fn drop(&mut self) {
        if self.chan.senders.fetch_sub(1, Ordering::AcqRel) == 1 {
            let wake = {
                let mut inner = self.chan.lock();
                self.chan.senders.load(Ordering::Acquire) == 0
                    && std::mem::replace(&mut inner.wait, CONSUMER_RUNNING) != 0
            };
            if wake {
                self.chan.notify.notify_one();
            }
        }
    }
}
/// Receiving end owned by the connection's writer task.
#[derive(Debug)]
pub struct OutboundReceiver {
    chan: Arc<Chan>,
    /// Messages already swapped out of the shared queue, oldest first, consumed via `local_head`.
    local: Vec<Outbound>,
    local_head: usize,
}
impl Drop for OutboundReceiver {
    fn drop(&mut self) {
        let mut inner = self.chan.lock();
        inner.receiver_alive = false;
        inner.bytes = 0;
        let queue = std::mem::take(&mut inner.queue);
        drop(inner);
        drop(queue);
    }
}
fn outbound_size(msg: &Outbound) -> usize {
    match msg {
        Outbound::Packet(body) => body.len(),
        Outbound::Batch(packets) => packets.iter().map(|body| body.len()).sum(),
        Outbound::SharedPacketBatch(packets) => packets.iter().map(|body| body.len()).sum(),
        Outbound::SharedFrame(shared) => shared.raw_len(),
        Outbound::SharedBatch(frames) => frames.iter().map(|f| f.raw_len()).sum(),
        Outbound::FramedBytes(bytes) => bytes.len(),
        Outbound::SharedFramedBytes(bytes) => bytes.len(),
        Outbound::SharedFramedBatch(chunks) => chunks.iter().map(|b| b.len()).sum(),
        Outbound::SharedFramedExclude {
            bytes, skip_len, ..
        } => bytes.len().saturating_sub(*skip_len as usize),
        Outbound::Disconnect(_) | Outbound::Overflow => 0,
    }
}
impl OutboundSender {
    /// End this play session and negotiate the current registries on the same socket.
    pub fn reconfigure(&self) -> Result<(), SendError> {
        self.chan.reconfigure.store(true, Ordering::Release);
        self.send(Outbound::Batch(Vec::new()))
    }
    /// Waiters belong to this connection, including across a reconnect with the same UUID.
    pub fn request_cookie(
        &self,
        key: &str,
    ) -> anyhow::Result<tokio::sync::oneshot::Receiver<Option<Vec<u8>>>> {
        anyhow::ensure!(valid_key(key) && key.len() <= 32767, "invalid cookie key");
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut pending = self.chan.cookies.lock();
        pending.retain(|_, tx| !tx.is_closed());
        anyhow::ensure!(
            pending.len() < 32 && !pending.contains_key(key),
            "cookie request pending or limit reached"
        );
        self.send(packet(&CookieRequest { key: key.into() }))
            .map_err(|_| anyhow::anyhow!("closed connection"))?;
        pending.insert(key.to_owned(), tx);
        Ok(rx)
    }
    pub fn store_cookie(&self, key: &str, payload: Vec<u8>) -> anyhow::Result<()> {
        anyhow::ensure!(
            valid_key(key) && key.len() <= 32767 && payload.len() <= 5120,
            "invalid cookie"
        );
        self.send(packet(&StoreCookie {
            key: key.into(),
            payload,
        }))
        .map_err(|_| anyhow::anyhow!("closed connection"))
    }
    pub(crate) fn answer_cookie(&self, response: CookieResponse) {
        if let Some(tx) = self.chan.cookies.lock().remove(&response.key) {
            let _ = tx.send(response.payload);
        }
    }

    /// `limit` is the maximum number of still-uncompressed packet bytes queued for this
    /// connection.
    pub fn channel(limit: usize) -> (Self, OutboundReceiver) {
        let chan = Arc::new(Chan {
            reconfigure: AtomicBool::new(false),
            cookies: Default::default(),
            limit,
            inner: Mutex::new(Inner {
                queue: Vec::new(),
                bytes: 0,
                receiver_alive: true,
                wait: CONSUMER_RUNNING,
            }),
            senders: AtomicUsize::new(1),
            tags: std::sync::atomic::AtomicU64::new(0),
            notify: Notify::new(),
            overflow: AtomicBool::new(false),
            has_items: AtomicBool::new(false),
        });
        (
            Self {
                chan: Arc::clone(&chan),
            },
            OutboundReceiver {
                chan,
                local: Vec::new(),
                local_head: 0,
            },
        )
    }
    /// Notes which tags the client was sent; the number before is returned.
    pub fn set_tags_version(&self, version: u64) -> u64 {
        self.chan.tags.swap(version, Ordering::Relaxed)
    }
    /// Queue a packet without blocking. A full queue latches the connection into the
    /// "Timed out" path and drops this packet.
    pub fn send(&self, msg: Outbound) -> Result<(), SendError> {
        let chan = &*self.chan;
        if chan.overflow.load(Ordering::Acquire) {
            return Err(SendError::Closed);
        }
        let size = outbound_size(&msg);
        let urgent = matches!(msg, Outbound::Disconnect(_));
        let mut inner = chan.lock();
        if !inner.receiver_alive {
            return Err(SendError::Closed);
        }
        if inner.bytes + size > chan.limit {
            // The sentinel carries no bytes, so it never affects the budget accounting; it
            // wakes the writer through the queue it already awaits.
            let first = !chan.overflow.swap(true, Ordering::AcqRel);
            let wake = first && {
                inner.queue.push(Outbound::Overflow);
                chan.has_items.store(true, Ordering::Release);
                std::mem::replace(&mut inner.wait, CONSUMER_RUNNING) != CONSUMER_RUNNING
            };
            drop(inner);
            if wake {
                chan.notify.notify_one();
            }
            return Err(SendError::Full);
        }
        inner.bytes += size;
        inner.queue.push(msg);
        chan.has_items.store(true, Ordering::Release);
        let wake = match inner.wait {
            CONSUMER_RUNNING => false,
            CONSUMER_WAIT_URGENT if !urgent => false,
            _ => {
                inner.wait = CONSUMER_RUNNING;
                true
            }
        };
        drop(inner);
        if wake {
            if urgent {
                chan.notify.notify_one();
            } else {
                wake_writer(&self.chan);
            }
        }
        Ok(())
    }
    pub fn is_overflowed(&self) -> bool {
        self.chan.overflow.load(Ordering::Acquire)
    }
}
/// One step of the writer task: a queued packet, a latched overflow, or a closed queue.
#[derive(Debug)]
pub enum Incoming {
    Message(Outbound),
    Overflow,
    Closed,
}
enum Poll {
    Message(Outbound),
    Closed,
    Wait,
}
impl OutboundReceiver {
    pub(crate) fn reconfiguring(&self) -> bool {
        self.chan.reconfigure.load(Ordering::Acquire)
    }
    /// Swaps everything producers queued into `local` in O(1), refunding the whole byte budget.
    /// With `park` set, an empty queue also registers the consumer for a wake-up under the same
    /// lock. Non-blocking `try_recv` (`park == CONSUMER_RUNNING`) skips the mutex completely when
    /// `has_items` is false.
    fn poll(&mut self, park: u8) -> Poll {
        if self.local_head < self.local.len() {
            let msg = std::mem::replace(&mut self.local[self.local_head], Outbound::Overflow);
            self.local_head += 1;
            if self.local_head == self.local.len() {
                self.local.clear();
                self.local_head = 0;
            }
            return Poll::Message(msg);
        }
        if park == CONSUMER_RUNNING && !self.chan.has_items.load(Ordering::Acquire) {
            return Poll::Wait;
        }
        let mut inner = self.chan.lock();
        if inner.queue.is_empty() {
            if self.chan.senders.load(Ordering::Acquire) == 0 {
                return Poll::Closed;
            }
            if park != CONSUMER_RUNNING {
                inner.wait = park;
            }
            return Poll::Wait;
        }
        inner.bytes = 0;
        inner.wait = CONSUMER_RUNNING;
        self.chan.has_items.store(false, Ordering::Release);
        std::mem::swap(&mut self.local, &mut inner.queue);
        drop(inner);
        let msg = std::mem::replace(&mut self.local[0], Outbound::Overflow);
        self.local_head = 1;
        if self.local_head == self.local.len() {
            self.local.clear();
            self.local_head = 0;
        }
        Poll::Message(msg)
    }
    pub async fn recv(&mut self) -> Option<Outbound> {
        loop {
            match self.poll(CONSUMER_WAIT_ANY) {
                Poll::Message(Outbound::Overflow) | Poll::Closed => return None,
                Poll::Message(msg) => return Some(msg),
                Poll::Wait => self.chan.notify.notified().await,
            }
        }
    }
    pub fn try_recv(&mut self) -> Option<Outbound> {
        match self.poll(CONSUMER_RUNNING) {
            Poll::Message(Outbound::Overflow) | Poll::Closed | Poll::Wait => None,
            Poll::Message(msg) => Some(msg),
        }
    }
    /// Wait for the next packet. Cancel-safe: used directly inside the writer's `select!`.
    /// A latched overflow wakes `next` even when packets are still queued, so the writer can
    /// drop the backlog and deliver the disconnect promptly.
    pub async fn next(&mut self) -> Incoming {
        self.next_parked(CONSUMER_WAIT_ANY).await
    }
    /// Like [`Self::next`], for the batching linger: when the queue is empty, only a
    /// disconnect, an overflow or a closed queue wakes the caller. Ordinary packets that arrive
    /// meanwhile stay queued for the `try_recv` drain once the linger ends, so a crowded
    /// fan-out does not wake the writer task once per packet.
    pub async fn next_lingering(&mut self) -> Incoming {
        self.next_parked(CONSUMER_WAIT_URGENT).await
    }
    async fn next_parked(&mut self, park: u8) -> Incoming {
        loop {
            if self.chan.overflow.load(Ordering::Acquire) {
                return Incoming::Overflow;
            }
            match self.poll(park) {
                Poll::Message(Outbound::Overflow) => return Incoming::Overflow,
                Poll::Message(msg) => return Incoming::Message(msg),
                Poll::Closed => return Incoming::Closed,
                Poll::Wait => self.chan.notify.notified().await,
            }
        }
    }
    pub fn overflowed(&self) -> bool {
        self.chan.overflow.load(Ordering::Acquire)
    }
    /// Drop every queued packet and refund its budget. Used once the connection is closing.
    pub fn discard(&mut self) {
        self.local.clear();
        self.local_head = 0;
        let mut inner = self.chan.lock();
        inner.bytes = 0;
        self.chan.has_items.store(false, Ordering::Release);
        let queue = std::mem::take(&mut inner.queue);
        drop(inner);
        drop(queue);
    }
}
pub fn decode_play(data: &[u8]) -> Result<Option<ServerboundPlay>, DecodeError> {
    let mut b = data;
    let id = VarInt::decode(&mut b)?.0;
    decode_play_after_id(id, b)
}

/// Decodes a play packet body when the caller already read its packet id.
pub fn decode_play_after_id(id: i32, mut b: &[u8]) -> Result<Option<ServerboundPlay>, DecodeError> {
    Ok(match id {
        16 => Some(ServerboundPlay::ConfigurationAcknowledged(
            ConfigurationAcknowledged::decode(&mut b)?,
        )),
        23 => Some(ServerboundPlay::DebugSubscriptionRequest(
            DebugSubscriptionRequest::decode(&mut b)?,
        )),
        25 => Some(ServerboundPlay::EntityTagQuery(EntityTagQuery::decode(
            &mut b,
        )?)),
        27 => Some(ServerboundPlay::JigsawGenerate(JigsawGenerate::decode(
            &mut b,
        )?)),
        51 => Some(ServerboundPlay::SeenAdvancements(SeenAdvancements::decode(
            &mut b,
        )?)),
        56 => Some(ServerboundPlay::SetCommandMinecart(
            SetCommandMinecart::decode(&mut b)?,
        )),
        60 => Some(ServerboundPlay::SetStructureBlock(Box::new(
            SetStructureBlock::decode(&mut b)?,
        ))),
        61 => Some(ServerboundPlay::SetTestBlock(SetTestBlock::decode(&mut b)?)),
        63 => Some(ServerboundPlay::SpectatorAction(SpectatorAction::decode(
            &mut b,
        )?)),
        65 => Some(ServerboundPlay::TestInstanceBlockAction(Box::new(
            TestInstanceBlockAction::decode(&mut b)?,
        ))),
        68 => Some(ServerboundPlay::CustomClickAction(Box::new(
            CustomClickAction::decode(&mut b)?,
        ))),
        0 => Some(ServerboundPlay::Confirm(ConfirmTeleport::decode(&mut b)?)),
        6 => Some(ServerboundPlay::ChatAck(ServerboundChatAck::decode(
            &mut b,
        )?)),
        47 => Some(ServerboundPlay::RecipeBookSettings {
            book: VarInt::decode(&mut b)?.0,
            open: bool::decode(&mut b)?,
            filtering: bool::decode(&mut b)?,
        }),
        48 => Some(ServerboundPlay::RecipeSeen {
            display: VarInt::decode(&mut b)?.0,
        }),
        7 => Some(ServerboundPlay::ChatCommand(
            ServerboundChatCommand::decode(&mut b)?,
        )),
        8 => Some(ServerboundPlay::ChatCommandSigned(
            ServerboundChatCommandSigned::decode(&mut b)?,
        )),
        9 => Some(ServerboundPlay::Chat(Box::new(ServerboundChat::decode(
            &mut b,
        )?))),
        10 => Some(ServerboundPlay::ChatSessionUpdate(
            ServerboundChatSessionUpdate::decode(&mut b)?,
        )),
        11 => Some(ServerboundPlay::ChunkBatchReceived(
            ChunkBatchReceived::decode(&mut b)?.chunks_per_tick,
        )),
        30 => Some(ServerboundPlay::Position(MovePosition::decode(&mut b)?)),
        31 => Some(ServerboundPlay::PositionRotation(
            MovePositionRotation::decode(&mut b)?,
        )),
        32 => Some(ServerboundPlay::Rotation(MoveRotation::decode(&mut b)?)),
        33 => Some(ServerboundPlay::Flags(MoveFlags::decode(&mut b)?)),
        18 => Some(ServerboundPlay::ContainerClick(ContainerClick::decode(
            &mut b,
        )?)),
        17 => Some(ServerboundPlay::ContainerButtonClick(
            ContainerButtonClick::decode(&mut b)?,
        )),
        19 => Some(ServerboundPlay::ContainerClose(
            ServerboundContainerClose::decode(&mut b)?.window.0,
        )),
        1 => Some(ServerboundPlay::Attack(
            ferrite_protocol::packets::play::ServerboundAttack::decode(&mut b)?,
        )),
        2 => Some(ServerboundPlay::BlockEntityTagQuery(
            BlockEntityTagQuery::decode(&mut b)?,
        )),
        26 => Some(ServerboundPlay::Interact(
            ferrite_protocol::packets::play::ServerboundInteract::decode(&mut b)?,
        )),
        49 => Some(ServerboundPlay::RenameItem(RenameItem::decode(&mut b)?)),
        39 => Some(ServerboundPlay::PlaceRecipe(
            ferrite_protocol::packets::play::PlaceRecipe::decode(&mut b)?,
        )),
        53 => Some(ServerboundPlay::SetBeacon(SetBeacon::decode(&mut b)?)),
        52 => Some(ServerboundPlay::SelectTrade(SelectTrade::decode(&mut b)?)),
        41 => Some(ServerboundPlay::PlayerAction(PlayerAction::decode(&mut b)?)),
        43 => Some(ServerboundPlay::PlayerInput(PlayerInput::decode(&mut b)?)),
        34 => Some(ServerboundPlay::MoveVehicle(
            ferrite_protocol::packets::play::ServerboundMoveVehicle::decode(&mut b)?,
        )),
        21 => {
            let response = CookieResponse::decode(&mut b)?;
            if !b.is_empty()
                || !valid_key(&response.key)
                || response.payload.as_ref().is_some_and(|v| v.len() > 5120)
            {
                return Err(DecodeError::Invalid("cookie response"));
            }
            Some(ServerboundPlay::CookieResponse(response))
        }
        22 => Some(ServerboundPlay::CustomPayload(
            ServerboundCustomPayload::decode(&mut b)?,
        )),
        50 => Some(ServerboundPlay::ResourcePackResponse(
            ResourcePackResponse::decode(&mut b)?,
        )),
        42 => Some(ServerboundPlay::PlayerCommand(
            ServerboundPlayerCommand::decode(&mut b)?,
        )),
        62 => Some(ServerboundPlay::SignUpdate(SignUpdate::decode(&mut b)?)),
        54 => Some(ServerboundPlay::SetHeldItem(SetHeldItem::decode(&mut b)?)),
        55 => Some(ServerboundPlay::SetCommandBlock(
            ferrite_protocol::packets::play::SetCommandBlock::decode(&mut b)?,
        )),
        57 => Some(ServerboundPlay::CreativeSlot(CreativeSlot::decode(&mut b)?)),
        66 => Some(ServerboundPlay::UseItemOn(UseItemOn::decode(&mut b)?)),
        67 => Some(ServerboundPlay::UseItem(Box::new(
            ferrite_protocol::packets::play::ServerboundUseItem::decode(&mut b)?,
        ))),
        12 => Some(ServerboundPlay::ClientCommand(
            ferrite_protocol::packets::play::ServerboundClientCommand::decode(&mut b)?,
        )),
        44 => {
            PlayerLoaded::decode(&mut b)?;
            Some(ServerboundPlay::Loaded)
        }
        3 => Some(ServerboundPlay::BundleItemSelected(
            ServerboundBundleItemSelected::decode(&mut b)?,
        )),
        5 => Some(ServerboundPlay::ChangeGameMode(
            ServerboundChangeGameMode::decode(&mut b)?,
        )),
        13 => {
            ServerboundClientTickEnd::decode(&mut b)?;
            Some(ServerboundPlay::ClientTickEnd)
        }
        14 => Some(ServerboundPlay::ClientInfo(Box::new(
            ServerboundClientInfoPlay::decode(&mut b)?,
        ))),
        24 => Some(ServerboundPlay::EditBook(Box::new(
            ServerboundEditBook::decode(&mut b)?,
        ))),
        36 => Some(ServerboundPlay::PickItemFromBlock(
            ServerboundPickItemFromBlock::decode(&mut b)?,
        )),
        37 => Some(ServerboundPlay::PickItemFromEntity(
            ServerboundPickItemFromEntity::decode(&mut b)?,
        )),
        40 => Some(ServerboundPlay::PlayerAbilities(
            ServerboundPlayerAbilities::decode(&mut b)?,
        )),
        46 => {
            ServerboundPunch::decode(&mut b)?;
            Some(ServerboundPlay::Punch)
        }
        59 => Some(ServerboundPlay::SetJigsawBlock(Box::new(
            ServerboundSetJigsawBlock::decode(&mut b)?,
        ))),
        4 => Some(ServerboundPlay::ChangeDifficulty(
            ServerboundChangeDifficulty::decode(&mut b)?,
        )),
        15 => Some(ServerboundPlay::CommandSuggestion(
            ServerboundCommandSuggestion::decode(&mut b)?,
        )),
        20 => Some(ServerboundPlay::ContainerSlotStateChanged(
            ServerboundContainerSlotStateChanged::decode(&mut b)?,
        )),
        29 => Some(ServerboundPlay::LockDifficulty(
            ServerboundLockDifficulty::decode(&mut b)?,
        )),
        35 => Some(ServerboundPlay::PaddleBoat(ServerboundPaddleBoat::decode(
            &mut b,
        )?)),
        38 => Some(ServerboundPlay::PingRequest(PlayPingRequest::decode(
            &mut b,
        )?)),
        45 => Some(ServerboundPlay::Pong(ServerboundPong::decode(&mut b)?)),
        58 => Some(ServerboundPlay::SetGameRule(SetGameRule::decode(&mut b)?)),
        64 => Some(ServerboundPlay::TeleportToEntity(
            ServerboundTeleportToEntity::decode(&mut b)?,
        )),
        _ => None,
    })
}

#[cfg(test)]
mod recipe_book_tests {
    use super::*;
    #[test]
    fn seen_recipe_decodes_the_display_id() {
        // Display id 300 is the VarInt `ac 02`.
        let packet = decode_play(&[48, 0xac, 0x02]).unwrap().unwrap();
        assert!(matches!(
            packet,
            ServerboundPlay::RecipeSeen { display: 300 }
        ));
        assert!(decode_play(&[48]).is_err());
    }

    #[test]
    fn change_settings_decodes() {
        let packet = decode_play(&[47, 2, 1, 0]).unwrap().unwrap();
        assert!(matches!(
            packet,
            ServerboundPlay::RecipeBookSettings {
                book: 2,
                open: true,
                filtering: false
            }
        ));
    }
}
#[cfg(test)]
mod queue_tests {
    use super::*;

    #[tokio::test]
    async fn a_batch_is_one_message_and_releases_its_full_byte_budget() {
        let (tx, mut rx) = OutboundSender::channel(10);
        let batch = Outbound::Batch(vec![
            Arc::from([1u8, 2, 3].as_slice()),
            Arc::from([4u8, 5].as_slice()),
        ]);
        tx.send(batch).unwrap();
        let received = rx.recv().await.unwrap();
        let Outbound::Batch(packets) = received else {
            panic!("expected a batch");
        };
        assert_eq!(packets.len(), 2);
        assert_eq!(&*packets[0], &[1, 2, 3]);
        assert_eq!(&*packets[1], &[4, 5]);
        // The whole batch's five bytes were refunded when the writer took it.
        tx.send(Outbound::Packet(Arc::from([6u8; 5].as_slice())))
            .unwrap();
    }

    #[test]
    fn a_frame_without_its_body_gives_the_body_back() {
        use ferrite_protocol::FrameEncoder;
        let small = vec![7u8; 100];
        let large: Vec<u8> = (0..60_000u32).map(|i| (i % 251) as u8).collect();
        // xorshift output does not compress, so the encoder stores it as it is.
        let mut state = 1u32;
        let noise: Vec<u8> = std::iter::repeat_with(|| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .take(5000)
        .collect();
        for threshold in [None, Some(0), Some(256)] {
            let encoder = FrameEncoder::new_compressed(threshold, 6, true);
            for body in [&small, &large, &noise] {
                let whole = shared_frame_arc(&encoder, body.as_slice().into());
                let only = shared_frame_only(&encoder, body);
                assert_eq!(only.framed, whole.framed);
                assert_eq!(only.raw_len(), body.len());
                assert_eq!(&*only.raw(), body.as_slice());
                assert_eq!(&*whole.raw(), body.as_slice());
                assert_eq!(
                    outbound_size(&Outbound::SharedFrame(only)),
                    outbound_size(&Outbound::SharedFrame(whole))
                );
            }
        }
    }

    #[tokio::test]
    async fn a_shared_batch_is_one_message_and_releases_its_full_byte_budget() {
        let frame = |raw: &[u8]| {
            Arc::new(SharedFrame {
                raw: Some(Arc::from(raw)),
                raw_len: raw.len(),
                framed: Arc::from(raw),
                threshold: None,
                level: 0,
                skip_incompressible: false,
            })
        };
        let (tx, mut rx) = OutboundSender::channel(10);
        tx.send(Outbound::SharedBatch(vec![
            frame(&[1, 2, 3]),
            frame(&[4, 5]),
        ]))
        .unwrap();
        let Outbound::SharedBatch(frames) = rx.recv().await.unwrap() else {
            panic!("expected a shared batch");
        };
        assert_eq!(frames.len(), 2);
        assert_eq!(&*frames[1].raw(), &[4, 5]);
        tx.send(Outbound::Packet(Arc::from([6u8; 5].as_slice())))
            .unwrap();
    }

    #[tokio::test]
    async fn queue_rejects_when_byte_budget_is_exhausted() {
        let (tx, mut rx) = OutboundSender::channel(8);
        let packet = || Outbound::Packet(Arc::from([0u8; 4].as_slice()));
        tx.send(packet()).unwrap();
        tx.send(packet()).unwrap();
        assert_eq!(tx.send(packet()).unwrap_err(), SendError::Full);
        assert!(rx.overflowed());
        let incoming = tokio::time::timeout(std::time::Duration::from_secs(1), rx.next())
            .await
            .expect("overflow must wake the writer");
        assert!(matches!(incoming, Incoming::Overflow));
        // Overflow is latched: the connection is being torn down, so later packets are dropped.
        assert_eq!(tx.send(packet()).unwrap_err(), SendError::Closed);
        let first = rx.recv().await.unwrap();
        assert!(matches!(first, Outbound::Packet(_)));
        rx.discard();
    }
}
#[cfg(test)]
mod queue_concurrency_tests {
    use super::*;
    use std::time::Duration;

    fn flatten(msg: Outbound, out: &mut Vec<Vec<u8>>) {
        match msg {
            Outbound::Packet(body) => out.push(body.to_vec()),
            Outbound::Batch(packets) => out.extend(packets.iter().map(|p| p.to_vec())),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Several producers interleave single packets and batches; each producer's packets must
    /// arrive complete and in its own send order, with exactly the bytes that were sent.
    #[tokio::test]
    async fn interleaved_single_and_batch_sends_keep_order_and_bytes() {
        const THREADS: u8 = 4;
        const PER_THREAD: u32 = 2000;
        let (tx, mut rx) = OutboundSender::channel(usize::MAX / 2);
        let handles: Vec<_> = (0..THREADS)
            .map(|t| {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let mut seq = 0u32;
                    while seq < PER_THREAD {
                        let packet = |n: u32| -> Arc<[u8]> {
                            let mut v = vec![t];
                            v.extend_from_slice(&n.to_be_bytes());
                            v.extend(std::iter::repeat_n(t ^ 0x5a, (n % 7) as usize));
                            v.into()
                        };
                        if seq.is_multiple_of(3) {
                            let batch: Vec<_> =
                                (seq..(seq + 3).min(PER_THREAD)).map(packet).collect();
                            seq += batch.len() as u32;
                            tx.send(Outbound::Batch(batch)).unwrap();
                        } else {
                            tx.send(Outbound::Packet(packet(seq))).unwrap();
                            seq += 1;
                        }
                    }
                })
            })
            .collect();
        drop(tx);
        let mut got = Vec::new();
        while let Some(msg) = rx.recv().await {
            flatten(msg, &mut got);
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(got.len(), THREADS as usize * PER_THREAD as usize);
        let mut next = [0u32; THREADS as usize];
        for p in got {
            let t = p[0];
            let n = u32::from_be_bytes(p[1..5].try_into().unwrap());
            assert_eq!(n, next[t as usize], "producer {t} reordered");
            next[t as usize] += 1;
            assert_eq!(p.len(), 5 + (n % 7) as usize);
            assert!(p[5..].iter().all(|b| *b == t ^ 0x5a));
        }
    }

    /// The limit is the same as before: exactly `limit` queued bytes fit, one more does not,
    /// and draining refunds the budget.
    #[tokio::test]
    async fn byte_limit_triggers_at_exactly_the_same_threshold() {
        let (tx, mut rx) = OutboundSender::channel(10);
        let pkt = |n: usize| Outbound::Packet(Arc::from(vec![0u8; n]));
        tx.send(pkt(4)).unwrap();
        tx.send(Outbound::Batch(vec![
            Arc::from([0u8; 3].as_slice()),
            Arc::from([0u8; 3].as_slice()),
        ]))
        .unwrap(); // 10 bytes queued: exactly the limit
        assert!(!rx.overflowed());
        assert_eq!(tx.send(pkt(1)).unwrap_err(), SendError::Full);
        assert!(rx.overflowed() && tx.is_overflowed());
        assert_eq!(tx.send(pkt(0)).unwrap_err(), SendError::Closed);
        rx.discard();

        // After draining, the freed budget is usable again (limit is on queued bytes).
        let (tx, mut rx) = OutboundSender::channel(10);
        tx.send(pkt(10)).unwrap();
        assert!(rx.try_recv().is_some());
        tx.send(pkt(10)).unwrap();
        assert_eq!(tx.send(pkt(1)).unwrap_err(), SendError::Full);
        // Zero-size control messages never count against the budget.
        let (tx, _rx) = OutboundSender::channel(0);
        tx.send(Outbound::Disconnect("bye".into())).unwrap();
    }

    #[tokio::test]
    async fn dropping_every_sender_closes_after_the_backlog() {
        let (tx, mut rx) = OutboundSender::channel(100);
        let tx2 = tx.clone();
        tx.send(Outbound::Packet(Arc::from([1u8].as_slice())))
            .unwrap();
        drop(tx);
        assert!(matches!(rx.next().await, Incoming::Message(_)));
        let waiting = tokio::spawn(async move { (rx.next().await, rx) });
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(tx2);
        let (incoming, _rx) = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("closing must wake the writer")
            .unwrap();
        assert!(matches!(incoming, Incoming::Closed));
    }

    /// A lost wake-up would park the writer with packets queued. Producers send single packets
    /// at irregular gaps (so the consumer parks between most of them) from several threads while
    /// the consumer alternates plain and lingering waits; every packet must arrive promptly.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parked_consumer_never_misses_a_packet() {
        const THREADS: usize = 4;
        const PER_THREAD: usize = 1500;
        let (tx, mut rx) = OutboundSender::channel(usize::MAX / 2);
        let producers: Vec<_> = (0..THREADS)
            .map(|t| {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let mut state = 0x9e37_79b9u32.wrapping_mul(t as u32 + 1);
                    for n in 0..PER_THREAD {
                        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        if state >> 28 < 3 {
                            std::thread::sleep(Duration::from_micros(u64::from(
                                (state >> 20) & 0x3ff,
                            )));
                        }
                        let mut body = vec![t as u8];
                        body.extend_from_slice(&(n as u32).to_be_bytes());
                        tx.send(Outbound::Packet(body.into())).unwrap();
                    }
                })
            })
            .collect();
        drop(tx);
        let mut next = [0u32; THREADS];
        let mut total = 0;
        let mut lingering = false;
        while total < THREADS * PER_THREAD {
            lingering = !lingering;
            let step = async {
                if lingering {
                    // A lingering wait is only woken by urgent messages; fall back to a plain
                    // drain after a short linger, as the writer does.
                    match tokio::time::timeout(Duration::from_millis(2), rx.next_lingering()).await
                    {
                        Ok(incoming) => incoming,
                        Err(_) => match rx.try_recv() {
                            Some(msg) => Incoming::Message(msg),
                            None => rx.next().await,
                        },
                    }
                } else {
                    rx.next().await
                }
            };
            let incoming = tokio::time::timeout(Duration::from_secs(5), step)
                .await
                .expect("the consumer stayed parked with packets queued");
            let Incoming::Message(Outbound::Packet(body)) = incoming else {
                panic!("queue closed early after {total} packets");
            };
            let t = usize::from(body[0]);
            let n = u32::from_be_bytes(body[1..5].try_into().unwrap());
            assert_eq!(n, next[t], "producer {t} reordered");
            next[t] += 1;
            total += 1;
        }
        for p in producers {
            p.join().unwrap();
        }
        assert!(matches!(rx.next().await, Incoming::Closed));
    }

    #[tokio::test]
    async fn send_after_the_receiver_is_dropped_reports_closed() {
        let (tx, rx) = OutboundSender::channel(100);
        drop(rx);
        let err = tx
            .send(Outbound::Packet(Arc::from([1u8].as_slice())))
            .unwrap_err();
        assert_eq!(err, SendError::Closed);
    }

    #[tokio::test]
    async fn a_wake_batch_wakes_the_writer_when_it_is_dropped() {
        let (tx, mut rx) = OutboundSender::channel(1024);
        let waiting = tokio::spawn(async move { rx.next().await });
        tokio::task::yield_now().await;
        let batch = WakeBatch::new(tokio::runtime::Handle::current());
        tx.send(Outbound::Packet(Arc::from([1u8].as_slice())))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished(), "the wake-up is held back");
        drop(batch);
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the batch must wake the writer")
            .unwrap();
    }

    #[tokio::test]
    async fn a_nested_wake_batch_leaves_the_wake_up_to_the_outer_one() {
        let (tx, mut rx) = OutboundSender::channel(1024);
        let waiting = tokio::spawn(async move { rx.next().await });
        tokio::task::yield_now().await;
        let outer = WakeBatch::new(tokio::runtime::Handle::current());
        {
            let _inner = WakeBatch::new(tokio::runtime::Handle::current());
            tx.send(Outbound::Packet(Arc::from([1u8].as_slice())))
                .unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished(), "the outer batch still holds it");
        drop(outer);
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the outer batch must wake the writer")
            .unwrap();
    }

    /// While lingering, ordinary packets do not wake the consumer, but a disconnect and an
    /// overflow still do.
    #[tokio::test]
    async fn lingering_consumer_wakes_only_for_urgent_messages() {
        let (tx, mut rx) = OutboundSender::channel(8);
        let waiting = tokio::spawn(async move {
            let incoming = rx.next_lingering().await;
            (incoming, rx)
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        tx.send(Outbound::Packet(Arc::from([1u8].as_slice())))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(
            !waiting.is_finished(),
            "a plain packet must not wake the lingering writer"
        );
        tx.send(Outbound::Disconnect("x".into())).unwrap();
        let (incoming, mut rx) = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("disconnect must wake the lingering writer")
            .unwrap();
        // The queued packet is delivered first, in order.
        assert!(matches!(incoming, Incoming::Message(Outbound::Packet(_))));
        assert!(matches!(rx.try_recv(), Some(Outbound::Disconnect(_))));

        let (tx, mut rx) = OutboundSender::channel(2);
        let waiting = tokio::spawn(async move { rx.next_lingering().await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(
            tx.send(Outbound::Packet(Arc::from([0u8; 3].as_slice())))
                .unwrap_err(),
            SendError::Full
        );
        let incoming = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("overflow must wake the lingering writer")
            .unwrap();
        assert!(matches!(incoming, Incoming::Overflow));
    }
}
#[cfg(test)]
mod interaction_tests {
    use super::*;
    #[test]
    fn routes_interaction_packets() {
        let mut bytes = Vec::new();
        encode_packet(
            &PlayerAction {
                status: VarInt(0),
                location: 0,
                face: 1,
                sequence: VarInt(3),
            },
            &mut bytes,
        );
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::PlayerAction(_))
        ));
    }
    #[test]
    fn routes_survival_input_packets() {
        use ferrite_protocol::packets::play::{
            ServerboundClientCommand, ServerboundPlayerCommand, ServerboundUseItem,
        };
        let mut bytes = Vec::new();
        encode_packet(&ServerboundClientCommand { action: VarInt(0) }, &mut bytes);
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::ClientCommand(ServerboundClientCommand {
                action: VarInt(0)
            }))
        ));
        let mut bytes = Vec::new();
        encode_packet(
            &ServerboundUseItem {
                hand: VarInt(0),
                sequence: VarInt(7),
                yaw: 0.0,
                pitch: 0.0,
            },
            &mut bytes,
        );
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::UseItem(_))
        ));
        let mut bytes = Vec::new();
        encode_packet(
            &ServerboundPlayerCommand {
                entity_id: VarInt(3),
                action: VarInt(3),
                data: VarInt(0),
            },
            &mut bytes,
        );
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::PlayerCommand(_))
        ));
    }

    #[test]
    fn routes_signed_chat_and_acknowledgements() {
        use ferrite_protocol::packets::play::{LastSeenUpdate, MessageSignature};
        let mut bytes = Vec::new();
        encode_packet(
            &ServerboundChat {
                message: "hello".into(),
                timestamp: 1,
                salt: 2,
                signature: Some(MessageSignature([7; 256])),
                last_seen: LastSeenUpdate::new(0, &[1], 0),
            },
            &mut bytes,
        );
        let Some(ServerboundPlay::Chat(chat)) = decode_play(&bytes).unwrap() else {
            panic!("expected chat");
        };
        assert_eq!(chat.message, "hello");
        assert!(chat.signature.is_some());

        let mut bytes = Vec::new();
        encode_packet(&ServerboundChatAck { offset: VarInt(4) }, &mut bytes);
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::ChatAck(ServerboundChatAck {
                offset: VarInt(4)
            }))
        ));

        bytes.clear();
        encode_packet(&PlayPingRequest { time: 42_000 }, &mut bytes);
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::PingRequest(PlayPingRequest {
                time: 42_000
            }))
        ));

        bytes.clear();
        encode_packet(&ServerboundPong { id: 9 }, &mut bytes);
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::Pong(ServerboundPong { id: 9 }))
        ));

        bytes.clear();
        encode_packet(
            &SetGameRule {
                entries: vec![("minecraft:keep_inventory".into(), "true".into())],
            },
            &mut bytes,
        );
        assert!(matches!(
            decode_play(&bytes).unwrap(),
            Some(ServerboundPlay::SetGameRule(SetGameRule { entries }))
                if entries == vec![("minecraft:keep_inventory".to_owned(), "true".to_owned())]
        ));
    }
}

#[test]
fn cookie_requests_are_bounded_and_connection_local() {
    let (tx, _rx) = OutboundSender::channel(32768);
    let (other, _other_rx) = OutboundSender::channel(32768);
    assert!(tx.store_cookie("test:key", vec![1; 5121]).is_err());
    assert!(tx.request_cookie("bad key").is_err());
    let mut wait = tx.request_cookie("test:key").unwrap();
    assert!(tx.request_cookie("test:key").is_err());
    let reply = CookieResponse {
        key: "test:key".into(),
        payload: Some(vec![1, 2, 3]),
    };
    other.answer_cookie(reply.clone());
    assert!(wait.try_recv().is_err());
    tx.answer_cookie(reply);
    assert_eq!(wait.try_recv().unwrap(), Some(vec![1, 2, 3]));
    let mut bytes = Vec::new();
    encode_packet(
        &CookieResponse {
            key: "test:key".into(),
            payload: Some(vec![0; 5121]),
        },
        &mut bytes,
    );
    assert!(decode_play(&bytes).is_err());
}
