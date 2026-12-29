//! The parsers that read what a stranger sends or what lies in a world folder, one function per
//! fuzz target. A target fails on a panic, on a value that does not survive being written and
//! read again, and on memory far above the size of the input.
//!
//! `cargo +nightly fuzz run <target>` searches; `cargo test` in this folder replays the inputs
//! that once failed (`regressions/<target>/`) and those of a local search (`corpus/<target>/`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::{Arc, OnceLock};

use ferrite_protocol::{Decode, FrameDecoder};

type Target = fn(&[u8]);

/// Every target, with the memory it may use: so many bytes, and so many more per input byte.
const TARGETS: &[(&str, usize, usize, Target)] = &[
    ("play", 1 << 20, 128, play),
    ("login", 1 << 20, 128, login),
    ("frame", 32 << 20, 256, frame),
    ("nbt", 4 << 20, 256, nbt),
    ("snbt", 4 << 20, 512, snbt),
    ("item", 1 << 20, 256, item),
    ("command", 4 << 20, 1024, command),
    ("anvil", 96 << 20, 256, anvil),
    ("fworld", 32 << 20, 256, fworld),
    ("rcon", 1 << 20, 16, rcon),
    ("forwarding", 1 << 20, 256, forwarding),
];

/// The names of all targets.
pub fn targets() -> impl Iterator<Item = &'static str> {
    TARGETS.iter().map(|target| target.0)
}

/// Runs one input and panics when the target used more memory than it may.
pub fn run(name: &str, data: &[u8]) {
    let &(_, base, factor, target) = TARGETS
        .iter()
        .find(|target| target.0 == name)
        .expect("a known target");
    // What a target loads once is not the input's doing.
    prepare(name);
    USED.with(|used| used.set((0, 0)));
    target(data);
    let (_, peak) = USED.with(|used| used.get());
    let limit = base + factor * data.len();
    assert!(
        peak <= limit as isize,
        "{name}: {peak} bytes of memory for an input of {} (limit {limit})",
        data.len()
    );
}

fn prepare(name: &str) {
    match name {
        "command" => drop(black_box(tree())),
        "anvil" => drop(black_box(registry())),
        _ => {}
    }
}

/// The system allocator, counting what this thread holds and held at most.
struct Counting;

thread_local! {
    static USED: std::cell::Cell<(isize, isize)> = const { std::cell::Cell::new((0, 0)) };
}

fn count(bytes: isize) {
    let _ = USED.try_with(|used| {
        let (now, peak) = used.get();
        let now = now + bytes;
        used.set((now, peak.max(now)));
    });
}

// SAFETY: every call goes to the system allocator unchanged; the counter does not allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A packet of a playing client, its id first.
fn play(data: &[u8]) {
    let _ = black_box(ferrite_net::game::decode_play(data));
}

/// A packet before the client plays; the first byte chooses which.
fn login(data: &[u8]) {
    use ferrite_protocol::packets::{configuration as conf, handshake, login};
    let Some((&kind, mut body)) = data.split_first() else {
        return;
    };
    fn decode<T: Decode>(body: &mut &[u8]) {
        let _ = black_box(T::decode(body));
    }
    let decoders: [fn(&mut &[u8]); 10] = [
        decode::<handshake::Intention>,
        decode::<login::LoginStart>,
        decode::<login::EncryptionResponse>,
        decode::<login::CustomQueryAnswer>,
        decode::<conf::ConfigCookieResponse>,
        decode::<conf::ClientInformation>,
        decode::<conf::ServerboundKnownPacks>,
        decode::<conf::ResourcePackResponse>,
        decode::<conf::ConfigCustomClick>,
        decode::<conf::ServerboundCustomPayload>,
    ];
    decoders[usize::from(kind) % decoders.len()](&mut body);
}

/// A byte stream in pieces, plain or compressed.
fn frame(data: &[u8]) {
    let Some((&mode, stream)) = data.split_first() else {
        return;
    };
    let mut decoder = FrameDecoder::default();
    if mode & 1 != 0 {
        decoder.set_compression(Some(usize::from(mode >> 4) * 16));
    }
    if mode & 2 != 0 {
        decoder.set_max_frame(Some(4096));
    }
    let mut left = 256;
    for piece in stream.chunks(usize::from(mode >> 2) + 1) {
        decoder.feed(piece);
        loop {
            // Many tiny frames show nothing new.
            if left == 0 {
                return;
            }
            left -= 1;
            let more = if mode & 1 == 0 && mode & 4 != 0 {
                decoder.next_uncompressed_range().map(|frame| {
                    frame.is_some_and(|(start, end)| {
                        black_box(&decoder.raw_buf()[start..end]);
                        true
                    })
                })
            } else {
                match decoder.next_frame_prefix(16) {
                    Ok(prefix) => {
                        black_box(prefix.map(<[u8]>::len));
                    }
                    Err(_) => return,
                }
                decoder.next_frame_ref().map(|frame| frame.is_some())
            };
            match more {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => return,
            }
        }
    }
}

