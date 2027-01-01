//! Incremental saving for [`FworldColdStore`].
//!
//! Rewriting the whole blob for every autosave costs time and disk writes in proportion to the
//! world, however little changed. [`FworldColdStore::save`] appends the changed chunks to
//! `<blob>.journal` instead and rewrites the blob only once the journal has grown large, or in
//! [`FworldColdStore::compact`]. The blob keeps its format.
//!
//! Journal (`FWJL` v1, big-endian): a 24-byte header `magic, version u16, compression u8, 0u8,
//! base chunk count u32, base raw length u64, base digest u32`, then one batch per save:
//! `body_len u32, xxh32(body) u32, body`, where `body` is a run of
//! `[x: i32, z: i32, raw_len: u32, stored_len: u32, xxh32: u32, payload]` records.
//!
//! What a crash can leave behind:
//! - A half-written batch at the end fails its length or checksum, and is dropped on load.
//! - A journal next to a blob it was not written for (the crash came between the rewrite of the
//!   blob and the removal of the journal, or somebody put an older blob back) names another base
//!   in its header, and is ignored.

use std::collections::HashSet;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use xxhash_rust::xxh32::{Xxh32, xxh32};

use super::record::{self, ColdRecord, Saved, Source};
use super::{
    BlobCompression, BlobError, CompressedChunkRecord, FworldColdStore,
    MAX_FWORLD_UNCOMPRESSED_BYTES, RECORD_HEADER_LEN_V3, record_header, unpack,
};

const MAGIC: &[u8; 4] = b"FWJL";
const VERSION: u16 = 1;
const HEADER_LEN: usize = 24;
const BATCH_HEADER_LEN: usize = 8;
/// The journal may grow to a quarter of the blob, and to this much for small worlds, before the
/// blob is rewritten.
const MIN_COMPACT_BYTES: u64 = 32 * 1024 * 1024;

/// The journal that belongs to the blob at `path`: `world.fworld` -> `world.fworld.journal`.
pub fn fworld_journal_path(path: impl AsRef<Path>) -> PathBuf {
    let mut name = path.as_ref().as_os_str().to_os_string();
    name.push(".journal");
    PathBuf::from(name)
}

/// Which blob a journal continues. Computed from the chunk checksums, so it does not depend on
/// the compression the records happen to be held in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BaseId {
    spawn: [i32; 3],
    count: u32,
    raw_len: u64,
    digest: u32,
}

impl BaseId {
    fn of(store: &FworldColdStore) -> Self {
        let mut entries: Vec<_> = store.chunks.iter().collect();
        entries.sort_unstable_by_key(|&(&key, _)| key);
        let mut hasher = Xxh32::new(0);
        for axis in store.spawn {
            hasher.update(&axis.to_be_bytes());
        }
        let mut raw_len = 0u64;
        for (&(x, z), record) in entries {
            for word in [x as u32, z as u32, record.raw_len, record.checksum] {
                hasher.update(&word.to_be_bytes());
            }
            raw_len += u64::from(record.raw_len);
        }
        Self {
            spawn: store.spawn,
            count: store.chunks.len() as u32,
            raw_len,
            digest: hasher.digest(),
        }
    }

    fn header(&self, compression: BlobCompression) -> [u8; HEADER_LEN] {
        let mut header = [0u8; HEADER_LEN];
        header[0..4].copy_from_slice(MAGIC);
        header[4..6].copy_from_slice(&VERSION.to_be_bytes());
        header[6] = compression as u8;
        header[8..12].copy_from_slice(&self.count.to_be_bytes());
        header[12..20].copy_from_slice(&self.raw_len.to_be_bytes());
        header[20..24].copy_from_slice(&self.digest.to_be_bytes());
        header
    }
}

/// What of a store is already on disk.
#[derive(Debug, Default)]
pub(super) struct SaveState {
    /// Chunks changed since they were last written.
    pub(super) unsaved: HashSet<(i32, i32)>,
    /// The blob on disk that saves can be appended for. `None` until the store was read from or
    /// written to one, and after reading a journal in another compression than the store's.
    base: Option<BaseId>,
    /// Bytes of the journal that hold good data; `0` means there is no journal.
    journal_len: u64,
    /// The journal that is being appended to, as the records in it refer to it.
    journal: Option<Arc<Source>>,
    /// Saves whose chunks are still in RAM; see [`FworldColdStore::release_saved`].
    pub(super) saved: Vec<Saved>,
}

