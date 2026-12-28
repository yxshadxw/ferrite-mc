//! Operator editors run on the scheduled chunk owner. If a split, transfer
//! or reconnect separates the editor from the block, discard the stale request.
use super::{Player, Region, ServerboundPlay, send};
use crate::game::{
    anvil::AnvilChunkSource,
    blocks,
    commands_world::WorldBlocks,
    pack_startup,
    structure_template::{Mirror, Rotation, Template, parse_state},
};
use ferrite_nbt::{Compound, List, Tag, binary};
use ferrite_protocol::{
    VarInt,
    packets::play::*,
    types::{BlockPos, PlainText},
};
use ferrite_region::ChunkPos;
use std::path::{Path, PathBuf};

type Pos = [i32; 3];
const MODES: [&str; 4] = ["save", "load", "corner", "data"];
const TEST_MODES: [&str; 4] = ["start", "log", "fail", "accept"];
const ROTATIONS: [&str; 4] = ["none", "clockwise_90", "180", "counterclockwise_90"];
const MIRRORS: [&str; 3] = ["none", "left_right", "front_back"];

fn target(action: &ServerboundPlay) -> Option<(BlockPos, &'static str)> {
    use ServerboundPlay as P;
    let (location, key) = match action {
        P::SetJigsawBlock(p) => return Some((p.pos, "minecraft:jigsaw")),
        P::JigsawGenerate(p) => (p.location, "minecraft:jigsaw"),
        P::SetStructureBlock(p) => (p.location, "minecraft:structure_block"),
        P::SetTestBlock(p) => (p.location, "minecraft:test_block"),
        P::TestInstanceBlockAction(p) => (p.location, "minecraft:test_instance_block"),
        _ => return None,
    };
    Some((BlockPos::unpack(location), key))
}
pub(in crate::game) fn schedule(
    worlds: &crate::game::Worlds,
    world: crate::game::WorldId,
    who: uuid::Uuid,
    session: u64,
    action: ServerboundPlay,
) {
    let Some((target, key)) = target(&action) else {
        return;
    };
    let chunk = ChunkPos(target.x >> 4, target.z >> 4);
    if worlds.owner_world(world, chunk).is_none() {
        return;
    }
    worlds.schedule_at_world_chunk(world, chunk, move |region| {
        let Some(p) = region.players.get(&who) else {
            return;
        };
        if p.session != session
            || p.world_id != world
            || !allowed(p.permission, p.gamemode)
            || !p.can_interact_block(target)
        {
            return;
        }
        let Some(source) = p.source.as_deref() else {
            return;
        };
        let pos = [target.x, target.y, target.z];
        let Some(state) = blocks::state_at(p, pos) else {
            return;
        };
        if blocks::block_name(state) != Some(key) {
            return;
        }
        let editor = Editor {
            p,
            region,
            source,
            pos,
            state,
        };
        let mut pending = None;
        let replaces = matches!(&action, ServerboundPlay::TestInstanceBlockAction(p) if matches!(p.action.0,2..=4|6));
        if let Err(e) = editor.run(action, key, &mut pending) {
            tracing::debug!(%e,?pos,"block edit rejected");
            p.sync_block_entity(pos);
        } else if replaces {
            for test in region.block_tests.iter_mut().filter(|test| test.pos == pos) {
                test.cancelled = true;
            }
            region.block_tests.extend(pending);
        }
    });
}

