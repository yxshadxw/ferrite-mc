//! The locator bar: every player is a waypoint transmitter and every other player in the same
//! dimension receives it, the way `ServerWaypointManager` connects them. The kind of connection
//! follows vanilla: beyond 332 blocks an azimuth, inside the receiver's view distance an exact
//! position, otherwise the chunk. `/waypoint modify` styles and colors are applied to the icon.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::fx::{FxMap, FxSet};
use ferrite_net::game::Outbound;
use ferrite_protocol::packets::play::{TrackedWaypoint, WaypointData};
use ferrite_protocol::{Encode, FrameEncoder, Packet, VarInt};
use uuid::Uuid;

use super::commands::OnlinePlayer;
use super::commands_more::WaypointStyle;

const FAR: f64 = 332.0;
/// Vanilla re-sends an azimuth only after it moved by half a degree.
const AZIMUTH_STEP: f32 = 0.008_726_646;
/// `cos²` of 98% of [`AZIMUTH_STEP`]: a direction closer than that cannot need a new azimuth.
const AZIMUTH_KEEP_COS_SQ: f64 = 0.999_926_863_1;
const DEFAULT_STYLE: &str = "minecraft:default";

/// What a receiver was last told about one source, in 12 bytes: there is one per pair of players,
/// so at 2,000 players four million of them are held and walked.
///
/// The position itself is not stored. A source numbers each block, chunk and look it had (see
/// [`PrevSource`]), and a pair is brought up to date at every sync, so equal numbers mean the
/// receiver already has the current value.
#[derive(Debug, Clone, Copy, Default)]
struct Sent {
    /// Look number `<< 2 |` one of the `KIND_` values; 0 when nothing is tracked.
    tag: u32,
    /// The block or chunk number, or the bits of the azimuth.
    value: u32,
    /// Receiver-minus-source direction at the sync that sent an azimuth, scaled to `i16`. It
    /// lets the next sync test the half-degree threshold with a dot product instead of
    /// recomputing `atan2` for every far pair.
    az_dir: [i16; 2],
}

const KIND_MASK: u32 = 3;
const KIND_POSITION: u32 = 1;
const KIND_CHUNK: u32 = 2;
const KIND_AZIMUTH: u32 = 3;

/// Snapshot of a source/receiver from the previous sync. When both snapshots match and belong
/// to the immediately preceding sync, every pair between them is unchanged and the pair loop
/// can skip it without any distance or angle math.
struct PrevSource {
    epoch: u64,
    pos: [f64; 3],
    dimension: super::Dimension,
    transmit: Option<f64>,
    style: Cow<'static, str>,
    color: Option<u32>,
    block: [i32; 3],
    look_rev: u32,
    block_rev: u32,
    chunk_rev: u32,
    frames: Arc<SourceFrames>,
}

struct PrevReceiver {
    epoch: u64,
    pos: [f64; 3],
    dimension: super::Dimension,
    view: i32,
    spectator: bool,
    receive_range: f64,
    home: [i32; 2],
}

struct ReceiverInfo {
    uuid: Uuid,
    /// The receiver's own slot as a source, which it is never told about.
    own_slot: Option<usize>,
    pos: [f64; 3],
    dimension: super::Dimension,
    view: i32,
    home: [i32; 2],
    spectator: bool,
    receive_range: f64,
    unchanged: bool,
}

struct Source {
    uuid: Uuid,
    pos: [f64; 3],
    dimension: super::Dimension,
    transmit: Option<f64>,
    block: [i32; 3],
    chunk: [i32; 2],
    style: Cow<'static, str>,
    color: Option<u32>,
    /// Pre-encoded track/update/removal frames, reused across syncs while the source's
    /// position, style and color stay unchanged.
    frames: Option<Arc<SourceFrames>>,
    /// Dense index of this source in every receiver's `sent` vector; assigned per sync.
    slot: usize,
    look_rev: u32,
    block_rev: u32,
    chunk_rev: u32,
    /// The source's position, range, dimension and style did not change since the last sync.
    unchanged: bool,
}

/// Encodes what `TrackedWaypoint` writes between its operation and its position data.
fn source_header(uuid: Uuid, style: &str, color: Option<u32>) -> Vec<u8> {
    let mut header = Vec::with_capacity(16 + 1 + 1 + style.len() + 1 + 3 + 1);
    true.encode(&mut header);
    uuid.encode(&mut header);
    style.to_owned().encode(&mut header);
    match color {
        Some(rgb) => {
            true.encode(&mut header);
            header.extend_from_slice(&rgb.to_be_bytes()[1..]);
        }
        None => false.encode(&mut header),
    }
    header
}

impl Source {
    fn new(
        uuid: Uuid,
        pos: [f64; 3],
        dimension: super::Dimension,
        transmit: Option<f64>,
        styles: &BTreeMap<Uuid, WaypointStyle>,
    ) -> Self {
        let custom = styles.get(&uuid);
        let style = custom
            .and_then(|s| s.style.as_deref())
            .map_or(Cow::Borrowed(DEFAULT_STYLE), |s| Cow::Owned(s.to_owned()));
        let color = custom.and_then(|s| s.color.as_deref()).and_then(color_of);
        let block = [
            pos[0].floor() as i32,
            pos[1].floor() as i32,
            pos[2].floor() as i32,
        ];
        Self {
            uuid,
            pos,
            dimension,
            transmit,
            block,
            chunk: [block[0] >> 4, block[2] >> 4],
            style,
            color,
            frames: None,
            slot: 0,
            look_rev: 0,
            block_rev: 0,
            chunk_rev: 0,
            unchanged: false,
        }
    }
}

pub struct Locator {
    /// Per receiver, what it was last told about each source, indexed by the source's slot.
    sent: [FxMap<Uuid, Vec<Sent>>; LOCATOR_SHARDS],
    /// Stable dense slot per source uuid, reused after the source goes away.
    slots: FxMap<Uuid, usize>,
    free_slots: Vec<usize>,
    next_slot: usize,
    /// `(waypoint_transmit_range, waypoint_receive_range)` per player; a player missing here has
    /// no limit.
    pub ranges: HashMap<Uuid, (f64, f64)>,
    /// `locator_bar=false`: keep the receivers but stop advertising sources, which makes the
    /// next sync send the removal packet for everything already tracked.
    pub disabled: bool,
    sources_buf: Vec<Source>,
    receivers_buf: [Vec<ReceiverInfo>; LOCATOR_SHARDS],
    active_sources: FxSet<Uuid>,
    dead_sources_buf: Vec<(Uuid, usize)>,
    prev_sources: FxMap<Uuid, PrevSource>,
    prev_receivers: FxMap<Uuid, PrevReceiver>,
    sync_epoch: u64,
    /// Numbers looks, blocks and chunks of sources. It may wrap: a pair only ever compares
    /// against the number of the sync before.
    next_rev: u32,
}

