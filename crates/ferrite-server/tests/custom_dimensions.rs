//! Dimensions, biomes, noise settings and structures of a data pack, from the files to chunks on
//! the disk. This is a process of its own, because a server reads such packs once.

use ferrite_server::game::{ChunkGenerator, Dimension, DimensionRegistry, RustGenerator};
use ferrite_world::RuntimeRegistry;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

fn write(pack: &Path, name: &str, value: &Value) {
    let path = pack.join("data").join(format!("{name}.json"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, value.to_string()).unwrap();
}

fn write_pack(pack: &Path, game: &Path) {
    let game = |name: &str| -> Value {
        let path = game.join(format!("data/minecraft/{name}.json"));
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    };
    std::fs::create_dir_all(pack).unwrap();
    let meta = json!({ "pack": { "description": "t", "min_format": 121, "max_format": 121 } });
    std::fs::write(pack.join("pack.mcmeta"), meta.to_string()).unwrap();

    // Land of glass-like stone with a low sea, one biome with one ore, and a lot of huts.
    let mut noise = game("worldgen/noise_settings/overworld");
    noise["default_block"] = json!("minecraft:end_stone");
    noise["sea_level"] = json!(40);
    write(pack, "test/worldgen/noise_settings/pale", &noise);
    let mut glade = game("worldgen/biome/plains");
    glade["features"] = json!([[], [], [], [], [], [], ["test:gems"]]);
    glade["carvers"] = json!([]);
    write(pack, "test/worldgen/biome/glade", &glade);
    let mut inline = glade.clone();
    inline["features"] = json!([[{ "feature": "test:gems", "placement": [] }]]);
    write(pack, "test/worldgen/biome/inline", &inline);
    write(
        pack,
        "test/worldgen/feature/gems",
        &json!({ "type": "minecraft:ore", "size": 20, "discard_chance_on_air_exposure": 0.0,
            "targets": [{
                "target": { "predicate_type": "minecraft:block_match", "block": "minecraft:end_stone" },
                "state": "minecraft:emerald_ore",
            }],
        }),
    );
    write(
        pack,
        "test/worldgen/placed_feature/gems",
        &json!({ "feature": "test:gems", "placement": [
            { "type": "minecraft:count", "count": 40 },
            { "type": "minecraft:in_square" },
            { "type": "minecraft:height_range", "height": { "type": "minecraft:uniform",
                "min_inclusive": { "absolute": -40 }, "max_inclusive": { "absolute": 30 } } },
            { "type": "minecraft:biome" },
        ]}),
    );
    write(
        pack,
        "test/worldgen/template_pool/hut",
        &json!({ "fallback": "minecraft:empty", "elements": [{ "weight": 1, "element": {
            "element_type": "minecraft:single_pool_element",
            "location": "minecraft:village/plains/houses/plains_small_house_1",
            "processors": "minecraft:empty", "projection": "rigid",
        }}]}),
    );
    let mut hut = game("worldgen/structure/village_plains");
    hut["biomes"] = json!("test:glade");
    hut["start_pool"] = json!("test:hut");
    hut["size"] = json!(0);
    write(pack, "test/worldgen/structure/hut", &hut);
    write(
        pack,
        "test/worldgen/structure_set/huts",
        &json!({ "structures": [{ "structure": "test:hut", "weight": 1 }], "placement": {
            "type": "minecraft:random_spread", "spacing": 3, "separation": 1, "salt": 5,
        }}),
    );
    write(
        pack,
        "test/dimension/land",
        &json!({ "type": "minecraft:overworld", "generator": {
            "type": "minecraft:noise", "settings": "test:pale",
            "biome_source": { "type": "minecraft:fixed", "biome": "test:glade" },
        }}),
    );

    let mut low = game("dimension_type/the_nether");
    low["coordinate_scale"] = json!(4.0);
    write(pack, "test/dimension_type/low", &low);
    let layers = json!([{ "block": "minecraft:sandstone", "height": 9 }]);
    let flat = |kind: &str, biome: &str| {
        json!({ "type": kind, "generator": { "type": "minecraft:flat", "settings": {
            "biome": biome, "layers": layers, "structure_overrides": [],
        }}})
    };
    write(
        pack,
        "test/dimension/small/flat",
        &flat("test:low", "test:glade"),
    );
    write(
        pack,
        "test/dimension/no_biome",
        &flat("test:low", "test:none"),
    );
    write(
        pack,
        "test/dimension/no_type",
        &flat("test:none", "test:glade"),
    );
    let mut tall = low;
    tall["height"] = json!(512);
    write(pack, "test/dimension_type/tall", &tall);
    write(
        pack,
        "test/dimension/tall",
        &flat("test:tall", "test:glade"),
    );
}

fn state(name: &str) -> u32 {
    u32::from(ferrite_data::blocks::default_state(name).unwrap())
}

async fn block(dimensions: &DimensionRegistry, dimension: Dimension, at: [i32; 3]) -> u32 {
    let source = dimensions.source(dimension);
    for _ in 0..6_000 {
        match source.get(at[0] >> 4, at[2] >> 4, 0) {
            Some(result) => {
                result.expect("the chunk");
                return source.block(at[0], at[1], at[2]).unwrap();
            }
            None => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
        }
    }
    panic!("the chunk never came");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pack_adds_dimensions_that_are_generated_and_saved() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vanilla/26.3/generated");
    if !root.join("data/minecraft/worldgen").is_dir() {
        return;
    }
    let world = tempfile::tempdir().unwrap();
    let world = world.path();
    write_pack(&world.join("datapacks/test"), &root);
    let data = ferrite_server::game::pack_startup::apply(Some(world), &root).unwrap();

    // What can be used is there, and the rest is left out.
    let keys: Vec<&str> = Dimension::installed().skip(3).map(Dimension::key).collect();
    assert_eq!(keys, ["test:land", "test:small/flat"]);
    let land = Dimension::from_key("test:land").unwrap();
    let flat = Dimension::from_key("test:small/flat").unwrap();
    assert_eq!((land.shape(), land.sea_level()), (Dimension::Overworld, 40));
    assert_eq!(
        (flat.shape(), flat.coordinate_scale()),
        (Dimension::Nether, 4.0)
    );
    assert_eq!(land.dimension_type_id(), 0);
    assert_eq!(
        flat.dimension_type_id(),
        4,
        "after the four types of the game"
    );
    let biomes = ferrite_data::registries::data_entries("worldgen/biome").unwrap();
    assert!(biomes.contains(&"test:glade") && !biomes.contains(&"test:inline"));

    let registry = Arc::new(RuntimeRegistry::load(&data).unwrap());
    let main = RustGenerator::with_vanilla_data(7, Arc::clone(&registry), &data);
    let terrain = main.for_custom(land).unwrap();
    assert_eq!(terrain.biome_at(land, 100, 50, 100).unwrap(), "test:glade");
    let hut = terrain
        .locate_structure(land, "test:hut", 0, 0, 20)
        .unwrap()
        .expect("huts are everywhere");
    let starts = terrain
        .structure_starts(land, hut.0 >> 4, hut.2 >> 4)
        .unwrap();
    assert_eq!(starts[0].0, "test:hut");
    let pieces = terrain
        .structure_pieces(land, "test:hut", hut.0 >> 4, hut.2 >> 4)
        .unwrap();
    assert_eq!(pieces.len(), 1, "one house: {pieces:?}");
    // The game's own overworld has no part of it.
    let own = main.locate_structure(Dimension::Overworld, "test:hut", 0, 0, 20);
    assert_eq!(own.unwrap(), None);

    let [x0, y0, z0, x1, _, z1] = pieces[0];
    let at = [(x0 + x1) / 2, y0, (z0 + z1) / 2];
    let chunk = terrain
        .generate(land, at[0] >> 4, at[2] >> 4)
        .unwrap()
        .chunk;
    let mut seen = std::collections::HashMap::<u32, usize>::new();
    for y in -64..320 {
        for z in 0..16 {
            for x in 0..16 {
                *seen.entry(chunk.block(x, y, z).unwrap()).or_default() += 1;
            }
        }
    }
    let count = |name: &str| seen.get(&state(name)).copied().unwrap_or(0);
    assert!(count("minecraft:end_stone") > 5_000);
    assert!(
        count("minecraft:emerald_ore") > 100,
        "{}",
        count("minecraft:emerald_ore")
    );
    assert!(count("minecraft:oak_planks") > 0, "a part of a house");
    assert_eq!(count("minecraft:stone"), 0);
    assert_eq!(count("minecraft:coal_ore"), 0);

    // Blocks survive a restart, each dimension in a folder of its own.
    let terrain: Arc<dyn ChunkGenerator> = Arc::new(main);
    let open = || {
        let terrain = Some(Arc::clone(&terrain));
        DimensionRegistry::standard(Some(world), Arc::clone(&registry), terrain, [0, 70, 0])
    };
    let dimensions = open();
    let sandstone = state("minecraft:sandstone");
    assert_eq!(block(&dimensions, flat, [3, 8, 3]).await, sandstone);
    assert_eq!(
        block(&dimensions, flat, [3, 9, 3]).await,
        state("minecraft:air")
    );
    let gold = state("minecraft:gold_block");
    let source = dimensions.source(flat);
    source.set_block(3, 20, 3, gold).unwrap();
    source.flush_all().await.unwrap();
    assert!(
        world
            .join("dimensions/test/small/flat/region/r.0.0.mca")
            .is_file()
    );
    drop(dimensions);
    let dimensions = open();
    assert_eq!(block(&dimensions, flat, [3, 20, 3]).await, gold);
    assert_eq!(block(&dimensions, flat, [3, 8, 3]).await, sandstone);
}
