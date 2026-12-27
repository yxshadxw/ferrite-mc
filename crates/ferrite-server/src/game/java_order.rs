//! The iteration order of the hash collections vanilla lists names from, so that `/team list`,
//! `/tag … list` and similar answers name things in vanilla's order.

/// `String.hashCode()`.
fn string_hash(text: &str) -> i32 {
    text.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// `Identifier.hashCode()`.
fn identifier_hash(id: &str) -> i32 {
    let (namespace, path) = id.split_once(':').unwrap_or(("minecraft", id));
    string_hash(namespace)
        .wrapping_mul(31)
        .wrapping_add(string_hash(path))
}

fn java_util(names: Vec<String>, hash: fn(&str) -> i32) -> Vec<String> {
    let mut size = 16;
    while names.len() > size * 3 / 4 {
        size *= 2;
    }
    let mut placed: Vec<(usize, String)> = names
        .into_iter()
        .map(|name| {
            let hash = hash(&name) as u32;
            ((hash ^ (hash >> 16)) as usize & (size - 1), name)
        })
        .collect();
    placed.sort_by_key(|(bucket, _)| *bucket);
    placed.into_iter().map(|(_, name)| name).collect()
}

/// `HashSet<String>`.
pub(super) fn string_set(names: Vec<String>) -> Vec<String> {
    java_util(names, string_hash)
}

/// `HashMap<Identifier, _>`.
pub(super) fn identifier_map(names: Vec<String>) -> Vec<String> {
    java_util(names, identifier_hash)
}

/// fastutil's `Object2ObjectOpenHashMap<String, _>` made with room for 16 names.
pub(super) fn open_map(names: Vec<String>, load: f32) -> Vec<String> {
    let room = |count: usize| ((count as f32 / load).ceil() as usize).next_power_of_two();
    let mut size = room(16).max(2);
    let mut slots: Vec<Option<String>> = vec![None; size];
    let place = |slots: &mut Vec<Option<String>>, name: String| {
        let mixed = (string_hash(&name) as u32).wrapping_mul(0x9E37_79B9);
        let mut at = (mixed ^ (mixed >> 16)) as usize & (slots.len() - 1);
        while slots[at].is_some() {
            at = (at + 1) & (slots.len() - 1);
        }
        slots[at] = Some(name);
    };
    for (count, name) in names.into_iter().enumerate() {
        place(&mut slots, name);
        let limit = ((size as f32 * load).ceil() as usize).min(size - 1);
        if count >= limit {
            size = room(count + 2);
            let old = std::mem::replace(&mut slots, vec![None; size]);
            for name in old.into_iter().rev().flatten() {
                place(&mut slots, name);
            }
        }
    }
    slots.into_iter().rev().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_java() {
        assert_eq!(string_hash("hello"), 99_162_322);
        assert_eq!(string_hash("minecraft:dummy"), {
            "minecraft:dummy"
                .bytes()
                .fold(0_i32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
        });
    }

    #[test]
    fn every_name_is_kept_when_the_table_grows() {
        let names: Vec<String> = (0..100).map(|i| format!("team{i}")).collect();
        for mut listed in [
            string_set(names.clone()),
            identifier_map(names.clone()),
            open_map(names.clone(), 0.5),
            open_map(names.clone(), 0.75),
        ] {
            assert_eq!(listed.len(), 100);
            listed.sort();
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(listed, sorted);
        }
    }
}
