//! The block entities of sculk sensors, shriekers and catalysts.

use ferrite_nbt::{Compound, List, Tag};
use ferrite_world::BlockEntity;

use super::anvil::AnvilChunkSource;
use super::rust_gen::sculk_spread::SculkCursor;
use super::vibrations::Hearing;

pub const CATALYST: &str = "minecraft:sculk_catalyst";
pub const SHRIEKER: &str = "minecraft:sculk_shrieker";
pub const SENSOR: &str = "minecraft:sculk_sensor";
pub const CALIBRATED_SENSOR: &str = "minecraft:calibrated_sculk_sensor";

const DIRECTIONS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

/// Which of the four a block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Sensor,
    Calibrated,
    Shrieker,
    Catalyst,
}

impl Kind {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            SENSOR => Self::Sensor,
            CALIBRATED_SENSOR => Self::Calibrated,
            SHRIEKER => Self::Shrieker,
            CATALYST => Self::Catalyst,
            _ => return None,
        })
    }

    pub fn of(state: u16) -> Option<Self> {
        ferrite_data::blocks::state(state).and_then(|(name, _)| Self::named(name))
    }

    pub fn is_sensor(self) -> bool {
        matches!(self, Self::Sensor | Self::Calibrated)
    }

    /// `getListenerRadius`.
    pub fn radius(self) -> i32 {
        if self == Self::Calibrated { 16 } else { 8 }
    }
}

/// What a block entity remembers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Memory {
    pub hearing: Hearing,
    pub last_frequency: u8,
    pub warning_level: u8,
    pub cursors: Vec<SculkCursor>,
}

impl Memory {
    pub fn load(kind: Kind, nbt: &Compound) -> Self {
        let int = |key| match nbt.get(key) {
            Some(Tag::Int(value)) => *value,
            _ => 0,
        };
        Self {
            hearing: match nbt.get("listener") {
                Some(Tag::Compound(listener)) => Hearing::from_nbt(listener),
                _ => Hearing::default(),
            },
            last_frequency: int("last_vibration_frequency").clamp(0, 15) as u8,
            warning_level: int("warning_level").clamp(0, 4) as u8,
            cursors: match nbt.get("cursors") {
                Some(Tag::List(List::Compound(list))) if kind == Kind::Catalyst => {
                    (list.iter().take(MAX_CURSORS))
                        .filter_map(read_cursor)
                        .collect()
                }
                _ => Vec::new(),
            },
        }
    }

    pub fn save(&self, kind: Kind, nbt: &mut Compound) {
        if kind == Kind::Catalyst {
            let cursors = self.cursors.iter().map(cursor_tag).collect();
            nbt.insert("cursors".into(), Tag::List(List::Compound(cursors)));
            return;
        }
        let (key, value) = if kind == Kind::Shrieker {
            ("warning_level", self.warning_level)
        } else {
            ("last_vibration_frequency", self.last_frequency)
        };
        nbt.insert(key.into(), Tag::Int(value.into()));
        nbt.insert("listener".into(), Tag::Compound(self.hearing.to_nbt()));
    }

    /// `SculkSpreader.addCursors`.
    pub fn add_cursors(&mut self, at: [i32; 3], mut charge: i32) {
        while charge > 0 {
            let part = charge.min(MAX_CHARGE);
            if self.cursors.len() < MAX_CURSORS {
                self.cursors.push(SculkCursor::new(at, part));
            }
            charge -= part;
        }
    }
}

const MAX_CURSORS: usize = 32;
pub const MAX_CHARGE: i32 = 1000;

/// `SculkSpreader.ChargeCursor.CODEC`; defaults are left out.
fn cursor_tag(cursor: &SculkCursor) -> Compound {
    let mut nbt = Compound::new();
    nbt.insert("pos".into(), Tag::IntArray(cursor.pos.to_vec()));
    for (key, value, default) in [
        ("charge", cursor.charge, 0),
        ("decay_delay", cursor.decay_delay, 1),
        ("update_delay", cursor.update_delay, 0),
    ] {
        if value != default {
            nbt.insert(key.into(), Tag::Int(value));
        }
    }
    if let Some(faces) = &cursor.facings {
        let faces = faces.iter().map(|&face| DIRECTIONS[face].into()).collect();
        nbt.insert("facings".into(), Tag::List(List::String(faces)));
    }
    nbt
}

