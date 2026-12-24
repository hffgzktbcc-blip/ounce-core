//! What the `vector` profile draws besides integer words and forward branches:
//! integer AdvSIMD words, and SIMD&FP loads and stores.
//!
//! Every word is defined and has one architectural result: a load pair names two
//! registers, SP is 16-byte aligned wherever it is a base, and every access stays
//! in the 256 scratch bytes. A general base register cannot overlap a vector
//! register, so writeback is defined whatever `Rt` is. Accesses need not be
//! aligned: Linux allows user code unaligned access to normal memory.

use crate::r#gen::SplitMix64;
use crate::structured::{Unit, add_sub_imm, fold_x17, logical_imm};

/// One integer AdvSIMD word: three same, two-register miscellaneous, `DUP`,
/// `EXT`, `SHRN` or `USHLL`.
pub(crate) fn data_word(rng: &mut SplitMix64) -> u32 {
    match rng.below(8) {
        0..=3 => three_same_word(rng),
        4 | 5 => two_misc_word(rng),
        6 => copy_word(rng),
        _ => shift_word(rng),
    }
}

/// Mostly `v0..v3`, so that words depend on each other; else any of the 32.
pub(crate) fn vreg(rng: &mut SplitMix64) -> u32 {
    if rng.below(2) == 0 { rng.below(4) } else { rng.below(32) }
}

// Lane sizes an operation has: bit n allows lanes of `8 << n` bits.
const B: u8 = 0b0001;
const BH: u8 = 0b0011;
const BHS: u8 = 0b0111;
const BHSD: u8 = 0b1111;
const HS: u8 = 0b0110;
const S: u8 = 0b0100;

/// A size that `sizes`, which is not empty, allows.
fn lane_size(rng: &mut SplitMix64, sizes: u8) -> u32 {
    loop {
        let size = rng.below(4);
        if sizes & (1 << size) != 0 {
            return size;
        }
    }
}

/// Q for lanes of `size`: a single 64-bit lane has no vector form.
fn q_for(rng: &mut SplitMix64, size: u32) -> u32 {
    if size == 3 { 1 } else { rng.below(2) }
}

/// `AND`, `BIC`, `ORR`, `ORN`, `EOR`, `BSL`, `BIT`, `BIF`: `size` picks one.
const LOGICAL: u32 = 3;

/// The sizes of the integer three-same `opcode`; none if it is not one.
fn three_same_sizes(u: u32, opcode: u32) -> u8 {
    match (u, opcode) {
        // SQADD, SQSUB, compares, register shifts, ADD, SUB, CMTST, CMEQ, ADDP.
        (_, 1 | 5..=11 | 16 | 17) | (0, 23) => BHSD,
        // SQDMULH, SQRDMULH.
        (_, 22) => HS,
        // PMUL.
        (1, 19) => B,
        // Halving add and sub, min, max, absolute difference, MLA, MLS, MUL, pairwise min and max.
        (_, 0 | 2 | 4 | 12..=15 | 18..=21) => BHS,
        _ => 0,
    }
}

fn three_same_word(rng: &mut SplitMix64) -> u32 {
    let (rm, rn, rd) = (vreg(rng), vreg(rng), vreg(rng));
    loop {
        // 24 stands for SQRDMLAH and SQRDMLSH (FEAT_RDM), a class of their own.
        let (u, opcode) = (rng.below(2), rng.below(25));
        if opcode == 24 {
            let size = lane_size(rng, HS);
            return rdm(q_for(rng, size), size, u, rm, rn, rd);
        }
        if opcode == LOGICAL {
            return three_same(rng.below(2), u, rng.below(4), opcode, rm, rn, rd);
        }
        let sizes = three_same_sizes(u, opcode);
        if sizes != 0 {
            let size = lane_size(rng, sizes);
            return three_same(q_for(rng, size), u, size, opcode, rm, rn, rd);
        }
    }
}

/// The sizes of the integer two-register `opcode`; none if it is not one.
fn two_misc_sizes(u: u32, opcode: u32) -> u8 {
    match (u, opcode) {
        // SUQADD, USQADD, SQABS, SQNEG, compares with zero, ABS, NEG.
        (_, 3 | 7..=9 | 11) | (0, 10) => BHSD,
        // CLS, CLZ, REV64, XTN, SHLL.
        (_, 4) | (0, 0 | 18) | (1, 19) => BHS,
        // REV32; NOT (size 0) and RBIT (size 1).
        (1, 0 | 5) => BH,
        // REV16, CNT.
        (0, 1 | 5) => B,
        // URECPE, URSQRTE.
        (_, 28) => S,
        _ => 0,
    }
}

fn two_misc_word(rng: &mut SplitMix64) -> u32 {
    let (rn, rd) = (vreg(rng), vreg(rng));
    loop {
        let (u, opcode) = (rng.below(2), rng.below(29));
        let sizes = two_misc_sizes(u, opcode);
        if sizes != 0 {
            let size = lane_size(rng, sizes);
            return two_misc(q_for(rng, size), u, size, opcode, rn, rd);
        }
    }
}

/// `DUP` (element, scalar or general) or `EXT`.
fn copy_word(rng: &mut SplitMix64) -> u32 {
    let size = rng.below(4);
    let index = rng.below(16 >> size);
    let imm5 = (index << (size + 1)) | (1 << size);
    let (rm, rn, rd) = (vreg(rng), vreg(rng), vreg(rng));
    match rng.below(4) {
        0 => dup_element(q_for(rng, size), imm5, rn, rd),
        1 => dup_scalar(imm5, rn, rd),
        2 => {
            // Register 31 reads as zero here, not as SP.
            let rn = if rng.below(8) == 0 { 31 } else { rng.src() };
            dup_general(q_for(rng, size), 1 << size, rn, rd)
        }
        _ => {
            let q = rng.below(2);
            ext(q, rm, rng.below(8 << q), rn, rd)
        }
    }
}

/// `SHRN`/`SHRN2` or `USHLL`/`USHLL2`, any shift.
fn shift_word(rng: &mut SplitMix64) -> u32 {
    let esize = 8 << rng.below(3);
    let immhb = esize + rng.below(u64::from(esize));
    let (q, rn, rd) = (rng.below(2), vreg(rng), vreg(rng));
    if rng.below(2) == 0 {
        shrn(q, immhb, rn, rd)
    } else {
        ushll(q, immhb, rn, rd)
    }
}

/// What an access is based on.
#[derive(Clone, Copy)]
enum Base {
    /// `x0`, `x1` or `x2`: 0, 64 or 128 bytes into the scratch area.
    Fixed,
    /// `x17`, which the unit points wherever the access needs it.
    Anywhere,
    /// SP, which the unit points at a multiple of 16 in the scratch area.
    Sp,
}

