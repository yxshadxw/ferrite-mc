//! Vanilla data (registries, tags, block states, entity types, packet ids) extracted from the
//! official server jar.
//!
//! The tables are generated at build time by `build.rs` from the data generator output in
//! `vanilla/26.3/generated/`. When that directory is missing, the build fails with a pointer to
//! `python tools/fetch_vanilla.py`, which produces it.
//!
//! Lookup tables are prepared at build time. Names are accepted with or without the
//! `minecraft:` namespace.

/// Strips an optional `minecraft:` namespace so lookups accept both spellings of a name.
#[inline]
fn key(name: &str) -> &str {
    const PREFIX: &[u8; 10] = b"minecraft:";
    let bytes = name.as_bytes();
    if bytes.len() >= 10 && bytes[..10] == *PREFIX {
        &name[10..]
    } else {
        name
    }
}

pub mod blocks {
    //! Global block state ids (0..[`STATE_COUNT`]) and their properties.

    /// One block property: its name, its values (sorted) and the value the default state uses.
    struct Prop {
        name: &'static str,
        values: &'static [&'static str],
        /// Index into `values`, applied when a lookup omits the property.
        default: u16,
    }

    /// A block, with the state ids of the whole block indexed by property combination.
    struct Block {
        name: &'static str,
        props: &'static [Prop],
        /// Global state id per mixed-radix index of the `props` values (first property is the
        /// most significant digit, values in their order in [`Prop::values`]).
        map: &'static [u16],
    }

    include!(concat!(env!("OUT_DIR"), "/blocks.rs"));

    /// The block with the given name, if vanilla has one.
    fn locate(name: &str) -> Option<&'static Block> {
        let name = super::key(name);
        let index = BLOCKS
            .binary_search_by(|block| super::key(block.name).cmp(name))
            .ok()?;
        BLOCKS.get(index)
    }

    /// Global block state id for a block name (with or without `"minecraft:"`) and property
    /// values. Missing properties use the block's default.
    ///
    /// Returns `None` for an unknown block, an unknown or misspelled property, or a value that
    /// the property does not take.
    #[inline]
    pub fn state_id(name: &str, props: &[(&str, &str)]) -> Option<u16> {
        let block = locate(name)?;
        // Unknown property names are an error rather than being silently dropped.
        for (name, _) in props {
            if !block.props.iter().any(|prop| prop.name == *name) {
                return None;
            }
        }

        let mut index = 0;
        let mut stride = block.map.len();
        for prop in block.props {
            stride /= prop.values.len();
            let position = match props.iter().find(|(name, _)| *name == prop.name) {
                Some((_, value)) => prop.values.binary_search(value).ok()?,
                None => prop.default as usize,
            };
            index += position * stride;
        }
        block.map.get(index).copied()
    }

    /// Global block state id of the default state of a block.
    #[inline]
    pub fn default_state(name: &str) -> Option<u16> {
        state_id(name, &[])
    }

    /// Name and property list of a state id.
    #[inline]
    pub fn state(id: u16) -> Option<(&'static str, &'static [(&'static str, &'static str)])> {
        let index = id as usize;
        let block = BLOCKS.get(*STATE_BLOCK.get(index)? as usize)?;
        let props = PROP_SETS.get(*STATE_PROP_SET.get(index)? as usize)?;
        Some((block.name, props))
    }

    /// Whether two state ids belong to the same block (properties ignored).
    #[inline]
    pub fn same_block(a: u16, b: u16) -> bool {
        let Some(block_a) = STATE_BLOCK.get(usize::from(a)) else {
            return false;
        };
        STATE_BLOCK.get(usize::from(b)) == Some(block_a)
    }
}

/// Vanilla piston reactions and block-entity flags, extracted for each block state.
pub mod piston_props {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PushReaction {
        PushPull,
        PushOnly,
        Destroy,
        Immovable,
        IgnoreEntity,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Properties {
        pub reaction: PushReaction,
        pub has_block_entity: bool,
    }
    include!(concat!(env!("OUT_DIR"), "/piston_props.rs"));
    pub fn get(state: u16) -> Properties {
        let bits = PISTON_STATES.get(usize::from(state)).copied().unwrap_or(3);
        let reaction = match bits & 7 {
            0 => PushReaction::PushPull,
            1 => PushReaction::PushOnly,
            2 => PushReaction::Destroy,
            4 => PushReaction::IgnoreEntity,
            _ => PushReaction::Immovable,
        };
        Properties {
            reaction,
            has_block_entity: bits & 8 != 0,
        }
    }
}

#[cfg(test)]
mod piston_property_tests {
    #[test]
    fn vanilla_piston_properties_cover_block_entities_and_push_reactions() {
        use super::{
            blocks,
            piston_props::{self, PushReaction},
        };
        let get = |name| piston_props::get(blocks::default_state(name).unwrap());
        assert_eq!(get("stone").reaction, PushReaction::PushPull);
        assert_eq!(get("obsidian").reaction, PushReaction::Immovable);
        assert_eq!(get("redstone_wire").reaction, PushReaction::Destroy);
        assert!(get("chest").has_block_entity);
        assert!(!get("stone").has_block_entity);
    }
}

pub mod block_props {
    //! Physical properties of every block state, extracted from the vanilla server by
    //! `tools/extractor` into `generated/ferrite/block_states.json`.