fn nbt(data: &[u8]) {
    use ferrite_nbt::binary::{self, Compression};
    let Some((&mode, data)) = data.split_first() else {
        return;
    };
    match mode % 5 {
        0 => {
            let owned = binary::read_named(data);
            let borrowed = binary::read_named_ref(data)
                .and_then(|(name, tag)| Ok((name.into_owned(), tag.to_owned()?)));
            if let Ok((name, tag)) = &owned {
                let bytes = binary::write_named(name, tag).expect("a tag that was read");
                let again = binary::read_named(&bytes).expect("a tag that was written");
                // Compared as bytes: a NaN is not equal to itself.
                assert_eq!(binary::write_named(&again.0, &again.1).unwrap(), bytes);
                if let Ok((name, tag)) = &borrowed {
                    assert_eq!(binary::write_named(name, tag).unwrap(), bytes);
                }
            }
        }
        1 => drop(black_box(binary::read_network(data))),
        2 => {
            if let Ok((_, used)) = binary::read_network_prefix(data) {
                assert!(used <= data.len());
            }
        }
        3 if data.len() < 4096 => {
            // Inflating is bounded by the size limit of NBT, not by the input.
            let _ = black_box(binary::zlib_decompress(data, 1 << 20, 0));
        }
        3 => {}
        _ => drop(black_box(binary::read_compressed(data, Compression::None))),
    }
}

fn snbt(data: &[u8]) {
    use ferrite_nbt::snbt;
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok((_, used)) = snbt::parse_prefix(text) {
        assert!(text.is_char_boundary(used));
    }
    if let Ok(tag) = snbt::parse(text) {
        let written = snbt::format(&tag);
        let again = snbt::parse(&written)
            .unwrap_or_else(|error| panic!("{written:?} was written and is refused: {error}"));
        assert_eq!(snbt::format(&again), written);
    }
}

fn item(data: &[u8]) {
    use ferrite_item::{HashedSlot, ItemStack};
    let Some((&mode, data)) = data.split_first() else {
        return;
    };
    let decoded = match mode % 3 {
        0 => ItemStack::decode_network_prefix(data),
        1 => ItemStack::decode_untrusted_prefix(data),
        _ => {
            if let Ok(Some(slot)) = HashedSlot::decode_network(data) {
                let bytes = slot.encode_network().expect("a slot that was read");
                assert_eq!(HashedSlot::decode_network(&bytes).unwrap(), Some(slot));
            }
            return;
        }
    };
    if let Ok((stack, used)) = decoded {
        assert!(used <= data.len());
        if let Ok(bytes) = stack.encode_network() {
            ItemStack::decode_network(&bytes).expect("a stack that was written");
        }
    }
}

#[derive(Clone)]
struct Anyone;
impl ferrite_command::vanilla::PermissionSource for Anyone {
    fn has_permission(&self, _: ferrite_command::vanilla::PermissionLevel) -> bool {
        true
    }
}

fn generated() -> std::path::PathBuf {
    ferrite_protocol::vanilla_generated_dir(Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))))
}

fn tree() -> Arc<ferrite_command::CommandDispatcher<Anyone>> {
    static TREE: OnceLock<Arc<ferrite_command::CommandDispatcher<Anyone>>> = OnceLock::new();
    TREE.get_or_init(|| {
        let json = std::fs::read_to_string(generated().join("reports/commands.json"))
            .expect("the generated reports (cargo run -p ferrite-fetch)");
        let mut tree = ferrite_command::CommandDispatcher::new();
        tree.load_vanilla_json(&json, Default::default())
            .expect("vanilla's command report");
        Arc::new(tree)
    })
    .clone()
}

/// A command line of a player who may use every command, and its completion at some place.
fn command(data: &[u8]) {
    let Some((&at, data)) = data.split_first() else {
        return;
    };
    let Ok(line) = std::str::from_utf8(data) else {
        return;
    };
    let tree = tree();
    let parsed = tree.parse(line, Anyone);
    let _ = black_box(tree.execute_parsed(&parsed));
    let _ = black_box(tree.completion_suggestions(&parsed, usize::from(at)));
    let _ = black_box(tree.suggest(line, Anyone));
}

fn registry() -> &'static ferrite_world::RuntimeRegistry {
    static REGISTRY: OnceLock<ferrite_world::RuntimeRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        ferrite_world::RuntimeRegistry::load(generated())
            .expect("the generated reports (cargo run -p ferrite-fetch)")
    })
}

fn scratch() -> std::path::PathBuf {
    thread_local! {
        static DIR: tempfile::TempDir = {
            let memory = std::path::Path::new("/dev/shm");
            if memory.is_dir() { tempfile::tempdir_in(memory) } else { tempfile::tempdir() }
                .expect("a scratch folder")
        };
    }
    DIR.with(|dir| dir.path().to_owned())
}

