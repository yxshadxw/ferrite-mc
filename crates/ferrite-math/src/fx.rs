use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// Canonical zero-dependency FxHash hasher shared across Ferrite crates.
#[derive(Default)]
pub struct FxHasher(u64);

impl FxHasher {
    /// Mixes in eight bytes. Bytes carry what tells keys apart anywhere (a player's UUID may
    /// differ from the next in its last bytes only), and a plain product never moves the top of
    /// the word down to the bits a table picks its bucket by, so both halves of the full product
    /// are folded together.
    #[inline]
    fn fold(&mut self, word: u64) {
        let mixed = u128::from(self.0.rotate_left(5) ^ word) * 0x517c_c1b7_2722_0a95;
        self.0 = mixed as u64 ^ (mixed >> 64) as u64;
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.fold(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.fold(u64::from_le_bytes(word));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u32(i as u32);
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    #[inline]
    fn write_u128(&mut self, i: u128) {
        self.write_u64(i as u64);
        self.write_u64((i >> 64) as u64);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

pub type FxBuildHasher = BuildHasherDefault<FxHasher>;
pub type FxMap<K, V> = HashMap<K, V, FxBuildHasher>;
pub type FxSet<K> = HashSet<K, FxBuildHasher>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;

    /// The most keys of `keys` that share one of 1,024 buckets, and how many of the 128 control
    /// tags of a hash table they use.
    fn spread(keys: impl Iterator<Item = [u8; 16]>) -> (usize, usize) {
        let mut buckets = vec![0; 1024];
        let mut tags = HashSet::new();
        for key in keys {
            let hash = FxBuildHasher::default().hash_one(key);
            buckets[(hash & 1023) as usize] += 1;
            tags.insert(hash >> 57);
        }
        (buckets.into_iter().max().unwrap(), tags.len())
    }

    #[test]
    fn sixteen_byte_keys_spread_wherever_they_differ() {
        // Counting in the last bytes, in the first bytes, and in the middle of a UUID.
        for shift in [0, 20, 60, 100, 116] {
            let keys = (0..1024_u128).map(|n| (n << shift).to_be_bytes());
            let (fullest, tags) = spread(keys);
            assert!(fullest <= 12, "shift {shift}: {fullest} keys in one bucket");
            assert!(tags >= 100, "shift {shift}: {tags} tags");
        }
    }

    #[test]
    fn strings_of_every_length_get_their_own_hash() {
        let text = "minecraft:polished_blackstone_brick_stairs";
        let hashes: HashSet<u64> = (0..=text.len())
            .map(|end| FxBuildHasher::default().hash_one(&text[..end]))
            .collect();
        assert_eq!(hashes.len(), text.len() + 1);
    }
}
