//! Frozen profiles, and the `structured` one: the M2 words plus immediate
//! forms, more branches, loops, calls, stack use and more addressing forms; the
//! `stateful` one adds what is in `stateful.rs` to those. The `vector`,
//! `atomic` and `vector-fp` ones have plain words and forward branches, and what
//! is in `vector.rs`, `atomic.rs` or `vector_fp.rs`.

use crate::atomic::{cas_unit, casp_unit, ordered_unit, rmw_unit};
use crate::elf::{build, build_atomic, build_stateful, build_vector, build_vector_fp};
use crate::r#gen::{SplitMix64, generate, word};
use crate::stateful::{compare_swap_unit, failing_unit, fp_unit, fpcr_unit, retry_unit};
use crate::vector::{data_word, memory_unit as vector_memory_unit};
use crate::vector_fp::{by_element_word, special_unit, three_same_word};

/// Which words one seed means. Profiles are frozen, so old seeds replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// The M2 words, one per unit.
    Basic,
    Structured,
    Stateful,
    Vector,
    Atomic,
    VectorFp,
}

impl Profile {
    /// The `--profile` value.
    pub fn name(self) -> &'static str {
        match self {
            Profile::Basic => "basic",
            Profile::Structured => "structured",
            Profile::Stateful => "stateful",
            Profile::Vector => "vector",
            Profile::Atomic => "atomic",
            Profile::VectorFp => "vector-fp",
        }
    }
}

/// Words that stay together: no branch from outside enters the middle, and the
/// minimiser replaces all of them or none.
pub type Unit = Vec<u32>;

/// XORed into the seed, so `structured` does not repeat the `basic` draws.
const STREAM: u64 = 0xe703_7ed1_a0b4_28db;

/// The same for `stateful`.
const STATEFUL_STREAM: u64 = 0x8ebc_6af0_9c88_c6e3;

/// The same for `vector`.
const VECTOR_STREAM: u64 = 0x5899_65cc_7537_4cc3;

/// The same for `atomic`.
const ATOMIC_STREAM: u64 = 0x1d8e_4e27_c47d_124f;

/// The same for `vector-fp`.
const VECTOR_FP_STREAM: u64 = 0xeb44_acca_b455_d165;

/// A branch targets the start of one of the next `HOPS` units, or the end.
const HOPS: u64 = 8;

/// Units holding `len` words in total, fully determined by the arguments.
pub fn generate_units(p: Profile, seed: u64, len: usize) -> Vec<Unit> {
    match p {
        Profile::Basic => generate(seed, len).into_iter().map(|w| vec![w]).collect(),
        Profile::Structured => sequence(seed ^ STREAM, len, |rng| {
            let choice = rng.below(16);
            structured_unit(rng, choice)
        }),
        Profile::Stateful => sequence(seed ^ STATEFUL_STREAM, len, stateful_unit),
        Profile::Vector => sequence(seed ^ VECTOR_STREAM, len, vector_unit),
        Profile::Atomic => sequence(seed ^ ATOMIC_STREAM, len, atomic_unit),
        Profile::VectorFp => sequence(seed ^ VECTOR_FP_STREAM, len, vector_fp_unit),
    }
}

/// The ELF for `words` of profile `p`.
///
/// # Panics
///
/// If `words` is longer than `MAX_LEN`.
pub fn build_profile(p: Profile, seed: u64, words: &[u32]) -> Vec<u8> {
    match p {
        // Both run in the same frame: stack units use the SP the kernel set.
        Profile::Basic | Profile::Structured => build(seed, words),
        Profile::Stateful => build_stateful(seed, words),
        Profile::Vector => build_vector(seed, words),
        Profile::Atomic => build_atomic(seed, words),
        Profile::VectorFp => build_vector_fp(seed, words),
    }
}

/// A unit, and for a forward branch how many units on it goes.
type Draw = (Unit, Option<usize>);

/// Units from `draw` until `len` words; one that does not fit becomes a plain word.
fn sequence(state: u64, len: usize, draw: impl Fn(&mut SplitMix64) -> Draw) -> Vec<Unit> {
    let mut rng = SplitMix64(state);
    let mut units = Vec::new();
    // Forward branches, patched once every unit's place is known.
    let mut branches = Vec::new();
    let mut used = 0;
    while used < len {
        let (mut unit, mut hop) = draw(&mut rng);
        if unit.len() > len - used {
            (unit, hop) = (vec![plain(&mut rng)], None);
        }
        if let Some(hop) = hop {
            branches.push((units.len(), hop));
        }
        used += unit.len();
        units.push(unit);
    }
    let mut starts = vec![0];
    for unit in &units {
        starts.push(starts[starts.len() - 1] + unit.len() as u32);
    }
    for (i, hop) in branches {
        let target = (i + hop).min(units.len());
        // imm19 and imm14 both start at bit 5.
        units[i][0] |= (starts[target] - starts[i]) << 5;
    }
    units
}