fn allowed(permission: u8, mode: i32) -> bool {
    permission >= 2 && mode == 1
}
fn add(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] + b[i])
}
fn string<'a>(data: &'a Compound, key: &str) -> Option<&'a str> {
    match data.get(key)? {
        Tag::String(s) => Some(s),
        _ => None,
    }
}
fn file(root: &Path, id: &str) -> Option<PathBuf> {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    let valid = |s: &str| !matches!(s, "" | "." | "..") && !s.ends_with('.');
    if !valid_key(id) || !valid(namespace) || !path.split('/').all(valid) {
        return None;
    }
    Some(
        root.join("generated")
            .join(namespace)
            .join("structures")
            .join(format!("{path}.nbt")),
    )
}
fn template(root: Option<&Path>, name: &str) -> Option<Template> {
    if let Some(path) = root.and_then(|r| file(r, name))
        && path.is_file()
    {
        let bytes = std::fs::read(path).ok()?;
        let (_, Tag::Compound(data)) =
            binary::read_compressed(&bytes, binary::Compression::Gzip).ok()?
        else {
            return None;
        };
        return Template::from_nbt(&data);
    }
    Template::load(name)
}
fn state_tag(state: u16) -> Option<Compound> {
    let (name, props) = ferrite_data::blocks::state(state)?;
    let mut c = Compound::new();
    c.insert("id".into(), name.into());
    if !props.is_empty() {
        c.insert(
            "properties".into(),
            Tag::Compound(
                props
                    .iter()
                    .map(|&(k, v)| (k.to_string(), v.into()))
                    .collect(),
            ),
        );
    }
    Some(c)
}
fn capture(
    size: Pos,
    mut read: impl FnMut(Pos) -> Option<(u16, Option<Compound>)>,
) -> Option<Compound> {
    if !size.iter().all(|n| (1..=48).contains(n)) {
        return None;
    }
    let mut palette = Vec::new();
    let mut ids = std::collections::HashMap::new();
    let mut rows = Vec::new();
    for y in 0..size[1] {
        for x in 0..size[0] {
            for z in 0..size[2] {
                let (state, nbt) = read([x, y, z])?;
                let index = if let Some(&i) = ids.get(&state) {
                    i
                } else {
                    let i = palette.len() as i32;
                    palette.push(state_tag(state)?);
                    ids.insert(state, i);
                    i
                };
                let mut row = Compound::new();
                row.insert("pos".into(), Tag::List(List::Int(vec![x, y, z])));
                row.insert("state".into(), Tag::Int(index));
                if let Some(mut nbt) = nbt {
                    for key in ["x", "y", "z"] {
                        nbt.shift_remove(key);
                    }
                    row.insert("nbt".into(), nbt.into());
                }
                rows.push(row);
            }
        }
    }
    Some(Compound::from([
        ("size".into(), Tag::List(List::Int(size.to_vec()))),
        ("palette".into(), Tag::List(List::Compound(palette))),
        ("blocks".into(), Tag::List(List::Compound(rows))),
        ("entities".into(), Tag::List(List::Compound(Vec::new()))),
        ("DataVersion".into(), Tag::Int(5023)),
    ]))
}
struct Editor<'a> {
    region: &'a Region,
    p: &'a Player,
    source: &'a AnvilChunkSource,
    pos: Pos,
    state: u16,
}
impl Editor<'_> {
    fn update_state(&self, next: u16) -> bool {
        let [x, y, z] = self.pos;
        self.state == next
            || self.p.change_block(
                BlockPos::new(x, y, z).pack(),
                Some(self.state.into()),
                next.into(),
            )
    }
    fn owns(&self, [x, _, z]: Pos) -> bool {
        self.region.has_chunk_hold(ChunkPos(x >> 4, z >> 4))
    }
    fn save(&self, name: &str, origin: Pos, size: Pos) -> anyhow::Result<()> {
        let path = self
            .source
            .data_root()
            .and_then(|r| file(&r, name))
            .ok_or_else(|| anyhow::anyhow!("invalid template destination"))?;
        let data = capture(size, |delta| {
            let at = add(origin, delta);
            if !self.owns(at) {
                return None;
            }
            Some((
                blocks::state_at(self.p, at)?,
                self.source.block_entity_at(at),
            ))
        })
        .ok_or_else(|| anyhow::anyhow!("area outside owner or invalid dimensions"))?;
        let bytes = binary::write_compressed("", &data.into(), binary::Compression::Gzip)?;
        let parent = path.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        std::io::Write::write_all(&mut tmp, &bytes)?;
        tmp.persist(path)?;
        Ok(())
    }
    fn place(
        &self,
        origin: Pos,
        blocks: Vec<(Pos, u16)>,
        entities: Vec<(Pos, Compound)>,
    ) -> anyhow::Result<()> {
        // Check the entire write set before touching a single block.
        anyhow::ensure!(
            blocks.len() <= 48 * 48 * 48
                && blocks.iter().all(|(pos, _)| {
                    let at = add(origin, *pos);
                    self.owns(at) && blocks::state_at(self.p, at).is_some()
                }),
            "placement extends outside loaded owner"
        );
        let mut tags: std::collections::HashMap<_, _> = entities.into_iter().collect();
        for (offset, state) in blocks {
            let at = add(origin, offset);
            if at == self.pos {
                continue;
            }
            let [x, y, z] = at;
            let nbt = tags.remove(&offset).map(Tag::Compound);
            if self
                .p
                .change_block(BlockPos::new(x, y, z).pack(), None, u32::from(state))
            {
                self.source
                    .place_block_entity(at, u32::from(state), nbt.as_ref());
                if nbt.is_some() {
                    self.p.sync_block_entity(at);
                }
            }
        }
        Ok(())
    }
    fn scan(&self, name: &str) -> Option<(Pos, Pos)> {
        let corners =
            self.source
                .block_entity_positions_in_held(&self.region.held_chunks, |at, e| {
                    (at[0] - self.pos[0]).abs() <= 80
                        && (at[2] - self.pos[2]).abs() <= 80
                        && string(&e.data, "id") == Some("minecraft:structure_block")
                        && string(&e.data, "mode").is_some_and(|s| s.eq_ignore_ascii_case("corner"))
                        && string(&e.data, "name") == Some(name)
                });
        let mut min = if corners.len() == 1 {
            self.pos
        } else {
            *corners.first()?
        };
        let mut max = min;
        for c in corners {
            for i in 0..3 {
                min[i] = min[i].min(c[i]);
                max[i] = max[i].max(c[i]);
            }
        }
        let size: Pos = std::array::from_fn(|i| max[i] - min[i] - 1);
        size.iter()
            .all(|n| (1..=48).contains(n))
            .then(|| (std::array::from_fn(|i| min[i] - self.pos[i] + 1), size))
    }
    fn structure(
        &self,
        p: &SetStructureBlock,
        data: &mut Compound,
    ) -> anyhow::Result<&'static str> {
        let mode = MODES[p.mode.0 as usize];
        let name = if p.name.is_empty() {
            String::new()
        } else {
            ferrite_datapack::full_id(&p.name)
        };
        let mut offset = [p.dx, p.dy, p.dz].map(i32::from);
        let mut size = [p.sx, p.sy, p.sz].map(i32::from);
        let origin = add(self.pos, offset);
        match (p.action.0, mode) {
            (1, "save") => self.save(&name, origin, size)?,
            (2, "load") => {
                let t = template(self.source.data_root().as_deref(), &name)
                    .ok_or_else(|| anyhow::anyhow!("missing template"))?;
                if t.size == size {
                    let (blocks, tags) = t.place_with_entities(
                        Rotation::from_steps(p.rotation.0 as u8),
                        Mirror::parse(MIRRORS[p.mirror.0 as usize]).unwrap(),
                        p.integrity,
                        p.seed.0 as u64,
                    );
                    self.place(origin, blocks, tags)?;
                }
                size = t.size;
            }
            (3, "save") => {
                if let Some(result) = self.scan(&name) {
                    (offset, size) = result;
                }
            }
            (0, _) => {}
            _ => anyhow::bail!("invalid structure action for mode"),
        }
        for (key, value) in ["posX", "posY", "posZ", "sizeX", "sizeY", "sizeZ"]
            .into_iter()
            .zip(offset.into_iter().chain(size))
        {
            data.insert(key.into(), value.into());
        }
        for (key, mask) in [
            ("ignoreEntities", 1),
            ("showair", 2),
            ("showboundingbox", 4),
            ("strict", 8),
        ] {
            data.insert(key.into(), Tag::from(p.flags & mask != 0));
        }
        data.insert("name".into(), name.into());
        data.insert("author".into(), self.p.name.clone().into());
        data.insert("metadata".into(), p.metadata.clone().into());
        data.insert(
            "rotation".into(),
            [
                "NONE",
                "CLOCKWISE_90",
                "CLOCKWISE_180",
                "COUNTERCLOCKWISE_90",
            ][p.rotation.0 as usize]
                .into(),
        );
        data.insert(
            "mirror".into(),
            MIRRORS[p.mirror.0 as usize].to_ascii_uppercase().into(),
        );
        data.insert("mode".into(), mode.to_ascii_uppercase().into());
        data.insert("integrity".into(), p.integrity.into());
        data.insert("seed".into(), p.seed.0.into());
        Ok(mode)
    }
    fn test(
        &self,
        p: &TestInstanceBlockAction,
        data: &mut Compound,
        pending: &mut Option<BlockTest>,
    ) -> anyhow::Result<()> {
        let name = p.test.as_deref().map(ferrite_datapack::full_id);
        let instance = name.as_ref().and_then(|id| {
            let found = self
                .p
                .recipe_state
                .lock()
                .ok()?
                .functions
                .test_instances()
                .get(id)
                .cloned();
            found.or_else(|| {
                pack_startup::files("test_instance")
                    .into_iter()
                    .find(|(key, _)| key == id)
                    .map(|(_, v)| v)
            })
        });
        let structure = instance.as_ref().and_then(|v| v["structure"].as_str());
        let load = || template(self.source.data_root().as_deref(), structure?);
        let status = |message: String, size: Option<Pos>| {
            send(
                self.p,
                &TestInstanceBlockStatus {
                    message: PlainText(message),
                    size: size.map(|[x, y, z]| TestSize {
                        x: VarInt(x),
                        y: VarInt(y),
                        z: VarInt(z),
                    }),
                },
            )
        };
        if p.action.0 <= 1 {
            let size = if p.action.0 == 1 {
                load().map(|t| t.size)
            } else {
                None
            };
            status(
                if instance.is_some() {
                    name.unwrap_or_default()
                } else {
                    "Unknown test".into()
                },
                size,
            );
            return Ok(());
        }
        let size = [p.sx.0, p.sy.0, p.sz.0];
        let origin = add(self.pos, [0, 1, 1]);
        let mut settings = Compound::new();
        if let Some(id) = name {
            settings.insert("test".into(), id.into());
        }
        settings.insert("size".into(), Tag::List(List::Int(size.to_vec())));
        settings.insert("rotation".into(), ROTATIONS[p.rotation.0 as usize].into());
        settings.insert("ignore_entities".into(), p.ignore_entities.into());
        // Status and errors are server results, never accepted from an editor.
        let mut result = "cleared";
        match p.action.0 {
            2 => {}
            3 => {
                if let Some(t) = load() {
                    let (blocks, tags) = t.place_with_entities(
                        Rotation::from_steps(p.rotation.0 as u8),
                        Mirror::None,
                        1.0,
                        0,
                    );
                    self.place(origin, blocks, tags)?;
                }
            }
            4 => self.save(
                structure.ok_or_else(|| anyhow::anyhow!("unknown test"))?,
                origin,
                size,
            )?,
            5 => {
                status("Test export is disabled".into(), None);
                return Ok(());
            }
            6 if instance
                .as_ref()
                .is_some_and(|v| v["type"] == "minecraft:block_based") =>
            {
                let spec = instance.as_ref().unwrap();
                let t = load().ok_or_else(|| anyhow::anyhow!("missing test structure"))?;
                let (blocks, tags) = t.place_with_entities(
                    Rotation::from_steps(p.rotation.0 as u8),
                    Mirror::None,
                    1.0,
                    0,
                );
                let mut nodes = Vec::new();
                for &(offset, state) in &blocks {
                    if blocks::block_name(state) == Some("minecraft:test_block") {
                        nodes.push((
                            add(origin, offset),
                            blocks::property(state, "mode").unwrap_or("log").to_owned(),
                        ));
                    }
                }
                anyhow::ensure!(
                    nodes.iter().filter(|(_, mode)| mode == "start").count() == 1,
                    "expected one start"
                );
                self.place(origin, blocks, tags)?;
                result = "running";
                *pending = Some(BlockTest {
                    pos: self.pos,
                    nodes,
                    setup: spec["setup_ticks"].as_u64().unwrap_or_default(),
                    remaining: spec["max_ticks"].as_u64().unwrap_or(1).max(1),
                    started: false,

                    cancelled: false,
                });
            }
            6 => {
                result = "finished";
                let passed = instance.as_ref().is_some_and(|v| {
                    v["function"] == "minecraft:always_pass"
                        && v["setup_ticks"].as_i64().unwrap_or(0)
                            <= v["max_ticks"].as_i64().unwrap_or(0)
                });
                if !passed {
                    settings.insert(
                        "error_message".into(),
                        "Unknown or unsupported test function".into(),
                    );
                }
                status(
                    if passed {
                        "Passed".into()
                    } else {
                        "Test failed".into()
                    },
                    None,
                );
            }
            _ => anyhow::bail!("unknown test action"),
        }
        settings.insert("status".into(), result.into());
        data.insert("data".into(), settings.into());
        data.shift_remove("errors");
        Ok(())
    }
    fn run(
        &self,
        action: ServerboundPlay,
        key: &str,
        pending: &mut Option<BlockTest>,
    ) -> anyhow::Result<()> {
        use ServerboundPlay as P;
        let mut data = self.source.block_entity_at(self.pos).unwrap_or_default();
        data.insert("id".into(), key.into());
        let mut mode = None;
        match action {
            P::SetJigsawBlock(p) => {
                anyhow::ensure!(
                    valid_key(&p.name)
                        && valid_key(&p.pool)
                        && valid_key(&p.target)
                        && matches!(p.joint.as_str(), "rollable" | "aligned")
                        && parse_state(&p.final_state).is_some(),
                    "invalid jigsaw"
                );
                for (key, value) in [
                    ("name", p.name),
                    ("target", p.target),
                    ("pool", p.pool),
                    ("joint", p.joint),
                    ("final_state", p.final_state),
                ] {
                    data.insert(key.into(), value.into());
                }
                data.insert("selection_priority".into(), p.selection_priority.0.into());
                data.insert("placement_priority".into(), p.placement_priority.0.into());
            }
            P::JigsawGenerate(p) => {
                let pool = string(&data, "pool")
                    .filter(|s| valid_key(s))
                    .ok_or_else(|| anyhow::anyhow!("missing pool"))?;
                let target = string(&data, "target")
                    .filter(|s| valid_key(s))
                    .ok_or_else(|| anyhow::anyhow!("missing target"))?;
                let dir = blocks::property(self.state, "orientation")
                    .unwrap_or("north_up")
                    .split('_')
                    .next()
                    .unwrap();
                let [x, y, z] = add(
                    self.pos,
                    match dir {
                        "north" => [0, 0, -1],
                        "south" => [0, 0, 1],
                        "west" => [-1, 0, 0],
                        "east" => [1, 0, 0],
                        "up" => [0, 1, 0],
                        _ => [0, -1, 0],
                    },
                );
                let placed = self
                    .source
                    .place(&format!(
                        "jigsaw;{pool};{target};{};{x};{y};{z}",
                        p.levels.0
                    ))
                    .ok_or_else(|| anyhow::anyhow!("no generator"))??;
                anyhow::ensure!(!placed.blocks.is_empty(), "empty jigsaw");
                self.place([0; 3], placed.blocks, placed.entities)?;
                if !p.keep
                    && let Some(state) = string(&data, "final_state").and_then(parse_state)
                {
                    anyhow::ensure!(self.update_state(state), "stale jigsaw");
                    let [x, y, z] = self.pos;
                    let _ = self
                        .source
                        .update_block_entity(x, y, z, |slot| (slot.take().is_some(), ()));
                }
                return Ok(());
            }
            P::SetTestBlock(p) => {
                let name = TEST_MODES[p.mode.0 as usize];
                mode = Some(name);
                data.insert("mode".into(), name.into());
                data.insert("message".into(), p.message.into());
                data.insert("powered".into(), false.into());
            }
            P::SetStructureBlock(p) => mode = Some(self.structure(&p, &mut data)?),
            P::TestInstanceBlockAction(p) => {
                self.test(&p, &mut data, pending)?;
                if matches!(p.action.0, 0 | 1 | 5) {
                    return Ok(());
                }
            }
            _ => return Ok(()),
        }
        if let Some(mode) = mode {
            let next = blocks::with_props(self.state, &[("mode", mode)])
                .ok_or_else(|| anyhow::anyhow!("invalid mode"))?;
            anyhow::ensure!(self.update_state(next), "stale block");
        }
        anyhow::ensure!(
            self.source.set_block_entity(self.pos, &data),
            "block entity update failed"
        );
        self.p.sync_block_entity(self.pos);
        Ok(())
    }
}

