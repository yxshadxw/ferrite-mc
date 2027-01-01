//! Where [`FworldColdStore`] keeps the compressed chunks it is not using: in RAM until they are
//! saved, and from then on in the file that holds them.
//!
//! A world used to sit in RAM whole, compressed, next to an identical copy in the page cache.
//! A saved record is now a position in the blob or the journal. The open file keeps that
//! position valid: both are only ever replaced by another file or appended to.

use std::borrow::Cow;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use xxhash_rust::xxh32::Xxh32;

use super::{
    BlobCompression, BlobError, CompressedChunkRecord, FworldColdStore, HEADER_LEN_V4,
    MAX_FWORLD_FILE_UNCOMPRESSED_BYTES, MAX_FWORLD_UNCOMPRESSED_BYTES, RECORD_HEADER_LEN_V3,
    record_header, unpack,
};

/// Whether saved records stay on disk. Windows refuses to replace an open file on some file
/// systems, which would make every rewrite of the blob fail there, so it keeps them in RAM.
pub(super) const ON_DISK: bool = cfg!(unix);

/// How much of a blob is copied at a time.
const COPY_BYTES: usize = 1024 * 1024;

const INDEX_MAGIC: &[u8; 4] = b"FIDX";
/// `records u32, xxh32 u32, records end u64, magic`.
const INDEX_TRAILER_LEN: usize = 20;

type Key = (i32, i32);

/// An open blob or journal that records point into.
#[derive(Debug)]
pub(super) struct Source {
    file: File,
    /// Length and modification time of a finished blob. Nothing of ours writes to it again.
    stamp: Option<(u64, SystemTime)>,
}

impl Source {
    pub(super) fn blob(file: File) -> std::io::Result<Arc<Self>> {
        let stamp = Some(stamp(&file)?);
        Ok(Arc::new(Self { file, stamp }))
    }

    pub(super) fn journal(file: File) -> Arc<Self> {
        Arc::new(Self { file, stamp: None })
    }

    /// Whether `file` is this same file, and not another one under its name.
    pub(super) fn same_file(&self, file: &File) -> std::io::Result<bool> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (ours, other) = (self.file.metadata()?, file.metadata()?);
            Ok((ours.dev(), ours.ino()) == (other.dev(), other.ino()))
        }
        #[cfg(not(unix))]
        {
            let _ = file;
            Ok(false)
        }
    }

    fn untouched(&self) -> std::io::Result<bool> {
        Ok(match self.stamp {
            Some(stamp_then) => stamp(&self.file)? == stamp_then,
            None => true,
        })
    }

    fn read(&self, buf: &mut [u8], offset: u64) -> Result<(), BlobError> {
        read_exact_at(&self.file, buf, offset).map_err(eof_is_truncated)
    }
}

fn stamp(file: &File) -> std::io::Result<(u64, SystemTime)> {
    let meta = file.metadata()?;
    Ok((
        meta.len(),
        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    ))
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(not(unix))]
fn read_exact_at(_: &File, _: &mut [u8], _: u64) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn eof_is_truncated(error: std::io::Error) -> BlobError {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        BlobError::Truncated
    } else {
        BlobError::Io(error)
    }
}

/// Has the disk start on what was written while the rest is still being copied. Without it all of
/// the blob waits for the final sync, which alone makes it durable.
struct EarlyWriteback<'a> {
    file: &'a mut File,
    written: u64,
    started: u64,
}

impl<'a> EarlyWriteback<'a> {
    const STEP: u64 = 8 * 1024 * 1024;

    /// `file` is empty and nobody else writes to it.
    fn new(file: &'a mut File) -> Self {
        Self {
            file,
            written: 0,
            started: 0,
        }
    }
}