/// The `structured` unit kind `choice`, of 16.
fn structured_unit(rng: &mut SplitMix64, choice: u32) -> Draw {
    let unit = match choice {
        0..=4 => vec![plain(rng)],
        5..=7 => vec![immediate(rng)],
        8 | 9 => return (vec![branch(rng)], Some(1 + rng.below(HOPS) as usize)),
        10 => {
            let count = 2 + rng.below(5);
            loop_unit(count, &body(rng, 4))
        }
        11 => {
            let indirect = rng.below(2) == 1;
            call_unit(indirect, &body(rng, 3))
        }
        12 => stack_unit(rng),
        _ => memory_unit(rng),
    };
    (unit, None)
}

/// The `structured` kinds, plus FP, `FPCR` and exclusive units.
fn stateful_unit(rng: &mut SplitMix64) -> Draw {
    let unit = match rng.below(24) {
        choice @ 0..=15 => return structured_unit(rng, choice),
        16..=18 => fp_unit(rng),
        19 => fpcr_unit(rng.below(16)),
        20 => retry_unit(rng, false),
        21 => retry_unit(rng, true),
        22 => compare_swap_unit(rng),
        _ => failing_unit(rng),
    };
    (unit, None)
}

/// Vector words and accesses, with enough plain words and forward branches that
/// Tier-4 has something to compile before it lowers any of them.
fn vector_unit(rng: &mut SplitMix64) -> Draw {
    let unit = match rng.below(16) {
        0..=2 => vec![plain(rng)],
        3 => return (vec![branch(rng)], Some(1 + rng.below(HOPS) as usize)),
        4..=9 => vec![data_word(rng)],
        _ => vector_memory_unit(rng),
    };
    (unit, None)
}

/// Atomics and acquire and release accesses, with enough plain words and forward
/// branches that Tier-4 has something to compile before it lowers any of them.
fn atomic_unit(rng: &mut SplitMix64) -> Draw {
    let unit = match rng.below(16) {
        0..=2 => vec![plain(rng)],
        3 => return (vec![branch(rng)], Some(1 + rng.below(HOPS) as usize)),
        4..=9 => rmw_unit(rng),
        10 | 11 => cas_unit(rng),
        12 => casp_unit(rng),
        _ => ordered_unit(rng),
    };
    (unit, None)
}

/// Vector FP words, with enough plain words and forward branches that Tier-4 has
/// something to compile before it lowers any of them.
fn vector_fp_unit(rng: &mut SplitMix64) -> Draw {
    let unit = match rng.below(32) {
        0..=5 => vec![plain(rng)],
        6 | 7 => return (vec![branch(rng)], Some(1 + rng.below(HOPS) as usize)),
        8..=18 => vec![three_same_word(rng)],
        19..=30 => vec![by_element_word(rng)],
        _ => special_unit(rng),
    };
    (unit, None)
}

/// An M2 word that is not a branch.
fn plain(rng: &mut SplitMix64) -> u32 {
    loop {
        let w = word(rng, 1);
        let b_cond = w & 0xff00_0010 == 0x5400_0000;
        let cb = w & 0x7e00_0000 == 0x3400_0000;
        if !b_cond && !cb {
            return w;
        }
    }
}

/// 1 to `max` plain words.
fn body(rng: &mut SplitMix64, max: u64) -> Vec<u32> {
    let n = 1 + rng.below(max);
    (0..n).map(|_| plain(rng)).collect()
}

/// An immediate ALU form. `Rd` is never 31, which would be SP in some of these.
fn immediate(rng: &mut SplitMix64) -> u32 {
    let sf = rng.below(2);
    let width = if sf == 0 { 32 } else { 64 };
    let (rn, rd) = (rng.src(), rng.dst());
    match rng.below(6) {
        0 => add_sub_imm(sf, rng.below(2), rng.below(2), rng.below(2), rng.below(4096), rn, rd),
        1 => {
            // A run of `ones` in an element of `size` bits, rotated by `immr`.
            let size = 2u32 << rng.below(if sf == 0 { 5 } else { 6 });
            let ones = 1 + rng.below(u64::from(size - 1));
            let immr = rng.below(u64::from(size));
            // imms also encodes the element size, as a prefix of ones.
            let prefix = if size == 64 { 0 } else { 0x3f & !(2 * size - 1) };
            let n = u32::from(size == 64);
            logical_imm(sf, rng.below(4), n, immr, prefix | (ones - 1), rn, rd)
        }
        2 => {
            let opc = [0, 2, 3][rng.below(3) as usize];
            move_wide(sf, opc, rng.below(width / 16), rng.below(0x1_0000), rd)
        }
        3 => bitfield(sf, rng.below(3), rng.below(width), rng.below(width), rn, rd),
        4 => extr(sf, rng.src(), rng.below(width), rn, rd),
        _ => ccmp_imm(sf, rng.below(32), rng.below(16), rn, rng.below(16)),
    }
}

/// `B.cond`, `CBZ`, `CBNZ`, `TBZ` or `TBNZ` with a zero offset.
fn branch(rng: &mut SplitMix64) -> u32 {
    match rng.below(3) {
        0 => b_cond(rng.below(16)),
        1 => cb(rng.below(2), rng.below(2), rng.src()),
        _ => tb(rng.below(2), rng.below(64), rng.src()),
    }
}