/// What [`FworldColdStore::save`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveKind {
    /// Nothing had changed.
    Unchanged,
    /// The changed chunks were added to the journal, this many bytes.
    Appended(u64),
    /// The whole blob was rewritten and the journal removed.
    Rewritten,
}

impl FworldColdStore {
    /// Makes the changes since the last save durable at `path`. `path` must be the blob this
    /// store was read from, or one it is the first to write.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<SaveKind, BlobError> {
        let path = path.as_ref();
        let mut state = self.save_state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(base) = state.base else {
            return self.rewrite(path, &mut state);
        };
        if base.spawn != self.spawn || !path.exists() {
            return self.rewrite(path, &mut state);
        }
        if state.unsaved.is_empty() {
            return Ok(SaveKind::Unchanged);
        }
        let records: Vec<_> = state
            .unsaved
            .iter()
            .filter_map(|key| self.chunks.get(key).map(|record| (*key, record)))
            .collect();
        let body_len: usize = records
            .iter()
            .map(|(_, record)| RECORD_HEADER_LEN_V3 + record.stored_len())
            .sum();
        let blob_len = std::fs::metadata(path)?.len();
        let grown = state.journal_len + (BATCH_HEADER_LEN + body_len) as u64;
        if grown > (blob_len / 4).max(MIN_COMPACT_BYTES) {
            return self.rewrite(path, &mut state);
        }

        let mut batch = Vec::with_capacity(BATCH_HEADER_LEN + body_len);
        batch.extend_from_slice(&[0; BATCH_HEADER_LEN]);
        let mut places = Vec::with_capacity(records.len());
        for (key, record) in &records {
            let stored = record.stored()?;
            batch.extend_from_slice(&record_header(
                *key,
                record.raw_len,
                stored.len() as u32,
                record.checksum,
            ));
            places.push((*key, batch.len() as u64));
            batch.extend_from_slice(&stored);
        }
        let checksum = xxh32(&batch[BATCH_HEADER_LEN..], 0);
        batch[0..4].copy_from_slice(&(body_len as u32).to_be_bytes());
        batch[4..8].copy_from_slice(&checksum.to_be_bytes());