    /// Which fluid fills a block state.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum FluidKind {
        Water,
        FlowingWater,
        Lava,
        FlowingLava,
        /// A fluid without a dedicated variant.
        Other(&'static str),
    }

    /// Vanilla `NoteBlockInstrument`: the sound a note block makes, decided by the block in or
    /// above it (`BlockBehaviour.Properties.instrument`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum NoteBlockInstrument {
        Harp,
        Basedrum,
        Snare,
        Hat,
        Bass,
        Flute,
        Bell,
        Guitar,
        Chime,
        Xylophone,
        IronXylophone,
        CowBell,
        Didgeridoo,
        Bit,
        Banjo,
        Pling,
        Trumpet,
        TrumpetExposed,
        TrumpetOxidized,
        TrumpetWeathered,
        Zombie,
        Skeleton,
        Creeper,
        Dragon,
        WitherSkeleton,
        Piglin,
        CustomHead,
    }

    impl NoteBlockInstrument {
        /// The vanilla serialized name, which is also the note block's `instrument` property.
        pub fn name(self) -> &'static str {
            match self {
                Self::Harp => "harp",
                Self::Basedrum => "basedrum",
                Self::Snare => "snare",
                Self::Hat => "hat",
                Self::Bass => "bass",
                Self::Flute => "flute",
                Self::Bell => "bell",
                Self::Guitar => "guitar",
                Self::Chime => "chime",
                Self::Xylophone => "xylophone",
                Self::IronXylophone => "iron_xylophone",
                Self::CowBell => "cow_bell",
                Self::Didgeridoo => "didgeridoo",
                Self::Bit => "bit",
                Self::Banjo => "banjo",
                Self::Pling => "pling",
                Self::Trumpet => "trumpet",
                Self::TrumpetExposed => "trumpet_exposed",
                Self::TrumpetOxidized => "trumpet_oxidized",
                Self::TrumpetWeathered => "trumpet_weathered",
                Self::Zombie => "zombie",
                Self::Skeleton => "skeleton",
                Self::Creeper => "creeper",
                Self::Dragon => "dragon",
                Self::WitherSkeleton => "wither_skeleton",
                Self::Piglin => "piglin",
                Self::CustomHead => "custom_head",
            }
        }

        /// The instrument a note block's `instrument` property names.
        pub fn from_name(name: &str) -> Option<Self> {
            Some(match name {
                "harp" => Self::Harp,
                "basedrum" => Self::Basedrum,
                "snare" => Self::Snare,
                "hat" => Self::Hat,
                "bass" => Self::Bass,
                "flute" => Self::Flute,
                "bell" => Self::Bell,
                "guitar" => Self::Guitar,
                "chime" => Self::Chime,
                "xylophone" => Self::Xylophone,
                "iron_xylophone" => Self::IronXylophone,
                "cow_bell" => Self::CowBell,
                "didgeridoo" => Self::Didgeridoo,
                "bit" => Self::Bit,
                "banjo" => Self::Banjo,
                "pling" => Self::Pling,
                "trumpet" => Self::Trumpet,
                "trumpet_exposed" => Self::TrumpetExposed,
                "trumpet_oxidized" => Self::TrumpetOxidized,
                "trumpet_weathered" => Self::TrumpetWeathered,
                "zombie" => Self::Zombie,
                "skeleton" => Self::Skeleton,
                "creeper" => Self::Creeper,
                "dragon" => Self::Dragon,
                "wither_skeleton" => Self::WitherSkeleton,
                "piglin" => Self::Piglin,
                "custom_head" => Self::CustomHead,
                _ => return None,
            })
        }

        /// `NoteBlockInstrument.isTunable`: a base-block instrument follows the note; a head
        /// plays a fixed pitch.
        pub fn is_tunable(self) -> bool {
            !matches!(
                self,
                Self::Zombie
                    | Self::Skeleton
                    | Self::Creeper
                    | Self::Dragon
                    | Self::WitherSkeleton
                    | Self::Piglin
                    | Self::CustomHead
            )
        }

        /// `NoteBlockInstrument.worksAboveNoteBlock`: a head sounds from the block above the
        /// note block, so it needs no air over the note block.
        pub fn works_above_note_block(self) -> bool {
            !self.is_tunable()
        }

