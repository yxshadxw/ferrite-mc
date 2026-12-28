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
per-release comparisons below.