        let journal = fworld_journal_path(path);
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&journal)?;
        let start = state.journal_len;
        // Drops the tail of a write that never finished, or a journal of another blob.
        file.set_len(start)?;
        file.seek(SeekFrom::Start(start))?;
        let mut written = batch.len() as u64;
        if start == 0 {
            file.write_all(&base.header(self.compression))?;
            written += HEADER_LEN as u64;
        }
        file.write_all(&batch)?;
        file.sync_all()?;
        if start == 0 {
            sync_parent(path)?;
        }
        state.journal_len += written;
        state.unsaved.clear();
        if record::ON_DISK {
            let first = state.journal_len - batch.len() as u64;
            for (_, place) in &mut places {
                *place += first;
            }
            // One open file for all of its records, unless somebody put another in its place.
            let source = match &state.journal {
                Some(source) if start != 0 && source.same_file(&file)? => Arc::clone(source),
                _ => Source::journal(file),
            };
            state.journal = Some(Arc::clone(&source));
            state.saved.push(Saved::new(source, places));
        }
        Ok(SaveKind::Appended(written))
    }

    /// Folds the journal and every unsaved change into the blob, so that the blob alone holds
    /// the world. Used when the world closes: tools and older versions read only the blob.
    pub fn compact(&self, path: impl AsRef<Path>) -> Result<SaveKind, BlobError> {
        let path = path.as_ref();
        let mut state = self.save_state.lock().unwrap_or_else(|e| e.into_inner());
        if state.base.is_some_and(|base| base.spawn == self.spawn)
            && state.journal_len == 0
            && state.unsaved.is_empty()
            && path.exists()
        {
            return Ok(SaveKind::Unchanged);
        }
        self.rewrite(path, &mut state)
    }

    fn rewrite(&self, path: &Path, state: &mut SaveState) -> Result<SaveKind, BlobError> {
        let saved = self.replace_blob(path)?;
        // A rename has happened. Until both directory sync and journal cleanup
        // succeed, retry a full rewrite rather than append against a stale base.
        state.base = None;
        sync_parent(path)?;
        match std::fs::remove_file(fworld_journal_path(path)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        state.base = Some(BaseId::of(self));
        state.journal_len = 0;
        state.journal = None;
        state.unsaved.clear();
        // The new blob holds every chunk, so what earlier saves wrote no longer matters.
        state.saved.clear();
        state.saved.extend(saved);
        Ok(SaveKind::Rewritten)
    }

    /// Applies the journal read next to the blob this store was just loaded from.
    pub(super) fn replay(
        &mut self,
        journal: Option<(std::fs::File, Vec<u8>)>,
    ) -> Result<(), BlobError> {
        let base = BaseId::of(self);
        let mut good = 0usize;
        let mut source = None;
        // A journal holds records of one compression, the one its header names.
        let mut continues = true;
        if let Some((file, data)) = journal
            && data.len() >= HEADER_LEN
        {
            let mut expected = base.header(self.compression);
            // Neither says which blob this is: the compression and a reserved byte.
            expected[6..8].copy_from_slice(&data[6..8]);
            if data[..HEADER_LEN] == expected {
                let compression = BlobCompression::from_u8(data[6])?;
                continues = compression == self.compression;
                good = HEADER_LEN;
                source = (record::ON_DISK && continues).then(|| Source::journal(file));
                while let Some(records) = next_batch(&data[good..]) {
                    let at = (good + BATCH_HEADER_LEN) as u64;
                    good += BATCH_HEADER_LEN + records.len();
                    self.apply(records, compression, source.as_ref().map(|file| (file, at)))?;
                }
                if good < data.len() {
                    tracing::warn!(
                        dropped = data.len() - good,
                        "the .fworld journal ends in an unfinished save"
                    );
                }
            } else {
                tracing::warn!("ignoring a .fworld journal written for another blob");
            }
        }
        let state = self.save_state.get_mut().unwrap_or_else(|e| e.into_inner());
        // Without a base the next save rewrites the blob, which ends the old journal.
        state.base = continues.then_some(base);
        state.journal_len = good as u64;
        state.journal = source;
        state.unsaved.clear();
        Ok(())
    }

    /// `source` is the file `body` is in and where, if its records can stay there.
    fn apply(
        &mut self,
        body: &[u8],
        compression: BlobCompression,
        source: Option<(&Arc<Source>, u64)>,
    ) -> Result<(), BlobError> {
        let end = body.len();
        let mut body = body;
        while !body.is_empty() {
            let (header, rest) = body
                .split_at_checked(RECORD_HEADER_LEN_V3)
                .ok_or(BlobError::Truncated)?;
            let word = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap());
            let (stored, rest) = rest
                .split_at_checked(word(12) as usize)
                .ok_or(BlobError::Truncated)?;
            let key = (word(0) as i32, word(4) as i32);
            let (raw_len, checksum) = (word(8), word(16));
            if let Some((file, at)) = source {
                let offset = at + (end - rest.len() - stored.len()) as u64;
                let record =
                    ColdRecord::in_file(raw_len, checksum, file, offset, stored.len() as u32);
                self.chunks.insert(key, record);
            } else if compression == self.compression {
                let record = CompressedChunkRecord {
                    raw_len,
                    checksum,
                    stored: stored.to_vec(),
                };
                self.chunks.insert(key, record.into());
            } else {
                let limit = MAX_FWORLD_UNCOMPRESSED_BYTES;
                let raw = unpack(compression, stored, raw_len, checksum, limit)?;
                self.insert_raw(key.0, key.1, &raw)?;
            }
            body = rest;
        }
        Ok(())
    }
}

/// The records of the batch at the start of `data`, if it was written in full.
fn next_batch(data: &[u8]) -> Option<&[u8]> {
    let (header, rest) = data.split_at_checked(BATCH_HEADER_LEN)?;
    let len = u32::from_be_bytes(header[0..4].try_into().unwrap()) as usize;
    let checksum = u32::from_be_bytes(header[4..8].try_into().unwrap());
    let body = rest.get(..len)?;
    (len > 0 && xxh32(body, 0) == checksum).then_some(body)
}

#[cfg(unix)]
fn directory_sync_unsupported(error: &std::io::Error) -> bool {
    // ENOTSUP and EOPNOTSUPP are aliases on some platforms.
    error.raw_os_error().is_some_and(|code| {
        [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS].contains(&code)
    })
}

