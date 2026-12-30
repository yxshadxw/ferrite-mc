//! Runs the kept inputs of every target.

#[test]
fn kept_inputs_pass() {
    for target in ferrite_fuzz::targets() {
        for folder in ["regressions", "corpus"] {
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(folder)
                .join(target);
            let Ok(files) = std::fs::read_dir(folder) else {
                continue;
            };
            for file in files {
                let path = file.unwrap().path();
                println!("{}", path.display());
                ferrite_fuzz::run(target, &std::fs::read(&path).unwrap());
            }
        }
    }
}

/// With `FERRITE_FUZZ_SEEDS` set, also puts them where a search starts from.
#[test]
fn valid_files_are_read() {
    for (target, name, input) in ferrite_fuzz::seeds() {
        ferrite_fuzz::run(target, &input);
        if std::env::var_os("FERRITE_FUZZ_SEEDS").is_some() {
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("corpus")
                .join(target);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(name), input).unwrap();
        }
    }
}