        /// `NoteBlockInstrument.getSoundEvent`. A custom head takes its sound from the skull
        /// above it, so it has none of its own.
        pub fn sound(self) -> Option<&'static str> {
            Some(match self {
                Self::Harp => "minecraft:block.note_block.harp",
                Self::Basedrum => "minecraft:block.note_block.basedrum",
                Self::Snare => "minecraft:block.note_block.snare",
                Self::Hat => "minecraft:block.note_block.hat",
                Self::Bass => "minecraft:block.note_block.bass",
                Self::Flute => "minecraft:block.note_block.flute",
                Self::Bell => "minecraft:block.note_block.bell",
                Self::Guitar => "minecraft:block.note_block.guitar",
                Self::Chime => "minecraft:block.note_block.chime",
                Self::Xylophone => "minecraft:block.note_block.xylophone",
                Self::IronXylophone => "minecraft:block.note_block.iron_xylophone",
                Self::CowBell => "minecraft:block.note_block.cow_bell",
                Self::Didgeridoo => "minecraft:block.note_block.didgeridoo",
                Self::Bit => "minecraft:block.note_block.bit",
                Self::Banjo => "minecraft:block.note_block.banjo",
                Self::Pling => "minecraft:block.note_block.pling",
                Self::Trumpet => "minecraft:block.note_block.trumpet",
                Self::TrumpetExposed => "minecraft:block.note_block.trumpet_exposed",
                Self::TrumpetOxidized => "minecraft:block.note_block.trumpet_oxidized",
                Self::TrumpetWeathered => "minecraft:block.note_block.trumpet_weathered",
                Self::Zombie => "minecraft:block.note_block.imitate.zombie",
                Self::Skeleton => "minecraft:block.note_block.imitate.skeleton",
                Self::Creeper => "minecraft:block.note_block.imitate.creeper",
                Self::Dragon => "minecraft:block.note_block.imitate.ender_dragon",
                Self::WitherSkeleton => "minecraft:block.note_block.imitate.wither_skeleton",
                Self::Piglin => "minecraft:block.note_block.imitate.piglin",
                Self::CustomHead => return None,
            })
        }
    }

    /// Physical properties of one block state.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct BlockProps {
        /// `SoundType.getStepSound` of the block, a `minecraft:sound_event` name.
        pub step_sound: &'static str,
        /// `SoundType.getPlaceSound` of the block, a `minecraft:sound_event` name.
        pub place_sound: &'static str,
        pub sound_volume: f32,
        pub sound_pitch: f32,
        /// Light level the state emits (0..=15).
        pub light_emission: u8,
        /// Light level the state dampens by (vanilla's `getLightDampening`, 0..=15).
        pub light_opacity: u8,
        /// The id of vanilla's `MapColor`: what the block looks like on a map (0 is nothing).
        pub map_color: u8,
        /// Lava nearby may set the air beside the block on fire.
        pub ignited_by_lava: bool,
        /// `FireBlock.getIgniteOdds`: how readily fire spreads beside the block, 0 for never.
        pub ignite_odds: u8,
        /// `FireBlock.getBurnOdds`: how readily fire destroys the block.
        pub burn_odds: u8,
        pub can_occlude: bool,
        pub use_shape_for_light_occlusion: bool,
        pub propagates_skylight_down: bool,
        pub is_air: bool,
        /// Vanilla's `isSolid()`: the state blocks entity motion.
        pub blocks_motion: bool,
        pub is_solid_render: bool,
        pub is_redstone_conductor: bool,
        /// The note block instrument the block carries (`BlockState.instrument()`).
        pub instrument: NoteBlockInstrument,
        /// The state's fluid: kind, amount (8 is a full source block) and whether it is falling.
        pub fluid: Option<(FluidKind, u8, bool)>,
        /// Destroy speed in vanilla's units; `-1.0` for states that cannot be broken.
        pub hardness: f32,
        pub requires_correct_tool: bool,
        pub replaceable: bool,
        /// The collision shape is the unit cube.
        pub full_collision: bool,
        /// The collision shape is empty, so entities pass through.
        pub empty_collision: bool,
        /// The occlusion shape is the unit cube.
        pub full_occlusion: bool,
        /// The occlusion shape is empty.
        pub empty_occlusion: bool,
        /// Bit mask of the heightmaps the state counts for: [`WORLD_SURFACE`], [`OCEAN_FLOOR`],
        /// [`MOTION_BLOCKING`] and [`MOTION_BLOCKING_NO_LEAVES`].
        pub heightmaps: u8,
        pub randomly_ticking: bool,
        pub is_signal_source: bool,
        pub has_analog_output: bool,
        pub friction: f32,
        pub speed_factor: f32,
        pub jump_factor: f32,
    }

    /// Per-block metadata extracted alongside the states.
    #[derive(Clone, Copy, Debug)]
    pub struct BlockInfo {
        /// Vanilla block name, e.g. `"minecraft:stone"`.
        pub name: &'static str,
        /// Global state id of the block's default state.
        pub default_state: u16,
        pub explosion_resistance: f32,
        /// Item the block is mined with, `None` for blocks without an item (water, fire).
        pub item: Option<&'static str>,
    }

    /// The state counts for the `WORLD_SURFACE` heightmap.
    pub const WORLD_SURFACE: u8 = 1;
    /// The state counts for the `OCEAN_FLOOR` heightmap.
    pub const OCEAN_FLOOR: u8 = 2;
    /// The state counts for the `MOTION_BLOCKING` heightmap.
    pub const MOTION_BLOCKING: u8 = 4;
    /// The state counts for the `MOTION_BLOCKING_NO_LEAVES` heightmap.
    pub const MOTION_BLOCKING_NO_LEAVES: u8 = 8;

    include!(concat!(env!("OUT_DIR"), "/block_props.rs"));

    /// Physical properties of a global block state id.
    ///
    /// Panics when `state` is not a valid state id; [`crate::blocks::STATE_COUNT`] is the
    /// number of valid ids.
    #[inline]
    pub fn get(state: u16) -> &'static BlockProps {
        &PROPS[usize::from(STATE_PROPS[usize::from(state)])]
    }

    /// Collision boxes of a state, each `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    pub fn collision_shape(state: u16) -> &'static [[f64; 6]] {
        SHAPES[usize::from(STATE_COLLISION[usize::from(state)])]
    }

    /// Boxes of the shape a player aims at, which hanging and resting things also use.
    pub fn outline_shape(state: u16) -> &'static [[f64; 6]] {
        SHAPES[usize::from(STATE_OUTLINE[usize::from(state)])]
    }

    /// Occlusion boxes of a state, used for light propagation and face culling.
    pub fn occlusion_shape(state: u16) -> &'static [[f64; 6]] {
        SHAPES[usize::from(STATE_OCCLUSION[usize::from(state)])]
    }

    /// Face shape in west, east, down, up, north, south order.
    pub fn face_occlusion(state: u16, direction: usize) -> &'static [[f64; 6]] {
        SHAPES[usize::from(STATE_FACES[usize::from(state)][direction])]
    }

    /// Compact face shape identifier (zero is empty, one is full).
    pub fn face_occlusion_id(state: u16, direction: usize) -> u16 {
        STATE_FACES[usize::from(state)][direction]
    }

    /// Shape boxes for a compact face identifier.
    pub fn shape_by_id(id: u16) -> &'static [[f64; 6]] {
        SHAPES[usize::from(id)]
    }

    /// Per-block metadata for a block name, with or without `"minecraft:"`.
    pub fn block_info(name: &str) -> Option<&'static BlockInfo> {
        let name = super::key(name);
        let index = BLOCK_INFO
            .binary_search_by(|info| super::key(info.name).cmp(name))
            .ok()?;
        BLOCK_INFO.get(index)
    }
}