/// Makes a rename or a new file in `path`'s directory durable. Windows cannot open a directory
/// for this and journals its metadata itself.
fn sync_parent(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if let Err(error) = std::fs::File::open(parent)?.sync_all() {
            if !directory_sync_unsupported(&error) {
                return Err(error);
            }
            tracing::warn!(%error, directory = %parent.display(), "directory sync unsupported");
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn only_unsupported_directory_sync_errors_are_tolerated() {
        for code in [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS] {
            assert!(directory_sync_unsupported(
                &std::io::Error::from_raw_os_error(code)
            ));
        }
        for code in [libc::EIO, libc::ENOSPC, libc::EACCES, libc::EROFS] {
            assert!(!directory_sync_unsupported(
                &std::io::Error::from_raw_os_error(code)
            ));
        }
        assert!(!directory_sync_unsupported(&std::io::Error::other(
            "sync failed"
        )));
    }

    fn chunk(store: &mut FworldColdStore, x: i32, value: u8) {
        store.insert_raw(x, 0, &vec![value; 4096]).unwrap();
    }

    fn value(store: &FworldColdStore, x: i32) -> Option<u8> {
        store.get_raw(x, 0).unwrap().map(|raw| raw[0])
    }

    fn load(path: &Path) -> FworldColdStore {
        FworldColdStore::read_file(path, BlobCompression::Lz4).unwrap()
    }

    /// A blob holding chunks 0 and 1 with value 1, then a journal with two saves on top:
    /// chunk 0 becomes 2, then chunk 1 becomes 3 and chunk 2 appears.
    fn journalled(dir: &Path) -> (PathBuf, FworldColdStore) {
        let path = dir.join("world.fworld");
        let mut store = FworldColdStore::new([0, 64, 0], BlobCompression::Lz4);
        chunk(&mut store, 0, 1);
        chunk(&mut store, 1, 1);
        assert_eq!(store.save(&path).unwrap(), SaveKind::Rewritten);
        chunk(&mut store, 0, 2);
        assert!(matches!(store.save(&path).unwrap(), SaveKind::Appended(_)));
        chunk(&mut store, 1, 3);
        chunk(&mut store, 2, 3);
        assert!(matches!(store.save(&path).unwrap(), SaveKind::Appended(_)));
        assert_eq!(store.save(&path).unwrap(), SaveKind::Unchanged);
        (path, store)
    }

    #[test]
    fn a_save_appends_only_what_changed_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.fworld");
        let mut store = FworldColdStore::new([0, 64, 0], BlobCompression::None);
        for x in 0..50 {
            chunk(&mut store, x, 1);
        }
        store.save(&path).unwrap();
        let blob = std::fs::read(&path).unwrap();
        chunk(&mut store, 7, 9);
        let written = (HEADER_LEN + BATCH_HEADER_LEN + RECORD_HEADER_LEN_V3 + 4096) as u64;
        assert_eq!(store.save(&path).unwrap(), SaveKind::Appended(written));
        assert_eq!(std::fs::read(&path).unwrap(), blob);
        // Read in another compression than it was written in.
        let loaded = load(&path);
        assert_eq!(value(&loaded, 7), Some(9));
        assert_eq!(value(&loaded, 8), Some(1));
    }

    #[test]
    fn a_save_cut_short_keeps_the_saves_before_it_and_later_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = journalled(dir.path());
        let journal = fworld_journal_path(&path);
        let full = std::fs::read(&journal).unwrap();
        for cut in [full.len() - 1, full.len() - 20] {
            std::fs::write(&journal, &full[..cut]).unwrap();
            let mut loaded = load(&path);
            // Nothing of the second save shows, all of the first.
            assert_eq!(value(&loaded, 0), Some(2));
            assert_eq!(value(&loaded, 1), Some(1));
            assert_eq!(value(&loaded, 2), None);
            chunk(&mut loaded, 3, 4);
            loaded.save(&path).unwrap();
            let again = load(&path);
            assert_eq!(value(&again, 0), Some(2));
            assert_eq!(value(&again, 3), Some(4));
        }
        // Less than a header: as if there were no journal.
        std::fs::write(&journal, &full[..HEADER_LEN - 1]).unwrap();
        assert_eq!(value(&load(&path), 0), Some(1));
    }

    #[test]
    fn a_damaged_batch_ends_the_journal() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = journalled(dir.path());
        let journal = fworld_journal_path(&path);
        let mut data = std::fs::read(&journal).unwrap();
        *data.last_mut().unwrap() ^= 0xff;
        std::fs::write(&journal, data).unwrap();
        let loaded = load(&path);
        assert_eq!(value(&loaded, 0), Some(2));
        assert_eq!(value(&loaded, 2), None);
    }

    #[test]
    fn a_journal_left_behind_by_a_rewrite_or_a_restored_blob_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut store) = journalled(dir.path());
        let journal = fworld_journal_path(&path);
        let old = std::fs::read(&journal).unwrap();
        chunk(&mut store, 0, 5);
        assert_eq!(store.compact(&path).unwrap(), SaveKind::Rewritten);
        assert!(!journal.exists());
        assert_eq!(store.compact(&path).unwrap(), SaveKind::Unchanged);
        // The crash came after the new blob and before the journal was removed.
        std::fs::write(&journal, old).unwrap();
        let mut loaded = load(&path);
        assert_eq!(value(&loaded, 0), Some(5));
        chunk(&mut loaded, 1, 6);
        loaded.save(&path).unwrap();
        let again = load(&path);
        assert_eq!(value(&again, 0), Some(5));
        assert_eq!(value(&again, 1), Some(6));
    }

    #[test]
    fn a_large_journal_is_folded_into_the_blob() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.fworld");
        let mut store = FworldColdStore::new([0, 64, 0], BlobCompression::None);
        chunk(&mut store, 0, 1);
        store.save(&path).unwrap();
        store
            .insert_raw(1, 0, &vec![2; MIN_COMPACT_BYTES as usize])
            .unwrap();
        assert_eq!(store.save(&path).unwrap(), SaveKind::Rewritten);
        assert!(!fworld_journal_path(&path).exists());
    }

    /// Regression: after a crash and a change of the configured compression, saves were added
    /// to a journal whose header names the old one, and the world no longer opened.
    #[test]
    fn a_journal_in_another_compression_is_not_continued() {
        use BlobCompression::{Lz4, Zstd};
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = journalled(dir.path());
        let mut changed = FworldColdStore::read_file(&path, Zstd).unwrap();
        chunk(&mut changed, 5, 7);
        assert_eq!(changed.save(&path).unwrap(), SaveKind::Rewritten);
        chunk(&mut changed, 6, 8);
        assert!(matches!(
            changed.save(&path).unwrap(),
            SaveKind::Appended(_)
        ));
        for compression in [Zstd, Lz4] {
            let loaded = FworldColdStore::read_file(&path, compression).unwrap();
            for (x, expected) in [(0, 2), (1, 3), (2, 3), (5, 7), (6, 8)] {
                assert_eq!(value(&loaded, x), Some(expected), "chunk {x}");
            }
        }
    }

    /// The header reaches the disk with the first save. A crash can leave anything in it.
    #[test]
    fn a_damaged_journal_header_does_not_keep_the_world_closed() {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = journalled(dir.path());
        std::fs::write(fworld_journal_path(&path), [0xff; 64]).unwrap();
        assert_eq!(value(&load(&path), 0), Some(1));
    }

    #[test]
    fn prepared_records_survive_a_failed_append_and_a_torn_tail() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut store) = journalled(dir.path());
        let journal = fworld_journal_path(&path);
        let good = std::fs::read(&journal).unwrap();
        let record = CompressedChunkRecord::compress(&[9; 4096], store.compression).unwrap();
        store.store_record((0, 0), record);
        std::fs::remove_file(&journal).unwrap();
        std::fs::create_dir(&journal).unwrap();
        assert!(store.save(&path).is_err());
        std::fs::remove_dir(&journal).unwrap();
        std::fs::write(&journal, &good).unwrap();
        assert!(matches!(store.save(&path).unwrap(), SaveKind::Appended(_)));
        let bytes = std::fs::read(&journal).unwrap();
        assert_eq!(value(&load(&path), 0), Some(9));
        for cut in good.len()..bytes.len() {
            std::fs::write(&journal, &bytes[..cut]).unwrap();
            assert_eq!(value(&load(&path), 0), Some(2));
        }
    }

    #[test]
    fn failed_journal_cleanup_forces_a_retry_even_without_new_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut store) = journalled(dir.path());
        let journal = fworld_journal_path(&path);
        let stale = std::fs::read(&journal).unwrap();
        std::fs::remove_file(&journal).unwrap();
        std::fs::create_dir(&journal).unwrap();
        chunk(&mut store, 0, 8);
        assert!(store.compact(&path).is_err());
        std::fs::remove_dir(&journal).unwrap();
        std::fs::write(&journal, &stale[..stale.len() - 1]).unwrap();
        assert_eq!(value(&load(&path), 0), Some(8));
        assert_eq!(store.save(&path).unwrap(), SaveKind::Rewritten);
        assert!(!journal.exists());
        assert_eq!(value(&load(&path), 0), Some(8));
    }
}
