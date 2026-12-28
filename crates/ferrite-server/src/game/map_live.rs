//! A saved map in use: what is drawn on it, the markers on it, and what each player looking at
//! it still has to be sent (vanilla `MapItemSavedData` with its `HoldingPlayer`s, and the drawing
//! in `MapItem`).
//!
//! One [`LiveMap`] exists per map id, shared by every region behind a short mutex. Vanilla lets
//! one player's tick move the markers of all carriers; here each player only moves its own,
//! since the others may tick in another region.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use ferrite_data::block_props::{self, FluidKind};
use ferrite_nbt::Tag;
use ferrite_protocol::{
    VarInt,
    packets::play::{MapDecoration, MapItemData},
    types::NetworkText,
};
use uuid::Uuid;

use super::{
    anvil::AnvilChunkSource,
    map::{MAP_COLORS, MAP_SIZE, MapBanner, MapFrame, SavedMap},
    neighbors::sturdy,
};

/// Most markers a map takes before it refuses banners and frames
/// (`MapItemSavedData.isTrackedCountOverLimit`).
const MAX_TRACKED: usize = 256;
/// A carrier not seen for this long has left the server or its world.
const CARRIER_TIMEOUT: Duration = Duration::from_secs(2);
/// A player who last saw the map in an item frame this long ago is no longer near it.
const VIEWER_TIMEOUT: Duration = Duration::from_secs(5);

/// `MapColor.Brightness`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Brightness {
    Low = 0,
    Normal = 1,
    High = 2,
    Lowest = 3,
}

/// `MapColor.getPackedId`.
pub fn packed(color: u8, brightness: Brightness) -> u8 {
    color << 2 | brightness as u8
}

/// `MapColor.WATER`.
const WATER: u8 = 12;

#[derive(Clone, Debug, PartialEq)]
struct Marker {
    kind: String,
    x: i8,
    y: i8,
    rotation: i8,
    name: Option<Tag>,
}

/// Where a marker belongs in the world, before it is placed on a map.
struct Place<'a> {
    kind: &'a str,
    x: f64,
    z: f64,
    yaw: f64,
}

/// Vanilla `HoldingPlayer`: a player who is shown the map.
struct Holder {
    uuid: Uuid,
    name: String,
    /// The map is in the player's inventory, not only seen in an item frame.
    carries: bool,
    /// The player wears something that hides them from the maps of others.
    hidden: bool,
    seen: Instant,
    /// Pixels changed since the last packet: min x, min y, max x, max y.
    dirty: Option<[u8; 4]>,
    dirty_markers: bool,
    tick: u32,
    step: i32,
}

impl Holder {
    fn new(uuid: Uuid, name: &str) -> Self {
        Self {
            uuid,
            name: name.to_owned(),
            carries: false,
            hidden: false,
            seen: Instant::now(),
            dirty: Some([0, 0, 127, 127]),
            dirty_markers: true,
            tick: 0,
            step: 0,
        }
    }

    fn stale(&self, now: Instant) -> bool {
        let limit = if self.carries {
            CARRIER_TIMEOUT
        } else {
            VIEWER_TIMEOUT
        };
        now.duration_since(self.seen) > limit
    }
}

/// The player whose tick shows them a map.
pub struct Carrier<'a> {
    pub uuid: Uuid,
    pub name: &'a str,
    pub pos: [f64; 3],
    pub yaw: f32,
    /// Key of the world the player is in (see [`super::map_menu::world_key`]).
    pub world: &'a str,
    /// `MapItemSavedData.hasMapInvisibilityItemEquipped`.
    pub hidden: bool,
    pub game_time: i64,
}

/// An entry of the `minecraft:map_decorations` component.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticMarker {
    pub key: String,
    pub kind: String,
    pub x: f64,
    pub z: f64,
    pub rotation: f32,
}

/// One map id's data while it is in use.
pub struct LiveMap {
    saved: SavedMap,
    /// Changed since the last [`Self::take_unsaved`].
    unsaved: bool,
    /// In the order they were first added, which is the order clients draw them in.
    markers: Vec<(String, Marker)>,
    holders: Vec<Holder>,
}

impl LiveMap {
    pub fn new(saved: SavedMap) -> Self {
        let mut map = Self {
            saved,
            unsaved: false,
            markers: Vec::new(),
            holders: Vec::new(),
        };
        map.place_saved_markers();
        map
    }

    pub fn saved(&self) -> &SavedMap {
        &self.saved
    }