/// The NBT of a chunk, or a region file with its header and sectors.
fn anvil(data: &[u8]) {
    let Some((&mode, data)) = data.split_first() else {
        return;
    };
    match mode % 3 {
        0 => {
            let _ = black_box(ferrite_world::chunk_from_nbt_bytes(
                data,
                -64,
                384,
                registry(),
            ));
        }
        1 => {
            let _ = black_box(ferrite_world::chunk_and_light_from_nbt_bytes(
                data,
                -64,
                384,
                26,
                registry(),
            ));
        }
        _ => {
            // The first 5 bytes are the place and length of chunk 0; the rest lies behind the
            // two header sectors.
            let Some((place, rest)) = data.split_at_checked(4) else {
                return;
            };
            let mut file = vec![0; 8192];
            file[..4].copy_from_slice(place);
            file.extend_from_slice(rest);
            let path = scratch().join("r.0.0.mca");
            std::fs::write(&path, &file).expect("the scratch folder is writable");
            if let Ok(region) = ferrite_world::RegionFile::open(&path, 0, 0) {
                let _ = black_box(region.read_chunk(0, 0));
                let _ = black_box(region.read_chunk(31, 31));
            }
        }
    }
}

fn fworld(data: &[u8]) {
    let _ = black_box(ferrite_world::Fworld::decode_from_bytes_with_limit(
        data,
        1 << 20,
    ));
}

fn rcon(data: &[u8]) {
    if let Some((id, kind, body)) = ferrite_net::rcon::parse_payload(data) {
        black_box((id, kind, body));
    }
}

/// What a proxy says about the player it sends, in the three ways there are.
fn forwarding(data: &[u8]) {
    use hmac::Mac;
    let Some((&mode, data)) = data.split_first() else {
        return;
    };
    match mode % 3 {
        0 => {
            // Signed here: a stranger cannot get past the signature, a broken proxy can.
            let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(b"secret").unwrap();
            mac.update(data);
            let mut payload = mac.finalize().into_bytes().to_vec();
            payload.extend_from_slice(data);
            let _ = black_box(ferrite_net::forwarding::parse_velocity_payload(
                b"secret", &payload,
            ));
            let _ = black_box(ferrite_net::forwarding::parse_velocity_payload(
                b"secret", data,
            ));
        }
        1 => {
            if let Ok(host) = std::str::from_utf8(data) {
                let _ = black_box(ferrite_net::forwarding::parse_legacy_host(host));
            }
        }
        _ => {
            let peer = "127.0.0.1:1".parse().unwrap();
            let mut stream = data;
            let mut read = std::pin::pin!(ferrite_net::proxy_protocol::read_proxy_header(
                &mut stream,
                peer
            ));
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            // A slice never has to be waited for.
            assert!(read.as_mut().poll(&mut context).is_ready());
        }
    }
}

/// Valid inputs that a search would hardly find by itself: a chunk with some blocks, by itself,
/// in a region file and in `.fworld` files.
pub fn seeds() -> Vec<(&'static str, String, Vec<u8>)> {
    use ferrite_world::BlockStateRegistry;
    let registry = registry();
    let biome = registry.biome_id("minecraft:plains").expect("a biome");
    let mut chunk = ferrite_world::Chunk::new(
        -64,
        384,
        0,
        biome,
        registry.block_bits(),
        registry.biome_bits(),
    )
    .expect("a chunk of the overworld");
    for index in 0..600u32 {
        let (x, z) = ((index % 16) as u8, (index / 16 % 16) as u8);
        let at = -64 + (index / 7) as i32;
        chunk
            .set_block(x, at, z, 1 + index % 40, registry)
            .expect("a block of the chunk");
    }
    let mut nbt = Vec::new();
    let light = ferrite_world::LightData::default();
    ferrite_world::chunk_to_nbt_bytes(&chunk, registry, (0, 0), &light, -5, &mut nbt)
        .expect("a chunk that can be written");

    let mut seeds = Vec::new();
    for (mode, target) in [(0, "anvil"), (1, "anvil"), (0, "nbt")] {
        let input = [&[mode], nbt.as_slice()].concat();
        seeds.push((target, format!("chunk-{mode}"), input));
    }
    let packed = ferrite_nbt::binary::zlib_compress(&nbt).expect("a chunk that can be packed");
    let mut sector = (packed.len() as u32 + 1).to_be_bytes().to_vec();
    sector.push(2);
    sector.extend_from_slice(&packed);
    let sectors = sector.len().div_ceil(4096);
    sector.resize(sectors * 4096, 0);
    let region = [&[2, 0, 0, 2, sectors as u8], sector.as_slice()].concat();
    seeds.push(("anvil", "region".to_owned(), region));

    let mut world = ferrite_world::Fworld::new([0, 64, 0]);
    world.chunks.insert((0, 0), nbt.clone());
    world.chunks.insert((-3, 31), nbt);
    use ferrite_world::BlobCompression::{Gzip, Lz4, None, Zlib, Zstd};
    for compression in [None, Lz4, Zlib, Gzip, Zstd] {
        let bytes = world.encode_to_bytes(compression).expect("a small world");
        seeds.push(("fworld", format!("{compression:?}"), bytes));
    }
    seeds
}
