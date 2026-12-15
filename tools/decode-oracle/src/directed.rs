//! Encoding-directed sweep: every word of a fixed opcode template's field space.
//!
//! The random sweep samples 2^32 words, and one instruction class is a few hundred words wide. A
//! class rejected wholesale - a missing 64-bit form, say - is therefore invisible to it: 100,000
//! random words land in the data-processing (1 source) group with probability below 1 in 4,000.
//! These classes vary the register fields of one template instead, so every encoding is compared.

use crate::report::Stats;

pub struct Class {
    /// Stable name, used in the report and in the CI log.
    pub name: &'static str,
    /// The encoding with every varied field zeroed.
    base: u32,
    /// (shift, width) of each field that is enumerated over all of its values.
    fields: &'static [(u32, u32)],
}

/// `Rd` [4:0] and `Rn` [9:5]: the two register fields of the data-processing (1 source) group.
const REGS: &[(u32, u32)] = &[(0, 5), (5, 5)];

/// Data-processing (1 source) at both widths: `RBIT`, `REV16`, `REV32`, `REV`, `CLZ`, `CLS`.
///
/// Every class here is implemented, so the directed sweep fails on any word the oracle accepts and
/// ounce-core rejects. A class ounce-core does not implement must not be added: it belongs in
/// `known_gaps.json` with the random sweep, which caps it per mnemonic.
pub const CLASSES: &[Class] = &[
    Class { name: "rbit.32", base: 0x5ac0_0000, fields: REGS },
    Class { name: "rbit.64", base: 0xdac0_0000, fields: REGS },
    Class { name: "rev16.32", base: 0x5ac0_0400, fields: REGS },
    Class { name: "rev16.64", base: 0xdac0_0400, fields: REGS },
    Class { name: "rev.32", base: 0x5ac0_0800, fields: REGS },
    Class { name: "rev32.64", base: 0xdac0_0800, fields: REGS },
    Class { name: "rev.64", base: 0xdac0_0c00, fields: REGS },
    Class { name: "clz.32", base: 0x5ac0_1000, fields: REGS },
    Class { name: "clz.64", base: 0xdac0_1000, fields: REGS },
    Class { name: "cls.32", base: 0x5ac0_1400, fields: REGS },
    Class { name: "cls.64", base: 0xdac0_1400, fields: REGS },
];

impl Class {
    /// Number of words the class enumerates: the product of its field widths.
    pub fn len(&self) -> usize {
        self.fields.iter().map(|&(_, w)| 1usize << w).product()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The `i`th word of the class, counting the last field fastest.
    pub fn word(&self, mut i: usize) -> u32 {
        let mut w = self.base;
        for &(shift, width) in self.fields {
            let n = 1usize << width;
            w |= ((i % n) as u32) << shift;
            i /= n;
        }
        w
    }

    pub fn words(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.len()).map(move |i| self.word(i))
    }
}

/// Compare every word of every class in [`CLASSES`], one `Stats` per class.
pub fn sweep() -> Vec<(&'static str, Stats)> {
    CLASSES
        .iter()
        .map(|c| {
            let mut s = Stats::default();
            for w in c.words() {
                s.add(w, c.name);
            }
            (c.name, s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_register_pair_is_covered_once() {
        for c in CLASSES {
            assert_eq!(c.len(), 1024, "{}", c.name);
            let mut seen = std::collections::BTreeSet::new();
            for w in c.words() {
                assert!(seen.insert(w), "{} repeats 0x{w:08x}", c.name);
            }
            assert_eq!(seen.len(), c.len(), "{}", c.name);
        }
    }

    #[test]
    fn implemented_classes_have_no_gap() {
        for (name, s) in sweep() {
            assert_eq!(s.gaps(), 0, "{name} rejects {} valid words the oracle accepts", s.gaps());
            assert!(!s.failed(), "{name} failed");
        }
    }

    /// Negative control: the same sweep pointed at a class ounce-core does not implement (CSSC
    /// `CTZ`, FEAT_CSSC) must report a gap for every word. If it ever reports zero, the directed
    /// sweep cannot see a wrong rejection at all, and `implemented_classes_have_no_gap` is worthless.
    #[test]
    fn sweep_reports_a_class_that_is_not_implemented() {
        let c = Class { name: "ctz.32", base: 0x5ac0_1800, fields: REGS };
        let mut s = Stats::default();
        for w in c.words() {
            s.add(w, c.name);
        }
        assert_eq!(s.gaps(), c.len() as u64);
        assert!(!s.failed(), "an unimplemented class is a gap, not a hard failure");
    }
}