impl Write for EarlyWriteback<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let count = self.file.write(buf)?;
        self.written += count as u64;
        let pending = self.written - self.started;
        if pending >= Self::STEP {
            start_writeback(self.file, self.started, pending);
            self.started = self.written;
        }
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Only a hint: a file system without it writes everything in the sync, as before.
#[cfg(target_os = "linux")]
fn start_writeback(file: &File, offset: u64, len: u64) {
    use std::os::fd::AsRawFd;
    // SAFETY: the descriptor is open for as long as `file` is borrowed, and the call takes no
    // pointers.
    unsafe {
        libc::sync_file_range(
            file.as_raw_fd(),
            offset as libc::off64_t,
            len as libc::off64_t,
            libc::SYNC_FILE_RANGE_WRITE,
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn start_writeback(_: &File, _: u64, _: u64) {}

#[derive(Debug, Clone)]
enum Payload {
    Ram(Box<[u8]>),
    /// `len` bytes at `offset`, right after the record's header.
    File {
        source: Arc<Source>,
        offset: u64,
        len: u32,
    },
}

/// One compressed chunk of a [`FworldColdStore`].
#[derive(Debug, Clone)]
pub struct ColdRecord {
    pub raw_len: u32,
    pub checksum: u32,
    payload: Payload,
}

impl From<CompressedChunkRecord> for ColdRecord {
    fn from(record: CompressedChunkRecord) -> Self {
        Self {
            raw_len: record.raw_len,
            checksum: record.checksum,
            payload: Payload::Ram(record.stored.into_boxed_slice()),
        }
    }
}

impl ColdRecord {
    pub(super) fn in_file(
        raw_len: u32,
        checksum: u32,
        source: &Arc<Source>,
        offset: u64,
        len: u32,
    ) -> Self {
        let source = Arc::clone(source);
        Self {
            raw_len,
            checksum,
            payload: Payload::File {
                source,
                offset,
                len,
            },
        }
    }

    /// Size of the compressed chunk.
    pub fn stored_len(&self) -> usize {
        match &self.payload {
            Payload::Ram(bytes) => bytes.len(),
            Payload::File { len, .. } => *len as usize,
        }
    }

    /// Bytes of it that are held in RAM.
    pub fn ram_len(&self) -> usize {
        match &self.payload {
            Payload::Ram(bytes) => bytes.len(),
            Payload::File { .. } => 0,
        }
    }

    pub(super) fn stored(&self) -> Result<Cow<'_, [u8]>, BlobError> {
        match &self.payload {
            Payload::Ram(bytes) => Ok(Cow::Borrowed(bytes)),
            Payload::File {
                source,
                offset,
                len,
            } => {
                let mut bytes = vec![0; *len as usize];
                source.read(&mut bytes, *offset)?;
                Ok(Cow::Owned(bytes))
            }
        }
    }

    pub fn decompress(
        &self,
        compression: BlobCompression,
        max_uncompressed_bytes: usize,
    ) -> Result<Vec<u8>, BlobError> {
        unpack(
            compression,
            &self.stored()?,
            self.raw_len,
            self.checksum,
            max_uncompressed_bytes,
        )
    }
}

/// Where a save put a chunk.
#[derive(Debug)]
pub(super) struct Saved {
    source: Arc<Source>,
    places: Vec<(Key, u64)>,
}

impl Saved {
    pub(super) fn new(source: Arc<Source>, places: Vec<(Key, u64)>) -> Self {
        Self { source, places }
    }
}

impl FworldColdStore {
    /// Lets go of the RAM copies of everything the last saves made durable, and of files that
    /// were replaced since. Needs the store to itself for as long as it takes to visit the saved
    /// chunks; the returned memory can be dropped without it.
    #[must_use = "drop this after releasing the store's lock"]
    pub fn release_saved(&mut self) -> Released {
        let state = self.save_state.get_mut().unwrap_or_else(|e| e.into_inner());
        let mut released = Vec::new();
        for saved in state.saved.drain(..) {
            released.reserve(saved.places.len());
            for (key, offset) in saved.places {
                // Changed again after the save: what it wrote is not this record.
                if state.unsaved.contains(&key) {
                    continue;
                }
                if let Some(record) = self.chunks.get_mut(&key) {
                    let payload = Payload::File {
                        source: Arc::clone(&saved.source),
                        offset,
                        len: record.stored_len() as u32,
                    };
                    released.push(std::mem::replace(&mut record.payload, payload));
                }
            }
        }
        Released(released)
    }

    /// Writes a finished blob to `tmp` and makes it durable. Returns where its chunks are.
    pub(super) fn write_indexed(&self, tmp: &Path) -> Result<Option<Saved>, BlobError> {
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(tmp)?;
        let places = self.encode_indexed(&mut EarlyWriteback::new(&mut file))?;
        file.sync_all()?;
        if !ON_DISK {
            return Ok(None);
        }
        Ok(Some(Saved::new(Source::blob(file)?, places)))
    }

    /// Writes this store as `FWRD` v4, followed by an index of the chunks: a copy of every
    /// record header and a trailer. Readers of v4 stop after the last record.
    pub(super) fn encode_indexed(
        &self,
        writer: &mut impl Write,
    ) -> Result<Vec<(Key, u64)>, BlobError> {
        let mut entries: Vec<(&Key, &ColdRecord)> = self.chunks.iter().collect();
        entries.sort_unstable_by_key(|&(&(x, z), _)| (z, x));
        self.check_sources(&entries)?;

        let header = self.header_v4();
        writer.write_all(&header)?;
        let mut index = Vec::with_capacity(entries.len() * RECORD_HEADER_LEN_V3);
        let mut places = Vec::with_capacity(entries.len());
        let mut offset = HEADER_LEN_V4 as u64;
        let mut out = Vec::with_capacity(COPY_BYTES + COPY_BYTES / 4);
        let mut rest = &entries[..];
        while !rest.is_empty() {
            let (run, bytes) = adjacent(rest);
            let start = out.len();
            match &run[0].1.payload {
                Payload::Ram(stored) => {
                    out.resize(start + RECORD_HEADER_LEN_V3, 0);
                    out.extend_from_slice(stored);
                }
                Payload::File {
                    source, offset: at, ..
                } => {
                    out.resize(start + bytes, 0);
                    source.read(&mut out[start..], at - RECORD_HEADER_LEN_V3 as u64)?;
                }
            }
            let mut at = start;
            for &(&key, record) in run {
                let head = record_header(
                    key,
                    record.raw_len,
                    record.stored_len() as u32,
                    record.checksum,
                );
                out[at..at + RECORD_HEADER_LEN_V3].copy_from_slice(&head);
                index.extend_from_slice(&head);
                places.push((key, offset + RECORD_HEADER_LEN_V3 as u64));
                let len = RECORD_HEADER_LEN_V3 + record.stored_len();
                at += len;
                offset += len as u64;
            }
            if out.len() >= COPY_BYTES {
                writer.write_all(&out)?;
                out.clear();
            }
            rest = &rest[run.len()..];
        }
        writer.write_all(&out)?;

        let mut trailer = [0u8; INDEX_TRAILER_LEN];
        trailer[0..4].copy_from_slice(&(entries.len() as u32).to_be_bytes());
        trailer[4..8].copy_from_slice(&index_checksum(&header, &index).to_be_bytes());
        trailer[8..16].copy_from_slice(&offset.to_be_bytes());
        trailer[16..20].copy_from_slice(INDEX_MAGIC);
        writer.write_all(&index)?;
        writer.write_all(&trailer)?;
        Ok(places)
    }

    /// Somebody may have written into the open blob, such as a copy made over a running world.
    /// What is read from it then has to prove itself before it goes into a new blob.
    fn check_sources(&self, entries: &[(&Key, &ColdRecord)]) -> Result<(), BlobError> {
        let mut last: Option<(&Arc<Source>, bool)> = None;
        for (_, record) in entries {
            let Payload::File { source, .. } = &record.payload else {
                continue;
            };
            let untouched = match last {
                Some((seen, untouched)) if Arc::ptr_eq(seen, source) => untouched,
                _ => source.untouched()?,
            };
            last = Some((source, untouched));
            if !untouched {
                record.decompress(self.compression, MAX_FWORLD_UNCOMPRESSED_BYTES)?;
            }
        }
        Ok(())
    }

    /// Opens a v4 blob by the index at its end. `None` if it has none, or a damaged one: the
    /// records themselves say the same.
    pub(super) fn open_indexed(
        file: &File,
        header: &[u8; HEADER_LEN_V4],
    ) -> Result<Option<Self>, BlobError> {
        let file_len = file.metadata()?.len();
        let count = u32::from_be_bytes(header[20..24].try_into().unwrap());
        let index_len = u64::from(count) * RECORD_HEADER_LEN_V3 as u64;
        let tail_len = index_len + INDEX_TRAILER_LEN as u64;
        let Some(end) = file_len.checked_sub(tail_len) else {
            return Ok(None);
        };
        // The trailer alone first: without one, `count` may be anything.
        let mut trailer = [0u8; INDEX_TRAILER_LEN];
        read_exact_at(file, &mut trailer, end + index_len).map_err(eof_is_truncated)?;
        if trailer[16..20] != *INDEX_MAGIC
            || trailer[0..4] != count.to_be_bytes()
            || trailer[8..16] != end.to_be_bytes()
        {
            return Ok(None);
        }
        let mut index = vec![0u8; index_len as usize];
        read_exact_at(file, &mut index, end).map_err(eof_is_truncated)?;
        if trailer[4..8] != index_checksum(header, &index).to_be_bytes() {
            return Ok(None);
        }

        let source = Source::blob(file.try_clone()?)?;
        let word =
            |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut offset = HEADER_LEN_V4 as u64;
        let mut total_raw = 0u64;
        let mut store = Self::new(
            [8, 12, 16].map(|at| word(header, at) as i32),
            BlobCompression::from_u8(header[6])?,
        );
        store.chunks.reserve(count as usize);
        for head in index.as_chunks::<RECORD_HEADER_LEN_V3>().0 {
            let (raw_len, len) = (word(head, 8), word(head, 12));
            offset += RECORD_HEADER_LEN_V3 as u64;
            total_raw += u64::from(raw_len);
            if total_raw > MAX_FWORLD_FILE_UNCOMPRESSED_BYTES as u64 {
                return Err(BlobError::PayloadTooLarge {
                    max: MAX_FWORLD_FILE_UNCOMPRESSED_BYTES,
                });
            }
            let record = ColdRecord::in_file(raw_len, word(head, 16), &source, offset, len);
            (store.chunks).insert((word(head, 0) as i32, word(head, 4) as i32), record);
            offset += u64::from(len);
        }
        Ok((offset == end).then_some(store))
    }
}

/// RAM copies that [`FworldColdStore::release_saved`] replaced.
#[derive(Debug)]
pub struct Released(Vec<Payload>);

impl Released {
    /// Bytes of compressed chunks this gives back.
    pub fn bytes(&self) -> usize {
        let ram = |payload: &Payload| match payload {
            Payload::Ram(bytes) => bytes.len(),
            Payload::File { .. } => 0,
        };
        self.0.iter().map(ram).sum()
    }
}

fn index_checksum(header: &[u8; HEADER_LEN_V4], index: &[u8]) -> u32 {
    let mut hasher = Xxh32::new(0);
    hasher.update(header);
    hasher.update(index);
    hasher.digest()
}

/// The records at the start of `entries` that follow each other in one file as well, up to
/// [`COPY_BYTES`], and their size there. A record in RAM stands alone.
fn adjacent<'a, 'b>(
    entries: &'b [(&'a Key, &'a ColdRecord)],
) -> (&'b [(&'a Key, &'a ColdRecord)], usize) {
    let mut bytes = 0usize;
    let mut next: Option<(&Arc<Source>, u64)> = None;
    let mut count = 0;
    for (_, record) in entries {
        let Payload::File {
            source,
            offset,
            len,
        } = &record.payload
        else {
            count = count.max(1);
            break;
        };
        let head = offset - RECORD_HEADER_LEN_V3 as u64;
        if let Some((file, at)) = next
            && (!Arc::ptr_eq(file, source) || at != head || bytes >= COPY_BYTES)
        {
            break;
        }
        bytes += RECORD_HEADER_LEN_V3 + *len as usize;
        next = Some((source, offset + u64::from(*len)));
        count += 1;
    }
    (&entries[..count], bytes)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::super::Fworld;
    #[cfg(unix)]
    use super::super::{SaveKind, fworld_journal_path};
    use super::*;

    const ZSTD: BlobCompression = BlobCompression::Zstd;

    fn load(path: &Path) -> FworldColdStore {
        FworldColdStore::read_file(path, ZSTD).unwrap()
    }

    fn contents(store: &FworldColdStore) -> HashMap<Key, Vec<u8>> {
        let read = |&(x, z): &Key| ((x, z), store.get_raw(x, z).unwrap().unwrap());
        store.chunks.keys().map(read).collect()
    }

    #[cfg(unix)]
    fn ram(store: &FworldColdStore) -> usize {
        store.chunks.values().map(ColdRecord::ram_len).sum()
    }

    fn noise(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    fn payload(state: &mut u64) -> Vec<u8> {
        let len = noise(state) % 2000;
        (0..len)
            .map(|i| (noise(state) % (1 + i % 200)) as u8)
            .collect()
    }

    /// Random edits, saves, releases, closes and crashes against a plain map. Every state that
    /// reaches the disk has to read back as it was saved, through the index and without it.
    #[test]
    fn a_store_on_disk_holds_what_a_store_in_ram_would() {
        for seed in 1..=8u64 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("world.fworld");
            let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut store = FworldColdStore::new([1, 64, -1], ZSTD);
            let mut now: HashMap<Key, Vec<u8>> = HashMap::new();
            let mut saved = now.clone();
            for _ in 0..100 {
                match noise(&mut rng) % 10 {
                    0..=4 => {
                        for _ in 0..noise(&mut rng) % 12 {
                            let key = (
                                (noise(&mut rng) % 9) as i32 - 4,
                                (noise(&mut rng) % 9) as i32 - 4,
                            );
                            let raw = payload(&mut rng);
                            store.insert_raw(key.0, key.1, &raw).unwrap();
                            now.insert(key, raw);
                        }
                    }
                    5 | 6 => {
                        store.save(&path).unwrap();
                        saved = now.clone();
                    }
                    7 => drop(store.release_saved()),
                    8 => {
                        store.compact(&path).unwrap();
                        saved = now.clone();
                        let whole = Fworld::read_file(&path).unwrap();
                        assert_eq!(whole.chunks, saved);
                    }
                    _ if path.exists() => {
                        store = load(&path);
                        now = saved.clone();
                    }
                    _ => {}
                }
                assert_eq!(contents(&store), now, "seed {seed}");
                if path.exists() {
                    assert_eq!(contents(&load(&path)), saved, "seed {seed}");
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn saved_chunks_leave_ram_and_later_edits_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.fworld");
        let mut store = FworldColdStore::new([0, 64, 0], ZSTD);
        for x in 0..40 {
            store.insert_raw(x, 0, &[x as u8; 4096]).unwrap();
        }
        let held = ram(&store);
        assert_eq!(store.save(&path).unwrap(), SaveKind::Rewritten);
        assert_eq!(ram(&store), held);
        assert_eq!(store.release_saved().bytes(), held);
        assert_eq!(ram(&store), 0);

        // Chunk 1 changes again between the save and the release.
        store.insert_raw(0, 0, &[100; 4096]).unwrap();
        store.insert_raw(1, 0, &[101; 4096]).unwrap();
        assert!(matches!(store.save(&path).unwrap(), SaveKind::Appended(_)));
        store.insert_raw(1, 0, &[102; 4096]).unwrap();
        drop(store.release_saved());
        assert!(ram(&store) > 0);
        assert_eq!(store.get_raw(0, 0).unwrap().unwrap()[0], 100);
        assert_eq!(store.get_raw(1, 0).unwrap().unwrap()[0], 102);

        // The files it reads from are gone from the directory, not from the store.
        store.compact(&path).unwrap();
        assert!(!fworld_journal_path(&path).exists());
        assert_eq!(store.get_raw(0, 0).unwrap().unwrap()[0], 100);
        drop(store.release_saved());
        assert_eq!(ram(&store), 0);
        assert_eq!(ram(&load(&path)), 0);
        assert_eq!(contents(&load(&path)), contents(&store));
    }

    #[test]
    fn a_missing_or_damaged_index_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.fworld");
        let mut store = FworldColdStore::new([3, 70, 9], ZSTD);
        let mut rng = 7;
        for x in 0..30 {
            store.insert_raw(x, -x, &payload(&mut rng)).unwrap();
        }
        store.write_file_atomic(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let indexed = bytes.len() - INDEX_TRAILER_LEN - 30 * RECORD_HEADER_LEN_V3;
        for cut in [indexed, indexed + 1, bytes.len() - 1, bytes.len()] {
            std::fs::write(&path, &bytes[..cut]).unwrap();
            let loaded = load(&path);
            assert_eq!(loaded.spawn, [3, 70, 9]);
            assert_eq!(contents(&loaded), contents(&store), "cut at {cut}");
        }
        for at in indexed..bytes.len() {
            let mut bytes = bytes.clone();
            bytes[at] ^= 0x10;
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(contents(&load(&path)), contents(&store), "damaged at {at}");
        }
        // Without all of its chunks it is as broken as it always was.
        std::fs::write(&path, &bytes[..indexed - 1]).unwrap();
        assert!(matches!(
            FworldColdStore::read_file(&path, ZSTD),
            Err(BlobError::Truncated)
        ));
    }

    /// Somebody copies an older world over the blob of a running server.
    #[cfg(unix)]
    #[test]
    fn a_blob_overwritten_in_place_is_never_folded_into_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world.fworld");
        let mut store = FworldColdStore::new([0, 64, 0], ZSTD);
        let mut rng = 3;
        for x in 0..30 {
            store.insert_raw(x, 0, &payload(&mut rng)).unwrap();
        }
        store.write_file_atomic(&path).unwrap();
        let mut running = load(&path);
        let mut other = FworldColdStore::new([0, 64, 0], ZSTD);
        for x in 0..30 {
            other.insert_raw(x, 0, &payload(&mut rng)).unwrap();
        }
        let mut older = Vec::new();
        other.encode_into_writer(&mut older).unwrap();
        std::fs::write(&path, &older).unwrap();

        assert!(running.get_raw(5, 0).is_err());
        running.insert_raw(5, 0, &[1; 64]).unwrap();
        assert!(running.compact(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), older);
    }
}