    /// Replaces the saved data; everyone looking at the map gets all of it again.
    pub fn replace(&mut self, saved: SavedMap) {
        self.saved = saved;
        self.markers.clear();
        self.place_saved_markers();
        for holder in &mut self.holders {
            holder.dirty = Some([0, 0, 127, 127]);
        }
        self.markers_changed();
    }

    /// The data to write, if it changed since the last call.
    pub fn take_unsaved(&mut self) -> Option<SavedMap> {
        std::mem::take(&mut self.unsaved).then(|| self.saved.clone())
    }

    /// Marks the data as still to be written, after a failed write.
    pub fn mark_unsaved(&mut self) {
        self.unsaved = true;
    }

    /// Nobody is looking at the map.
    pub fn idle(&self) -> bool {
        let now = Instant::now();
        self.holders.iter().all(|holder| holder.stale(now))
    }

    fn place_saved_markers(&mut self) {
        for banner in self.saved.banners.clone() {
            self.place_banner(&banner);
        }
        for frame in self.saved.frames.clone() {
            let place = Place {
                kind: "frame",
                x: f64::from(frame.pos[0]),
                z: f64::from(frame.pos[2]),
                yaw: f64::from(frame.rotation),
            };
            self.place(&frame_key(frame.entity_id), &place, None, None);
        }
    }

    fn place_banner(&mut self, banner: &MapBanner) {
        let place = Place {
            kind: &format!("banner_{}", banner.color),
            x: f64::from(banner.pos[0]),
            z: f64::from(banner.pos[2]),
            yaw: 180.0,
        };
        self.place(&banner_key(banner.pos), &place, None, banner.name.clone());
    }

    fn markers_changed(&mut self) {
        for holder in &mut self.holders {
            holder.dirty_markers = true;
        }
    }

    fn remove_marker(&mut self, key: &str) {
        if let Some(at) = self.markers.iter().position(|(other, _)| other == key) {
            self.markers.remove(at);
            self.markers_changed();
        }
    }

    /// Vanilla `MapItemSavedData.addDecoration`.
    fn place(&mut self, key: &str, place: &Place, game_time: Option<i64>, name: Option<Tag>) {
        let scale = f64::from(1u32 << self.saved.scale);
        let dx = (place.x - f64::from(self.saved.x_center)) as f32 / scale as f32;
        let dy = (place.z - f64::from(self.saved.z_center)) as f32 / scale as f32;
        let inside = |d: f32| (-63.0..=63.0).contains(&d);
        let kind = if inside(dx) && inside(dy) {
            place.kind
        } else if place.kind == "player" {
            if dx.abs() < 320.0 && dy.abs() < 320.0 {
                "player_off_map"
            } else if self.saved.unlimited_tracking {
                "player_off_limits"
            } else {
                return self.remove_marker(key);
            }
        } else if self.saved.unlimited_tracking {
            place.kind
        } else {
            return self.remove_marker(key);
        };
        let marker = Marker {
            kind: kind.to_owned(),
            x: marker_coordinate(dx),
            y: marker_coordinate(dy),
            rotation: self.marker_rotation(place.yaw, game_time),
            name,
        };
        match self.markers.iter_mut().find(|(other, _)| other == key) {
            Some((_, old)) if *old == marker => return,
            Some((_, old)) => *old = marker,
            None => self.markers.push((key.to_owned(), marker)),
        }
        self.markers_changed();
    }

    /// Vanilla `MapItemSavedData.calculateRotation`: markers spin in the Nether.
    fn marker_rotation(&self, yaw: f64, game_time: Option<i64>) -> i8 {
        if let Some(time) = game_time
            && self.saved.dimension == "minecraft:the_nether"
        {
            let s = (time / 10) as i32;
            let mixed = s
                .wrapping_mul(s)
                .wrapping_mul(34_187_121)
                .wrapping_add(s.wrapping_mul(121));
            return (mixed >> 15 & 15) as i8;
        }
        let turned = if yaw < 0.0 { yaw - 8.0 } else { yaw + 8.0 };
        // Java narrows a double to a byte through an int, which wraps.
        (turned * 16.0 / 360.0) as i32 as i8
    }

    fn holder(&mut self, uuid: Uuid, name: &str) -> &mut Holder {
        let at = match self.holders.iter().position(|holder| holder.uuid == uuid) {
            Some(at) => at,
            None => {
                self.holders.push(Holder::new(uuid, name));
                self.holders.len() - 1
            }
        };
        &mut self.holders[at]
    }

    fn drop_stale(&mut self) {
        let now = Instant::now();
        while let Some(at) = self.holders.iter().position(|holder| holder.stale(now)) {
            let gone = self.holders.swap_remove(at);
            if gone.carries {
                self.remove_marker(&gone.name);
            }
        }
    }

