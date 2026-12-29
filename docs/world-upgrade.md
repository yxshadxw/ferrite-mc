# Offline Anvil upgrade to Java 26.3

Branch baseline is `origin/main` at `c606882b949bafff3d3ecf30c3051260233fa0fa`.
The table groups releases by storage changes. Numbers mark representative
DataVersions, not a list of patch versions to round to. Each NBT record
can predate its enclosing world. Use its own version when selecting fixes.

| Release | Storage changes relevant to conversion |
| --- | --- |
| 1.13 (1519) | Flattened block states and item names, chunk `Level.Sections[].Palette/BlockStates`, embedded entities and `TileEntities`. Legacy structure references may need neighboring saved data. |
| 1.14 (1952) | Village POIs in separate region files, village professions and raid saved data. |
| 1.15 (2225) | 3D chunk biome array, bees and nested hive entity records. |
| 1.16 (2566) | Padded bit packing, UUID int arrays, dimension and generator settings in WorldGenSettings. |
| 1.17 (2724) | Entities stored in separate Anvil regions. Older embedded records must survive the chunk upgrade. |
| 1.18 (2860) | Chunk fields move out of Level. Lowercase sections contain section-local block and biome palettes. Overworld height and blending depend on dimension and generator. |
| 1.19 (3105) | Deep dark blocks, sculk block entities, POIs and additional entity variants. |
| 1.20 (3463) | Signs gain independent front and back text. Update block entities inside chunks. |
| 1.20.5 (3837) | Item Count/tag becomes count/components, including stacks in player inventories, containers and entity equipment. |
| 1.21 (3953) through 1.21.11 | Component, text, equipment and attribute changes. Versioned player, stats and advancement files can lag behind level.dat. |
| 26.1 | DIM-1, DIM1 and root terrain become dimensions/minecraft/{the_nether,the_end,overworld}. Player storage moves under players. Maps and their allocator move to data/minecraft/maps. Saved data is namespaced. |
| 26.2 through 26.3 (5023 target) | Target fixture has global data/minecraft/{scoreboard,game_rules,world_gen_settings,weather,world_clocks}.dat, dimension-local raids and world borders, and level.dat Data.spawn, difficulty_settings and Version. |