/// `STP` below SP, plain words, `LDP` of the same 16 bytes. SP is never copied
/// to a register: its value differs from run to run.
fn stack_unit(rng: &mut SplitMix64) -> Unit {
    let mut unit = vec![pair(X_PAIR, PRE, 0, -2, rng.src(), 31, rng.src())];
    unit.extend(body(rng, 3));
    let (rt, rt2) = two_destinations(rng);
    unit.push(pair(X_PAIR, POST, 1, 2, rt2, 31, rt));
    unit
}

/// Two different registers, as a load pair needs.
pub(crate) fn two_destinations(rng: &mut SplitMix64) -> (u32, u32) {
    let rt = rng.dst();
    let rt2 = 3 + (rt - 3 + 1 + rng.below(12)) % 13;
    (rt, rt2)
}

/// A pair, a masked register offset or a writeback access, all inside the
/// 256 scratch bytes. `x0`, `x1`, `x2` point 0, 64 and 128 bytes into them.
fn memory_unit(rng: &mut SplitMix64) -> Unit {
    let base = rng.below(3);
    let at = base as i32 * 64;
    let load = rng.below(2);
    match rng.below(3) {
        0 => {
            let kind = [W_PAIR, SW_PAIR, X_PAIR][rng.below(3) as usize];
            let load = if kind == SW_PAIR { 1 } else { load };
            let scale: i32 = if kind == X_PAIR { 8 } else { 4 };
            let start = rng.below((256 / scale - 1) as u64) as i32 * scale;
            let (rt, rt2) = if load == 1 {
                two_destinations(rng)
            } else {
                (rng.src(), rng.src())
            };
            vec![pair(kind, OFFSET, load, (start - at) / scale, rt2, base, rt)]
        }
        1 => {
            let index = rng.src();
            let rt = if load == 1 { rng.dst() } else { rng.src() };
            vec![mask7(index), register_offset(load, base, rt)]
        }
        _ => {
            let size = rng.below(4);
            let bytes = 1 << size;
            let add = rng.below(121) as i32;
            // x17 = xB + add. Pre-index accesses x17 + imm; post-index
            // accesses x17 and then adds any imm.
            let (mode, imm) = if rng.below(2) == 0 {
                let start = rng.below(257 - bytes as u64) as i32;
                (PRE_INDEX, start - at - add)
            } else {
                (POST_INDEX, rng.below(512) as i32 - 256)
            };
            let rt = if load == 1 { rng.dst() } else { rng.src() };
            vec![
                add_x17(base, add as u32),
                writeback(size, load, mode, imm, rt),
                fold_x17(rng.dst()),
            ]
        }
    }
}

/// `movz w16, #count; body; subs w16, w16, #1; b.ne body`
fn loop_unit(count: u32, body: &[u32]) -> Unit {
    let mut unit = vec![move_wide(0, 2, 0, count, 16)];
    unit.extend_from_slice(body);
    unit.push(add_sub_imm(0, 1, 1, 0, 1, 16, 16));
    let back = (body.len() as u32 + 1).wrapping_neg() & 0x7_ffff;
    unit.push(b_cond(1) | (back << 5));
    unit
}

/// A call to a function made of `body`. `x30` holds the digest, so `x17` keeps it.
fn call_unit(indirect: bool, body: &[u32]) -> Unit {
    // mov x17, x30
    let mut unit = vec![0xaa1e_03f1];
    if indirect {
        // adr x16, f (12 bytes on); blr x16
        unit.extend([0x1000_0070, 0xd63f_0200]);
    } else {
        unit.push(0x9400_0002); // bl f (2 words on)
    }
    // Over the body and the ret.
    unit.push(b(body.len() as u32 + 2));
    unit.extend_from_slice(body);
    unit.extend([0xd65f_03c0, 0xaa11_03fe]); // ret; mov x30, x17
    unit
}

// Encodings. `templates_match_gas` pins each against GNU `as`.

/// `ADD`/`SUB` (`op`), flag-setting if `s`, with `imm12` shifted by 12 if `sh`.
pub(crate) fn add_sub_imm(sf: u32, op: u32, s: u32, sh: u32, imm12: u32, rn: u32, rd: u32) -> u32 {
    0x1100_0000 | (sf << 31) | (op << 30) | (s << 29) | (sh << 22) | (imm12 << 10) | (rn << 5) | rd
}

/// `AND`, `ORR`, `EOR`, `ANDS` (`opc`) with a bitmask immediate.
pub(crate) fn logical_imm(sf: u32, opc: u32, n: u32, immr: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    0x1200_0000 | (sf << 31) | (opc << 29) | (n << 22) | (immr << 16) | (imms << 10) | (rn << 5) | rd
}

/// `MOVN`, `MOVZ`, `MOVK` (`opc` 0, 2, 3).
pub(crate) fn move_wide(sf: u32, opc: u32, hw: u32, imm16: u32, rd: u32) -> u32 {
    0x1280_0000 | (sf << 31) | (opc << 29) | (hw << 21) | (imm16 << 5) | rd
}