/// Players the locator bar hides: wearing a carved pumpkin or a mob head, sneaking (vanilla's
/// `waypoint_transmit_range_crouch` modifier on `ServerPlayer`) or under the invisibility effect
/// (`effect.waypoint_transmit_range_hide`); each is a -1 `add_multiplied_total` modifier on
/// `waypoint_transmit_range`. The region threads refresh it on `Command::ScanInventory`.
pub static HEAD_HIDDEN: std::sync::Mutex<std::collections::BTreeSet<Uuid>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Items whose `waypoint_transmit_range_hide` modifier sits on the head slot (26.3 item data).
pub const HIDING_HEAD_ITEMS: [&str; 8] = [
    "minecraft:carved_pumpkin",
    "minecraft:creeper_head",
    "minecraft:dragon_head",
    "minecraft:piglin_head",
    "minecraft:player_head",
    "minecraft:skeleton_skull",
    "minecraft:wither_skeleton_skull",
    "minecraft:zombie_head",
];

/// Whether a player transmits nothing: a hiding head item, sneaking or invisibility.
pub fn hides(head_item: Option<&str>, sneaking: bool, invisible: bool) -> bool {
    sneaking || invisible || head_item.is_some_and(|name| HIDING_HEAD_ITEMS.contains(&name))
}

/// The `(transmit, receive)` ranges of one player: the attribute with its stored modifiers, plus
/// the head item's hide modifier (`add_multiplied_total` of -1) when it is worn.
pub fn player_ranges(
    attributes: &BTreeMap<(Uuid, String), super::attributes::Stored>,
    uuid: Uuid,
    hidden: bool,
) -> (f64, f64) {
    let value = |path: &str, hide: bool| {
        let limits = super::attributes::default_for(path, true).expect("known attribute");
        let mut stored = attributes
            .get(&(uuid, path.to_owned()))
            .cloned()
            .unwrap_or_default();
        if hide {
            stored.modifiers.insert(
                "minecraft:waypoint_transmit_range_hide".to_owned(),
                (-1.0, super::attributes::Operation::AddMultipliedTotal),
            );
        }
        stored.value(limits, limits.default)
    };
    (
        value("waypoint_transmit_range", hidden),
        value("waypoint_receive_range", false),
    )
}

/// [`player_ranges`] of everyone online. Few players have a changed range, so the rest share the
/// two default results; this runs every tick under the game state lock.
pub fn all_player_ranges<'a>(
    attributes: &BTreeMap<(Uuid, String), super::attributes::Stored>,
    online: impl Iterator<Item = &'a Uuid>,
    hidden: &std::collections::BTreeSet<Uuid>,
) -> HashMap<Uuid, (f64, f64)> {
    let changed: FxSet<Uuid> = attributes
        .keys()
        .filter(|(_, path)| path.starts_with("waypoint_"))
        .map(|(uuid, _)| *uuid)
        .collect();
    let none = BTreeMap::new();
    let defaults = [false, true].map(|hide| player_ranges(&none, Uuid::nil(), hide));
    online
        .map(|uuid| {
            let hide = hidden.contains(uuid);
            let ranges = if changed.contains(uuid) {
                player_ranges(attributes, *uuid, hide)
            } else {
                defaults[usize::from(hide)]
            };
            (*uuid, ranges)
        })
        .collect()
}

/// A transmitter that is not a player: a mob (or any living entity) whose
/// `waypoint_transmit_range` attribute was raised above its default of 0 with `/attribute`
/// (`LivingEntity.isTransmittingWaypoint`).
#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    pub uuid: Uuid,
    pub pos: [f64; 3],
    pub dimension: super::Dimension,
    pub range: f64,
}

/// The non-player transmitters among the entities the command view knows. Players (`is_player`)
/// are the locator's own sources; an entity without a stored attribute has the vanilla default
/// of 0 and does not transmit.
pub fn non_player_transmitters(
    attributes: &BTreeMap<(Uuid, String), super::attributes::Stored>,
    entities: &super::entity_index::EntityIndex,
    is_player: impl Fn(&Uuid) -> bool,
) -> Vec<Extra> {
    let limits = super::attributes::range_of("waypoint_transmit_range").expect("known attribute");
    attributes
        .iter()
        .filter(|((_, path), _)| path == "waypoint_transmit_range")
        .filter(|((uuid, _), _)| !is_player(uuid))
        .filter_map(|((uuid, _), stored)| {
            let entity = entities.get(*uuid)?;
            let default =
                super::attributes::default_for_kind("waypoint_transmit_range", entity.kind)
                    .map_or(0.0, |range| range.default);
            let range = stored.value(limits, default);
            (range > 0.0).then_some(Extra {
                uuid: *uuid,
                pos: entity.pos,
                dimension: entity.dimension,
                range,
            })
        })
        .collect()
}

const NAMED: [(&str, u32); 16] = [
    ("black", 0x000000),
    ("dark_blue", 0x0000AA),
    ("dark_green", 0x00AA00),
    ("dark_aqua", 0x00AAAA),
    ("dark_red", 0xAA0000),
    ("dark_purple", 0xAA00AA),
    ("gold", 0xFFAA00),
    ("gray", 0xAAAAAA),
    ("dark_gray", 0x555555),
    ("blue", 0x5555FF),
    ("green", 0x55FF55),
    ("aqua", 0x55FFFF),
    ("red", 0xFF5555),
    ("light_purple", 0xFF55FF),
    ("yellow", 0xFFFF55),
    ("white", 0xFFFFFF),
];

pub(super) fn color_of(text: &str) -> Option<u32> {
    if let Some((_, rgb)) = NAMED.iter().find(|(name, _)| *name == text) {
        return Some(*rgb);
    }
    u32::from_str_radix(text.trim_start_matches('#'), 16)
        .ok()
        .filter(|rgb| *rgb <= 0xFF_FFFF)
}

/// The azimuth vanilla sends: the receiver's offset from the source rotated a quarter turn.
fn azimuth(receiver: [f64; 3], source: [f64; 3]) -> f32 {
    let (dx, dz) = (receiver[0] - source[0], receiver[2] - source[2]);
    f64::atan2(dx, -dz) as f32
}

fn frame_with(packet: &TrackedWaypoint) -> Arc<[u8]> {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SCRATCH.with(|cell| {
        let mut out = cell.borrow_mut();
        out.clear();
        VarInt(TrackedWaypoint::ID).encode(&mut out);
        packet.encode(&mut out);
        Arc::from(out.as_slice())
    })
}

/// A track (`0`) or update (`2`) packet for a source whose header was encoded by
/// [`source_header`]. Byte-for-byte the same as [`frame_with`] on the equivalent
/// `TrackedWaypoint`, without building one: no style `String` and no field-by-field encode per
/// receiver.
fn frame_tracked(operation: i32, header: &[u8], data: &WaypointData) -> Arc<[u8]> {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SCRATCH.with(|cell| {
        let mut out = cell.borrow_mut();
        out.clear();
        VarInt(TrackedWaypoint::ID).encode(&mut out);
        VarInt(operation).encode(&mut out);
        out.extend_from_slice(header);
        match data {
            WaypointData::Empty => VarInt(0).encode(&mut out),
            WaypointData::Position(p) => {
                VarInt(1).encode(&mut out);
                for v in p {
                    VarInt(*v).encode(&mut out);
                }
            }
            WaypointData::Chunk(c) => {
                VarInt(2).encode(&mut out);
                for v in c {
                    VarInt(*v).encode(&mut out);
                }
            }
            WaypointData::Azimuth(angle) => {
                VarInt(3).encode(&mut out);
                angle.encode(&mut out);
            }
        }
        Arc::from(out.as_slice())
    })
}