pub mod entity_props {
    //! Entity type properties, extracted from the vanilla server by `tools/extractor` into
    //! `generated/ferrite/entity_types.json`.

    /// Properties and default attributes of one entity type.
    #[derive(Clone, Copy, Debug)]
    pub struct EntityProps {
        /// Global protocol id, also the index of this entry in the generated table.
        pub id: u16,
        /// Vanilla entity type id, e.g. `"minecraft:zombie"`.
        pub key: &'static str,
        /// Spawn category (`MobCategory`), e.g. `"monster"` or `"creature"`.
        pub category: &'static str,
        /// Base width in blocks.
        pub width: f32,
        /// Base height in blocks.
        pub height: f32,
        pub eye_height: f32,
        /// Whether the dimensions ignore scale modifiers (vanilla's `EntityDimensions.fixed`).
        pub fixed: bool,
        /// Single-point attachments, sorted by name: passenger, vehicle, name tag, warden chest.
        pub attachments: &'static [(&'static str, [f32; 3])],
        /// Chunk tracking range in blocks.
        pub client_tracking_range: i32,
        /// Update interval in ticks; `i32::MAX` means the type never updates.
        pub update_interval: i32,
        pub fire_immune: bool,
        pub can_spawn_far_from_player: bool,
        pub is_summonable: bool,
        pub is_serializable: bool,
        /// Vanilla exposes one serialization flag; this mirrors [`Self::is_serializable`].
        pub can_be_serialized: bool,
        /// Default attribute values for living entity types, sorted by attribute name.
        pub attributes: &'static [(&'static str, f64)],
    }

    include!(concat!(env!("OUT_DIR"), "/entity_props.rs"));

    /// Properties of a global entity type protocol id.
    ///
    /// Panics when `id` is not a valid entity type id; [`ENTITY_TYPE_COUNT`] is the number of
    /// valid ids.
    pub fn get(id: u16) -> &'static EntityProps {
        &ENTITY_TYPES[usize::from(id)]
    }

    /// Properties of an entity type by name, with or without `"minecraft:"`.
    pub fn by_name(name: &str) -> Option<&'static EntityProps> {
        entity_id_by_name(super::key(name)).map(get)
    }

    #[cfg(test)]
    #[test]
    fn lookup_agrees_with_the_id_table_for_both_spellings() {
        for props in ENTITY_TYPES {
            assert_eq!(by_name(props.key).map(|found| found.id), Some(props.id));
            assert_eq!(
                by_name(super::key(props.key)).map(|found| found.id),
                Some(props.id)
            );
        }
        assert!(by_name("other:player").is_none());
        assert!(by_name("minecraft:minecraft:player").is_none());
        assert!(by_name("minecraft:").is_none());
    }

    /// Base value of one of an entity type's default attributes, e.g.
    /// `default_attribute(entity_props::by_name("zombie").unwrap(), "max_health")`.
    ///
    /// `attribute` accepts names with or without `"minecraft:"`; returns `None` when the type
    /// does not define that attribute (or is not a living entity type).
    pub fn default_attribute(id: u16, attribute: &str) -> Option<f64> {
        let attribute = super::key(attribute);
        let attributes = get(id).attributes;
        let index = attributes
            .binary_search_by(|(name, _)| super::key(name).cmp(attribute))
            .ok()?;
        attributes.get(index).map(|(_, value)| *value)
    }
}