/// `SBFM`, `BFM`, `UBFM` (`opc` 0, 1, 2); N equals sf.
fn bitfield(sf: u32, opc: u32, immr: u32, imms: u32, rn: u32, rd: u32) -> u32 {
    0x1300_0000 | (sf << 31) | (opc << 29) | (sf << 22) | (immr << 16) | (imms << 10) | (rn << 5) | rd
}

/// `EXTR`; N equals sf.
fn extr(sf: u32, rm: u32, lsb: u32, rn: u32, rd: u32) -> u32 {
    0x1380_0000 | (sf << 31) | (sf << 22) | (rm << 16) | (lsb << 10) | (rn << 5) | rd
}

/// `CCMP` (immediate).
fn ccmp_imm(sf: u32, imm5: u32, cond: u32, rn: u32, nzcv: u32) -> u32 {
    0x7a40_0800 | (sf << 31) | (imm5 << 16) | (cond << 12) | (rn << 5) | nzcv
}

fn b_cond(cond: u32) -> u32 {
    0x5400_0000 | cond
}

/// `CBZ` (`op` 0) or `CBNZ`.
fn cb(sf: u32, op: u32, rt: u32) -> u32 {
    0x3400_0000 | (sf << 31) | (op << 24) | rt
}

/// `TBZ` (`op` 0) or `TBNZ` of `bit`.
fn tb(op: u32, bit: u32, rt: u32) -> u32 {
    0x3600_0000 | ((bit >> 5) << 31) | (op << 24) | ((bit & 31) << 19) | rt
}

/// `B`, `words` ahead.
fn b(words: u32) -> u32 {
    0x1400_0000 | words
}

/// The `opc` field of a load/store pair.
const W_PAIR: u32 = 0;
const SW_PAIR: u32 = 1;
const X_PAIR: u32 = 2;
/// The addressing field of a pair.
const POST: u32 = 1;
const OFFSET: u32 = 2;
const PRE: u32 = 3;

/// `STP`, `LDP` or `LDPSW`; `imm` counts registers' widths.
fn pair(kind: u32, mode: u32, load: u32, imm: i32, rt2: u32, rn: u32, rt: u32) -> u32 {
    let imm7 = imm as u32 & 0x7f;
    0x2800_0000 | (kind << 30) | (mode << 23) | (load << 22) | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt
}

/// `and x16, x<rn>, #7`
fn mask7(rn: u32) -> u32 {
    logical_imm(1, 0, 1, 0, 2, rn, 16)
}

/// `LDR`/`STR` `x<rt>, [x<rn>, x16, lsl #3]`
fn register_offset(load: u32, rn: u32, rt: u32) -> u32 {
    0xf830_7800 | (load << 22) | (rn << 5) | rt
}

/// `add x17, x<rn>, #imm`
fn add_x17(rn: u32, imm: u32) -> u32 {
    add_sub_imm(1, 0, 0, 0, imm, rn, 17)
}

const POST_INDEX: u32 = 1;
const PRE_INDEX: u32 = 3;

/// `LDR`/`STR` of `1 << size` bytes through `x17` with writeback.
fn writeback(size: u32, load: u32, mode: u32, imm: i32, rt: u32) -> u32 {
    let imm9 = imm as u32 & 0x1ff;
    0x3800_0000 | (size << 30) | (load << 22) | (imm9 << 12) | (mode << 10) | (17 << 5) | rt
}