/// Frames that depend only on the source, encoded when it moves to another block and shared by
/// every receiver.
struct SourceFrames {
    /// Indexed by `KIND_POSITION - 1` / `KIND_CHUNK - 1`, then track (0) or update (1).
    placed: [[Arc<[u8]>; 2]; 2],
    removal: Arc<[u8]>,
}

/// Packet bodies as they are, or wire frames when every connection shares one encoder.
fn finish(encoder: Option<&FrameEncoder>, body: Arc<[u8]>) -> Arc<[u8]> {
    match encoder {
        Some(encoder) => encoder.encode_to_arc(&body),
        None => body,
    }
}

fn removal_frame(encoder: Option<&FrameEncoder>, uuid: Uuid) -> Arc<[u8]> {
    finish(
        encoder,
        frame_with(&TrackedWaypoint {
            operation: VarInt(1),
            uuid,
            style: DEFAULT_STYLE.to_owned(),
            color: None,
            data: WaypointData::Empty,
        }),
    )
}

impl SourceFrames {
    fn new(source: &Source, encoder: Option<&FrameEncoder>) -> Self {
        let header = source_header(source.uuid, &source.style, source.color);
        let frames = |data: WaypointData| {
            [0, 2].map(|operation| finish(encoder, frame_tracked(operation, &header, &data)))
        };
        Self {
            placed: [
                frames(WaypointData::Position(source.block)),
                frames(WaypointData::Chunk(source.chunk)),
            ],
            removal: removal_frame(encoder, source.uuid),
        }
    }
}

/// The packets of one receiver, gathered so that they are queued with one send.
enum Packets {
    /// Packet bodies, for connections that encode on their own.
    Bodies(Vec<Arc<[u8]>>),
    /// Consecutive wire frames.
    Framed(Vec<u8>),
}

impl Packets {
    fn push(&mut self, frame: &Arc<[u8]>) {
        match self {
            Self::Bodies(bodies) => bodies.push(Arc::clone(frame)),
            Self::Framed(bytes) => bytes.extend_from_slice(frame),
        }
    }

    /// Hands the gathered packets over, leaving `self` empty with its buffer.
    fn take(&mut self) -> Option<Outbound> {
        match self {
            Self::Bodies(bodies) if !bodies.is_empty() => {
                Some(Outbound::Batch(std::mem::take(bodies)))
            }
            Self::Framed(bytes) if !bytes.is_empty() => {
                let framed = Outbound::SharedFramedBytes(Arc::from(bytes.as_slice()));
                bytes.clear();
                Some(framed)
            }
            _ => None,
        }
    }
}

/// Receivers are sharded by UUID, which keeps each `sent` map small.
const LOCATOR_SHARDS: usize = 4;

/// Ticks between locator syncs. Mid-sized servers cap the bar at 10 Hz to bound its O(players²)
/// cost; at 512+ keeping 20 Hz is cheaper overall, because halving the rate only doubles the
/// changed-packet burst without reducing the bandwidth the writers must drain.
pub fn update_interval(players: usize) -> u64 {
    if (256..512).contains(&players) { 2 } else { 1 }
}

fn shard_of(uuid: Uuid) -> usize {
    let value = uuid.as_u128();
    ((value as usize) ^ ((value >> 64) as usize)) % LOCATOR_SHARDS
}

impl Default for Locator {
    fn default() -> Self {
        Self {
            sent: std::array::from_fn(|_| FxMap::default()),
            slots: FxMap::default(),
            free_slots: Vec::new(),
            next_slot: 0,
            ranges: HashMap::new(),
            disabled: false,
            sources_buf: Vec::new(),
            receivers_buf: std::array::from_fn(|_| Vec::new()),
            active_sources: FxSet::default(),
            dead_sources_buf: Vec::new(),
            prev_sources: FxMap::default(),
            prev_receivers: FxMap::default(),
            sync_epoch: 0,
            next_rev: 0,
        }
    }
}

impl Locator {
    /// [`Self::sync_with`] returning every packet body with its receiver.
    #[cfg(test)]
    fn sync(
        &mut self,
        online: &HashMap<Uuid, OnlinePlayer>,
        styles: &BTreeMap<Uuid, WaypointStyle>,
        spectators: &std::collections::BTreeSet<Uuid>,
        extra: &[Extra],
    ) -> Vec<(Uuid, Arc<[u8]>)> {
        let mut out = Vec::new();
        self.sync_with(
            online,
            styles,
            spectators,
            extra,
            None,
            &mut |receiver, message| {
                let Outbound::Batch(bodies) = message else {
                    panic!("without an encoder the locator sends bodies");
                };
                out.extend(bodies.into_iter().map(|body| (receiver, body)));
            },
        );
        out
    }