/// A number in `min..=max`.
pub(crate) fn within(rng: &mut SplitMix64, min: i32, max: i32) -> i32 {
    min + rng.below((max - min + 1) as u64) as i32
}

/// Points `x<rd>`, or SP if `rd` is 31, `at` bytes into the scratch area. For
/// `x17` and a large unsigned offset, `at` is far below it.
pub(crate) fn point(rng: &mut SplitMix64, rd: u32, at: i32) -> Unit {
    let r = rng.below(3);
    set_base(rd, r, at - 64 * r as i32)
}

/// A base for `len` bytes at `base + k * scale`, `k` in `min..=max`: the
/// register, the words that set it if any, and `k`.
fn place(rng: &mut SplitMix64, base: Base, len: i32, scale: i32, (min, max): (i32, i32)) -> (u32, Unit, i32) {
    let (rn, at, setup) = match base {
        Base::Anywhere => {
            let k = within(rng, min, max);
            let start = within(rng, 0, 256 - len);
            return (17, point(rng, 17, start - k * scale), k);
        }
        Base::Fixed => {
            let r = rng.below(3);
            (r, 64 * r as i32, Vec::new())
        }
        Base::Sp => {
            let at = 16 * within(rng, 0, 15);
            (31, at, point(rng, 31, at))
        }
    };
    // `at` is a multiple of 16, so of `scale`.
    let lowest = min.max(-(at / scale));
    let highest = max.min((256 - len - at).div_euclid(scale));
    (rn, setup, within(rng, lowest, highest))
}

/// Folds an `x17` or SP base the unit set into a register, so that a wrong
/// writeback, or any other write to it, reaches the digest.
pub(crate) fn fold_base(rng: &mut SplitMix64, unit: &mut Unit, rn: u32) {
    if rn == 31 {
        unit.push(READ_SP);
    }
    if rn == 31 || rn == 17 {
        unit.push(fold_x17(rng.dst()));
    }
}

/// One load or store, with the words that set its base and index.
pub(crate) fn memory_unit(rng: &mut SplitMix64) -> Unit {
    let load = rng.below(2);
    let form = rng.below(8);
    if form == 0 {
        return register_unit(rng, load);
    }
    // 1, 2: unsigned and unscaled offset; 3, 4: pre- and post-index; 5 to 7:
    // pair with a signed offset, pre- and post-index.
    let pair_form = form >= 5;
    let post = form == 4 || form == 7;
    let writeback = matches!(form, 3 | 4 | 6 | 7);
    let log = if pair_form { 2 + rng.below(3) } else { rng.below(5) };
    let bytes = 1 << log;
    let len = if pair_form { 2 * bytes } else { bytes };
    // The offsets the immediate encodes, as `k * scale`.
    let (scale, range) = match form {
        1 => (bytes, (0, 4095)),
        2..=4 => (1, (-256, 255)),
        _ => (bytes, (-64, 63)),
    };
    let base = if writeback {
        [Base::Anywhere, Base::Sp][rng.below(2) as usize]
    } else {
        [Base::Fixed, Base::Anywhere, Base::Sp][rng.below(3) as usize]
    };
    let (rn, setup, k) = if post {
        // The access is at the base itself, and the offset is free.
        let (rn, at) = match base {
            Base::Sp => (31, 16 * within(rng, 0, (256 - len) / 16)),
            _ => (17, within(rng, 0, 256 - len)),
        };
        (rn, point(rng, rn, at), within(rng, range.0, range.1))
    } else {
        place(rng, base, len, scale, range)
    };
    let rt = vreg(rng);
    let rt2 = loop {
        let r = vreg(rng);
        if load == 0 || r != rt {
            break r;
        }
    };
    let mut unit = setup;
    unit.push(match form {
        1 => unsigned_offset(log, load, k as u32, rn, rt),
        2 => unscaled(log, load, UNSCALED, k, rn, rt),
        3 => unscaled(log, load, PRE, k, rn, rt),
        4 => unscaled(log, load, POST, k, rn, rt),
        5 => pair(log, [OFFSET, NON_TEMPORAL][rng.below(2) as usize], load, k, rt2, rn, rt),
        6 => pair(log, PRE, load, k, rt2, rn, rt),
        _ => pair(log, POST, load, k, rt2, rn, rt),
    });
    fold_base(rng, &mut unit, rn);
    unit
}

/// A register offset: `x16` is made from a source register so that any value of
/// it stays in the scratch area; or the index is `XZR`.
fn register_unit(rng: &mut SplitMix64, load: u32) -> Unit {
    let log = rng.below(5);
    let s = rng.below(2);
    let shift = if s == 1 { log } else { 0 };
    // UXTW, LSL, SXTW, SXTX.
    let option = [0b010, 0b011, 0b110, 0b111][rng.below(4) as usize];
    // Register 31 reads as zero here, not as SP, and needs no words.
    let zero = rng.below(8) == 0;
    // The index is 0 to 7, or -8 to 7 for those that can be negative.
    let signed = !zero && option != 0b010 && rng.below(2) == 1;
    let lowest = if signed { 8 << shift } else { 0 };
    let highest = 256 - (1 << log) - if zero { 0 } else { 7 << shift };
    let (rn, setup) = match rng.below(3) {
        0 => loop {
            let r = rng.below(3);
            if (lowest..=highest).contains(&(64 * r as i32)) {
                break (r, Vec::new());
            }
        },
        1 => {
            let at = within(rng, lowest, highest);
            (17, point(rng, 17, at))
        }
        _ => {
            // The multiples of 16 from `lowest` to `highest`.
            let at = 16 * within(rng, (lowest + 15) / 16, highest / 16);
            (31, point(rng, 31, at))
        }
    };
    let mut unit = setup;
    if !zero {
        unit.push(mask_index(rng.src(), if signed { 4 } else { 3 }));
        if signed {
            unit.push(BIAS_INDEX);
        }
        // A W extend must ignore the upper half.
        if option & 1 == 0 {
            unit.push(FLIP_UPPER);
        }
    }
    let rm = if zero { 31 } else { 16 };
    unit.push(register_offset(log, load, option, s, rm, rn, vreg(rng)));
    fold_base(rng, &mut unit, rn);
    unit
}

// Encodings. `templates_match_gas` pins each against GNU `as`.

/// AdvSIMD three same.
pub(crate) fn three_same(q: u32, u: u32, size: u32, opcode: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    0x0e20_0400 | (q << 30) | (u << 29) | (size << 22) | (rm << 16) | (opcode << 11) | (rn << 5) | rd
}

