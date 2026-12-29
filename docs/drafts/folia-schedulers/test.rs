
/// Two parts of the world far enough from each other for a region each.
async fn two_regions(dir: &std::path::Path) -> Scene {
    let mut scene = Scene::new(dir).await;
    scene.says("forceload add 640 0", "force").await;
    let mut there = false;
    for _ in 0..40 {
        let said = scene.says("execute if loaded 648 140 8", "Test ").await;
        if said.contains("Test passed") {
            there = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(there, "the far chunk did not load");
    scene
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_run_on_the_regions_of_their_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = two_regions(dir.path()).await;
    for check in ["apart", "entity", "none", "rate"] {
        let check = format!("check regions_{check}");
        scene.says(&check, &format!("{check}: ok")).await;
    }
    scene.passes("block 8 140 8 gold_block").await;
    scene.passes("block 648 140 8 gold_block").await;
}

/// Regions, the thread of the plugins and async tasks wait for each other in every way they can
/// while the two regions become one and two again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_keep_running_while_regions_merge_and_split() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = two_regions(dir.path()).await;
    scene.says("check regions_busy", "check regions_busy: ok").await;
    let from = scene.console.mark();
    for _ in 0..8 {
        scene.says("forceload add 0 0 640 0", "force").await;
        scene.says("check regions_turns", "check regions_turns: ok").await;
        scene.says("forceload remove 16 0 624 0", "force").await;
        scene.says("check regions_turns", "check regions_turns: ok").await;
    }
    scene.says("check regions_rest", "check regions_rest: ok").await;
    let logs = scene.console.logs.lock().unwrap()[from..].to_vec();
    let changes: Vec<u32> = logs
        .iter()
        .filter_map(|line| line.split("regions changed ").nth(1)?.split(' ').next()?.parse().ok())
        .collect();
    let last = *changes.last().unwrap();
    assert!(last >= 8, "the regions merged and split only {last} times");
}