pub mod registries {
    //! Built-in registries (`reports/registries.json`) and data-driven registry entry names
    //! (`data/minecraft/**`).

    /// One built-in registry: entry names (sorted) with their protocol ids.
    struct Registry {
        name: &'static str,
        names: &'static [&'static str],
        ids: &'static [i32],
    }

    include!(concat!(env!("OUT_DIR"), "/registries.rs"));

    /// Built-in registries from `reports/registries.json`, e.g.
    /// `("minecraft:item", "minecraft:stone") -> protocol id`.
    pub fn id(registry: &str, entry: &str) -> Option<i32> {
        let registry = super::key(registry);
        let entry = super::key(entry);
        let index = REGISTRIES
            .binary_search_by(|candidate| super::key(candidate.name).cmp(registry))
            .ok()?;
        let registry = REGISTRIES.get(index)?;
        let index = registry
            .names
            .binary_search_by(|name| super::key(name).cmp(entry))
            .ok()?;
        registry.ids.get(index).copied()
    }

    /// Entry names of a built-in registry, sorted by name.
    pub fn entries(registry: &str) -> Option<&'static [&'static str]> {
        let registry = super::key(registry);
        let index = REGISTRIES
            .binary_search_by(|candidate| super::key(candidate.name).cmp(registry))
            .ok()?;
        REGISTRIES.get(index).map(|registry| registry.names)
    }

    /// Entry names of a data-driven registry: the entry names of
    /// `data/minecraft/<registry>/**/*.json`, sorted the way vanilla sorts them when sending a
    /// registry (by name).
    ///
    /// `registry` is the directory below `data/minecraft`, e.g. `"worldgen/biome"`,
    /// `"dimension_type"` or `"damage_type"`; `minecraft/` is accepted as a prefix.
    ///
    /// With data packs, what they leave of the game's entries comes first and theirs follow, so
    /// the game's own keep their numbers.
    pub fn data_entries(registry: &str) -> Option<&'static [&'static str]> {
        let registry = super::key(registry);
        if let Some(entries) = INSTALLED.get().and_then(|all| all.get(registry)) {
            return Some(entries);
        }
        built_in(registry)
    }

    static INSTALLED: std::sync::OnceLock<
        std::collections::BTreeMap<String, &'static [&'static str]>,
    > = std::sync::OnceLock::new();

    /// The entries of the registries data packs change, which [`data_entries`] answers from here
    /// on. Only the first call counts, and it must come before anything is read.
    pub fn install(changed: std::collections::BTreeMap<String, Vec<String>>) -> bool {
        // They live as long as the server.
        let leak = |entries: Vec<String>| -> &'static [&'static str] {
            let entries: Vec<&'static str> = (entries.into_iter()).map(|id| &*id.leak()).collect();
            entries.leak()
        };
        let changed = (changed.into_iter())
            .map(|(registry, entries)| (registry, leak(entries)))
            .collect();
        INSTALLED.set(changed).is_ok()
    }

    /// Whether data packs changed a registry when the server started.
    pub fn is_changed() -> bool {
        INSTALLED.get().is_some()
    }

    /// The game's own entries of `registry`.
    pub fn built_in(registry: &str) -> Option<&'static [&'static str]> {
        let registry = super::key(registry);
        let index = DATA
            .binary_search_by(|(name, _)| name.cmp(&registry))
            .ok()?;
        DATA.get(index).map(|(_, entries)| *entries)
    }
}

pub mod tags {
    //! Built-in registry tags (`data/minecraft/tags/**`), with nested `#tag` references expanded
    //! inside their own registry.

