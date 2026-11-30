//! A `HashMap` keyed by `u64` with a cheap multiply hash instead of SipHash.
//!
//! Page numbers and guest PCs are not attacker-chosen hash-flooding inputs, and every guest
//! instruction fetch, load and store looks one up, so SipHash showed up as the top cost in
//! profiles. Nothing iterates these maps in an order-sensitive way (std's `RandomState` already
//! made their order random per run).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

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

pub type U64Map<V> = HashMap<u64, V, BuildHasherDefault<U64Hasher>>;