pub(super) struct BlockTest {
    pub(super) pos: Pos,
    nodes: Vec<(Pos, String)>,
    setup: u64,
    remaining: u64,
    started: bool,

    cancelled: bool,
}

impl Region {
    pub(super) fn tick_block_tests(&mut self, ctx: &super::TickContext) {
        if self.block_tests.is_empty() && self.test_pulses.is_empty() {
            return;
        }
        let Some(source) = ctx.source.as_ref() else {
            return;
        };
        let mut world =
            crate::game::fluid::RegionFluidWorld::new(source, &self.held_chunks, &ctx.tracking);
        let held = |[x, _, z]: Pos| self.held_chunks.contains_key(&ChunkPos(x >> 4, z >> 4));
        let mut starts = Vec::new();
        self.block_tests.retain_mut(|test| {
            let Some((start, _)) = test.nodes.iter().find(|(_, mode)| mode == "start") else {
                return false;
            };
            if test.cancelled || !held(test.pos) || !test.nodes.iter().all(|(at, _)| held(*at)) {
                return false;
            }
            let Some(mut entity) = source.block_entity_at(test.pos) else {
                return false;
            };
            let Some(Tag::Compound(data)) = entity.get_mut("data") else {
                return false;
            };
            if string(data, "status") != Some("running") {
                return false;
            }
            if test.setup > 0 {
                test.setup -= 1;
                return true;
            }
            if !test.started {
                starts.push(*start);
                test.started = true;

                return true;
            }
            let mut accepted = false;
            let mut failure = None;
            for (at, mode) in &test.nodes {
                if mode == "start" {
                    continue;
                }
                let Some(mut node) = source.block_entity_at(*at) else {
                    continue;
                };
                if string(&node, "id") != Some("minecraft:test_block") {
                    continue;
                }
                let powered = self.redstone.power_at(&world, *at) > 0;
                let previous = matches!(node.get("powered"), Some(Tag::Byte(1)));
                if previous == powered {
                    continue;
                }
                node.insert("powered".into(), powered.into());
                source.set_block_entity(*at, &node);
                if !powered {
                    continue;
                }
                let message = string(&node, "message").unwrap_or_default();
                match mode.as_str() {
                    "accept" => accepted = true,
                    "fail" => failure = Some(message.to_owned()),
                    "log" => tracing::info!(?at,%message,"test block"),
                    _ => {}
                }
            }
            test.remaining -= 1;
            if !accepted && failure.is_none() {
                if test.remaining > 0 {
                    return true;
                }
                failure = Some("Test timed out".into());
            }
            data.insert("status".into(), "finished".into());
            if let Some(reason) = failure {
                data.insert("error_message".into(), reason.into());
            }
            if source.set_block_entity(test.pos, &entity) {
                for player in self.players.values() {
                    player.sync_block_entity(test.pos);
                }
            }
            false
        });
        for at in self.test_pulses.drain(..) {
            self.redstone.test_pulse(&mut world, at, false);
        }
        for at in starts {
            self.redstone.test_pulse(&mut world, at, true);
            self.test_pulses.push(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn operator_edit_policy_and_paths() {
        assert!(allowed(2, 1));
        for pair in [(0, 1), (1, 1), (2, 0), (4, 3)] {
            assert!(!allowed(pair.0, pair.1));
        }
        for id in [
            "../bad",
            "..:bad",
            "bad:/tmp",
            "test:a/../file",
            "test:a\\b",
            "test:",
        ] {
            assert!(file(Path::new("world"), id).is_none());
        }
        assert_eq!(
            file(Path::new("world"), "test:town/hut").unwrap(),
            Path::new("world/generated/test/structures/town/hut.nbt")
        );
    }
    #[test]
    fn capture_rejects_missing_owner_and_roundtrips_palette() {
        assert!(capture([2, 1, 1], |p| (p[0] == 0).then_some((0, None))).is_none());
        let state = ferrite_data::blocks::default_state("minecraft:stone").unwrap();
        let data = capture([2, 1, 1], |_| Some((state, None))).unwrap();
        let t = Template::from_nbt(&data).unwrap();
        assert_eq!(t.size, [2, 1, 1]);
        assert_eq!(t.raw_blocks().filter(|(_, s, _)| *s == state).count(), 2);
    }
}