    /// Vanilla `tickCarriedBy` for a map in `carrier`'s inventory.
    pub fn carry(&mut self, carrier: &Carrier, fixed: &[StaticMarker]) {
        let holder = self.holder(carrier.uuid, carrier.name);
        holder.seen = Instant::now();
        holder.carries = true;
        if std::mem::replace(&mut holder.hidden, carrier.hidden) != carrier.hidden {
            self.markers_changed();
        }
        self.drop_stale();
        if self.saved.tracking_position && self.saved.dimension == carrier.world {
            let place = Place {
                kind: "player",
                x: carrier.pos[0],
                z: carrier.pos[2],
                yaw: f64::from(carrier.yaw),
            };
            self.place(carrier.name, &place, Some(carrier.game_time), None);
        }
        self.place_fixed(fixed, carrier.game_time);
    }

    fn place_fixed(&mut self, fixed: &[StaticMarker], game_time: i64) {
        for marker in fixed {
            if !self.markers.iter().any(|(key, _)| *key == marker.key) {
                let place = Place {
                    kind: marker.kind.trim_start_matches("minecraft:"),
                    x: marker.x,
                    z: marker.z,
                    yaw: f64::from(marker.rotation),
                };
                self.place(&marker.key, &place, Some(game_time), None);
            }
        }
    }

    /// The map left a player's inventory.
    pub fn leave(&mut self, uuid: Uuid) {
        if let Some(at) = self.holders.iter().position(|holder| holder.uuid == uuid) {
            let gone = self.holders.swap_remove(at);
            self.remove_marker(&gone.name);
        }
    }

    /// Vanilla `tickCarriedBy` for the map in an item frame.
    pub fn framed(&mut self, frame: MapFrame, fixed: &[StaticMarker], game_time: i64) {
        self.drop_stale();
        if self.saved.tracking_position {
            let old = self
                .saved
                .frames
                .iter()
                .position(|old| old.pos == frame.pos);
            if let Some(old) = old.map(|at| &self.saved.frames[at])
                && old.entity_id != frame.entity_id
            {
                let key = frame_key(old.entity_id);
                self.remove_marker(&key);
            }
            let place = Place {
                kind: "frame",
                x: f64::from(frame.pos[0]),
                z: f64::from(frame.pos[2]),
                yaw: f64::from(frame.rotation),
            };
            self.place(&frame_key(frame.entity_id), &place, Some(game_time), None);
            match old {
                Some(at) if self.saved.frames[at] == frame => {}
                Some(at) => {
                    self.saved.frames[at] = frame;
                    self.unsaved = true;
                }
                None => {
                    self.saved.frames.push(frame);
                    self.unsaved = true;
                }
            }
        }
        self.place_fixed(fixed, game_time);
    }

    /// `uuid` sees the map in an item frame.
    pub fn watch(&mut self, uuid: Uuid, name: &str) {
        let holder = self.holder(uuid, name);
        if !holder.carries {
            holder.seen = Instant::now();
        }
    }

    /// Vanilla `removedFromFrame`.
    pub fn unframed(&mut self, pos: [i32; 3], entity_id: i32) {
        self.remove_marker(&frame_key(entity_id));
        self.saved.frames.retain(|frame| frame.pos != pos);
        self.unsaved = true;
    }

    /// Vanilla `isTrackedCountOverLimit(256)`.
    pub fn is_full(&self) -> bool {
        let tracked = self
            .markers
            .iter()
            .filter(|(_, marker)| {
                marker.kind.starts_with("banner_")
                    || matches!(
                        marker.kind.as_str(),
                        "player"
                            | "player_off_map"
                            | "player_off_limits"
                            | "frame"
                            | "red_marker"
                            | "blue_marker"
                    )
            })
            .count();
        tracked > MAX_TRACKED
    }

    /// Vanilla `toggleBanner`: marks the banner on the map, or takes its mark off. False when
    /// the map does not reach it or is full.
    pub fn toggle_banner(&mut self, banner: MapBanner) -> bool {
        let scale = f64::from(1u32 << self.saved.scale);
        let inside = |at: i32, center: i32| {
            let d = (f64::from(at) + 0.5 - f64::from(center)) / scale;
            (-63.0..=63.0).contains(&d)
        };
        if !inside(banner.pos[0], self.saved.x_center)
            || !inside(banner.pos[2], self.saved.z_center)
        {
            return false;
        }
        if let Some(at) = self.saved.banners.iter().position(|old| *old == banner) {
            self.saved.banners.remove(at);
            self.remove_marker(&banner_key(banner.pos));
            self.unsaved = true;
            return true;
        }
        if self.is_full() {
            return false;
        }
        // A fresh mark points at the middle of the block; one read from the file at its corner.
        let place = Place {
            kind: &format!("banner_{}", banner.color),
            x: f64::from(banner.pos[0]) + 0.5,
            z: f64::from(banner.pos[2]) + 0.5,
            yaw: 180.0,
        };
        self.place(&banner_key(banner.pos), &place, None, banner.name.clone());
        self.saved.banners.retain(|old| old.pos != banner.pos);
        self.saved.banners.push(banner);
        self.unsaved = true;
        true
    }