    /// Brings every receiver in line with the players around it. `emit` gets at most one message
    /// per receiver: packet bodies, or wire frames when all connections share `encoder`.
    pub fn sync_with(
        &mut self,
        online: &HashMap<Uuid, OnlinePlayer>,
        styles: &BTreeMap<Uuid, WaypointStyle>,
        spectators: &std::collections::BTreeSet<Uuid>,
        extra: &[Extra],
        encoder: Option<&FrameEncoder>,
        emit: &mut dyn FnMut(Uuid, Outbound),
    ) {
        self.sources_buf.clear();
        if !self.disabled {
            self.sources_buf.extend(
                online
                    .iter()
                    .filter(|(sid, _)| !spectators.contains(sid))
                    .map(|(sid, p)| {
                        Source::new(
                            *sid,
                            p.pos,
                            p.dimension,
                            self.ranges.get(sid).map(|(transmit, _)| *transmit),
                            styles,
                        )
                    })
                    .chain(
                        extra.iter().map(|e| {
                            Source::new(e.uuid, e.pos, e.dimension, Some(e.range), styles)
                        }),
                    ),
            );
        }

        // Detect sources that disappeared since last tick so steady ticks skip cleanup scans.
        self.dead_sources_buf.clear();
        if !self.active_sources.is_empty() {
            let mut present: FxSet<Uuid> = FxSet::default();
            present.reserve(self.sources_buf.len());
            for s in &self.sources_buf {
                present.insert(s.uuid);
            }
            for &prev_sid in &self.active_sources {
                if !present.contains(&prev_sid)
                    && let Some(&slot) = self.slots.get(&prev_sid)
                {
                    self.dead_sources_buf.push((prev_sid, slot));
                }
            }
            self.active_sources = present;
        } else if !self.sources_buf.is_empty() {
            self.active_sources.reserve(self.sources_buf.len());
            for s in &self.sources_buf {
                self.active_sources.insert(s.uuid);
            }
        }

        self.sync_epoch = self.sync_epoch.wrapping_add(1);
        let epoch = self.sync_epoch;
        if epoch.is_multiple_of(600) {
            self.prev_sources.retain(|_, prev| prev.epoch == epoch);
            self.prev_receivers.retain(|_, prev| prev.epoch == epoch);
        }
        // Give every source a dense slot. Slots of sources that just went away are freed only
        // after the shards ran, so a slot is never reused within the sync that clears it.
        let prev_sources = &mut self.prev_sources;
        for source in &mut self.sources_buf {
            source.slot = match self.slots.get(&source.uuid) {
                Some(&slot) => slot,
                None => {
                    let slot = self.free_slots.pop().unwrap_or_else(|| {
                        self.next_slot += 1;
                        self.next_slot - 1
                    });
                    self.slots.insert(source.uuid, slot);
                    slot
                }
            };
            let mut number = || {
                self.next_rev = self.next_rev.wrapping_add(1);
                self.next_rev
            };
            let prev = prev_sources
                .get(&source.uuid)
                .filter(|prev| prev.epoch.wrapping_add(1) == epoch);
            let same_look =
                prev.is_some_and(|p| p.style == source.style && p.color == source.color);
            let same_block = prev.is_some_and(|p| p.block == source.block);
            source.unchanged = same_look
                && prev.is_some_and(|p| {
                    p.pos == source.pos
                        && p.dimension == source.dimension
                        && p.transmit == source.transmit
                });
            source.look_rev = match prev {
                Some(prev) if same_look => prev.look_rev,
                // Two bits of the tag hold the kind.
                _ => number() & (u32::MAX >> 2),
            };
            source.block_rev = match prev {
                Some(prev) if same_block => prev.block_rev,
                _ => number(),
            };
            source.chunk_rev = match prev {
                Some(prev) if [prev.block[0] >> 4, prev.block[2] >> 4] == source.chunk => {
                    prev.chunk_rev
                }
                _ => number(),
            };
            let frames = match prev {
                Some(prev) if same_look && same_block => Arc::clone(&prev.frames),
                _ => Arc::new(SourceFrames::new(source, encoder)),
            };
            prev_sources.insert(
                source.uuid,
                PrevSource {
                    epoch,
                    pos: source.pos,
                    dimension: source.dimension,
                    transmit: source.transmit,
                    style: source.style.clone(),
                    color: source.color,
                    block: source.block,
                    look_rev: source.look_rev,
                    block_rev: source.block_rev,
                    chunk_rev: source.chunk_rev,
                    frames: Arc::clone(&frames),
                },
            );
            source.frames = Some(frames);
        }

        for buf in &mut self.receivers_buf {
            buf.clear();
        }
        let prev_receivers = &mut self.prev_receivers;
        for (rid, receiver) in online {
            let shard = shard_of(*rid);
            let pos = receiver.pos;
            let dimension = receiver.dimension;
            let view = receiver.view;
            let spectator = spectators.contains(rid);
            let receive_range = self
                .ranges
                .get(rid)
                .map_or(f64::INFINITY, |(_, receive)| *receive);
            let home = [(pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4];
            let unchanged = prev_receivers.get(rid).is_some_and(|prev| {
                prev.epoch.wrapping_add(1) == epoch
                    && prev.pos == pos
                    && prev.dimension == dimension
                    && prev.view == view
                    && prev.spectator == spectator
                    && prev.receive_range == receive_range
                    && prev.home == home
            });
            prev_receivers.insert(
                *rid,
                PrevReceiver {
                    epoch,
                    pos,
                    dimension,
                    view,
                    spectator,
                    receive_range,
                    home,
                },
            );
            self.receivers_buf[shard].push(ReceiverInfo {
                uuid: *rid,
                own_slot: self.slots.get(rid).copied(),
                pos,
                dimension,
                view,
                home,
                spectator,
                receive_range,
                unchanged,
            });
        }

        let sources: &[Source] = &self.sources_buf;
        let dead_sources: &[(Uuid, usize)] = &self.dead_sources_buf;
        let slot_count = self.next_slot;
        // One removal frame per dead source, shared by every receiver that tracked it.
        let dead: Vec<(usize, Arc<[u8]>)> = dead_sources
            .iter()
            .map(|&(uuid, slot)| (slot, removal_frame(encoder, uuid)))
            .collect();
        let points: Vec<SourcePoint> = sources
            .iter()
            .enumerate()
            .map(|(index, source)| SourcePoint {
                pos: source.pos,
                chunk: source.chunk,
                dimension: source.dimension,
                range: source.transmit.unwrap_or(f64::INFINITY),
                index: index as u32,
                slot: source.slot as u32,
                look: source.look_rev << 2,
                block_rev: source.block_rev,
                chunk_rev: source.chunk_rev,
            })
            .collect();
        // A receiver that did not change has nothing new to learn from a source that did not
        // either: it only looks at these.
        let changed: Vec<SourcePoint> = points
            .iter()
            .filter(|point| !sources[point.index as usize].unchanged)
            .cloned()
            .collect();
        let mut packets = match encoder {
            Some(_) => Packets::Framed(Vec::new()),
            None => Packets::Bodies(Vec::new()),
        };
        for (shard_index, shard) in self.sent.iter_mut().enumerate() {
            // Drop offline receivers in O(receivers), not O(players^2). Always: a receiver that
            // left and a new one that joined in the same shard leave the sizes equal, and a stale
            // vector would be read against slots that now belong to other sources.
            shard.retain(|rid, _| online.contains_key(rid));
            for receiver in &self.receivers_buf[shard_index] {
                let told = shard.entry(receiver.uuid).or_default();
                if told.len() < slot_count {
                    told.resize(slot_count, Sent::default());
                }
                for (slot, frame) in &dead {
                    if std::mem::take(&mut told[*slot]).tag != 0 {
                        packets.push(frame);
                    }
                }
                let points = if receiver.unchanged {
                    &changed
                } else {
                    &points
                };
                for point in points {
                    if receiver.own_slot != Some(point.slot as usize) {
                        let told = &mut told[point.slot as usize];
                        sync_pair(receiver, point, told, sources, encoder, &mut packets);
                    }
                }
                if let Some(message) = packets.take() {
                    emit(receiver.uuid, message);
                }
            }
        }
        for &(uuid, slot) in &self.dead_sources_buf {
            self.slots.remove(&uuid);
            self.free_slots.push(slot);
        }
    }
}

/// The part of a [`Source`] the pair loop reads, kept small so that walking all sources for
/// every receiver stays in the cache.
#[derive(Clone)]
struct SourcePoint {
    pos: [f64; 3],
    range: f64,
    chunk: [i32; 2],
    dimension: super::Dimension,
    index: u32,
    slot: u32,
    look: u32,
    block_rev: u32,
    chunk_rev: u32,
}

#[inline]
fn sync_pair(
    receiver: &ReceiverInfo,
    point: &SourcePoint,
    told: &mut Sent,
    sources: &[Source],
    encoder: Option<&FrameEncoder>,
    packets: &mut Packets,
) {
    let frames = || {
        sources[point.index as usize]
            .frames
            .as_deref()
            .expect("every source is encoded before the pair loop")
    };
    let dx = receiver.pos[0] - point.pos[0];
    let dy = receiver.pos[1] - point.pos[1];
    let dz = receiver.pos[2] - point.pos[2];
    let dist_sq = dx * dx + dy * dy + dz * dz;
    let range = if receiver.spectator {
        f64::INFINITY
    } else {
        point.range.min(receiver.receive_range)
    };
    // `doesSourceIgnoreReceiver`: ignored once the distance reaches the range.
    if receiver.dimension != point.dimension || dist_sq >= range * range {
        if std::mem::take(told).tag != 0 {
            packets.push(&frames().removal);
        }
        return;
    }
    if dist_sq > FAR * FAR {
        sync_azimuth(receiver, point, told, [dx, dz], sources, encoder, packets);
        return;
    }
    let apart = (point.chunk[0] - receiver.home[0])
        .abs()
        .max((point.chunk[1] - receiver.home[1]).abs());
    let (kind, value) = if apart <= receiver.view {
        (KIND_POSITION, point.block_rev)
    } else {
        (KIND_CHUNK, point.chunk_rev)
    };
    let tag = point.look | kind;
    if told.tag == tag && told.value == value {
        return;
    }
    let placed = &frames().placed[kind as usize - 1];
    match told.tag & KIND_MASK {
        0 => packets.push(&placed[0]),
        old if old == kind => packets.push(&placed[1]),
        _ => {
            packets.push(&frames().removal);
            packets.push(&placed[0]);
        }
    }
    *told = Sent {
        tag,
        value,
        az_dir: [0; 2],
    };
}

/// The far case of [`sync_pair`]: beyond [`FAR`] blocks only the direction is sent.
fn sync_azimuth(
    receiver: &ReceiverInfo,
    point: &SourcePoint,
    told: &mut Sent,
    [dx, dz]: [f64; 2],
    sources: &[Source],
    encoder: Option<&FrameEncoder>,
    packets: &mut Packets,
) {
    let tag = point.look | KIND_AZIMUTH;
    let len_sq = dx * dx + dz * dz;
    if told.tag == tag {
        // Skip `atan2` when the direction moved by clearly less than the azimuth step: a 2%
        // margin (1.7e-4 rad) covers the rounding of the stored direction (3e-5 rad) and angle.
        // `dot > 0` keeps the angle difference below a quarter turn, away from the `atan2`
        // branch cut.
        let (ox, oz) = (f64::from(told.az_dir[0]), f64::from(told.az_dir[1]));
        let dot = dx * ox + dz * oz;
        if dot > 0.0 && dot * dot >= len_sq * (ox * ox + oz * oz) * AZIMUTH_KEEP_COS_SQ {
            return;
        }
    }
    let angle = azimuth(receiver.pos, point.pos);
    if told.tag == tag && (f32::from_bits(told.value) - angle).abs() <= AZIMUTH_STEP {
        return;
    }
    let source = &sources[point.index as usize];
    let operation = match told.tag & KIND_MASK {
        0 => 0,
        KIND_AZIMUTH => 2,
        _ => {
            if let Some(frames) = &source.frames {
                packets.push(&frames.removal);
            }
            0
        }
    };
    let header = source_header(source.uuid, &source.style, source.color);
    let data = WaypointData::Azimuth(angle);
    packets.push(&finish(encoder, frame_tracked(operation, &header, &data)));
    let scale = f64::from(i16::MAX) / len_sq.sqrt().max(f64::MIN_POSITIVE);
    *told = Sent {
        tag,
        value: angle.to_bits(),
        az_dir: [(dx * scale).round() as i16, (dz * scale).round() as i16],
    };
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Dimension;
    use ferrite_protocol::Decode;

    fn player(pos: [f64; 3], dimension: Dimension) -> OnlinePlayer {
        let (outbound, _) = ferrite_net::game::OutboundSender::channel(1 << 10);
        OnlinePlayer {
            name: String::new(),
            entity: 0,
            outbound,
            pos,
            yaw: 0.0,
            pitch: 0.0,
            dimension,
            view: 10,
        }
    }

    /// Microbenchmark of the O(players²) pair loop at the 800-bot scale:
    /// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p ferrite-server --lib bench_locator_sync
    /// -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark; run explicitly with --ignored --nocapture"]
    fn bench_locator_sync_800_players() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / f64::from(1_u32 << 31)
        };
        let mut online = HashMap::new();
        for i in 0..800_u128 {
            let pos = [next() * 80.0, 64.0, next() * 80.0];
            online.insert(Uuid::from_u128(i + 1), player(pos, Dimension::Overworld));
        }
        let mut locator = Locator::default();
        let styles = BTreeMap::new();
        let spectators = Default::default();
        let first = locator.sync(&online, &styles, &spectators, &[]);
        let mut packets = first.len();
        let rounds = 40;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            for player in online.values_mut() {
                player.pos[0] += next() - 0.5;
                player.pos[2] += next() - 0.5;
            }
            packets += locator.sync(&online, &styles, &spectators, &[]).len();
        }
        let per = start.elapsed().as_secs_f64() * 1000.0 / f64::from(rounds);
        println!("locator sync, 800 players: {per:.3} ms per sync, {packets} packets total");
    }

    /// The pre-encoded fast path must produce exactly the bytes the generic encoder does.
    #[test]
    fn tracked_frames_match_the_generic_encoder_byte_for_byte() {
        let uuid = Uuid::from_u128(0xAB_CDEF);
        let datas = [
            WaypointData::Empty,
            WaypointData::Position([1, -64, 300_000]),
            WaypointData::Chunk([-5, 70_000]),
            WaypointData::Azimuth(-1.25),
        ];
        let icons = [
            ("minecraft:default", None),
            ("minecraft:default", Some(0x00FF_8800)),
            ("ferrite:custom_long_style_name", Some(0x0000_0001)),
        ];
        for (style, color) in icons {
            let header = source_header(uuid, style, color);
            for data in &datas {
                for operation in [0, 2] {
                    let generic = frame_with(&TrackedWaypoint {
                        operation: VarInt(operation),
                        uuid,
                        style: style.to_owned(),
                        color,
                        data: data.clone(),
                    });
                    let fast = frame_tracked(operation, &header, data);
                    assert_eq!(fast[..], generic[..], "{style} {color:?} {data:?}");
                }
            }
        }
    }

    fn decode(bytes: &[u8]) -> TrackedWaypoint {
        let mut buf = bytes;
        assert_eq!(VarInt::decode(&mut buf).unwrap().0, TrackedWaypoint::ID);
        TrackedWaypoint::decode(&mut buf).unwrap()
    }

    #[test]
    fn locator_tracks_updates_changes_kind_and_untracks() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0, 64.0, 0.0], Dimension::Overworld));
        online.insert(b, player([40.0, 70.0, -5.0], Dimension::Overworld));
        let mut locator = Locator::default();
        let styles = BTreeMap::new();

        let first = locator.sync(&online, &styles, &Default::default(), &[]);
        assert_eq!(first.len(), 2);
        let seen = decode(&first.iter().find(|(r, _)| *r == a).unwrap().1);
        assert_eq!((seen.operation.0, seen.uuid), (0, b));
        assert_eq!(seen.data, WaypointData::Position([40, 70, -5]));
        assert!(
            locator
                .sync(&online, &styles, &Default::default(), &[])
                .is_empty()
        );

        online.get_mut(&b).unwrap().pos = [41.0, 70.0, -5.0];
        let moved = locator.sync(&online, &styles, &Default::default(), &[]);
        assert_eq!(decode(&moved[0].1).operation.0, 2);

        online.get_mut(&b).unwrap().pos = [900.0, 70.0, 0.0];
        let far = locator.sync(&online, &styles, &Default::default(), &[]);
        let ops: Vec<i32> = far.iter().map(|(_, p)| decode(p).operation.0).collect();
        assert_eq!(ops.iter().filter(|op| **op == 1).count(), 2);
        assert!(
            far.iter()
                .any(|(_, p)| matches!(decode(p).data, WaypointData::Azimuth(_)))
        );

        online.get_mut(&b).unwrap().dimension = Dimension::Nether;
        let apart = locator.sync(&online, &styles, &Default::default(), &[]);
        assert!(apart.iter().all(|(_, p)| decode(p).operation.0 == 1));
        assert!(
            locator
                .sync(&online, &styles, &Default::default(), &[])
                .is_empty()
        );
    }

    #[test]
    fn disabling_the_locator_bar_removes_tracked_waypoints() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0, 64.0, 0.0], Dimension::Overworld));
        online.insert(b, player([40.0, 70.0, -5.0], Dimension::Overworld));
        let mut locator = Locator::default();
        let styles = BTreeMap::new();
        assert_eq!(
            locator
                .sync(&online, &styles, &Default::default(), &[])
                .len(),
            2
        );

        locator.disabled = true;
        let cleared = locator.sync(&online, &styles, &Default::default(), &[]);
        assert_eq!(cleared.len(), 2);
        assert!(cleared.iter().all(|(_, bytes)| {
            let packet = decode(bytes);
            packet.operation.0 == 1 && packet.data == WaypointData::Empty
        }));
        assert!(
            locator
                .sync(&online, &styles, &Default::default(), &[])
                .is_empty()
        );
    }

    #[test]
    fn transmit_and_receive_ranges_limit_the_locator() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        online.insert(b, player([50.0, 0.0, 0.0], Dimension::Overworld));
        let mut locator = Locator::default();
        // b transmits 10 blocks only: a is out of reach.
        locator.ranges.insert(a, (6e7, 6e7));
        locator.ranges.insert(b, (10.0, 6e7));
        let sent = locator.sync(&online, &BTreeMap::new(), &Default::default(), &[]);
        assert!(sent.iter().all(|(r, _)| *r != a), "a sees nobody");
        assert_eq!(sent.len(), 1, "b still sees a");
        // A carved pumpkin on b zeroes its range through the hide modifier.
        let (transmit, _) = player_ranges(&BTreeMap::new(), b, true);
        assert_eq!(transmit, 0.0);
        assert_eq!(player_ranges(&BTreeMap::new(), b, false), (6e7, 6e7));
    }

    #[test]
    fn sneaking_invisibility_and_hiding_heads_hide_a_transmitter() {
        assert!(!hides(None, false, false));
        assert!(!hides(Some("minecraft:diamond_helmet"), false, false));
        assert!(hides(Some("minecraft:carved_pumpkin"), false, false));
        assert!(hides(Some("minecraft:zombie_head"), false, false));
        assert!(hides(None, true, false), "sneaking");
        assert!(hides(None, false, true), "invisibility effect");
        let b = Uuid::from_u128(2);
        assert_eq!(
            player_ranges(&BTreeMap::new(), b, hides(None, true, false)).0,
            0.0
        );
        // A range of exactly zero reaches nobody, even someone standing in the same spot.
        let (a, b) = (Uuid::from_u128(1), b);
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        online.insert(b, player([0.0; 3], Dimension::Overworld));
        let mut locator = Locator::default();
        locator.ranges.insert(a, (6e7, 6e7));
        locator.ranges.insert(b, (0.0, 6e7));
        let sent = locator.sync(&online, &BTreeMap::new(), &Default::default(), &[]);
        assert!(
            sent.iter().all(|(r, _)| *r != a),
            "hidden b is not shown to a"
        );
    }

    #[test]
    fn a_mob_with_a_transmit_range_shows_up_on_the_locator_bar() {
        let a = Uuid::from_u128(1);
        let mob = Uuid::from_u128(0x30b);
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        let mut locator = Locator::default();
        locator.ranges.insert(a, (6e7, 6e7));
        let extra = [Extra {
            uuid: mob,
            pos: [30.0, 64.0, 0.0],
            dimension: Dimension::Overworld,
            range: 100.0,
        }];
        let sent = locator.sync(&online, &BTreeMap::new(), &Default::default(), &extra);
        assert_eq!(sent.len(), 1);
        let packet = decode(&sent[0].1);
        assert_eq!((packet.operation.0, packet.uuid), (0, mob));
        assert_eq!(packet.data, WaypointData::Position([30, 64, 0]));
        // Out of its own range, or in another dimension, it is removed again.
        let far = [Extra {
            pos: [500.0, 64.0, 0.0],
            ..extra[0].clone()
        }];
        let gone = locator.sync(&online, &BTreeMap::new(), &Default::default(), &far);
        assert_eq!(decode(&gone[0].1).operation.0, 1);
        let other = [Extra {
            dimension: Dimension::Nether,
            ..extra[0].clone()
        }];
        assert!(
            locator
                .sync(&online, &BTreeMap::new(), &Default::default(), &other)
                .is_empty()
        );
    }

    #[test]
    fn only_entities_with_a_raised_transmit_range_transmit() {
        let mob = Uuid::from_u128(0x30b);
        let (idle, steve) = (Uuid::from_u128(0x30c), Uuid::from_u128(1));
        let mut index = super::super::entity_index::EntityIndex::default();
        let zombie = ferrite_data::entity_props::by_name("minecraft:zombie")
            .unwrap()
            .id;
        for uuid in [mob, idle, steve] {
            index.insert(super::super::entity_index::CommandEntity {
                called: Default::default(),
                uuid,
                network_id: 1,
                kind: zombie,
                pos: [1.0, 2.0, 3.0],
                yaw: 0.0,
                pitch: 0.0,
                dimension: Dimension::Overworld,
                tags: Default::default(),
                custom_name: None,
                health: None,
                attacker: None,
                owner: None,
                leasher: None,
                target: None,
            });
        }
        let mut attributes = BTreeMap::new();
        let set = |base| super::super::attributes::Stored {
            base: Some(base),
            ..Default::default()
        };
        attributes.insert((mob, "waypoint_transmit_range".to_owned()), set(80.0));
        attributes.insert((idle, "waypoint_transmit_range".to_owned()), set(0.0));
        attributes.insert((steve, "waypoint_transmit_range".to_owned()), set(80.0));
        attributes.insert((mob, "armor".to_owned()), set(5.0));
        let found = non_player_transmitters(&attributes, &index, |uuid| *uuid == steve);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].uuid, found[0].range, found[0].pos),
            (mob, 80.0, [1.0, 2.0, 3.0])
        );
    }

    #[test]
    fn a_spectator_receiver_ignores_the_ranges() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        online.insert(b, player([50.0, 0.0, 0.0], Dimension::Overworld));
        let mut locator = Locator::default();
        locator.ranges.insert(a, (6e7, 6e7));
        locator.ranges.insert(b, (10.0, 6e7));
        let spectators = std::collections::BTreeSet::from([a]);
        let sent = locator.sync(&online, &BTreeMap::new(), &spectators, &[]);
        assert!(
            sent.iter().any(|(r, _)| *r == a),
            "spectator a sees out-of-range b"
        );
    }

    #[test]
    fn waypoint_modify_style_and_color_reach_the_icon() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        online.insert(b, player([5.0, 0.0, 0.0], Dimension::Overworld));
        let mut locator = Locator::default();
        let mut styles = BTreeMap::new();
        styles.insert(
            b,
            WaypointStyle {
                color: Some("#ff8800".into()),
                style: Some("minecraft:bowtie".into()),
            },
        );
        let sent = locator.sync(&online, &styles, &Default::default(), &[]);
        let packet = decode(&sent.iter().find(|(r, _)| *r == a).unwrap().1);
        assert_eq!(packet.style, "minecraft:bowtie");
        assert_eq!(packet.color, Some(0xff8800));
        assert_eq!(color_of("red"), Some(0xFF5555));
        assert_eq!(color_of("nope"), None);
    }

    #[test]
    fn spectators_do_not_transmit_and_are_removed_when_they_become_one() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut online = HashMap::new();
        online.insert(a, player([0.0; 3], Dimension::Overworld));
        online.insert(b, player([5.0, 0.0, 0.0], Dimension::Overworld));
        let mut locator = Locator::default();
        let styles = BTreeMap::new();
        let none = std::collections::BTreeSet::new();
        assert_eq!(locator.sync(&online, &styles, &none, &[]).len(), 2);
        let spectators = std::collections::BTreeSet::from([b]);
        let after = locator.sync(&online, &styles, &spectators, &[]);
        assert_eq!(after.len(), 1, "only a is told that b is gone");
        assert_eq!(after[0].0, a);
        assert_eq!(decode(&after[0].1).operation.0, 1);
    }

    #[test]
    fn large_servers_take_the_serial_shard_path() {
        let mut online = HashMap::new();
        for i in 0..512u128 {
            online.insert(
                Uuid::from_u128(i + 1),
                player([i as f64 * 3.0, 64.0, 0.0], Dimension::Overworld),
            );
        }
        let mut locator = Locator::default();
        let packets = locator.sync(&online, &BTreeMap::new(), &Default::default(), &[]);
        assert!(!packets.is_empty());
        // A second sync with unmoved players only refreshes epochs.
        assert!(
            locator
                .sync(&online, &BTreeMap::new(), &Default::default(), &[])
                .is_empty()
        );
    }

    /// With a shared encoder the client gets the same packets, as one run of wire frames.
    #[test]
    fn framed_sync_carries_the_same_packets() {
        let encoder = FrameEncoder::new_compressed(Some(256), 6, true);
        let mut online = HashMap::new();
        for i in 0..40_u128 {
            let pos = [i as f64 * 25.0, 64.0, (i % 7) as f64];
            online.insert(Uuid::from_u128(i + 1), player(pos, Dimension::Overworld));
        }
        let (mut plain, mut framed) = (Locator::default(), Locator::default());
        let (styles, none) = (BTreeMap::new(), Default::default());
        for step in 0..30 {
            for (i, player) in online.values_mut().enumerate() {
                player.pos[0] += f64::from(step % 5) * 0.4 + i as f64 * 0.01;
                player.pos[2] -= 0.3;
            }
            let mut expected: FxMap<Uuid, Vec<u8>> = FxMap::default();
            for (receiver, body) in plain.sync(&online, &styles, &none, &[]) {
                encoder.encode(&body, expected.entry(receiver).or_default());
            }
            let mut got: FxMap<Uuid, Vec<u8>> = FxMap::default();
            framed.sync_with(
                &online,
                &styles,
                &none,
                &[],
                Some(&encoder),
                &mut |to, m| {
                    let Outbound::SharedFramedBytes(bytes) = m else {
                        panic!("expected frames");
                    };
                    assert!(got.insert(to, bytes.to_vec()).is_none(), "one message each");
                },
            );
            // Both walk the same map, so the order of the sources is the same too.
            assert_eq!(got, expected, "step {step}");
        }
    }

    /// Replays the packets as a client and compares with what vanilla's rules ask for, while
    /// players wander across every distance band, change dimension, look and visibility.
    #[test]
    fn a_client_replaying_the_packets_ends_with_the_right_waypoints() {
        let mut state = 7_u64;
        let mut next = move |bound: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        };
        let id = |i: u64| Uuid::from_u128(u128::from(i) + 1);
        let mut online = HashMap::new();
        for i in 0..30 {
            let pos = [next(900) as f64, 64.0, next(900) as f64];
            online.insert(id(i), player(pos, Dimension::Overworld));
        }
        let mut locator = Locator::default();
        let mut styles = BTreeMap::new();
        let mut spectators = std::collections::BTreeSet::new();
        type Seen = (WaypointData, String, Option<u32>);
        let mut clients: HashMap<Uuid, HashMap<Uuid, Seen>> = HashMap::new();
        for _ in 0..400 {
            for player in online.values_mut() {
                if next(3) > 0 {
                    player.pos[0] += next(9) as f64 - 4.0;
                    player.pos[2] += next(100) as f64 / 25.0 - 2.0;
                }
            }
            let who = id(next(30));
            match next(12) {
                0 if online.remove(&who).is_some() => {
                    clients.remove(&who);
                }
                0 | 1 => {
                    let pos = [next(900) as f64, 64.0, next(900) as f64];
                    // A replaced connection starts with an empty bar on both sides.
                    if let std::collections::hash_map::Entry::Vacant(slot) = online.entry(who) {
                        slot.insert(player(pos, Dimension::Overworld));
                    }
                }
                2 => {
                    if let Some(p) = online.get_mut(&who) {
                        p.dimension = [Dimension::Overworld, Dimension::Nether][next(2) as usize];
                    }
                }
                3 => {
                    if !spectators.remove(&who) {
                        spectators.insert(who);
                    }
                }
                4 => {
                    let color = Some(format!("{:06x}", next(0xFF_FFFF)));
                    styles.insert(who, WaypointStyle { color, style: None });
                }
                5 => {
                    let range = [50.0, 6e7][next(2) as usize];
                    locator.ranges.insert(who, (range, 6e7));
                }
                _ => {}
            }
            for (receiver, body) in locator.sync(&online, &styles, &spectators, &[]) {
                let packet = decode(&body);
                let client = clients.entry(receiver).or_default();
                let seen = (packet.data, packet.style, packet.color);
                match packet.operation.0 {
                    0 => assert!(client.insert(packet.uuid, seen).is_none(), "tracked twice"),
                    1 => assert!(client.remove(&packet.uuid).is_some(), "unknown removed"),
                    _ => {
                        let old = client.insert(packet.uuid, seen.clone()).expect("tracked");
                        assert_eq!(
                            std::mem::discriminant(&old.0),
                            std::mem::discriminant(&seen.0)
                        );
                    }
                }
            }
            for (rid, receiver) in &online {
                let empty = HashMap::new();
                let client = clients.get(rid).unwrap_or(&empty);
                let mut expected = 0;
                for (sid, source) in &online {
                    let delta: Vec<f64> = (0..3).map(|a| receiver.pos[a] - source.pos[a]).collect();
                    let distance = delta.iter().map(|d| d * d).sum::<f64>().sqrt();
                    let limit = locator.ranges.get(sid).map_or(f64::INFINITY, |r| r.0);
                    let limit = if spectators.contains(rid) {
                        f64::INFINITY
                    } else {
                        limit
                    };
                    if rid == sid
                        || spectators.contains(sid)
                        || receiver.dimension != source.dimension
                        || distance >= limit
                    {
                        assert!(!client.contains_key(sid));
                        continue;
                    }
                    expected += 1;
                    let (data, _, color) = &client[sid];
                    let wanted = styles.get(sid).and_then(|s| color_of(s.color.as_deref()?));
                    assert_eq!(*color, wanted);
                    let block = source.pos.map(|v| v.floor() as i32);
                    let chunk = [block[0] >> 4, block[2] >> 4];
                    let home = [0, 2].map(|a| (receiver.pos[a].floor() as i32) >> 4);
                    let near = (0..2).all(|a| (chunk[a] - home[a]).abs() <= receiver.view);
                    match data {
                        WaypointData::Azimuth(angle) => {
                            assert!(distance > FAR);
                            let off = (angle - azimuth(receiver.pos, source.pos)).abs();
                            let off = off.min((off - std::f32::consts::TAU).abs());
                            assert!(off <= AZIMUTH_STEP * 1.001, "{off}");
                        }
                        WaypointData::Position(at) => {
                            assert!(distance <= FAR && near && *at == block);
                        }
                        WaypointData::Chunk(at) => {
                            assert!(distance <= FAR && !near && *at == chunk);
                        }
                        WaypointData::Empty => panic!("empty waypoint"),
                    }
                }
                assert_eq!(client.len(), expected);
            }
        }
    }

    #[test]
    fn crowded_servers_sample_the_locator_less_often() {
        assert_eq!(update_interval(0), 1);
        assert_eq!(update_interval(255), 1);
        assert_eq!(update_interval(256), 2);
        assert_eq!(update_interval(511), 2);
        assert_eq!(update_interval(512), 1);
        assert_eq!(update_interval(2_000), 1);
    }

    /// A source's slot is recycled by the next newcomer; receivers must get the removal for the
    /// old source and a fresh track for the new one, and a receiver that left and came back
    /// (possibly while another one took its place in the shard) must be told everything again.
    #[test]
    fn recycled_source_slots_and_rejoining_receivers_are_resent_correctly() {
        let (a, b, c, d) = (
            Uuid::from_u128(1),
            Uuid::from_u128(2),
            Uuid::from_u128(3),
            Uuid::from_u128(4),
        );
        let at = |x: f64| player([x, 64.0, 0.0], Dimension::Overworld);
        let mut online = HashMap::new();
        online.insert(a, at(0.0));
        online.insert(b, at(10.0));
        online.insert(c, at(20.0));
        let mut locator = Locator::default();
        let styles = BTreeMap::new();
        let none = Default::default();
        assert_eq!(locator.sync(&online, &styles, &none, &[]).len(), 6);

        // `c` leaves and `d` joins in the same sync: d reuses c's slot only after this sync.
        online.remove(&c);
        online.insert(d, at(30.0));
        let swap = locator.sync(&online, &styles, &none, &[]);
        let summary = |packets: &[(Uuid, Arc<[u8]>)], receiver: Uuid| {
            let mut ops: Vec<(i32, Uuid)> = packets
                .iter()
                .filter(|(r, _)| *r == receiver)
                .map(|(_, p)| {
                    let w = decode(p);
                    (w.operation.0, w.uuid)
                })
                .collect();
            ops.sort();
            ops
        };
        // a and b: remove c, track d. d: track a, b (nothing to remove).
        assert_eq!(summary(&swap, a), vec![(0, d), (1, c)]);
        assert_eq!(summary(&swap, b), vec![(0, d), (1, c)]);
        assert_eq!(summary(&swap, d), vec![(0, a), (0, b)]);
        assert!(locator.sync(&online, &styles, &none, &[]).is_empty());

        // Another newcomer takes the next free slot while nothing else changes.
        let e = Uuid::from_u128(5);
        online.insert(e, at(40.0));
        let join = locator.sync(&online, &styles, &none, &[]);
        assert_eq!(summary(&join, a), vec![(0, e)]);
        assert_eq!(summary(&join, e).len(), 3);

        // `a` leaves, a same-shard stranger `s` joins in the same sync, then `a` returns.
        online.remove(&a);
        let stranger = (100_u128..)
            .map(Uuid::from_u128)
            .find(|u| shard_of(*u) == shard_of(a))
            .unwrap();
        online.insert(stranger, at(5.0));
        let swap = locator.sync(&online, &styles, &none, &[]);
        assert!(
            swap.iter()
                .any(|(r, p)| { *r == b && decode(p).operation.0 == 1 && decode(p).uuid == a })
        );
        assert_eq!(summary(&swap, stranger).len(), 3);
        online.insert(a, at(0.0));
        let back = locator.sync(&online, &styles, &none, &[]);
        let told: Vec<Uuid> = summary(&back, a).into_iter().map(|(_, u)| u).collect();
        assert_eq!(summary(&back, a).len(), 4, "{told:?}");
        assert!(summary(&back, a).iter().all(|(op, _)| *op == 0));
        assert!(locator.sync(&online, &styles, &none, &[]).is_empty());
    }

    #[test]
    fn azimuth_matches_the_quarter_turn_formula() {
        assert!((azimuth([10.0, 0.0, 0.0], [0.0; 3]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((azimuth([0.0, 0.0, 10.0], [0.0; 3]) - std::f32::consts::PI).abs() < 1e-6);
        assert!(azimuth([0.0, 0.0, -10.0], [0.0; 3]).abs() < 1e-6);
    }
}
