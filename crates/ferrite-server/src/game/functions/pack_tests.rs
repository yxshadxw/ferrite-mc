//! Functions of data packs: ZIPs, filters and reloads.
use super::FunctionStore;

#[test]
fn zip_reload_and_disable() {
    use std::io::Write;
    let world = tempfile::tempdir().unwrap();
    let dir = world.path().join("datapacks");
    std::fs::create_dir(&dir).unwrap();
    let write = |name: &str| {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("a.zip")).unwrap());
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"say hello").unwrap();
        zip.finish().unwrap();
    };
    let path = Some(world.path());
    write("data/test/function/a.mcfunction");
    assert!(FunctionStore::load(path).get("test:a").is_some());
    assert!(
        FunctionStore::load_with_disabled(path, &["a.zip".to_owned()].into())
            .get("test:a")
            .is_none()
    );
    write("data/../../escape");
    assert!(FunctionStore::load(path).get("test:a").is_none());
}

#[test]
fn filter_applies_only_to_lower_priority_packs() {
    let world = tempfile::tempdir().unwrap();
    let lower = world.path().join("datapacks/a/data/test/function");
    let upper = world.path().join("datapacks/b");
    let upper_functions = upper.join("data/test/function");
    std::fs::create_dir_all(&lower).unwrap();
    std::fs::create_dir_all(&upper_functions).unwrap();
    std::fs::write(lower.join("a.mcfunction"), "say lower").unwrap();
    std::fs::write(lower.join("ab.mcfunction"), "say lower").unwrap();
    std::fs::write(lower.join("c.mcfunction"), "say lower").unwrap();
    std::fs::write(upper_functions.join("c.mcfunction"), "say upper").unwrap();
    std::fs::write(upper.join("pack.mcmeta"), r#"{"pack":{"min_format":121,"max_format":121},"filter":{"block":[{"namespace":"test","path":"function/[ac]\\.mcfunction"}]}}"#).unwrap();
    let store = FunctionStore::load(Some(world.path()));
    assert!(store.get("test:a").is_none());
    assert!(store.get("test:ab").is_some());
    assert_eq!(store.get("test:c").unwrap().lines, ["say upper"]);
}

#[test]
fn malformed_resource_preserves_live_generation() {
    use super::super::commands::{GameState, dispatcher};
    use std::sync::{Arc, Mutex};

    let world = tempfile::tempdir().unwrap();
    let data = world.path().join("datapacks/test/data/test");
    let functions = data.join("function");
    let predicates = data.join("predicate");
    std::fs::create_dir_all(&functions).unwrap();
    std::fs::create_dir_all(&predicates).unwrap();
    std::fs::write(functions.join("old.mcfunction"), "say old").unwrap();
    let state = Arc::new(Mutex::new(GameState::default()));
    let dispatcher = dispatcher();
    super::reload(Some(world.path()), &state, &dispatcher);
    let previous = Arc::clone(&state.lock().unwrap().functions);
    assert!(previous.get("test:old").is_some());

    std::fs::remove_file(functions.join("old.mcfunction")).unwrap();
    std::fs::write(functions.join("new.mcfunction"), "say new").unwrap();
    let invalid = predicates.join("bad.json");
    std::fs::write(&invalid, "{").unwrap();
    super::reload(Some(world.path()), &state, &dispatcher);
    assert!(Arc::ptr_eq(&state.lock().unwrap().functions, &previous));

    // A loot table that cannot be used keeps the functions as they were too.
    std::fs::remove_file(invalid).unwrap();
    let invalid = data.join("loot_table/bad.json");
    std::fs::create_dir_all(invalid.parent().unwrap()).unwrap();
    std::fs::write(&invalid, "[]").unwrap();
    super::reload(Some(world.path()), &state, &dispatcher);
    assert!(Arc::ptr_eq(&state.lock().unwrap().functions, &previous));

    std::fs::remove_file(invalid).unwrap();
    super::reload(Some(world.path()), &state, &dispatcher);
    let current = Arc::clone(&state.lock().unwrap().functions);
    assert!(current.get("test:new").is_some());
    assert!(current.get("test:old").is_none());
}
