//! Names of data files below `data/minecraft`.
//!
//! The generator reads one folder. What data packs add in their own namespaces lies there too, as
//! `<namespace>%<path>`: `%` is in no id, and unlike `:` every system allows it in a file name.

use std::borrow::Cow;

/// The name of the file of `id`, without its ending: `minecraft:a/b` is `a/b`, and `pack:a/b` is
/// `pack%a/b`.
pub fn file_name(id: &str) -> Cow<'_, str> {
    match id.split_once(':') {
        None => Cow::Borrowed(id),
        Some(("minecraft", path)) => Cow::Borrowed(path),
        Some((namespace, path)) => Cow::Owned(format!("{namespace}%{path}")),
    }
}

/// The id of a file named by [`file_name`].
pub fn id_of(file: &str) -> String {
    match file.split_once('%') {
        None => format!("minecraft:{file}"),
        Some((namespace, path)) => format!("{namespace}:{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lead_back_to_their_ids() {
        assert_eq!(file_name("stone"), "stone");
        assert_eq!(file_name("minecraft:nether/ridges"), "nether/ridges");
        assert_eq!(file_name("pack:a/b"), "pack%a/b");
        for id in ["minecraft:nether/ridges", "pack:a/b"] {
            assert_eq!(id_of(&file_name(id)), id);
        }
    }
}
