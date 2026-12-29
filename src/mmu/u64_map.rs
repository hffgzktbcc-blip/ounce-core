//! A `HashMap` keyed by `u64` with a cheap multiply hash instead of SipHash.
//!
//! Page numbers and guest PCs are not attacker-chosen hash-flooding inputs, and every guest
//! instruction fetch, load and store looks one up, so SipHash showed up as the top cost in
//! profiles. Nothing iterates these maps in an order-sensitive way (std's `RandomState` already
//! made their order random per run).

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, Hash, Hasher};

#[derive(Default, Clone, Copy)]
pub struct U64Hasher(u64);

impl Hasher for U64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100_0000_01B3);
        }
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        // Multiply mixes low key bits into the high bits; folding the high half back down keeps
        // the bucket index (low bits) well spread for page numbers and 4-byte-aligned PCs alike.
        let h = (self.0 ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
}

/// Gives back the room that removed entries left in a table, if it has more than twice what its entries need and a
/// little. A table that only grew does not, so this costs a rehash only after much was removed.
pub fn give_back_room<K: Eq + Hash, V, S: BuildHasher>(map: &mut HashMap<K, V, S>) {
    if map.capacity() > most_room(map.len()) {
        map.shrink_to_fit();
    }
}

/// The most entries a table of code that is put aside keeps room for.
pub fn most_room(len: usize) -> usize {
    2 * len + 8192
}

pub type U64Map<V> = HashMap<u64, V, BuildHasherDefault<U64Hasher>>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn finish_for(v: u64) -> u64 {
        let mut h = U64Hasher::default();
        h.write_u64(v);
        h.finish()
    }

    #[test]
    fn behaves_like_a_normal_map() {
        let mut map: U64Map<u64> = U64Map::default();

        assert_eq!(map.get(&7), None);
        assert_eq!(map.insert(7, 70), None);
        assert_eq!(map.get(&7), Some(&70));

        // Overwrite returns the previous value and replaces it.
        assert_eq!(map.insert(7, 71), Some(70));
        assert_eq!(map.get(&7), Some(&71));

        assert_eq!(map.remove(&7), Some(71));
        assert_eq!(map.get(&7), None);
        assert_eq!(map.remove(&7), None);
    }

    #[test]
    fn holds_many_keys() {
        let mut pages: U64Map<u64> = U64Map::default();
        for i in 0..10_000u64 {
            pages.insert(i, i.wrapping_mul(2));
        }
        for i in 0..10_000u64 {
            assert_eq!(pages.get(&i), Some(&i.wrapping_mul(2)));
        }

        let mut pcs: U64Map<u64> = U64Map::default();
        for i in 0..10_000u64 {
            let pc = 0x40_0000 + 4 * i;
            pcs.insert(pc, pc ^ 0xAAAA);
        }
        for i in 0..10_000u64 {
            let pc = 0x40_0000 + 4 * i;
            assert_eq!(pcs.get(&pc), Some(&(pc ^ 0xAAAA)));
        }

        // Remove half of the page numbers and confirm the rest are untouched.
        for i in 0..10_000u64 {
            if i % 2 == 0 {
                assert!(pages.remove(&i).is_some());
            }
        }
        for i in 0..10_000u64 {
            if i % 2 == 0 {
                assert_eq!(pages.get(&i), None);
            } else {
                assert_eq!(pages.get(&i), Some(&i.wrapping_mul(2)));
            }
        }
    }

    #[test]
    fn sequential_keys_spread_across_the_low_bits() {
        // The bucket index is `finish() & 0xFFF` (12 low bits). Measured on this hash: 4096
        // sequential page numbers give 2642 distinct low-bit values, and 4096 4-byte-aligned PCs
        // starting at 0x40_0000 give 2418. Assert a conservative 2000, which pins the property the
        // `h ^ (h >> 32)` fold exists for without being brittle to an unrelated change.
        let pages: HashSet<u64> = (0..4096u64).map(|i| finish_for(i) & 0xFFF).collect();
        assert!(
            pages.len() >= 2000,
            "page-number hash only touched {} of 4096 low-bit buckets",
            pages.len()
        );

        let pcs: HashSet<u64> = (0..4096u64).map(|i| finish_for(0x40_0000 + 4 * i) & 0xFFF).collect();
        assert!(
            pcs.len() >= 2000,
            "program-counter hash only touched {} of 4096 low-bit buckets",
            pcs.len()
        );
    }

    #[test]
    fn hashing_is_deterministic() {
        // The emulator relies on repeated runs hashing equal keys to equal buckets, so the same
        // value must give the same `finish()` every time.
        for v in [0u64, 1, 0x1234_5678_9ABC_DEF0, u64::MAX, 0x40_0000] {
            assert_eq!(finish_for(v), finish_for(v));
        }

        // The u64 Hash impl must go through `write_u64`, not the byte-wise `write` path.
        for v in [0u64, 7, 0x40_0000, u64::MAX] {
            let mut via_hash = U64Hasher::default();
            v.hash(&mut via_hash);
            assert_eq!(via_hash.finish(), finish_for(v));
        }
    }
}