    /// A resolved tag: its registry, its namespaced name and its sorted entries.
    #[derive(Clone, Copy, Debug)]
    pub struct Tag {
        registry: &'static str,
        name: &'static str,
        entries: &'static [&'static str],
    }

    include!(concat!(env!("OUT_DIR"), "/tags.rs"));

    impl Tag {
        /// Registry of the tag, e.g. `"minecraft:block"`.
        pub const fn registry(&self) -> &'static str {
            self.registry
        }

        /// Namespaced tag name, e.g. `"minecraft:logs"`.
        pub const fn name(&self) -> &'static str {
            self.name
        }

        /// The entries the tag resolves to, sorted by name and without duplicates.
        pub const fn entries(&self) -> &'static [&'static str] {
            self.entries
        }

        /// Number of resolved entries.
        pub const fn len(&self) -> usize {
            self.entries.len()
        }

        /// Whether the tag resolves to no entries.
        pub const fn is_empty(&self) -> bool {
            self.entries.is_empty()
        }

        /// Whether the tag contains `entry`; names are accepted with or without `minecraft:`.
        pub fn contains(&self, entry: &str) -> bool {
            let entry = super::key(entry);
            self.entries
                .binary_search_by(|candidate| super::key(candidate).cmp(entry))
                .is_ok()
        }

        /// Whether the tag contains the entry with the bare name `name`, e.g. `"oak_log"`.
        pub fn contains_name(&self, name: &str) -> bool {
            self.contains(name)
        }
    }

    /// Every built-in tag, sorted by registry and then name.
    pub fn all() -> &'static [Tag] {
        TAGS
    }

    /// Registries with built-in tags, sorted by name.
    pub fn registries() -> &'static [&'static str] {
        REGISTRIES
    }

    /// The tag in `registry` named `name`, e.g. `get("block", "logs")` or
    /// `get("minecraft:block", "minecraft:logs")`. The `minecraft:` prefix is optional for both.
    pub fn get(registry: &str, name: &str) -> Option<&'static Tag> {
        let registry = super::key(registry);
        let name = super::key(name);
        let index = TAGS
            .binary_search_by(|tag| {
                (super::key(tag.registry), super::key(tag.name)).cmp(&(registry, name))
            })
            .ok()?;
        TAGS.get(index)
    }

    /// Members of a tag as full ids.
    pub type Members = std::sync::Arc<std::collections::HashSet<String>>;

    /// Every tag as data packs left them, per registry. Names lack `minecraft:`.
    #[derive(Debug, Default)]
    pub struct Live {
        tags: std::collections::HashMap<String, std::collections::HashMap<String, Members>>,
        path_table: BlockTable,
    }

    /// One byte for each block state, worked out from block tags on first use.
    pub type BlockTable = std::sync::OnceLock<Box<[u8]>>;

    /// Whether a block tag, the first name, contains a block, the second.
    pub type BlockTagged<'a> = &'a dyn Fn(&str, &str) -> bool;

    impl Live {
        /// Puts the tag `name` of `registry` in, with full ids for members.
        pub fn insert(&mut self, registry: &str, name: &str, members: Members) {
            self.tags
                .entry(super::key(registry).to_owned())
                .or_default()
                .insert(super::key(name).to_owned(), members);
        }

        /// The members of a tag, or `None` when there is no such tag.
        pub fn members(&self, registry: &str, name: &str) -> Option<&Members> {
            self.tags.get(super::key(registry))?.get(super::key(name))
        }

        fn contains(&self, registry: &str, name: &str, entry: &str) -> bool {
            self.members(registry, name).is_some_and(|members| {
                if entry.contains(':') {
                    members.contains(entry)
                } else {
                    members.contains(&format!("minecraft:{entry}"))
                }
            })
        }
    }

    static LIVE: std::sync::LazyLock<arc_swap::ArcSwapOption<Live>> =
        std::sync::LazyLock::new(Default::default);
    /// Whether `LIVE` holds anything, so that a server without packs pays one plain read.
    static HAS_LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Counts the calls of [`set_live`], so that an answer kept from before is not used after.
    static LIVE_VERSION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// Replaces the tags [`contains`] answers from; `None` goes back to the built-in ones.
    pub fn set_live(tags: Option<std::sync::Arc<Live>>) {
        let any = tags.is_some();
        LIVE.store(tags);
        HAS_LIVE.store(any, std::sync::atomic::Ordering::Release);
        LIVE_VERSION.fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    /// The tags data packs left, when any pack changed one.
    pub fn live() -> Option<std::sync::Arc<Live>> {
        HAS_LIVE
            .load(std::sync::atomic::Ordering::Acquire)
            .then(|| LIVE.load_full())
            .flatten()
    }

    /// Whether the tag `name` in `registry` contains `entry`; names may omit `minecraft:`. Data
    /// packs count.
    pub fn contains(registry: &str, name: &str, entry: &str) -> bool {
        if HAS_LIVE.load(std::sync::atomic::Ordering::Acquire)
            && let Some(live) = &*LIVE.load()
        {
            return live.contains(registry, name, entry);
        }
        get(registry, name).is_some_and(|tag| tag.contains(entry))
    }

    /// An answer of [`block_has`]: the version of the tags, the tag, the block and what was said.
    type Kept = (u32, &'static str, &'static str, bool);

    /// [`contains`] for a block tag, for names that live as long as the program, such as literals
    /// and those of `blocks::state`. The same address and length are then always the same name, so
    /// each thread keeps its last answers by address instead of searching by name again.
    pub fn block_has(name: &'static str, block: &'static str) -> bool {
        const KEPT: usize = 1024;
        thread_local! {
            static ANSWERS: [std::cell::Cell<Kept>; KEPT] =
                const { [const { std::cell::Cell::new((0, "", "", false)) }; KEPT] };
        }
        let same = |a: &'static str, b: &'static str| std::ptr::eq(a, b);
        let version = LIVE_VERSION.load(std::sync::atomic::Ordering::Acquire);
        let mixed = (name.as_ptr() as usize).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (block.as_ptr() as usize).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
        ANSWERS.with(|answers| {
            let kept = &answers[(mixed >> 40) % KEPT];
            let (at, tag, of, said) = kept.get();
            if at == version && same(tag, name) && same(of, block) && !name.is_empty() {
                return said;
            }
            let said = contains("block", name, block);
            kept.set((version, name, block, said));
            said
        })
    }

    /// The entry of `state` in the table path finding keeps, or 0 for an unknown state. `built_in`
    /// holds the table for the built-in tags; tags from data packs keep their own, so a reload
    /// starts a new one. `build` gets the tags to ask, as `(tag, block)`, and must use only those.
    pub fn path_entry(
        built_in: &BlockTable,
        state: u16,
        build: fn(BlockTagged<'_>) -> Box<[u8]>,
    ) -> u8 {
        let read = |table: &[u8]| table.get(usize::from(state)).copied().unwrap_or(0);
        if HAS_LIVE.load(std::sync::atomic::Ordering::Acquire)
            && let Some(live) = &*LIVE.load()
        {
            return read(
                live.path_table
                    .get_or_init(|| build(&|name, block| live.contains("block", name, block))),
            );
        }
        read(built_in.get_or_init(|| {
            build(&|name, block| get("block", name).is_some_and(|tag| tag.contains(block)))
        }))
    }

    /// Whether the tag `name` in `registry` contains the entry with the bare name `entry`, e.g.
    /// `contains_name("block", "logs", "oak_log")`.
    pub fn contains_name(registry: &str, name: &str, entry: &str) -> bool {
        contains(registry, name, entry)
    }
}

pub mod villager_trades {
    //! Villager trade offers from the 26.3 data generator: `data/minecraft/villager_trade` for
    //! the offers, `trade_set` for how many a profession level draws and the `villager_trade`
    //! tags for the pools.
    //!
    //! Offers whose `merchant_predicate` restricts them to a villager variant are skipped, and
    //! an offer's result keeps its base item when the data attaches `given_item_modifier`
    //! effects (enchantment rolls, discards) that the item component model cannot apply.

    /// One offer definition, with item protocol ids and the counts the data asks for.
    #[derive(Clone, Copy, Debug)]
    pub struct TradeDef {
        /// Namespaced trade name, e.g. `minecraft:farmer/1/wheat_emerald`.
        pub name: &'static str,
        pub wants: u16,
        pub wants_count: i32,
        pub gives: u16,
        pub gives_count: i32,
        /// The optional second cost (`additional_wants`).
        pub second_wants: Option<(u16, i32)>,
        pub max_uses: i32,
        pub xp: i32,
        /// Vanilla `reputation_discount`, used as the price multiplier.
        pub price_multiplier: f32,
    }

    /// The offer pool of one profession level.
    #[derive(Clone, Copy, Debug)]
    pub struct TradeSet {
        /// Namespaced profession, e.g. `minecraft:farmer`.
        pub profession: &'static str,
        pub level: u8,
        /// How many distinct offers the level draws (vanilla `TradeSet.amount`).
        pub amount: usize,
        /// Trade names in the pool, sorted.
        pub trades: &'static [&'static str],
    }

    include!(concat!(env!("OUT_DIR"), "/villager_trades.rs"));

    /// The pool for a profession level, falling back to the closest lower level the data has
    /// (the vanilla smith family only defines some levels).
    pub fn set(profession: &str, level: u8) -> Option<&'static TradeSet> {
        let profession = super::key(profession);
        (1..=level.clamp(1, 5)).rev().find_map(|level| {
            TRADE_SETS
                .iter()
                .find(|set| super::key(set.profession) == profession && set.level == level)
        })
    }

    /// A trade definition by namespaced name.
    pub fn offer(name: &str) -> Option<&'static TradeDef> {
        let name = super::key(name);
        TRADES
            .binary_search_by(|def| super::key(def.name).cmp(name))
            .ok()
            .map(|index| &TRADES[index])
    }

    /// Number of compiled trade definitions.
    pub const fn count() -> usize {
        TRADES.len()
    }

    /// Number of profession level pools.
    pub const fn set_count() -> usize {
        TRADE_SETS.len()
    }
}

