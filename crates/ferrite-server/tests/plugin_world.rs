//! What plugins see and change is the server's real world.

mod common;

use common::Console;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_read_and_write_the_real_world() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = Console::start(dir.path(), "world-plugin").await;

    for (dimension, at) in [
        ("overworld", "0 0"),
        ("overworld", "100 100"),
        ("the_nether", "40 40"),
        ("the_end", "0 0"),
    ] {
        let command = format!("execute in minecraft:{dimension} run forceload add {at}");
        console.run(&command, "to be force loaded").await;
        // Changing a block waits some seconds for the chunk, and a debug build may need longer.
        let at = at.replace(' ', " 120 ");
        let change = format!("execute in minecraft:{dimension} run setblock {at} minecraft:stone");
        while !console
            .run(&change, "at")
            .await
            .contains("Changed the block")
        {}
    }
    console
        .run(
            "setblock 5 80 5 minecraft:oak_log[axis=x]",
            "Changed the block",
        )
        .await;
    console
        .check_all(&["worlds", "clock", "block-data", "read", "write", "chunk"])
        .await;
    // The server agrees with what the plugin wrote.
    for (dimension, block) in [
        (
            "overworld",
            "100 70 100 minecraft:oak_stairs[facing=west,half=top,waterlogged=true]",
        ),
        ("the_nether", "40 100 40 minecraft:glowstone"),
        ("the_end", "0 200 0 minecraft:lantern[hanging=true]"),
    ] {
        console
            .run(
                &format!("execute in minecraft:{dimension} if block {block}"),
                "Test passed",
            )
            .await;
    }
}