/// `eor x<d>, x<d>, x17`: the written-back address reaches the digest.
pub(crate) fn fold_x17(d: u32) -> u32 {
    0xca11_0000 | (d << 5) | d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_LEN;

    const NOP_WORD: u32 = 0xd503_201f;

    fn units(seed: u64) -> Vec<Unit> {
        generate_units(Profile::Structured, seed, 48)
    }

    fn all_units() -> impl Iterator<Item = Unit> {
        (0..500).flat_map(units)
    }

    fn sext(value: u32, bits: u32) -> i64 {
        i64::from(value) << (64 - bits) >> (64 - bits)
    }

    /// The offset in words of a PC-relative branch.
    fn branch_offset(w: u32) -> Option<i64> {
        let imm19 = sext((w >> 5) & 0x7_ffff, 19);
        if w & 0xff00_0010 == 0x5400_0000 || w & 0x7e00_0000 == 0x3400_0000 {
            Some(imm19)
        } else if w & 0x7e00_0000 == 0x3600_0000 {
            Some(sext((w >> 5) & 0x3fff, 14))
        } else if w & 0x7c00_0000 == 0x1400_0000 {
            Some(sext(w & 0x03ff_ffff, 26))
        } else {
            None
        }
    }

    fn kind(unit: &[u32]) -> &'static str {
        let w = unit[0];
        match w {
            0xaa1e_03f1 if unit[1] & 0xfc00_0000 == 0x9400_0000 => "call-bl",
            0xaa1e_03f1 => "call-blr",
            _ if w & 0xffe0_001f == 0x5280_0010 && unit.len() > 3 => "loop",
            _ if w & 0xffc0_03e0 == 0xa980_03e0 => "stack",
            _ if w & 0xffc0_0000 == 0x6940_0000 => "ldpsw",
            _ if w & 0x3f80_0000 == 0x2900_0000 => "pair",
            _ if w & 0xffff_fc1f == 0x9240_0810 => "regoff",
            _ if w & 0xffc0_001f == 0x9100_0011 && unit[1] & 0x0c00 == 0x0c00 => "pre",
            _ if w & 0xffc0_001f == 0x9100_0011 => "post",
            _ if w & 0x1f80_0000 == 0x1100_0000 => "add-imm",
            _ if w & 0x1f80_0000 == 0x1200_0000 => "logical-imm",
            _ if w & 0x1f80_0000 == 0x1280_0000 => "movw",
            _ if w & 0x1f80_0000 == 0x1300_0000 => "bitfield",
            _ if w & 0x1f80_0000 == 0x1380_0000 => "extr",
            _ if w & 0x3fe0_0800 == 0x3a40_0800 => "ccmp-imm",
            _ if w & 0x7e00_0000 == 0x3600_0000 => "tbz",
            _ if w & 0x7e00_0000 == 0x3400_0000 => "cbz",
            _ if w & 0xff00_0010 == 0x5400_0000 => "b.cond",
            _ => "plain",
        }
    }

    #[test]
    fn basic_profile_is_m2() {
        for seed in 0..200 {
            let words = generate_units(Profile::Basic, seed, 48).concat();
            assert_eq!(words, generate(seed, 48), "seed {seed}");
            assert_eq!(build_profile(Profile::Basic, seed, &words), build(seed, &words));
        }
    }

    #[test]
    fn units_fill_len_exactly() {
        for len in (1..=64).chain([MAX_LEN]) {
            for seed in 0..20 {
                let units = generate_units(Profile::Structured, seed, len);
                assert!(units.iter().all(|u| !u.is_empty()));
                assert_eq!(units.concat().len(), len, "seed {seed} len {len}");
                assert_eq!(units, generate_units(Profile::Structured, seed, len));
            }
        }
    }

    #[test]
    fn branches_target_unit_boundaries() {
        for seed in 0..500 {
            let units = units(seed);
            let mut starts = vec![0i64];
            for unit in &units {
                starts.push(starts[starts.len() - 1] + unit.len() as i64);
            }
            for (i, unit) in units.iter().enumerate() {
                for (j, &w) in unit.iter().enumerate() {
                    let Some(off) = branch_offset(w) else { continue };
                    assert_ne!(off, 0, "seed {seed} unit {i}: branch to itself");
                    let target = starts[i] + j as i64 + off;
                    let inside = target >= starts[i] && target < starts[i + 1];
                    if off < 0 {
                        assert!(inside, "seed {seed} unit {i}: backward to {target}");
                    } else if !inside {
                        let k = starts.iter().position(|&s| s == target);
                        let k = k.unwrap_or_else(|| panic!("seed {seed} unit {i}: into a unit, {target}"));
                        assert!(k > i && k <= i + 8, "seed {seed} unit {i}: {k}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_unit_kind_appears() {
        let mut seen: Vec<&str> = all_units().map(|u| kind(&u)).collect();
        seen.sort_unstable();
        seen.dedup();
        let mut expected = [
            "plain",
            "add-imm",
            "logical-imm",
            "movw",
            "bitfield",
            "extr",
            "ccmp-imm",
            "b.cond",
            "cbz",
            "tbz",
            "loop",
            "call-bl",
            "call-blr",
            "stack",
            "pair",
            "ldpsw",
            "regoff",
            "pre",
            "post",
        ];
        expected.sort_unstable();
        assert_eq!(seen, expected);
    }

    /// Evaluates every load and store: scratch offsets for `x0..x2` and `x17`,
    /// the largest value for `x16`, and the SP displacement.
    #[test]
    fn accesses_stay_in_scratch() {
        // Lowest start and highest end of the pair, pre- and post-index
        // accesses, and the largest offset added to x17.
        let mut reach = [(i64::MAX, i64::MIN); 3];
        let mut most_added = 0;
        // Enough seeds that every extreme is drawn.
        for unit in (0..20_000).flat_map(units) {
            let (mut x16, mut x17, mut sp) = (None::<i64>, None::<i64>, 0i64);
            for &w in &unit {
                let (rn, imm12) = (((w >> 5) & 31) as i64, i64::from((w >> 10) & 0xfff));
                let base = |x17: Option<i64>| match rn {
                    0..=2 => rn * 64,
                    17 => x17.expect("x17 set in this unit"),
                    _ => panic!("{w:#010x}: base x{rn}"),
                };
                if w & 0xffff_fc1f == 0x9240_0810 {
                    x16 = Some(7); // and x16, xN, #7
                } else if w & 0xffc0_001f == 0x9100_0011 {
                    x17 = Some(base(None) + imm12); // add x17, xB, #imm
                    most_added = most_added.max(imm12);
                }
                // Loads and stores: bit 27 set, bit 25 clear.
                if w & 0x0a00_0000 != 0x0800_0000 {
                    continue;
                }
                let size = 1i64 << (w >> 30);
                let (start, len) = if w & 0x3f00_0000 == 0x3900_0000 {
                    (base(x17) + imm12 * size, size)
                } else if w & 0x3e00_0000 == 0x2800_0000 {
                    let scale = if w >> 30 == 2 { 8 } else { 4 };
                    let imm = sext((w >> 15) & 0x7f, 7) * scale;
                    let len = 2 * scale;
                    if rn == 31 {
                        let (at, after) = match (w >> 23) & 3 {
                            3 => (sp + imm, sp + imm),
                            1 => (sp, sp + imm),
                            mode => panic!("{w:#010x}: mode {mode}"),
                        };
                        assert!(at == -16 && len == 16, "{w:#010x}: stack at {at}");
                        sp = after;
                        continue;
                    }
                    assert_eq!((w >> 23) & 7, 2, "{w:#010x}: pair form");
                    (base(x17) + imm, len)
                } else if w & 0x3f20_0c00 == 0x3820_0800 {
                    assert_eq!((w >> 16) & 31, 16, "{w:#010x}");
                    assert_eq!(w & 0xf000, 0x7000, "{w:#010x}: lsl #3");
                    (base(x17) + 8 * x16.expect("x16 masked in this unit"), size)
                } else if w & 0x3f20_0400 == 0x3800_0400 {
                    assert_eq!(rn, 17, "{w:#010x}");
                    let at = base(x17);
                    let moved = at + sext((w >> 12) & 0x1ff, 9);
                    x17 = Some(moved);
                    (if w & 0x800 != 0 { moved } else { at }, size)
                } else {
                    panic!("{w:#010x}: unexpected load or store");
                };
                assert!(0 <= start && start + len <= 256, "{w:#010x}: {start}..{}", start + len);
                let form = if w & 0x3e00_0000 == 0x2800_0000 {
                    Some(0)
                } else if w & 0x3f20_0400 == 0x3800_0400 {
                    Some(if w & 0x800 != 0 { 1 } else { 2 })
                } else {
                    None
                };
                if let Some(form) = form {
                    reach[form] = (reach[form].0.min(start), reach[form].1.max(start + len));
                }
            }
            assert_eq!(sp, 0, "{unit:08x?}");
        }
        assert_eq!(reach, [(0, 256); 3], "pair, pre-index, post-index");
        assert_eq!(most_added, 120);
    }

    #[test]
    fn no_unpredictable_overlap() {
        for w in all_units().flatten() {
            let (rt, rn, rt2) = (w & 31, (w >> 5) & 31, (w >> 10) & 31);
            let pair = w & 0x3e00_0000 == 0x2800_0000;
            if pair && w & (1 << 22) != 0 {
                assert_ne!(rt, rt2, "{w:#010x}: load pair destinations");
            }
            let pair_writeback = pair && w & (1 << 23) != 0;
            let single_writeback = w & 0x3f20_0400 == 0x3800_0400;
            if (pair_writeback || single_writeback) && rn != 31 {
                assert_ne!(rn, rt, "{w:#010x}: writeback base is data");
                assert!(!pair_writeback || rn != rt2, "{w:#010x}: writeback base is data");
            }
        }
    }

    #[test]
    fn vector_units_mix_integer_branch_data_and_memory() {
        for len in (1..=64).chain([MAX_LEN]) {
            for seed in 0..20 {
                let units = generate_units(Profile::Vector, seed, len);
                assert_eq!(units.concat().len(), len, "seed {seed} len {len}");
                assert_eq!(units, generate_units(Profile::Vector, seed, len));
            }
        }
        // Integer words, forward branches, vector words and vector loads and stores.
        let mut seen = [0u32; 4];
        for seed in 0..500 {
            let units = generate_units(Profile::Vector, seed, 48);
            let mut starts = vec![0i64];
            for unit in &units {
                starts.push(starts[starts.len() - 1] + unit.len() as i64);
            }
            for (i, unit) in units.iter().enumerate() {
                let w = unit[0];
                let memory = unit.iter().any(|&w| w & 0x0e00_0000 == 0x0c00_0000);
                let data = w & 0x9e00_0000 == 0x0e00_0000 || w & 0xffe0_fc00 == 0x5e00_0400;
                let kind = if let Some(off) = branch_offset(w) {
                    let target = starts[i] + off;
                    let k = starts.iter().position(|&s| s == target);
                    assert!(k.is_some_and(|k| k > i && k <= i + 8), "seed {seed} unit {i}");
                    1
                } else if data {
                    2
                } else if memory {
                    3
                } else {
                    assert_eq!(unit.len(), 1, "seed {seed}: {unit:08x?}");
                    0
                };
                seen[kind] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 500), "{seen:?}");
    }

    #[test]
    fn atomic_units_mix_integer_branch_and_atomic_accesses() {
        for len in (1..=64).chain([MAX_LEN]) {
            for seed in 0..20 {
                let units = generate_units(Profile::Atomic, seed, len);
                assert!(units.iter().all(|u| !u.is_empty()));
                assert_eq!(units.concat().len(), len, "seed {seed} len {len}");
                assert_eq!(units, generate_units(Profile::Atomic, seed, len));
            }
        }
        // Integer words, forward branches, and units with an LSE, compare or ordered access.
        let mut seen = [0u32; 3];
        for seed in 0..500 {
            let units = generate_units(Profile::Atomic, seed, 48);
            let mut starts = vec![0i64];
            for unit in &units {
                starts.push(starts[starts.len() - 1] + unit.len() as i64);
            }
            for (i, unit) in units.iter().enumerate() {
                let atomic = unit.iter().any(|&w| {
                    let group = w & 0x3f00_0000 == 0x0800_0000;
                    // An exclusive has o2 (bit 23) clear, unless it is CASP (bit 31 clear, bit 21 set).
                    let casp = w & 0x8020_0000 == 0x0020_0000;
                    assert!(!group || w & 0x0080_0000 != 0 || casp, "{w:#010x}: exclusive");
                    group || w & 0x3f20_0c00 == 0x3820_0000 || w & 0x3f20_0c00 == 0x1900_0000
                });
                let kind = if let Some(off) = branch_offset(unit[0]) {
                    let target = starts[i] + off;
                    let k = starts.iter().position(|&s| s == target);
                    assert!(k.is_some_and(|k| k > i && k <= i + 8), "seed {seed} unit {i}");
                    1
                } else if atomic {
                    2
                } else {
                    assert_eq!(unit.len(), 1, "seed {seed}: {unit:08x?}");
                    0
                };
                seen[kind] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 500), "{seen:?}");
    }

    #[test]
    fn vector_fp_units_mix_integer_branch_and_fp_words() {
        for len in (1..=64).chain([MAX_LEN]) {
            for seed in 0..20 {
                let units = generate_units(Profile::VectorFp, seed, len);
                assert!(units.iter().all(|u| !u.is_empty()));
                assert_eq!(units.concat().len(), len, "seed {seed} len {len}");
                assert_eq!(units, generate_units(Profile::VectorFp, seed, len));
            }
        }
        // Integer words, forward branches, three-same words, by-element words and units that set their operands.
        let mut seen = [0u32; 5];
        for seed in 0..500 {
            let units = generate_units(Profile::VectorFp, seed, 48);
            let mut starts = vec![0i64];
            for unit in &units {
                starts.push(starts[starts.len() - 1] + unit.len() as i64);
            }
            for (i, unit) in units.iter().enumerate() {
                let w = unit[0];
                let kind = if let Some(off) = branch_offset(w) {
                    let target = starts[i] + off;
                    let k = starts.iter().position(|&s| s == target);
                    assert!(k.is_some_and(|k| k > i && k <= i + 8), "seed {seed} unit {i}");
                    1
                } else if unit.len() > 1 {
                    // It ends with an FP word, after a `dup` to each operand.
                    assert_eq!(unit.iter().filter(|&&w| w & 0xffff_ffe0 == 0x4e08_0e20).count(), 3);
                    4
                } else if w & 0x9f20_0400 == 0x0e20_0400 {
                    2
                } else if w & 0x9f00_0400 == 0x0f00_0000 || w & 0xdf00_0400 == 0x5f00_0000 {
                    3
                } else {
                    0
                };
                seen[kind] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 300), "{seen:?}");
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        assert_eq!(add_sub_imm(1, 0, 0, 0, 0x123, 6, 5), 0x9104_8cc5); // add x5, x6, #0x123
        assert_eq!(add_sub_imm(0, 0, 1, 1, 7, 6, 5), 0x3140_1cc5); // adds w5, w6, #7, lsl #12
        assert_eq!(add_sub_imm(1, 1, 0, 1, 4095, 0, 15), 0xd17f_fc0f); // sub x15, x0, #4095, lsl #12
        assert_eq!(add_sub_imm(0, 1, 1, 0, 1, 15, 3), 0x7100_05e3); // subs w3, w15, #1
        assert_eq!(logical_imm(1, 0, 0, 4, 0x33, 6, 5), 0x9204_ccc5); // and x5, x6, #0xf0f0f0f0f0f0f0f0
        assert_eq!(logical_imm(0, 1, 0, 31, 29, 6, 5), 0x321f_74c5); // orr w5, w6, #0x7ffffffe
        assert_eq!(logical_imm(1, 2, 1, 32, 5, 4, 3), 0xd260_1483); // eor x3, x4, #0x3f00000000
        assert_eq!(logical_imm(0, 3, 0, 1, 1, 0, 15), 0x7201_040f); // ands w15, w0, #0x80000001
        assert_eq!(move_wide(1, 0, 3, 0x1234, 5), 0x92e2_4685); // movn x5, #0x1234, lsl #48
        assert_eq!(move_wide(0, 2, 1, 0xffff, 6), 0x52bf_ffe6); // movz w6, #0xffff, lsl #16
        assert_eq!(move_wide(1, 3, 2, 1, 7), 0xf2c0_0027); // movk x7, #1, lsl #32
        assert_eq!(bitfield(1, 0, 63, 1, 6, 5), 0x937f_04c5); // sbfm x5, x6, #63, #1
        assert_eq!(bitfield(0, 1, 3, 31, 6, 5), 0x3303_7cc5); // bfm w5, w6, #3, #31
        assert_eq!(bitfield(1, 2, 1, 62, 15, 3), 0xd341_f9e3); // ubfm x3, x15, #1, #62
        assert_eq!(extr(1, 7, 63, 6, 5), 0x93c7_fcc5); // extr x5, x6, x7, #63
        assert_eq!(extr(0, 7, 31, 6, 5), 0x1387_7cc5); // extr w5, w6, w7, #31
        assert_eq!(ccmp_imm(1, 31, 14, 5, 15), 0xfa5f_e8af); // ccmp x5, #31, #15, al
        assert_eq!(ccmp_imm(0, 0, 1, 15, 5), 0x7a40_19e5); // ccmp w15, #0, #5, ne
        assert_eq!(b_cond(1) | (2 << 5), 0x5400_0041); // b.ne .+8
        assert_eq!(cb(0, 0, 3) | (3 << 5), 0x3400_0063); // cbz w3, .+12
        assert_eq!(cb(1, 1, 15) | (8 << 5), 0xb500_010f); // cbnz x15, .+32
        assert_eq!(tb(0, 63, 5) | (2 << 5), 0xb6f8_0045); // tbz x5, #63, .+8
        assert_eq!(tb(1, 31, 7) | (4 << 5), 0x37f8_0087); // tbnz w7, #31, .+16
        let body = [NOP_WORD];
        assert_eq!(loop_unit(6, &body), [0x5280_00d0, NOP_WORD, 0x7100_0610, 0x54ff_ffc1]);
        // add w1..w4, w0, #0; the branch goes back over all four and the subs.
        let four = [0x1100_0001, 0x1100_0002, 0x1100_0003, 0x1100_0004];
        let unit = loop_unit(2, &four);
        assert_eq!(unit[0], 0x5280_0050);
        assert_eq!(unit[1..5], four);
        assert_eq!(unit[5..], [0x7100_0610, 0x54ff_ff61]); // subs; b.ne .-20
        assert_eq!(
            call_unit(false, &body),
            [
                0xaa1e_03f1,
                0x9400_0002,
                0x1400_0003,
                NOP_WORD,
                0xd65f_03c0,
                0xaa11_03fe
            ]
        );
        assert_eq!(
            call_unit(true, &body),
            [
                0xaa1e_03f1,
                0x1000_0070,
                0xd63f_0200,
                0x1400_0003,
                NOP_WORD,
                0xd65f_03c0,
                0xaa11_03fe
            ]
        );
        assert_eq!(b(5), 0x1400_0005); // b .+20
        assert_eq!(pair(X_PAIR, PRE, 0, -2, 6, 31, 5), 0xa9bf_1be5); // stp x5, x6, [sp, #-16]!
        assert_eq!(pair(X_PAIR, POST, 1, 2, 8, 31, 7), 0xa8c1_23e7); // ldp x7, x8, [sp], #16
        assert_eq!(pair(W_PAIR, OFFSET, 0, -16, 6, 1, 5), 0x2938_1825); // stp w5, w6, [x1, #-64]
        assert_eq!(pair(W_PAIR, OFFSET, 1, 31, 6, 2, 5), 0x294f_9845); // ldp w5, w6, [x2, #124]
        assert_eq!(pair(SW_PAIR, OFFSET, 1, 2, 6, 0, 5), 0x6941_1805); // ldpsw x5, x6, [x0, #8]
        assert_eq!(pair(X_PAIR, OFFSET, 0, -16, 6, 2, 5), 0xa938_1845); // stp x5, x6, [x2, #-128]
        assert_eq!(pair(X_PAIR, OFFSET, 1, 23, 3, 1, 15), 0xa94b_8c2f); // ldp x15, x3, [x1, #184]
        assert_eq!(mask7(9), 0x9240_0930); // and x16, x9, #7
        assert_eq!(register_offset(1, 2, 5), 0xf870_7845); // ldr x5, [x2, x16, lsl #3]
        assert_eq!(register_offset(0, 0, 15), 0xf830_780f); // str x15, [x0, x16, lsl #3]
        assert_eq!(add_x17(2, 120), 0x9101_e051); // add x17, x2, #120
        assert_eq!(writeback(0, 1, PRE_INDEX, -248, 5), 0x3850_8e25); // ldrb w5, [x17, #-248]!
        assert_eq!(writeback(3, 0, POST_INDEX, 255, 6), 0xf80f_f626); // str x6, [x17], #255
        assert_eq!(writeback(2, 1, POST_INDEX, -256, 7), 0xb850_0627); // ldr w7, [x17], #-256
        assert_eq!(writeback(1, 0, PRE_INDEX, 255, 8), 0x780f_fe28); // strh w8, [x17, #255]!
        assert_eq!(fold_x17(9), 0xca11_0129); // eor x9, x9, x17
    }
}
