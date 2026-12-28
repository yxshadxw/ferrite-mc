//! The record in a jukebox, kept in the block entity (`RecordItem`) like vanilla.

use super::anvil::AnvilChunkSource;
use ferrite_item::{Component, ItemStack, component_ids};
use ferrite_nbt::{Compound, Tag};
use ferrite_world::BlockEntity;
use std::collections::HashMap;
use std::sync::OnceLock;

const KEY: &str = "RecordItem";

/// How long the song of a disc plays, in ticks (`JukeboxSong.lengthInTicks`).
pub fn ticks(record: &ItemStack) -> u32 {
    let seconds = song(record).and_then(|song| song.get("length_in_seconds")?.as_f64());
    // Whole seconds, so that a note rises when it starts.
    seconds.unwrap_or(180.0).ceil() as u32 * 20
}

/// The song an item plays, by id (the `minecraft:jukebox_playable` component).
fn song_name(record: &ItemStack) -> Option<String> {
    let playable = record.effective_component(component_ids::JUKEBOX_PLAYABLE)?;
    let Component::Opaque(Tag::String(song)) = playable else {
        return None;
    };
    Some(ferrite_datapack::full_id(song.as_str()))
}

/// The number clients know the song of an item by; `None` for what no jukebox plays.
pub fn song_id(record: &ItemStack) -> Option<i32> {
    let song = song_name(record)?;
    let songs = ferrite_data::registries::data_entries("jukebox_song")?;
    let at = songs.iter().position(|name| *name == song)?;
    i32::try_from(at).ok()
}

/// The registry entry of a disc's song.
fn song(record: &ItemStack) -> Option<&'static serde_json::Value> {
    static SONGS: OnceLock<HashMap<String, serde_json::Value>> = OnceLock::new();
    SONGS
        .get_or_init(|| {
            super::pack_startup::files("jukebox_song")
                .into_iter()
                .collect()
        })
        .get(&song_name(record)?)
}

/// `JukeboxBlockEntity.getComparatorOutput`: every song has its own strength.
pub fn comparator_signal(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> u8 {
    let record = source.block_entity(x, y, z).and_then(|entity| {
        let Some(Tag::Compound(stack)) = entity.data.get(KEY) else {
            return None;
        };
        ItemStack::from_nbt(stack).ok()
    });
    record
        .and_then(|record| song(&record)?.get("comparator_output")?.as_u64())
        .map_or(0, |strength| strength.min(15) as u8)
}

/// Puts a record into the jukebox at `pos`. `false` when the chunk is not loaded.
pub fn insert(source: &AnvilChunkSource, [x, y, z]: [i32; 3], record: &ItemStack) -> bool {
    let Some(type_id) =
        ferrite_data::registries::id("minecraft:block_entity_type", "minecraft:jukebox")
            .and_then(|id| u32::try_from(id).ok())
    else {
        return false;
    };
    let Ok(stack) = record.to_nbt() else {
        return false;
    };
    source
        .update_block_entity(x, y, z, |entity| {
            let entity = entity.get_or_insert_with(|| {
                let mut data = Compound::new();
                data.insert("id".into(), Tag::String("minecraft:jukebox".into()));
                data.insert("x".into(), Tag::Int(x));
                data.insert("y".into(), Tag::Int(y));
                data.insert("z".into(), Tag::Int(z));
                BlockEntity { type_id, data }
            });
            entity.data.insert(KEY.into(), Tag::Compound(stack));
            (true, ())
        })
        .is_ok()
}

/// Takes the record out of the jukebox at `pos`, leaving the block entity without one.
pub fn take(source: &AnvilChunkSource, [x, y, z]: [i32; 3]) -> Option<ItemStack> {
    source
        .update_block_entity(x, y, z, |entity| {
            let Some(entity) = entity.as_mut() else {
                return (false, None);
            };
            match entity.data.shift_remove(KEY) {
                Some(Tag::Compound(stack)) => (true, ItemStack::from_nbt(&stack).ok()),
                _ => (false, None),
            }
        })
        .ok()
        .flatten()
        .filter(|stack| !stack.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_record_goes_in_and_comes_out_once() {
        let source = AnvilChunkSource::new_memory();
        while source.get(0, 0, 0).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let disc = ItemStack::from_name("minecraft:music_disc_13").unwrap();
        assert!(take(&source, [3, 70, 3]).is_none());
        assert!(insert(&source, [3, 70, 3], &disc));
        let out = take(&source, [3, 70, 3]).expect("the record");
        assert_eq!(out.name(), Some("minecraft:music_disc_13"));
        assert!(take(&source, [3, 70, 3]).is_none());
    }
    #[test]
    fn the_song_is_the_one_the_item_names() {
        let disc = ItemStack::from_name("minecraft:music_disc_13").unwrap();
        assert_eq!(
            song_id(&disc),
            ferrite_item::wire::registry_ids::jukebox_song_id("13")
        );
        assert_eq!(ticks(&disc), 178 * 20);
        let mut stick = ItemStack::from_name("minecraft:stick").unwrap();
        assert_eq!(song_id(&stick), None);
        let cat = Component::Opaque(Tag::String("minecraft:cat".into()));
        stick
            .components
            .insert(component_ids::JUKEBOX_PLAYABLE, cat);
        assert_eq!(
            song_id(&stick),
            ferrite_item::wire::registry_ids::jukebox_song_id("cat")
        );
        assert_eq!(ticks(&stick), 185 * 20);
    }
}