    /// Vanilla `checkBanners`: marks of banners that are gone or were replaced come off.
    fn check_banners(&mut self, source: &AnvilChunkSource, x: i32, z: i32) {
        let gone: Vec<_> = self
            .saved
            .banners
            .iter()
            .filter(|banner| {
                banner.pos[0] == x
                    && banner.pos[2] == z
                    && banner_at(source, banner.pos).as_ref() != Some(*banner)
            })
            .map(|banner| banner.pos)
            .collect();
        for pos in gone {
            self.saved.banners.retain(|banner| banner.pos != pos);
            self.remove_marker(&banner_key(pos));
            self.unsaved = true;
        }
    }

    /// Paints one pixel; true when that changed it.
    pub fn set_color(&mut self, x: usize, y: usize, color: u8) -> bool {
        let pixel = &mut self.saved.colors[x + y * MAP_SIZE];
        if *pixel == color {
            return false;
        }
        *pixel = color;
        self.unsaved = true;
        let (x, y) = (x as u8, y as u8);
        for holder in &mut self.holders {
            holder.dirty = Some(match holder.dirty {
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                None => [x, y, x, y],
            });
        }
        true
    }

    /// Vanilla `HoldingPlayer.nextUpdatePacket`: what changed since the last packet `uuid` got.
    pub fn packet_for(&mut self, id: i32, uuid: Uuid) -> Option<MapItemData> {
        let hidden: Vec<String> = self
            .holders
            .iter()
            .filter(|holder| holder.hidden && holder.uuid != uuid)
            .map(|holder| holder.name.clone())
            .collect();
        let holder = self.holders.iter_mut().find(|holder| holder.uuid == uuid)?;
        let dirty = holder.dirty.take();
        let mut markers = false;
        if holder.dirty_markers {
            markers = holder.tick.is_multiple_of(5);
            holder.tick = holder.tick.wrapping_add(1);
            holder.dirty_markers = !markers;
        }
        if dirty.is_none() && !markers {
            return None;
        }
        let decorations = markers.then(|| {
            self.markers
                .iter()
                .filter(|(key, _)| !hidden.contains(key))
                .filter_map(|(_, marker)| {
                    Some(MapDecoration {
                        kind: VarInt(ferrite_data::registries::id(
                            "minecraft:map_decoration_type",
                            &marker.kind,
                        )?),
                        x: marker.x,
                        y: marker.y,
                        direction: marker.rotation & 15,
                        caption: marker.name.clone().map(NetworkText::Rich),
                    })
                })
                .collect()
        });
        let mut packet = MapItemData {
            map_id: VarInt(id),
            scale: self.saved.scale,
            locked: self.saved.locked,
            decorations,
            width: 0,
            height: 0,
            x: 0,
            z: 0,
            colors: Vec::new(),
        };
        if let Some([x0, y0, x1, y1]) = dirty {
            packet.width = x1 - x0 + 1;
            packet.height = y1 - y0 + 1;
            (packet.x, packet.z) = (x0, y0);
            packet.colors = (y0..=y1)
                .flat_map(|y| {
                    let row = usize::from(y) * MAP_SIZE;
                    self.saved.colors[row + usize::from(x0)..=row + usize::from(x1)]
                        .iter()
                        .copied()
                })
                .collect();
        }
        Some(packet)
    }