/// `SQRDMLAH`, or `SQRDMLSH` if `sub`.
fn rdm(q: u32, size: u32, sub: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    0x2e00_8400 | (q << 30) | (size << 22) | (rm << 16) | (sub << 11) | (rn << 5) | rd
}

/// AdvSIMD two-register miscellaneous.
fn two_misc(q: u32, u: u32, size: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    0x0e20_0800 | (q << 30) | (u << 29) | (size << 22) | (opcode << 12) | (rn << 5) | rd
}

/// `DUP` (element) to a vector.
fn dup_element(q: u32, imm5: u32, rn: u32, rd: u32) -> u32 {
    0x0e00_0400 | (q << 30) | (imm5 << 16) | (rn << 5) | rd
}

/// `DUP` (element) to a scalar.
fn dup_scalar(imm5: u32, rn: u32, rd: u32) -> u32 {
    0x5e00_0400 | (imm5 << 16) | (rn << 5) | rd
}

/// `DUP` (general).
pub(crate) fn dup_general(q: u32, imm5: u32, rn: u32, rd: u32) -> u32 {
    0x0e00_0c00 | (q << 30) | (imm5 << 16) | (rn << 5) | rd
}

fn ext(q: u32, rm: u32, index: u32, rn: u32, rd: u32) -> u32 {
    0x2e00_0000 | (q << 30) | (rm << 16) | (index << 11) | (rn << 5) | rd
}

/// `SHRN`/`SHRN2`; `immhb` is twice the result's lane size less the shift.
fn shrn(q: u32, immhb: u32, rn: u32, rd: u32) -> u32 {
    0x0f00_8400 | (q << 30) | (immhb << 16) | (rn << 5) | rd
}

/// `USHLL`/`USHLL2`; `immhb` is the source's lane size plus the shift.
fn ushll(q: u32, immhb: u32, rn: u32, rd: u32) -> u32 {
    0x2f00_a400 | (q << 30) | (immhb << 16) | (rn << 5) | rd
}

/// The `size` and `opc` fields of a single register of `1 << log` bytes.
fn size_opc(log: u32, load: u32) -> u32 {
    let (size, q) = if log == 4 { (0, 2) } else { (log, 0) };
    (size << 30) | ((q | load) << 22)
}

/// The index field of `LDUR`/`STUR` and their writeback forms.
const UNSCALED: u32 = 0;
const POST: u32 = 1;
const PRE: u32 = 3;
/// The other addressing fields of a pair, which also uses `POST` and `PRE`.
const NON_TEMPORAL: u32 = 0;
const OFFSET: u32 = 2;

/// `LDUR`/`STUR`, or `LDR`/`STR` with writeback.
fn unscaled(log: u32, load: u32, mode: u32, imm: i32, rn: u32, rt: u32) -> u32 {
    let imm9 = imm as u32 & 0x1ff;
    0x3c00_0000 | size_opc(log, load) | (imm9 << 12) | (mode << 10) | (rn << 5) | rt
}

/// `LDR`/`STR` with an unsigned offset of `imm12` registers.
fn unsigned_offset(log: u32, load: u32, imm12: u32, rn: u32, rt: u32) -> u32 {
    0x3d00_0000 | size_opc(log, load) | (imm12 << 10) | (rn << 5) | rt
}

/// `LDR`/`STR` with `x<rm>` as the offset, shifted by `log` if `s`.
fn register_offset(log: u32, load: u32, option: u32, s: u32, rm: u32, rn: u32, rt: u32) -> u32 {
    0x3c20_0800 | size_opc(log, load) | (rm << 16) | (option << 13) | (s << 12) | (rn << 5) | rt
}

/// `LDP`, `STP`, `LDNP` or `STNP` of `S`, `D` or `Q`; `imm` counts registers' widths.
fn pair(log: u32, mode: u32, load: u32, imm: i32, rt2: u32, rn: u32, rt: u32) -> u32 {
    let imm7 = imm as u32 & 0x7f;
    0x2c00_0000 | ((log - 2) << 30) | (mode << 23) | (load << 22) | (imm7 << 15) | (rt2 << 10) | (rn << 5) | rt
}

/// Sets `x<rd>` to `x<r> + delta` with `add` or `sub`; `rd` 31 is SP. Two words if
/// `delta` needs more than 12 bits.
fn set_base(rd: u32, r: u32, delta: i32) -> Unit {
    let op = u32::from(delta < 0);
    let (high, low) = (delta.unsigned_abs() >> 12, delta.unsigned_abs() & 0xfff);
    assert!(high < 4096, "{delta} does not fit 24 bits");
    if high == 0 {
        return vec![add_sub_imm(1, op, 0, 0, low, r, rd)];
    }
    vec![
        add_sub_imm(1, op, 0, 1, high, r, rd),
        add_sub_imm(1, op, 0, 0, low, rd, rd),
    ]
}

/// `add x17, sp, #0`
const READ_SP: u32 = 0x9100_03f1;

/// `and x16, x<rn>, #((1 << bits) - 1)`
fn mask_index(rn: u32, bits: u32) -> u32 {
    logical_imm(1, 0, 1, 0, bits - 1, rn, 16)
}

/// `sub x16, x16, #8`
const BIAS_INDEX: u32 = 0xd100_2210;