pub mod packets {
    //! Packet ids per connection state and direction (`reports/packets.json`).

    /// One `(state, bound)` table: packet names (sorted) with their protocol ids.
    struct Table {
        state: &'static str,
        bound: &'static str,
        names: &'static [&'static str],
        ids: &'static [i32],
    }

    include!(concat!(env!("OUT_DIR"), "/packets.rs"));

    /// Packet id from `reports/packets.json`: `(state, bound, "minecraft:name") -> id`, with
    /// `state` in `{"handshake", "status", "login", "configuration", "play"}` and `bound` in
    /// `{"clientbound", "serverbound"}`. The `minecraft:` prefix is optional.
    pub fn id(state: &str, bound: &str, name: &str) -> Option<i32> {
        let name = super::key(name);
        let table = TABLES
            .iter()
            .find(|table| table.state == state && table.bound == bound)?;
        let index = table
            .names
            .binary_search_by(|candidate| super::key(candidate).cmp(name))
            .ok()?;
        table.ids.get(index).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{blocks, packets, registries, villager_trades};

    #[test]
    fn stone_state_matches_its_default() {
        assert_eq!(
            blocks::state_id("stone", &[]),
            blocks::default_state("minecraft:stone")
        );
        assert!(blocks::default_state("stone").is_some());
        assert_eq!(
            blocks::default_state("minecraft:stone"),
            Some(1),
            "stone is not state 1 in this report"
        );
    }

    #[test]
    fn air_is_state_zero() {
        assert_eq!(blocks::state_id("air", &[]), Some(0));
        assert_eq!(blocks::default_state("minecraft:air"), Some(0));
    }

    #[test]
    fn multi_property_state_round_trips() {
        let expected = [
            ("facing", "east"),
            ("half", "top"),
            ("shape", "straight"),
            ("waterlogged", "false"),
        ];
        let id = blocks::state_id("oak_stairs", &expected).expect("oak_stairs state exists");
        let (name, props) = blocks::state(id).expect("state id is in range");
        assert_eq!(name, "minecraft:oak_stairs");
        assert_eq!(props.len(), expected.len(), "unexpected props {props:?}");
        for (key, value) in expected {
            assert!(
                props.contains(&(key, value)),
                "{key}={value} missing from {props:?}"
            );
        }

        // Property order does not matter, and omitted properties fall back to the default.
        let reordered = blocks::state_id(
            "minecraft:oak_stairs",
            &[
                ("waterlogged", "false"),
                ("shape", "straight"),
                ("half", "top"),
                ("facing", "east"),
            ],
        );
        assert_eq!(reordered, Some(id));

        let partial = blocks::state_id("oak_stairs", &[("facing", "east")]).expect("state exists");
        let (_, props) = blocks::state(partial).expect("state id is in range");
        for defaulted in [
            ("half", "bottom"),
            ("shape", "straight"),
            ("waterlogged", "false"),
        ] {
            assert!(
                props.contains(&defaulted),
                "{defaulted:?} missing from {props:?}"
            );
        }
    }

    #[test]
    fn villager_trade_data_is_compiled_in() {
        assert!(
            villager_trades::count() > 250,
            "{} trades",
            villager_trades::count()
        );
        assert!(
            villager_trades::set_count() >= 60,
            "{} sets",
            villager_trades::set_count()
        );
        let set = villager_trades::set("farmer", 1).expect("a farmer level-1 pool");
        assert_eq!(set.amount, 2);
        assert!(!set.trades.is_empty());
        let def = villager_trades::offer(set.trades[0]).expect("the pool names real trades");
        assert!(def.wants_count > 0);
        assert!(def.gives_count > 0);
        assert!(def.max_uses > 0);
        assert!(villager_trades::set("farmer", 5).is_some());
        // The smith family has no level 2 pool; the closest lower level is used.
        assert_eq!(villager_trades::set("toolsmith", 2).unwrap().level, 1);
        assert!(villager_trades::set("not_a_profession", 1).is_none());
        assert!(villager_trades::offer("minecraft:not/a/trade").is_none());
    }

    #[test]
    fn unknown_lookups_are_none() {
        assert_eq!(blocks::state_id("not_a_block", &[]), None);
        assert_eq!(blocks::state_id("stone", &[("facing", "north")]), None);
        assert_eq!(blocks::state_id("stone", &[("facing", "sideways")]), None);
        assert_eq!(blocks::state_id("oak_stairs", &[("facing", "up")]), None);
        assert_eq!(blocks::default_state("oak_stairs_typo"), None);
        assert_eq!(blocks::state(u16::MAX), None);
    }

    #[test]
    fn every_state_round_trips() {
        assert_eq!(blocks::STATE_COUNT, 35_723, "unexpected state count");
        for id in 0..blocks::STATE_COUNT as u16 {
            let (name, props) =
                blocks::state(id).unwrap_or_else(|| panic!("state {id} is missing"));
            assert_eq!(
                blocks::state_id(name, props),
                Some(id),
                "{name} {props:?} does not round-trip"
            );
        }
    }

    #[test]
    fn built_in_registries() {
        assert_eq!(registries::id("minecraft:item", "minecraft:air"), Some(0));
        assert_eq!(registries::id("item", "air"), Some(0));
        assert_eq!(
            registries::id("minecraft:block", "minecraft:stone"),
            Some(1)
        );
        assert_eq!(
            registries::id("minecraft:item", "minecraft:not_an_item"),
            None
        );
        assert_eq!(registries::id("minecraft:not_a_registry", "air"), None);

        let items = registries::entries("minecraft:item").expect("item registry exists");
        assert!(items.contains(&"minecraft:air"));
        assert!(items.windows(2).all(|pair| pair[0] < pair[1]), "sorted");
        assert_eq!(registries::entries("minecraft:not_a_registry"), None);
    }

    #[test]
    fn data_driven_registries() {
        let biomes = registries::data_entries("worldgen/biome").expect("biomes are generated");
        assert!(biomes.contains(&"minecraft:plains"), "{biomes:?}");
        assert!(biomes.windows(2).all(|pair| pair[0] < pair[1]), "sorted");

        let dimensions = registries::data_entries("dimension_type").expect("dimension types");
        assert!(dimensions.contains(&"minecraft:overworld"));
        assert!(registries::data_entries("damage_type").is_some());
        assert_eq!(registries::data_entries("not_a_registry"), None);
    }

    #[test]
    fn packet_ids() {
        assert_eq!(
            packets::id("handshake", "serverbound", "minecraft:intention"),
            Some(0)
        );
        assert_eq!(
            packets::id("status", "clientbound", "minecraft:status_response"),
            Some(0)
        );
        assert_eq!(
            packets::id("status", "serverbound", "minecraft:status_request"),
            Some(0)
        );
        assert_eq!(packets::id("status", "serverbound", "intention"), None);
        assert_eq!(
            packets::id("handshake", "clientbound", "minecraft:intention"),
            None
        );
        assert_eq!(packets::id("play", "serverbound", "not_a_packet"), None);
    }
}