    /// Vanilla `MapItem.update`: one tick of drawing the land around a player holding the map.
    /// Chunks that are not loaded are left out.
    pub fn draw(&mut self, carrier: &Carrier, source: &Arc<AnvilChunkSource>) {
        if self.saved.locked || self.saved.dimension != carrier.world {
            return;
        }
        let scale = 1i32 << self.saved.scale;
        let ceiling = source.dimension().has_ceiling();
        let min_y = source.dimension().min_y();
        let origin_x = self.saved.x_center / scale - 64;
        let origin_z = self.saved.z_center / scale - 64;
        let pixel = |at: f64, center: i32| (at - f64::from(center)).floor() as i32 / scale + 64;
        let here_x = pixel(carrier.pos[0], self.saved.x_center);
        let here_y = pixel(carrier.pos[2], self.saved.z_center);
        let radius = if ceiling { 64 / scale } else { 128 / scale };
        let holder = self.holder(carrier.uuid, carrier.name);
        holder.step = holder.step.wrapping_add(1);
        let step = holder.step & 15;
        let area = f64::from(scale * scale);
        let mut again = false;
        for x in here_x - radius + 1..here_x + radius {
            if x & 15 != step && !again {
                continue;
            }
            again = false;
            if !(0..128).contains(&x) {
                continue;
            }
            let mut north = Some(0.0);
            let mut chunk_at = None;
            let mut chunk = None;
            for y in (here_y - radius - 1).max(-1)..(here_y + radius).min(128) {
                let distance = (x - here_x) * (x - here_x) + (y - here_y) * (y - here_y);
                let (min_x, min_z) = ((origin_x + x) * scale, (origin_z + y) * scale);
                let at = (min_x >> 4, min_z >> 4);
                if chunk_at != Some(at) {
                    chunk_at = Some(at);
                    chunk = source.chunk_arc(at.0, at.1);
                    if chunk.is_none() {
                        // Vanilla waits for the chunk; here it is drawn on a later pass.
                        source.request(at.0, at.1);
                    }
                }
                let Some(chunk) = &chunk else {
                    north = None;
                    continue;
                };
                let mut colors = Colors::default();
                let mut depth = 0;
                let mut height = 0.0;
                if ceiling {
                    let noise = min_x.wrapping_add(min_z.wrapping_mul(231_871));
                    let noise = noise
                        .wrapping_mul(noise)
                        .wrapping_mul(31_287_121)
                        .wrapping_add(noise.wrapping_mul(11));
                    if noise >> 20 & 1 == 0 {
                        colors.add(default_color("minecraft:dirt"), 10);
                    } else {
                        colors.add(default_color("minecraft:stone"), 100);
                    }
                    height = 100.0;
                } else {
                    for block_x in min_x..min_x + scale {
                        for block_z in min_z..min_z + scale {
                            let top = top_of(chunk, block_x, block_z, min_y);
                            depth += top.depth;
                            height += f64::from(top.y) / area;
                            colors.add(top.color, 1);
                            if !self.saved.banners.is_empty() {
                                self.check_banners(source, block_x, block_z);
                            }
                        }
                    }
                }
                // Its shade needs the height of the pixel before it.
                let Some(before) = north.replace(height) else {
                    continue;
                };
                let color = colors.most();
                let odd = (x + y) & 1;
                let brightness = if color == WATER {
                    let diff = f64::from(depth / (scale * scale)) * 0.1 + f64::from(odd) * 0.2;
                    if diff < 0.5 {
                        Brightness::High
                    } else if diff > 0.9 {
                        Brightness::Low
                    } else {
                        Brightness::Normal
                    }
                } else {
                    let diff = (height - before) * 4.0 / f64::from(scale + 4)
                        + (f64::from(odd) - 0.5) * 0.4;
                    if diff > 0.6 {
                        Brightness::High
                    } else if diff < -0.6 {
                        Brightness::Low
                    } else {
                        Brightness::Normal
                    }
                };
                // The edge of what the player sees is dithered.
                if y >= 0
                    && distance < radius * radius
                    && (distance <= (radius - 2) * (radius - 2) || odd != 0)
                {
                    again |= self.set_color(x as usize, y as usize, packed(color, brightness));
                }
            }
        }
    }
}

/// How often each colour occurs in one pixel's area, in the order they were met.
#[derive(Default)]
struct Colors(Vec<(u8, u32)>);

impl Colors {
    fn add(&mut self, color: u8, times: u32) {
        match self.0.iter_mut().find(|(other, _)| *other == color) {
            Some((_, count)) => *count += times,
            None => self.0.push((color, times)),
        }
    }

    /// The most frequent colour; of equals the one met first.
    fn most(&self) -> u8 {
        let mut best = (0, 0);
        for &(color, count) in &self.0 {
            if count > best.1 {
                best = (color, count);
            }
        }
        best.0
    }
}

struct Top {
    y: i32,
    color: u8,
    /// Blocks of fluid under the surface.
    depth: i32,
}