/// `eor x16, x16, #0xffffffff00000000`
const FLIP_UPPER: u32 = 0xd260_7e10;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn data_words() -> impl Iterator<Item = u32> {
        let mut rng = SplitMix64(1);
        (0..400_000).map(move |_| data_word(&mut rng))
    }

    fn memory_units() -> impl Iterator<Item = Unit> {
        let mut rng = SplitMix64(2);
        (0..200_000).map(move |_| memory_unit(&mut rng))
    }

    fn sext(value: u32, bits: u32) -> i32 {
        ((value << (32 - bits)) as i32) >> (32 - bits)
    }

    /// The word with every register field cleared: the operation, size and immediate.
    fn shape(w: u32) -> u32 {
        // Three same, three same extra and EXT also have Rm.
        let three = w & 0x9f20_0400 == 0x0e20_0400 || w & 0xbf20_8400 == 0x2e00_8400 || w & 0xbfe0_8400 == 0x2e00_0000;
        w & if three { !0x001f_03ff } else { !0x3ff }
    }

    /// Every defined shape the profile draws, from the Arm ARM's encoding tables.
    fn expected_shapes() -> BTreeSet<u32> {
        let mut shapes = BTreeSet::new();
        // Sizes allowed: bit 0 is 8-bit lanes, bit 3 is 64-bit lanes, which need Q.
        const B: u32 = 0b0001;
        const BH: u32 = 0b0011;
        const BHS: u32 = 0b0111;
        const BHSD: u32 = 0b1111;
        const HS: u32 = 0b0110;
        const S: u32 = 0b0100;
        let sized = |shapes: &mut BTreeSet<u32>, base: u32, u: u32, opcode_at: u32, sizes: u32| {
            for size in (0..4).filter(|s| sizes & (1 << s) != 0) {
                for q in 0..2 {
                    if size != 3 || q == 1 {
                        shapes.insert(base | (q << 30) | (u << 29) | (size << 22) | opcode_at);
                    }
                }
            }
        };
        // Three same: (U, opcode, sizes).
        let three_same: &[(u32, u32, u32)] = &[
            (0, 0, BHS),   // shadd
            (1, 0, BHS),   // uhadd
            (0, 1, BHSD),  // sqadd
            (1, 1, BHSD),  // uqadd
            (0, 2, BHS),   // srhadd
            (1, 2, BHS),   // urhadd
            (0, 4, BHS),   // shsub
            (1, 4, BHS),   // uhsub
            (0, 5, BHSD),  // sqsub
            (1, 5, BHSD),  // uqsub
            (0, 6, BHSD),  // cmgt
            (1, 6, BHSD),  // cmhi
            (0, 7, BHSD),  // cmge
            (1, 7, BHSD),  // cmhs
            (0, 8, BHSD),  // sshl
            (1, 8, BHSD),  // ushl
            (0, 9, BHSD),  // sqshl
            (1, 9, BHSD),  // uqshl
            (0, 10, BHSD), // srshl
            (1, 10, BHSD), // urshl
            (0, 11, BHSD), // sqrshl
            (1, 11, BHSD), // uqrshl
            (0, 12, BHS),  // smax
            (1, 12, BHS),  // umax
            (0, 13, BHS),  // smin
            (1, 13, BHS),  // umin
            (0, 14, BHS),  // sabd
            (1, 14, BHS),  // uabd
            (0, 15, BHS),  // saba
            (1, 15, BHS),  // uaba
            (0, 16, BHSD), // add
            (1, 16, BHSD), // sub
            (0, 17, BHSD), // cmtst
            (1, 17, BHSD), // cmeq
            (0, 18, BHS),  // mla
            (1, 18, BHS),  // mls
            (0, 19, BHS),  // mul
            (1, 19, B),    // pmul
            (0, 20, BHS),  // smaxp
            (1, 20, BHS),  // umaxp
            (0, 21, BHS),  // sminp
            (1, 21, BHS),  // uminp
            (0, 22, HS),   // sqdmulh
            (1, 22, HS),   // sqrdmulh
            (0, 23, BHSD), // addp
        ];
        for &(u, opcode, sizes) in three_same {
            sized(&mut shapes, 0x0e20_0400, u, opcode << 11, sizes);
        }
        // and, bic, orr, orn, eor, bsl, bit, bif: `size` picks the operation.
        for op in 0..8 {
            for q in 0..2 {
                shapes.insert(0x0e20_1c00 | (q << 30) | ((op >> 2) << 29) | ((op & 3) << 22));
            }
        }
        // sqrdmlah, sqrdmlsh (FEAT_RDM).
        for opcode in 0..2 {
            sized(&mut shapes, 0x0e00_8400, 1, opcode << 11, HS);
        }
        // Two-register miscellaneous: (U, opcode, sizes).
        let two_misc: &[(u32, u32, u32)] = &[
            (0, 0, BHS),   // rev64
            (1, 0, BH),    // rev32
            (0, 1, B),     // rev16
            (0, 3, BHSD),  // suqadd
            (1, 3, BHSD),  // usqadd
            (0, 4, BHS),   // cls
            (1, 4, BHS),   // clz
            (0, 5, B),     // cnt
            (1, 5, BH),    // not, rbit
            (0, 7, BHSD),  // sqabs
            (1, 7, BHSD),  // sqneg
            (0, 8, BHSD),  // cmgt #0
            (1, 8, BHSD),  // cmge #0
            (0, 9, BHSD),  // cmeq #0
            (1, 9, BHSD),  // cmle #0
            (0, 10, BHSD), // cmlt #0
            (0, 11, BHSD), // abs
            (1, 11, BHSD), // neg
            (0, 18, BHS),  // xtn, xtn2
            (1, 19, BHS),  // shll, shll2
            (0, 28, S),    // urecpe (size 10)
            (1, 28, S),    // ursqrte (size 10)
        ];
        for &(u, opcode, sizes) in two_misc {
            sized(&mut shapes, 0x0e20_0800, u, opcode << 12, sizes);
        }
        for log in 0..4 {
            for index in 0..16 >> log {
                let imm5 = (index << (log + 1)) | (1 << log);
                shapes.insert(0x5e00_0400 | (imm5 << 16)); // dup, scalar
                for q in 0..2 {
                    if log != 3 || q == 1 {
                        shapes.insert(0x0e00_0400 | (q << 30) | (imm5 << 16)); // dup, element
                    }
                }
            }
            for q in 0..2 {
                if log != 3 || q == 1 {
                    shapes.insert(0x0e00_0c00 | (q << 30) | ((1 << log) << 16)); // dup, general
                }
            }
        }
        for q in 0..2 {
            for index in 0..8 << q {
                shapes.insert(0x2e00_0000 | (q << 30) | (index << 11)); // ext
            }
            for log in 0..3 {
                let esize = 8 << log;
                for i in 0..esize {
                    // shrn by 1 to esize; ushll by 0 to esize - 1.
                    shapes.insert(0x0f00_8400 | (q << 30) | ((esize + i) << 16));
                    shapes.insert(0x2f00_a400 | (q << 30) | ((esize + i) << 16));
                }
            }
        }
        shapes
    }

    #[test]
    fn data_words_cover_exactly_the_defined_shapes() {
        let seen: BTreeSet<u32> = data_words().map(shape).collect();
        let expected = expected_shapes();
        let extra: Vec<String> = seen.difference(&expected).map(|w| format!("{w:#010x}")).collect();
        let missing: Vec<String> = expected.difference(&seen).map(|w| format!("{w:#010x}")).collect();
        assert_eq!((extra, missing), (Vec::new(), Vec::new()));
    }

    #[test]
    fn data_words_use_every_vector_register() {
        let (mut rd, mut rn, mut rm) = (0u32, 0u32, 0u32);
        for w in data_words() {
            rd |= 1 << (w & 31);
            // DUP (general) reads x0..x15.
            if w & 0xbfe0_fc00 == 0x0e00_0c00 {
                assert!(matches!((w >> 5) & 31, 0..=15 | 31), "{w:#010x}");
                continue;
            }
            rn |= 1 << ((w >> 5) & 31);
            if w & 0x9f20_0400 == 0x0e20_0400 {
                rm |= 1 << ((w >> 16) & 31);
            }
        }
        assert_eq!((rd, rn, rm), (u32::MAX, u32::MAX, u32::MAX));
    }

    /// One load or store of a unit, as the evaluator saw it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Form {
        /// `uoff`, `unscaled`, `pre`, `post`, `uxtw`, `lsl`, `sxtw`, `sxtx`, `pair`, `pair-nt`, `pair-pre`, `pair-post`.
        name: &'static str,
        /// `x`, `x17` or `sp`.
        base: &'static str,
        /// log2 of one register's bytes.
        log: u32,
        load: bool,
    }

    /// What one access touched.
    struct Access {
        form: Form,
        start: i32,
        end: i32,
        /// The lowest index, for a register offset.
        lowest_index: i32,
    }

    /// Runs one memory unit on scratch offsets: `x0..x2` are 0, 64 and 128.
    /// `x16` is an interval, and `junk` says its upper half was flipped.
    fn evaluate(unit: &[u32]) -> Access {
        let (mut x17, mut sp, mut index) = (None::<i32>, None::<i32>, None::<(i32, i32, bool)>);
        let mut access = None;
        for &w in unit {
            let (rt, rn, rt2) = (w & 31, (w >> 5) & 31, (w >> 10) & 31);
            let imm12 = ((w >> 10) & 0xfff) as i32;
            // add/sub (immediate), 64-bit, no flags, `imm12` or `imm12 << 12`.
            if w & 0xbf80_0000 == 0x9100_0000 {
                let imm = imm12 << if w & (1 << 22) == 0 { 0 } else { 12 };
                let imm = if w & (1 << 30) == 0 { imm } else { -imm };
                let from = |x16: Option<(i32, i32, bool)>| match rn {
                    0..=2 => 64 * rn as i32,
                    31 => sp.expect("sp set in this unit"),
                    16 => x16.expect("x16 set in this unit").0,
                    17 => x17.expect("x17 set in this unit"),
                    _ => panic!("{w:#010x}: from x{rn}"),
                };
                match rt {
                    16 => {
                        let (lo, hi, junk) = index.expect("x16 masked first");
                        assert!(rn == 16 && !junk, "{w:#010x}");
                        index = Some((lo + imm, hi + imm, junk));
                    }
                    17 => {
                        assert!(rn != 31 || imm == 0, "{w:#010x}");
                        x17 = Some(from(index) + imm);
                    }
                    31 => {
                        assert!(rn <= 2, "{w:#010x}: sp from x{rn}");
                        sp = Some(from(index) + imm);
                    }
                    _ => panic!("{w:#010x}: writes x{rt}"),
                }
                continue;
            }
            // and x16, x<n>, #(2^(imms + 1) - 1)
            if w & 0xffff_001f == 0x9240_0010 {
                index = Some((0, (2 << rt2) - 1, false));
                continue;
            }
            if w == 0xd260_7e10 {
                // eor x16, x16, #0xffffffff00000000
                index.as_mut().expect("x16 masked first").2 = true;
                continue;
            }
            // eor x<d>, x<d>, x17
            if w & 0xffff_0000 == 0xca11_0000 {
                assert!(rt == rn && (3..=15).contains(&rt) && x17.is_some(), "{w:#010x}");
                continue;
            }
            assert!(access.is_none(), "{unit:08x?}: two accesses");
            let base = |x17: Option<i32>, sp: Option<i32>| match rn {
                0..=2 => (64 * rn as i32, "x"),
                17 => (x17.expect("x17 set in this unit"), "x17"),
                31 => {
                    let at = sp.expect("sp set in this unit");
                    assert_eq!(at % 16, 0, "{unit:08x?}: unaligned sp as a base");
                    (at, "sp")
                }
                _ => panic!("{w:#010x}: base x{rn}"),
            };
            let (at, kind) = base(x17, sp);
            let load = w & (1 << 22) != 0;
            // The access, the written-back base, and the register offset's lowest index.
            let (name, log, start, len, after, lowest) = if w & 0x3e00_0000 == 0x2c00_0000 {
                let opc = w >> 30;
                assert!(opc < 3, "{w:#010x}");
                let log = 2 + opc;
                let imm = sext((w >> 15) & 0x7f, 7) << log;
                let (name, start, after) = match (w >> 23) & 3 {
                    0 => ("pair-nt", at + imm, None),
                    1 => ("pair-post", at, Some(at + imm)),
                    2 => ("pair", at + imm, None),
                    _ => ("pair-pre", at + imm, Some(at + imm)),
                };
                assert!(!load || rt != rt2, "{w:#010x}: load pair into one register");
                (name, log, start, 2 << log, after, 0)
            } else {
                let (size, opc) = (w >> 30, (w >> 22) & 3);
                let log = if opc >= 2 {
                    assert_eq!(size, 0, "{w:#010x}: size of a Q access");
                    4
                } else {
                    size
                };
                if w & 0x3f00_0000 == 0x3d00_0000 {
                    ("uoff", log, at + (imm12 << log), 1 << log, None, 0)
                } else if w & 0x3f20_0c00 == 0x3c20_0800 {
                    let zero = (w >> 16) & 31 == 31;
                    let (lo, hi, junk) = if zero {
                        (0, 0, false)
                    } else {
                        assert_eq!((w >> 16) & 31, 16, "{w:#010x}: index register");
                        index.expect("x16 masked in this unit")
                    };
                    let name = match (w >> 13) & 7 {
                        0b010 => "uxtw",
                        0b011 => "lsl",
                        0b110 => "sxtw",
                        0b111 => "sxtx",
                        other => panic!("{w:#010x}: option {other}"),
                    };
                    // Flipped upper bits are harmless only when a W extend drops them.
                    assert_eq!(junk, !zero && matches!(name, "uxtw" | "sxtw"), "{unit:08x?}");
                    assert!(name != "uxtw" || lo >= 0, "{unit:08x?}: negative uxtw");
                    let shift = if w & (1 << 12) != 0 { log } else { 0 };
                    let (first, last) = (at + (lo << shift), at + (hi << shift));
                    (name, log, first, last - first + (1 << log), None, lo)
                } else if w & 0x3f20_0000 == 0x3c00_0000 {
                    let imm = sext((w >> 12) & 0x1ff, 9);
                    match (w >> 10) & 3 {
                        0 => ("unscaled", log, at + imm, 1 << log, None, 0),
                        1 => ("post", log, at, 1 << log, Some(at + imm), 0),
                        3 => ("pre", log, at + imm, 1 << log, Some(at + imm), 0),
                        _ => panic!("{w:#010x}: unprivileged"),
                    }
                } else {
                    panic!("{w:#010x}: unexpected word");
                }
            };
            if let Some(after) = after {
                match rn {
                    17 => x17 = Some(after),
                    31 => sp = Some(after),
                    _ => panic!("{w:#010x}: writeback to a fixed base"),
                }
            }
            access = Some(Access {
                form: Form {
                    name,
                    base: kind,
                    log,
                    load,
                },
                start,
                end: start + len,
                lowest_index: lowest,
            });
        }
        // A base the unit set is folded, so a wrong writeback reaches the digest.
        let access = access.unwrap_or_else(|| panic!("{unit:08x?}: no access"));
        if access.form.base != "x" {
            let fold = unit.last().unwrap();
            assert_eq!(fold & 0xffff_0000, 0xca11_0000, "{unit:08x?}: base not folded");
        }
        if access.form.base == "sp" {
            // add x17, sp, #0
            assert_eq!(unit[unit.len() - 2], 0x9100_03f1, "{unit:08x?}: sp not read");
        }
        access
    }

    #[test]
    fn memory_accesses_stay_in_scratch_and_reach_both_ends() {
        let mut reach = std::collections::BTreeMap::new();
        for unit in memory_units() {
            let a = evaluate(&unit);
            assert!(0 <= a.start && a.end <= 256, "{unit:08x?}: {}..{}", a.start, a.end);
            let r = reach
                .entry((a.form.name, a.form.base))
                .or_insert((i32::MAX, i32::MIN, 0));
            *r = (r.0.min(a.start), r.1.max(a.end), r.2.min(a.lowest_index));
        }
        for ((name, base), (lowest, highest, index)) in reach {
            assert_eq!((lowest, highest), (0, 256), "{name} from {base}");
            let signed = matches!(name, "lsl" | "sxtw" | "sxtx");
            assert_eq!(index, if signed { -8 } else { 0 }, "{name} from {base}");
        }
    }

    #[test]
    fn every_addressing_form_size_and_base_appears() {
        let seen: BTreeSet<Form> = memory_units().map(|u| evaluate(&u).form).collect();
        let mut expected = BTreeSet::new();
        for load in [false, true] {
            for (name, bases) in [
                ("uoff", &["x", "x17", "sp"][..]),
                ("unscaled", &["x", "x17", "sp"]),
                ("uxtw", &["x", "x17", "sp"]),
                ("lsl", &["x", "x17", "sp"]),
                ("sxtw", &["x", "x17", "sp"]),
                ("sxtx", &["x", "x17", "sp"]),
                ("pre", &["x17", "sp"]),
                ("post", &["x17", "sp"]),
                ("pair", &["x", "x17", "sp"]),
                ("pair-nt", &["x", "x17", "sp"]),
                ("pair-pre", &["x17", "sp"]),
                ("pair-post", &["x17", "sp"]),
            ] {
                let logs = if name.starts_with("pair") { 2..5 } else { 0..5 };
                for &base in bases {
                    for log in logs.clone() {
                        expected.insert(Form { name, base, log, load });
                    }
                }
            }
        }
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_register_offset_is_drawn_with_and_without_shift() {
        let mut seen = BTreeSet::new();
        for unit in memory_units() {
            for &w in unit.iter().filter(|&&w| w & 0x3f20_0c00 == 0x3c20_0800) {
                seen.insert(((w >> 30), (w >> 23) & 1, (w >> 12) & 1));
            }
        }
        // B, H, S, D and Q, each with S 0 and 1.
        assert_eq!(seen.len(), 10, "{seen:?}");
    }

    /// A lowering that truncates a large immediate differs only above the low bits.
    #[test]
    fn unsigned_offsets_use_every_imm12_bit() {
        let mut bits = std::collections::BTreeMap::new();
        for unit in memory_units() {
            for &w in unit.iter().filter(|&&w| w & 0x3f00_0000 == 0x3d00_0000) {
                let log = if (w >> 23) & 1 == 1 { 4 } else { w >> 30 };
                *bits.entry((log, (w >> 22) & 1)).or_insert(0u32) |= (w >> 10) & 0xfff;
            }
        }
        assert_eq!(bits.len(), 10);
        assert!(bits.values().all(|&b| b == 0xfff), "{bits:x?}");
    }

    /// `XZR` as the index and as the source of `DUP`: a lowering that reads SP for
    /// register 31 differs there.
    #[test]
    fn register_31_is_read_as_zero() {
        let mut indexed = BTreeSet::new();
        for unit in memory_units() {
            for &w in &unit {
                if w & 0x3f20_0c00 == 0x3c20_0800 && (w >> 16) & 31 == 31 {
                    indexed.insert(((w >> 22) & 1, (w >> 13) & 7));
                }
            }
        }
        // Loads and stores, each with all four extends.
        assert_eq!(indexed.len(), 8, "{indexed:?}");
        assert!(
            data_words().any(|w| w & 0xbfe0_ffe0 == 0x0e00_0fe0),
            "no DUP from WZR or XZR"
        );
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        assert_eq!(three_same(0, 0, 0, 0, 3, 2, 1), 0x0e23_0441); // shadd v1.8b, v2.8b, v3.8b
        assert_eq!(three_same(1, 1, 0, 5, 29, 30, 31), 0x6e3d_2fdf); // uqsub v31.16b, v30.16b, v29.16b
        assert_eq!(three_same(1, 0, 3, 16, 6, 5, 4), 0x4ee6_84a4); // add v4.2d, v5.2d, v6.2d
        assert_eq!(three_same(0, 0, 0, 3, 9, 8, 7), 0x0e29_1d07); // and v7.8b, v8.8b, v9.8b
        assert_eq!(three_same(1, 1, 3, 3, 12, 11, 10), 0x6eec_1d6a); // bif v10.16b, v11.16b, v12.16b
        assert_eq!(three_same(1, 1, 0, 19, 15, 14, 13), 0x6e2f_9dcd); // pmul v13.16b, v14.16b, v15.16b
        assert_eq!(three_same(1, 1, 2, 22, 18, 17, 16), 0x6eb2_b630); // sqrdmulh v16.4s, v17.4s, v18.4s
        assert_eq!(three_same(1, 0, 1, 23, 21, 20, 19), 0x4e75_be93); // addp v19.8h, v20.8h, v21.8h
        assert_eq!(three_same(1, 0, 3, 8, 24, 23, 22), 0x4ef8_46f6); // sshl v22.2d, v23.2d, v24.2d
        assert_eq!(three_same(0, 1, 1, 21, 27, 26, 25), 0x2e7b_af59); // uminp v25.4h, v26.4h, v27.4h
        assert_eq!(rdm(0, 1, 0, 3, 2, 1), 0x2e43_8441); // sqrdmlah v1.4h, v2.4h, v3.4h
        assert_eq!(rdm(1, 2, 1, 17, 0, 31), 0x6e91_8c1f); // sqrdmlsh v31.4s, v0.4s, v17.4s
        assert_eq!(two_misc(0, 0, 0, 0, 2, 1), 0x0e20_0841); // rev64 v1.8b, v2.8b
        assert_eq!(two_misc(1, 0, 0, 1, 4, 3), 0x4e20_1883); // rev16 v3.16b, v4.16b
        assert_eq!(two_misc(1, 1, 1, 0, 6, 5), 0x6e60_08c5); // rev32 v5.8h, v6.8h
        assert_eq!(two_misc(1, 0, 3, 3, 8, 7), 0x4ee0_3907); // suqadd v7.2d, v8.2d
        assert_eq!(two_misc(1, 0, 2, 4, 10, 9), 0x4ea0_4949); // cls v9.4s, v10.4s
        assert_eq!(two_misc(0, 0, 0, 5, 12, 11), 0x0e20_598b); // cnt v11.8b, v12.8b
        assert_eq!(two_misc(1, 1, 0, 5, 14, 13), 0x6e20_59cd); // mvn v13.16b, v14.16b
        assert_eq!(two_misc(0, 1, 1, 5, 16, 15), 0x2e60_5a0f); // rbit v15.8b, v16.8b
        assert_eq!(two_misc(1, 1, 3, 7, 18, 17), 0x6ee0_7a51); // sqneg v17.2d, v18.2d
        assert_eq!(two_misc(0, 1, 2, 9, 20, 19), 0x2ea0_9a93); // cmle v19.2s, v20.2s, #0
        assert_eq!(two_misc(1, 0, 0, 10, 22, 21), 0x4e20_aad5); // cmlt v21.16b, v22.16b, #0
        assert_eq!(two_misc(1, 0, 1, 11, 24, 23), 0x4e60_bb17); // abs v23.8h, v24.8h
        assert_eq!(two_misc(1, 1, 3, 11, 26, 25), 0x6ee0_bb59); // neg v25.2d, v26.2d
        assert_eq!(two_misc(0, 0, 2, 28, 28, 27), 0x0ea1_cb9b); // urecpe v27.2s, v28.2s
        assert_eq!(two_misc(1, 1, 2, 28, 30, 29), 0x6ea1_cbdd); // ursqrte v29.4s, v30.4s
        assert_eq!(two_misc(0, 0, 0, 18, 2, 1), 0x0e21_2841); // xtn v1.8b, v2.8h
        assert_eq!(two_misc(1, 0, 2, 18, 4, 3), 0x4ea1_2883); // xtn2 v3.4s, v4.2d
        assert_eq!(two_misc(0, 1, 0, 19, 6, 5), 0x2e21_38c5); // shll v5.8h, v6.8b, #8
        assert_eq!(two_misc(1, 1, 2, 19, 8, 7), 0x6ea1_3907); // shll2 v7.2d, v8.4s, #32
        assert_eq!(dup_element(0, 31, 2, 1), 0x0e1f_0441); // dup v1.8b, v2.b[15]
        assert_eq!(dup_element(0, 14, 4, 3), 0x0e0e_0483); // dup v3.4h, v4.h[3]
        assert_eq!(dup_element(1, 20, 6, 5), 0x4e14_04c5); // dup v5.4s, v6.s[2]
        assert_eq!(dup_element(1, 24, 8, 7), 0x4e18_0507); // dup v7.2d, v8.d[1]
        assert_eq!(dup_scalar(15, 10, 9), 0x5e0f_0549); // dup b9, v10.b[7]
        assert_eq!(dup_scalar(22, 12, 11), 0x5e16_058b); // dup h11, v12.h[5]
        assert_eq!(dup_scalar(28, 14, 13), 0x5e1c_05cd); // dup s13, v14.s[3]
        assert_eq!(dup_scalar(8, 16, 15), 0x5e08_060f); // dup d15, v16.d[0]
        assert_eq!(dup_general(1, 1, 3, 17), 0x4e01_0c71); // dup v17.16b, w3
        assert_eq!(dup_general(0, 2, 4, 18), 0x0e02_0c92); // dup v18.4h, w4
        assert_eq!(dup_general(0, 4, 15, 19), 0x0e04_0df3); // dup v19.2s, w15
        assert_eq!(dup_general(1, 8, 5, 20), 0x4e08_0cb4); // dup v20.2d, x5
        assert_eq!(ext(0, 3, 7, 2, 1), 0x2e03_3841); // ext v1.8b, v2.8b, v3.8b, #7
        assert_eq!(ext(1, 6, 15, 5, 4), 0x6e06_78a4); // ext v4.16b, v5.16b, v6.16b, #15
        assert_eq!(shrn(0, 15, 2, 1), 0x0f0f_8441); // shrn v1.8b, v2.8h, #1
        assert_eq!(shrn(1, 16, 4, 3), 0x4f10_8483); // shrn2 v3.8h, v4.4s, #16
        assert_eq!(shrn(0, 32, 6, 5), 0x0f20_84c5); // shrn v5.2s, v6.2d, #32
        assert_eq!(ushll(0, 8, 8, 7), 0x2f08_a507); // ushll v7.8h, v8.8b, #0
        assert_eq!(ushll(1, 31, 10, 9), 0x6f1f_a549); // ushll2 v9.4s, v10.8h, #15
        assert_eq!(ushll(0, 63, 12, 11), 0x2f3f_a58b); // ushll v11.2d, v12.2s, #31
        assert_eq!(unscaled(0, 1, UNSCALED, -256, 0, 1), 0x3c50_0001); // ldur b1, [x0, #-256]
        assert_eq!(unscaled(1, 0, UNSCALED, 255, 1, 2), 0x7c0f_f022); // stur h2, [x1, #255]
        assert_eq!(unscaled(2, 1, UNSCALED, 1, 2, 3), 0xbc40_1043); // ldur s3, [x2, #1]
        assert_eq!(unscaled(3, 0, UNSCALED, -1, 17, 4), 0xfc1f_f224); // stur d4, [x17, #-1]
        assert_eq!(unscaled(4, 1, UNSCALED, 16, 31, 5), 0x3cc1_03e5); // ldur q5, [sp, #16]
        assert_eq!(unscaled(4, 0, UNSCALED, 0, 0, 6), 0x3c80_0006); // stur q6, [x0]
        assert_eq!(unscaled(0, 1, POST, 255, 17, 7), 0x3c4f_f627); // ldr b7, [x17], #255
        assert_eq!(unscaled(1, 0, PRE, -256, 17, 8), 0x7c10_0e28); // str h8, [x17, #-256]!
        assert_eq!(unscaled(2, 1, PRE, -4, 31, 9), 0xbc5f_cfe9); // ldr s9, [sp, #-4]!
        assert_eq!(unscaled(3, 0, POST, 8, 31, 10), 0xfc00_87ea); // str d10, [sp], #8
        assert_eq!(unscaled(4, 1, PRE, 16, 17, 11), 0x3cc1_0e2b); // ldr q11, [x17, #16]!
        assert_eq!(unscaled(4, 0, POST, -16, 17, 12), 0x3c9f_062c); // str q12, [x17], #-16
        assert_eq!(unsigned_offset(0, 1, 4095, 0, 13), 0x3d7f_fc0d); // ldr b13, [x0, #4095]
        assert_eq!(unsigned_offset(1, 0, 1, 1, 14), 0x7d00_042e); // str h14, [x1, #2]
        assert_eq!(unsigned_offset(2, 1, 1, 2, 15), 0xbd40_044f); // ldr s15, [x2, #4]
        assert_eq!(unsigned_offset(3, 0, 1, 31, 16), 0xfd00_07f0); // str d16, [sp, #8]
        assert_eq!(unsigned_offset(4, 1, 2, 0, 17), 0x3dc0_0811); // ldr q17, [x0, #32]
        assert_eq!(unsigned_offset(4, 0, 15, 1, 18), 0x3d80_3c32); // str q18, [x1, #240]
        assert_eq!(register_offset(0, 1, 0b011, 0, 16, 0, 1), 0x3c70_6801); // ldr b1, [x0, x16]
        assert_eq!(register_offset(1, 0, 0b011, 1, 16, 1, 2), 0x7c30_7822); // str h2, [x1, x16, lsl #1]
        assert_eq!(register_offset(2, 1, 0b010, 0, 16, 2, 3), 0xbc70_4843); // ldr s3, [x2, w16, uxtw]
        assert_eq!(register_offset(3, 0, 0b010, 1, 16, 31, 4), 0xfc30_5be4); // str d4, [sp, w16, uxtw #3]
        assert_eq!(register_offset(4, 1, 0b110, 1, 16, 0, 5), 0x3cf0_d805); // ldr q5, [x0, w16, sxtw #4]
        assert_eq!(register_offset(4, 0, 0b111, 0, 16, 2, 6), 0x3cb0_e846); // str q6, [x2, x16, sxtx]
        assert_eq!(register_offset(3, 1, 0b111, 1, 16, 2, 7), 0xfc70_f847); // ldr d7, [x2, x16, sxtx #3]
        assert_eq!(register_offset(0, 1, 0b011, 1, 16, 0, 8), 0x3c70_7808); // ldr b8, [x0, x16, lsl #0]
        assert_eq!(pair(2, OFFSET, 0, -64, 2, 0, 1), 0x2d20_0801); // stp s1, s2, [x0, #-256]
        assert_eq!(pair(2, OFFSET, 1, 63, 4, 1, 3), 0x2d5f_9023); // ldp s3, s4, [x1, #252]
        assert_eq!(pair(3, OFFSET, 0, 1, 6, 2, 5), 0x6d00_9845); // stp d5, d6, [x2, #8]
        assert_eq!(pair(3, POST, 1, -64, 8, 17, 7), 0x6ce0_2227); // ldp d7, d8, [x17], #-512
        assert_eq!(pair(4, PRE, 0, -4, 10, 31, 9), 0xadbe_2be9); // stp q9, q10, [sp, #-64]!
        assert_eq!(pair(4, PRE, 1, 63, 12, 17, 11), 0xaddf_b22b); // ldp q11, q12, [x17, #1008]!
        assert_eq!(pair(2, NON_TEMPORAL, 1, 1, 14, 0, 13), 0x2c40_b80d); // ldnp s13, s14, [x0, #4]
        assert_eq!(pair(4, NON_TEMPORAL, 0, 2, 15, 1, 15), 0xac01_3c2f); // stnp q15, q15, [x1, #32]
        assert_eq!(pair(3, NON_TEMPORAL, 1, 0, 17, 31, 16), 0x6c40_47f0); // ldnp d16, d17, [sp]
        assert_eq!(register_offset(0, 1, 0b011, 0, 31, 0, 1), 0x3c7f_6801); // ldr b1, [x0, xzr]
        assert_eq!(register_offset(4, 0, 0b010, 1, 31, 31, 6), 0x3cbf_5be6); // str q6, [sp, wzr, uxtw #4]
        assert_eq!(register_offset(3, 1, 0b111, 1, 31, 17, 7), 0xfc7f_fa27); // ldr d7, [x17, xzr, sxtx #3]
        assert_eq!(register_offset(1, 0, 0b110, 0, 31, 1, 2), 0x7c3f_c822); // str h2, [x1, wzr, sxtw]
        assert_eq!(set_base(17, 2, 120), [0x9101_e051]); // add x17, x2, #120
        assert_eq!(set_base(17, 0, -255), [0xd103_fc11]); // sub x17, x0, #255
        assert_eq!(set_base(31, 1, 48), [0x9100_c03f]); // add sp, x1, #48
        // sub x17, x1, #15, lsl #12; sub x17, x17, #3952
        assert_eq!(set_base(17, 1, -65392), [0xd140_3c31, 0xd13d_c231]);
        assert_eq!(set_base(17, 0, 12288 + 3952), [0x9140_0c11, 0x913d_c231]); // add x17, x0, #3, lsl #12
        assert_eq!(READ_SP, 0x9100_03f1); // add x17, sp, #0
        assert_eq!(mask_index(9, 3), 0x9240_0930); // and x16, x9, #7
        assert_eq!(mask_index(9, 4), 0x9240_0d30); // and x16, x9, #15
        assert_eq!(BIAS_INDEX, 0xd100_2210); // sub x16, x16, #8
        assert_eq!(FLIP_UPPER, 0xd260_7e10); // eor x16, x16, #0xffffffff00000000
    }
}