Evidence comes from the locally extracted 26.3 DataFixTypes, FileFixerUpper,
schema and fix classes, and inspection of fixture-world. See also the
[26.1 storage notes](https://feedback.minecraft.net/hc/en-us/articles/44551668333837-Minecraft-Java-Edition-26-1)
and [1.20.5 component notes](https://www.minecraft.net/en-us/article/minecraft-java-edition-1-20-5).
These are migration requirements. Actual release coverage requires the
[per-release comparisons](world-upgrade-results.md).

## Running the importer

Stop the source server and keep a backup. Use a destination with an existing
parent directory on a filesystem supporting hard links and same-directory
rename. Run the command from a built Ferrite distribution. The converter uses
Rust and the registries compiled into Ferrite. It starts no JVM.

```sh
ferrite-server convert upgrade old-world imported
# After an interruption, use exactly the same paths and source contents.
ferrite-server convert upgrade old-world imported --resume
# Use the new Anvil directory explicitly.
ferrite-server --anvil --world imported
```

Both modes reject nonempty destinations. A hidden sibling directory named
`.<path hash>.upgrade` holds the source fingerprint, per-file reports and
completed files. Resume verifies the source path and content fingerprint,
reuses completed files and retries unfinished ones. It assumes a private,
untampered staging directory. Use a new destination after changing importer
versions. Symlinks and special files in the source are rejected. Only regular
files participate in the fingerprint. The source file name and contents feed
SHA-256 per file, combined by XOR and hashed again in constant space. A final
scan checks for changes before publication. Keep the source offline throughout.

The traversal feeds at most four offline workers with two queued paths each.
Anvil regions have one owner per file. Each worker converts one record at a
time using an independent handle outside the live region cache. A region
checkpoint becomes visible by rename. Final assembly links only converter
outputs, rejects path collisions and publishes the directory by rename.
Space usage scales with the converted world, including extra copies of Nether
and End terrain. Checkpoints cover process interruption. There is no durability
guarantee for hardware failures or concurrent filesystem changes.

**Read `ferrite-upgrade.jsonl` before opening the result.** Its first line
identifies the source version and fingerprint. Issue lines contain a source
file, optional chunk coordinates, category, detail and count. Block counts are
palette entries, item counts are stacks. Unreadable chunks are omitted and may
regenerate if opened. A last sector without padding, left by a killed server,
is read normally. Inspect every such location against the original.
Unknown ids are kept where possible, so unsupported states can still fail
Ferrite's strict loader. Unrecognized files are copied as opaque data.
External .mcc payloads are consumed through the parent region. Orphans
remain only in the source.

### Interoperability limits

* This is a one-time import. The output contains vanilla dimension folders
  plus independent Ferrite copies of Nether and End terrain, per-chunk
  entity sidecars, a scoreboard import and JSON player saves. These can
  diverge after either server saves. Test each server on a separate copy.
* Items, entities, block entities, players, stats, advancements, scoreboards,
  maps, raids and boss bars are converted by typed rules in
  `ferrite-world/src/upgrade/records`. Each rule applies only below the
  DataVersion that made it necessary. The rules are compared with the official
  converter for single records. The lower bound is 1519 and the upper bound is 5023. Numeric
  bounds are not a promise of snapshot, experimental or modpack compatibility.
* Legacy biome resampling, flat generator options, structure references,
  unfinished terrain, below-zero generation and lighting can differ.
  Unknown numeric biomes use plains and are counted. The pre-1.16 generator
  fallback cannot reproduce arbitrary custom presets. Missing saved defaults
  may be created when the server opens the world.
* The Ferrite JSON companion imports supported stacks, position, rotation,
  selected slot, game mode and basic vitals. The vanilla record retains
  additional fields. Effects, mounts, full teams and plugin-specific command
  state are outside the companion mapping.
* Conflicts between old and new files targeting the same output, including
  mixed embedded and external entity regions, stop assembly. This protects
  both sources from a last-writer overwrite. No automatic conflict resolution
  or resource-pack/datapack conversion is attempted.

Game rules removed from the registry and unrecognized rule keys are reported
and kept under `Data.ferrite:legacy_game_rules` in the converted level.dat.
The official server can discard that field on save. Old fire tick settings
are combined into `minecraft:fire_spread_radius_around_player`.

## Repeating the comparison

Use local, version-named official jars in an isolated test environment with
an already accepted EULA for those versions. The harness starts servers on
loopback only, creates disposable superflat worlds, places a chest and an
armor stand and creates a score. It compares the untouched converted output
to a separate 26.3 force-upgraded copy before opening separate copies on both servers. Each run
also checks the source independently using sorted relative paths and file
digests and decodes the fixture through Ferrite's runtime registry.

```sh
cargo build -p ferrite-server
cargo build -p ferrite-world --examples
python3 tools/check_world_upgrade.py --eula /path/to/accepted/eula.txt vanilla/old-jars/*.jar
target/debug/examples/compare_upgrade reference/world imported
target/debug/examples/check_upgrade_fixture imported
```

The standalone comparator counts matching NBT records and differences by
field path across named .dat and .nbt files and populated Anvil slots.
Compound order and compression do not matter. Different list lengths count
once, compound list entries compare in order, and arrays count as one field.
A wholly missing file is a single difference. The `semantic` part of the output
compares blocks, biomes, entities, block entities and items by meaning.
`examples/compare_records.rs` compares single records with the answers of
`tools/world_upgrade/FixRecords.java`. The official server runs ticks,
loads spawn chunks and may generate terrain and save data, so timestamps,
world times, light caches, new defaults and added records remain visible.
The comparator does not mask these differences or equate them with lost blocks.