/// The block of a column a map shows.
fn top_of(chunk: &Arc<ferrite_world::Chunk>, x: i32, z: i32, min_y: i32) -> Top {
    let (x, z) = ((x & 15) as u8, (z & 15) as u8);
    let state = |y: i32| {
        chunk
            .block(x, y, z)
            .and_then(|state| u16::try_from(state).ok())
            .unwrap_or(0)
    };
    let mut y = chunk
        .height(ferrite_world::HeightmapKind::WorldSurface, x, z)
        .map_or(min_y, |stored| i32::from(stored) + min_y);
    if y <= min_y {
        return Top {
            y,
            color: default_color("minecraft:bedrock"),
            depth: 0,
        };
    }
    let mut block;
    loop {
        y -= 1;
        block = state(y);
        if block_props::get(block).map_color != 0 || y <= min_y {
            break;
        }
    }
    let props = block_props::get(block);
    let mut color = props.map_color;
    let mut depth = 0;
    if y > min_y
        && let Some((fluid, _, _)) = props.fluid
    {
        let mut solid = y - 1;
        loop {
            let below = state(solid);
            solid -= 1;
            depth += 1;
            if solid <= min_y || block_props::get(below).fluid.is_none() {
                break;
            }
        }
        // `getCorrectStateForFluidBlock`: a waterlogged fence shows as water.
        if !sturdy(block, ferrite_math::Direction::Up) {
            color = default_color(match fluid {
                FluidKind::Lava | FluidKind::FlowingLava => "minecraft:lava",
                _ => "minecraft:water",
            });
        }
    }
    Top { y, color, depth }
}

fn default_color(block: &str) -> u8 {
    block_props::block_info(block).map_or(0, |info| block_props::get(info.default_state).map_color)
}

/// Vanilla `MapBanner.fromWorld`.
pub fn banner_at(source: &AnvilChunkSource, pos: [i32; 3]) -> Option<MapBanner> {
    let state = u16::try_from(source.block(pos[0], pos[1], pos[2])?).ok()?;
    let (name, _) = ferrite_data::blocks::state(state)?;
    let name = name.trim_start_matches("minecraft:");
    let color = name
        .strip_suffix("_wall_banner")
        .or_else(|| name.strip_suffix("_banner"))?;
    Some(MapBanner {
        pos,
        color: color.to_owned(),
        name: source
            .block_entity(pos[0], pos[1], pos[2])
            .and_then(|entity| entity.data.get("CustomName").cloned()),
    })
}

/// Vanilla `clampMapCoordinate`.
fn marker_coordinate(d: f32) -> i8 {
    if d <= -63.0 {
        -128
    } else if d >= 63.0 {
        127
    } else {
        (f64::from(d * 2.0) + 0.5) as i8
    }
}

fn banner_key([x, y, z]: [i32; 3]) -> String {
    format!("banner-{x},{y},{z}")
}

fn frame_key(entity_id: i32) -> String {
    format!("frame-{entity_id}")
}