fn read_cursor(nbt: &Compound) -> Option<SculkCursor> {
    let Some(Tag::IntArray(pos)) = nbt.get("pos") else {
        return None;
    };
    let int = |key, default| match nbt.get(key) {
        Some(Tag::Int(value)) => *value,
        _ => default,
    };
    Some(SculkCursor {
        pos: <[i32; 3]>::try_from(&pos[..]).ok()?,
        charge: int("charge", 0).clamp(0, MAX_CHARGE),
        update_delay: int("update_delay", 0).max(0),
        decay_delay: int("decay_delay", 1).clamp(0, 1),
        facings: match nbt.get("facings") {
            Some(Tag::List(List::String(names))) => {
                let faces = (0..6).filter(|&face| names.iter().any(|n| **n == *DIRECTIONS[face]));
                Some(faces.collect())
            }
            Some(Tag::List(_)) => Some(Vec::new()),
            _ => None,
        },
    })
}

/// Creates the block entity of the sculk block `id` at `pos` where it is missing.
pub fn ensure(source: &AnvilChunkSource, [x, y, z]: [i32; 3], id: &str) {
    let Some(kind) = Kind::named(id) else {
        return;
    };
    let _ = source.update_block_entity(x, y, z, |entity| {
        let key = if kind == Kind::Catalyst {
            "cursors"
        } else {
            "listener"
        };
        let same = (entity.as_ref()).is_some_and(|e| {
            matches!(e.data.get("id"), Some(Tag::String(old)) if **old == *id)
                && e.data.contains_key(key)
        });
        if !same {
            *entity = blank(id, kind, [x, y, z]);
        }
        (!same, ())
    });
}

fn blank(id: &str, kind: Kind, [x, y, z]: [i32; 3]) -> Option<BlockEntity> {
    let type_id = ferrite_data::registries::id("minecraft:block_entity_type", id)?;
    let mut data = Compound::new();
    data.insert("id".into(), Tag::String(id.into()));
    for (key, value) in [("x", x), ("y", y), ("z", z)] {
        data.insert(key.into(), Tag::Int(value));
    }
    Memory::default().save(kind, &mut data);
    Some(BlockEntity {
        type_id: u32::try_from(type_id).ok()?,
        data,
    })
}

/// What the block entity at `pos` holds.
pub fn load(source: &AnvilChunkSource, kind: Kind, [x, y, z]: [i32; 3]) -> Memory {
    (source.block_entity(x, y, z))
        .map(|entity| Memory::load(kind, &entity.data))
        .unwrap_or_default()
}

pub fn save(source: &AnvilChunkSource, kind: Kind, [x, y, z]: [i32; 3], memory: &Memory) {
    let _ = source.update_block_entity_data(x, y, z, |entity| {
        let found = entity.as_mut().map(|e| memory.save(kind, &mut e.data));
        (found.is_some(), ())
    });
}

/// `SculkSensorBlockEntity.getLastVibrationFrequency`.
pub fn last_frequency(source: &AnvilChunkSource, pos: [i32; 3]) -> u8 {
    load(source, Kind::Sensor, pos).last_frequency
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalyst_keeps_its_charge_over_a_restart() {
        let mut memory = Memory::default();
        memory.add_cursors([3, -20, 7], 1005);
        memory.cursors[0].facings = Some(vec![0, 4]);
        memory.cursors[0].decay_delay = 0;
        memory.cursors[1].facings = Some(Vec::new());
        memory.cursors[1].update_delay = 1;
        assert_eq!(memory.cursors[1].charge, 5);
        let mut nbt = Compound::new();
        memory.save(Kind::Catalyst, &mut nbt);
        assert_eq!(Memory::load(Kind::Catalyst, &nbt), memory);
        memory.add_cursors([0, 0, 0], 100_000);
        assert_eq!(memory.cursors.len(), 32);
    }

    #[test]
    fn sensors_and_shriekers_keep_what_they_heard() {
        let memory = Memory {
            last_frequency: 12,
            ..Default::default()
        };
        let mut nbt = Compound::new();
        memory.save(Kind::Sensor, &mut nbt);
        assert_eq!(Memory::load(Kind::Sensor, &nbt), memory);
        let memory = Memory {
            warning_level: 3,
            ..Default::default()
        };
        let mut nbt = Compound::new();
        memory.save(Kind::Shrieker, &mut nbt);
        assert_eq!(Memory::load(Kind::Shrieker, &nbt), memory);
    }
}