/// Vanilla `MapItem.renderBiomePreviewMap`: the outlines of water on an explorer map. `watery`
/// tells whether the biome at a block is in `#water_on_map_outlines`.
pub fn draw_outlines(map: &mut SavedMap, watery: impl Fn(i32, i32) -> bool) {
    const ORANGE: u8 = 15;
    const BROWN: u8 = 26;
    let scale = 1i32 << map.scale;
    let (start_x, start_z) = (map.x_center / scale - 64, map.z_center / scale - 64);
    let water: Vec<bool> = (0..MAP_COLORS as i32)
        .map(|at| watery((start_x + at % 128) * scale, (start_z + at / 128) * scale))
        .collect();
    let is_water = |x: i32, z: i32| water[(z * 128 + x) as usize];
    for x in 1..127 {
        for z in 1..127 {
            let around = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)))
                .filter(|&(dx, dz)| (dx, dz) != (0, 0) && is_water(x + dx, z + dz))
                .count();
            let pixel = if is_water(x, z) {
                match around {
                    8 if z % 2 == 0 => {
                        // `Mth.sin` reads a table of 65536 steps.
                        const STEPS: f64 = 10_430.378_350_470_453;
                        let entry = (f64::from(z) * STEPS) as i64 & 65535;
                        let wave = ((entry as f64 / STEPS).sin() as f32 * 7.0) as i32;
                        let brightness = match (x + wave) / 8 % 5 {
                            0 | 4 => Brightness::Low,
                            1 | 3 => Brightness::Normal,
                            2 => Brightness::High,
                            _ => Brightness::Lowest,
                        };
                        packed(ORANGE, brightness)
                    }
                    8 => continue,
                    6 | 7 => packed(ORANGE, Brightness::Normal),
                    2..=5 => packed(ORANGE, Brightness::Low),
                    _ => packed(ORANGE, Brightness::Lowest),
                }
            } else {
                match around {
                    0 => continue,
                    1..=3 => packed(BROWN, Brightness::Lowest),
                    _ => packed(BROWN, Brightness::Normal),
                }
            };
            map.colors[(z * 128 + x) as usize] = pixel;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVERWORLD: &str = "minecraft:overworld";

    fn state(name: &str) -> u32 {
        u32::from(block_props::block_info(name).unwrap().default_state)
    }

    fn at(uuid: u128, name: &str, x: f64, z: f64) -> Carrier<'_> {
        Carrier {
            uuid: Uuid::from_u128(uuid),
            name,
            pos: [x, 65.0, z],
            yaw: 0.0,
            world: OVERWORLD,
            hidden: false,
            game_time: 0,
        }
    }

    fn blank() -> LiveMap {
        LiveMap::new(SavedMap::fresh(0.0, 0.0, 0, true, false, OVERWORLD))
    }

    fn kinds(packet: &MapItemData) -> Vec<String> {
        const REGISTRY: &str = "minecraft:map_decoration_type";
        packet
            .decorations
            .iter()
            .flatten()
            .map(|marker| {
                ferrite_data::registries::entries(REGISTRY)
                    .unwrap()
                    .iter()
                    .find(|name| {
                        ferrite_data::registries::id(REGISTRY, name) == Some(marker.kind.0)
                    })
                    .unwrap()
                    .trim_start_matches("minecraft:")
                    .to_owned()
            })
            .collect()
    }

    fn loaded(chunks: std::ops::RangeInclusive<i32>) -> Arc<AnvilChunkSource> {
        let source = AnvilChunkSource::new_memory();
        for x in chunks.clone() {
            for z in chunks.clone() {
                assert!(source.ensure_chunk_loaded(x, z, Duration::from_secs(10)));
            }
        }
        source
    }

    #[test]
    fn the_first_packet_has_the_whole_map_and_later_ones_only_changes() {
        let mut map = blank();
        let ann = at(1, "Ann", 0.0, 0.0);
        map.carry(&ann, &[]);
        let packet = map.packet_for(7, ann.uuid).unwrap();
        assert_eq!((packet.width, packet.height), (128, 128));
        assert_eq!(packet.colors.len(), MAP_COLORS);
        assert_eq!(kinds(&packet), ["player"]);
        assert_eq!(map.packet_for(7, ann.uuid), None);

        assert!(map.set_color(3, 5, 9));
        assert!(!map.set_color(3, 5, 9));
        assert!(map.set_color(4, 7, 8));
        let packet = map.packet_for(7, ann.uuid).unwrap();
        assert_eq!(
            (packet.x, packet.z, packet.width, packet.height),
            (3, 5, 2, 3)
        );
        assert_eq!(packet.colors, [9, 0, 0, 0, 0, 8]);
        assert_eq!(packet.decorations, None);
    }

    #[test]
    fn a_player_off_the_map_is_shown_at_its_edge_until_too_far() {
        let mut map = blank();
        for (x, kind) in [
            (0.0, Some("player")),
            (127.0, Some("player_off_map")),
            (319.0, Some("player_off_map")),
            (321.0, None),
        ] {
            let ann = at(1, "Ann", x, 0.0);
            map.leave(ann.uuid);
            map.carry(&ann, &[]);
            let packet = map.packet_for(0, ann.uuid).unwrap();
            assert_eq!(kinds(&packet), Vec::from_iter(kind), "at {x}");
        }
        map.saved.unlimited_tracking = true;
        let ann = at(1, "Ann", 5000.0, 0.0);
        map.leave(ann.uuid);
        map.carry(&ann, &[]);
        let packet = map.packet_for(0, ann.uuid).unwrap();
        assert_eq!(kinds(&packet), ["player_off_limits"]);
    }

    #[test]
    fn carriers_see_each_other_unless_one_hides() {
        let mut map = blank();
        let ann = at(1, "Ann", 0.0, 0.0);
        let mut ben = at(2, "Ben", 10.0, 0.0);
        map.carry(&ann, &[]);
        map.carry(&ben, &[]);
        assert_eq!(kinds(&map.packet_for(0, ann.uuid).unwrap()).len(), 2);
        ben.hidden = true;
        map.carry(&ben, &[]);
        assert_eq!(kinds(&map.packet_for(0, ben.uuid).unwrap()).len(), 2);
        let seen = (0..5).find_map(|_| map.packet_for(0, ann.uuid)).unwrap();
        assert_eq!(kinds(&seen).len(), 1);
        map.leave(ann.uuid);
        assert_eq!(map.markers.len(), 1);
    }

    #[test]
    fn a_banner_is_marked_once_and_unmarked_by_a_second_use() {
        let mut map = blank();
        let banner = MapBanner {
            pos: [10, 64, -20],
            color: "light_blue".into(),
            name: None,
        };
        assert!(map.toggle_banner(banner.clone()));
        assert_eq!(map.saved.banners.as_slice(), std::slice::from_ref(&banner));
        assert_eq!(map.markers[0].1.kind, "banner_light_blue");
        assert_eq!(map.markers[0].1.rotation, 8);
        assert!(map.take_unsaved().is_some());
        assert!(map.toggle_banner(banner));
        assert!(map.saved.banners.is_empty() && map.markers.is_empty());
        assert!(!map.toggle_banner(MapBanner {
            pos: [64, 64, 0],
            color: "red".into(),
            name: None,
        }));
    }

    #[test]
    fn a_frame_is_marked_until_the_map_is_taken_out() {
        let mut map = blank();
        let frame = MapFrame {
            pos: [1, 64, 2],
            rotation: 180,
            entity_id: 5,
        };
        map.framed(frame.clone(), &[], 0);
        // The frame gets another entity id after a restart.
        let moved = MapFrame {
            entity_id: 9,
            ..frame
        };
        map.framed(moved.clone(), &[], 0);
        assert_eq!(map.saved.frames, [moved]);
        assert_eq!(map.markers.len(), 1);
        map.unframed([1, 64, 2], 9);
        assert!(map.saved.frames.is_empty() && map.markers.is_empty());
    }

    #[test]
    fn drawing_shows_grass_water_and_heights() {
        let source = loaded(-2..=1);
        let top = source
            .heightmap_y(0, 0, ferrite_world::HeightmapKind::WorldSurface)
            .unwrap();
        for depth in 0..12 {
            source.set_block(4, top - depth, 4, state("water")).unwrap();
        }
        source
            .set_block(8, top + 1, 8, state("gold_block"))
            .unwrap();
        source.set_block(12, top + 1, 12, state("glass")).unwrap();
        let mut map = blank();
        let ann = at(1, "Ann", 0.0, 0.0);
        map.carry(&ann, &[]);
        for _ in 0..16 {
            map.draw(&ann, &source);
        }
        let color = |x: usize, z: usize| {
            let pixel = map.saved.colors[(x + 64) + (z + 64) * 128];
            (pixel >> 2, pixel & 3)
        };
        assert_eq!(color(0, 0), (1, Brightness::Normal as u8));
        assert_eq!(color(4, 4), (WATER, Brightness::Low as u8));
        // North is lower, so the block is lit; the one south of it is in its shade.
        assert_eq!(color(8, 8), (30, Brightness::High as u8));
        assert_eq!(color(8, 9), (1, Brightness::Low as u8));
        assert_eq!(color(12, 12).0, 1, "glass is not drawn");
        let mut locked = LiveMap::new(SavedMap {
            locked: true,
            ..SavedMap::fresh(0.0, 0.0, 0, true, false, OVERWORLD)
        });
        locked.draw(&ann, &source);
        assert!(locked.saved.colors.iter().all(|&color| color == 0));
    }

    #[test]
    fn a_banner_that_is_gone_comes_off_while_drawing() {
        let source = loaded(-1..=1);
        let pos = [5, 70, 5];
        source.set_block(5, 70, 5, state("red_banner")).unwrap();
        let banner = banner_at(&source, pos).unwrap();
        assert_eq!(banner.color, "red");
        let mut map = blank();
        assert!(map.toggle_banner(banner));
        let ann = at(1, "Ann", 0.0, 0.0);
        let draw = |map: &mut LiveMap| {
            for _ in 0..16 {
                map.draw(&ann, &source);
            }
        };
        draw(&mut map);
        assert_eq!(map.saved.banners.len(), 1);
        source.set_block(5, 70, 5, 0).unwrap();
        draw(&mut map);
        assert!(map.saved.banners.is_empty() && map.markers.is_empty());
    }

    #[test]
    fn outlines_follow_the_shore() {
        let mut map = SavedMap::fresh(0.0, 0.0, 2, true, true, OVERWORLD);
        let left = map.x_center;
        draw_outlines(&mut map, |x, _| x < left);
        let row = &map.colors[64 * 128..65 * 128];
        assert_eq!(row[64], packed(26, Brightness::Lowest), "land by the water");
        assert_eq!(row[63], packed(15, Brightness::Low), "the shore");
        assert_eq!(row[70], 0);
        assert_ne!(row[30], 0, "waves on every second line");
        assert_eq!(map.colors[65 * 128 + 30], 0);
    }
}
