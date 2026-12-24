//! What the `vector-fp` profile draws besides integer words and forward branches:
//! AdvSIMD floating-point `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMLA` and `FMLS` on
//! `.2S`, `.4S` and `.2D`, `FMUL`, `FMLA` and `FMLS` by element, also scalar
//! `S` and `D`, and the floating-point values the registers start each pass with.
//!
//! Every word is defined, and with `FPCR` 0 has one architectural result.

use crate::r#gen::SplitMix64;
use crate::structured::{Unit, move_wide};
use crate::vector::{dup_general, three_same, vreg, within};

/// `(U, a, opcode)` of `FADD`, `FSUB`, `FDIV`, `FMUL`, `FMLA` and `FMLS`, three
/// same; `a` is bit 23. Those from `MULTIPLY` on multiply.
const THREE_SAME: [(u32, u32, u32); 6] = [
    (0, 0, 0b11010),
    (0, 1, 0b11010),
    (1, 0, 0b11111),
    (1, 0, 0b11011),
    (0, 0, 0b11001),
    (0, 1, 0b11001),
];
const MULTIPLY: usize = 3;

/// The opcodes of `FMLA`, `FMLS` and `FMUL` by element.
const BY_ELEMENT: [u32; 3] = [0b0001, 0b0101, 0b1001];

/// The `Rd`, `Rn` and `Rm` of one word. `Rd` is often also a source, so that a
/// lowering which writes `Vd` before it has read every operand differs.
fn registers(rng: &mut SplitMix64) -> (u32, u32, u32) {
    let (rn, rm) = (vreg(rng), vreg(rng));
    let rd = match rng.below(8) {
        0 => rn,
        1 => rm,
        _ => rng.below(32),
    };
    (rd, rn, rm)
}

/// One three-same word.
pub(crate) fn three_same_word(rng: &mut SplitMix64) -> u32 {
    let regs = registers(rng);
    three_same_of(rng, 0, regs)
}

/// One by-element word.
pub(crate) fn by_element_word(rng: &mut SplitMix64) -> u32 {
    let regs = registers(rng);
    by_element_of(rng, regs)
}

/// A three-same word of `THREE_SAME[first..]`, in `.2S`, `.4S` or `.2D`.
fn three_same_of(rng: &mut SplitMix64, first: usize, (rd, rn, rm): (u32, u32, u32)) -> u32 {
    let (u, a, opcode) = THREE_SAME[first + rng.below((THREE_SAME.len() - first) as u64) as usize];
    let (q, sz) = [(0, 0), (1, 0), (1, 1)][rng.below(3) as usize];
    three_same(q, u, (a << 1) | sz, opcode, rm, rn, rd)
}

/// A by-element word in `.2S`, `.4S`, `.2D`, `S` or `D`, with any index.
fn by_element_of(rng: &mut SplitMix64, (rd, rn, rm): (u32, u32, u32)) -> u32 {
    let opcode = BY_ELEMENT[rng.below(3) as usize];
    // `None` is a scalar.
    let (q, double) = [
        (Some(0), false),
        (Some(1), false),
        (Some(1), true),
        (None, false),
        (None, true),
    ][rng.below(5) as usize];
    let index = rng.below(if double { 2 } else { 4 });
    by_element(q, double, opcode, index, rm, rn, rd)
}

/// Single-precision lanes where behaviour differs: signed zeros, infinities,
/// ±1 and 1 + an ulp, the subnormal and normal limits of both signs, and
/// signalling and quiet NaNs of both signs with different payloads.
pub(crate) const S_EDGES: [u32; 20] = [
    0x0000_0000,
    0x8000_0000,
    0x7f80_0000,
    0xff80_0000,
    0x3f80_0000,
    0xbf80_0000,
    0x3f80_0001,
    0x0000_0001,
    0x8000_0001,
    0x007f_ffff,
    0x807f_ffff,
    0x0080_0000,
    0x8080_0000,
    0x7f7f_ffff,
    0xff7f_ffff,
    0x7f80_0001,
    0xffa0_beef,
    0x7fc0_0000,
    0x7fc0_beef,
    0xffd5_5555,
];

/// The same in double precision.
pub(crate) const D_EDGES: [u64; 20] = [
    0x0000_0000_0000_0000,
    0x8000_0000_0000_0000,
    0x7ff0_0000_0000_0000,
    0xfff0_0000_0000_0000,
    0x3ff0_0000_0000_0000,
    0xbff0_0000_0000_0000,
    0x3ff0_0000_0000_0001,
    0x0000_0000_0000_0001,
    0x8000_0000_0000_0001,
    0x000f_ffff_ffff_ffff,
    0x800f_ffff_ffff_ffff,
    0x0010_0000_0000_0000,
    0x8010_0000_0000_0000,
    0x7fef_ffff_ffff_ffff,
    0xffef_ffff_ffff_ffff,
    0x7ff0_0000_0000_0001,
    0xfff4_0000_dead_beef,
    0x7ff8_0000_0000_0000,
    0x7ff8_0000_dead_beef,
    0xfffd_5555_5555_5555,
];

/// The sign and fraction bits of two `S` lanes, and of one `D` lane: what
/// changes from pass to pass in a number whose exponent stays.
const S_VARY: u64 = 0x807f_ffff_807f_ffff;
const D_VARY: u64 = 0x800f_ffff_ffff_ffff;

/// An exponent for a number of which a few multiply and add with rounding:
/// near the bias, or near half or three halves of it, so that products reach the
/// subnormal and overflow limits.
fn exponent(rng: &mut SplitMix64, bias: i32) -> u64 {
    let base = [bias, bias, (bias + 1) / 2, bias + bias / 2][rng.below(4) as usize];
    (base + within(rng, -4, 4)) as u64
}

fn s_number(rng: &mut SplitMix64) -> u32 {
    let exp = exponent(rng, 127) as u32;
    (rng.next() as u32 & S_VARY as u32) | (exp << 23)
}

fn d_number(rng: &mut SplitMix64) -> u64 {
    let exp = exponent(rng, 1023);
    (rng.next() & D_VARY) | (exp << 52)
}

fn lanes(low: u32, high: u32) -> u64 {
    u64::from(low) | u64::from(high) << 32
}

/// What one half of a vector register starts a pass with, and the bits of the
/// pass's random value that are then flipped in it: none for edge values, the
/// signs and fractions of numbers, or all.
pub(crate) fn register_half(rng: &mut SplitMix64) -> (u64, u64) {
    match rng.below(8) {
        0 => (D_EDGES[rng.below(D_EDGES.len() as u64) as usize], 0),
        1 => {
            let mut edge = || S_EDGES[rng.below(S_EDGES.len() as u64) as usize];
            (lanes(edge(), edge()), 0)
        }
        2 | 3 => (d_number(rng), D_VARY),
        4 | 5 => (lanes(s_number(rng), s_number(rng)), S_VARY),
        _ => (rng.next(), u64::MAX),
    }
}

/// A NaN of one lane: signalling or quiet, either sign, any payload.
fn nan(rng: &mut SplitMix64, double: bool) -> u64 {
    let (exp, quiet, sign) = if double {
        (0x7ff0_0000_0000_0000, 1 << 51, 63)
    } else {
        (0x7f80_0000, 1 << 22, 31)
    };
    let signalling = rng.below(2) == 0;
    // A signalling NaN's payload is not zero.
    let payload = if signalling {
        1 + rng.next() % (quiet - 1)
    } else {
        quiet | (rng.next() % quiet)
    };
    (u64::from(rng.below(2)) << sign) | exp | payload
}

/// A lane that is not a NaN, from the edges.
fn number(rng: &mut SplitMix64, double: bool) -> u64 {
    loop {
        let i = rng.below(S_EDGES.len() as u64) as usize;
        let (value, is_nan) = if double {
            (D_EDGES[i], f64::from_bits(D_EDGES[i]).is_nan())
        } else {
            (u64::from(S_EDGES[i]), f32::from_bits(S_EDGES[i]).is_nan())
        };
        if !is_nan {
            return value;
        }
    }
}

/// An infinity or a zero, of either sign.
fn infinity_or_zero(rng: &mut SplitMix64, infinity: bool, double: bool) -> u64 {
    let (inf, sign) = if double {
        (0x7ff0_0000_0000_0000, 63)
    } else {
        (0x7f80_0000, 31)
    };
    (u64::from(rng.below(2)) << sign) | if infinity { inf } else { 0 }
}

/// Sets both halves of `v<r>` to `value`: `movz` and `movk` to `x17`, then
/// `dup v<r>.2d, x17`.
fn set_vector(unit: &mut Unit, r: u32, value: u64) {
    unit.push(move_wide(1, 2, 0, value as u32 & 0xffff, 17));
    for hw in 1..4 {
        let imm16 = (value >> (16 * hw)) as u32 & 0xffff;
        if imm16 != 0 {
            unit.push(move_wide(1, 3, hw, imm16, 17));
        }
    }
    unit.push(dup_general(1, 8, 17, r));
}

/// Whether the word is `FMLA` or `FMLS`, which also read `Vd`.
fn accumulates(word: u32) -> bool {
    // Bit 24 is set by element.
    if word & (1 << 24) != 0 {
        word & 0xf000 != 0x9000
    } else {
        word & 0xfc00 == 0xcc00
    }
}

/// One FP word on operands this unit first sets, the same in every pass, so that
/// its lanes meet what random ones rarely do: `inf * 0`, mostly with a
/// quiet-NaN addend, or two or three NaN operands.
pub(crate) fn special_unit(rng: &mut SplitMix64) -> Unit {
    let rd = vreg(rng);
    let rn = loop {
        let r = vreg(rng);
        if r != rd {
            break r;
        }
    };
    let rm = loop {
        let r = vreg(rng);
        if r != rd && r != rn {
            break r;
        }
    };
    let inf_zero = rng.below(2) == 0;
    let word = if rng.below(2) == 0 {
        three_same_of(rng, if inf_zero { MULTIPLY } else { 0 }, (rd, rn, rm))
    } else {
        by_element_of(rng, (rd, rn, rm))
    };
    // `sz`, or the low bit of `size` by element.
    let double = word & (1 << 22) != 0;
    // The same in every lane, so that each lane of a by-element word, which has one `m`, is as chosen: which
    // operand is the infinity, and which of `d`, `n` and `m` is not a NaN (0: none). Only `FMLA` and `FMLS`
    // read `d`, so for the others it is `d` or none.
    let n_infinite = rng.below(2) == 0;
    let other = rng.below(if accumulates(word) { 4 } else { 2 });
    let mut lane = || {
        if inf_zero {
            let d = match rng.below(8) {
                0 => number(rng, double),
                _ => nan(rng, double), // half of these are quiet
            };
            let n = infinity_or_zero(rng, n_infinite, double);
            let m = infinity_or_zero(rng, !n_infinite, double);
            // Three in four addends that are NaNs are quiet.
            let quiet = if double { 1 << 51 } else { 1 << 22 };
            let is_nan = if double {
                f64::from_bits(d).is_nan()
            } else {
                f32::from_bits(d as u32).is_nan()
            };
            let d = if is_nan && rng.below(2) == 0 { d | quiet } else { d };
            [d, n, m]
        } else {
            [1, 2, 3].map(|i| {
                if i == other {
                    number(rng, double)
                } else {
                    nan(rng, double)
                }
            })
        }
    };
    let values = if double {
        lane()
    } else {
        let (low, high) = (lane(), lane());
        [0, 1, 2].map(|i| low[i] | high[i] << 32)
    };
    let mut unit = Vec::new();
    for (r, value) in [rd, rn, rm].into_iter().zip(values) {
        set_vector(&mut unit, r, value);
    }
    unit.push(word);
    unit
}

// Encodings. `templates_match_gas` pins each against GNU `as`, with `three_same`.

/// AdvSIMD floating point by element: a vector of `q`, or a scalar if `q` is `None`.
fn by_element(q: Option<u32>, double: bool, opcode: u32, index: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    let base = match q {
        Some(q) => 0x0f00_0000 | (q << 30),
        None => 0x5f00_0000,
    };
    // `S` indexes are H:L; a `D` index is H.
    let (size, h, l) = if double {
        (3, index, 0)
    } else {
        (2, index >> 1, index & 1)
    };
    // Bit 4 of `rm` is M, bit 20.
    base | (size << 22) | (l << 21) | (rm << 16) | (opcode << 12) | (h << 11) | (rn << 5) | rd
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn words() -> impl Iterator<Item = u32> {
        let mut rng = SplitMix64(1);
        (0..100_000).flat_map(move |_| [three_same_word(&mut rng), by_element_word(&mut rng)])
    }

    fn special_units() -> impl Iterator<Item = Unit> {
        let mut rng = SplitMix64(2);
        (0..100_000).map(move |_| special_unit(&mut rng))
    }

    /// The word with every register field cleared: the operation, size and index.
    fn shape(w: u32) -> u32 {
        w & !0x001f_03ff
    }

    fn is_by_element(w: u32) -> bool {
        w & 0x9f00_0400 == 0x0f00_0000 || w & 0xdf00_0400 == 0x5f00_0000
    }

    /// Every shape the profile draws, from the Arm ARM's encoding tables.
    fn expected_shapes() -> BTreeSet<u32> {
        let mut shapes = BTreeSet::new();
        // fadd, fsub, fmul, fdiv, fmla, fmls in .2s, .4s and .2d.
        for base in [
            0x0e20_d400,
            0x0ea0_d400,
            0x2e20_dc00,
            0x2e20_fc00,
            0x0e20_cc00,
            0x0ea0_cc00,
        ] {
            shapes.extend([base, base | 1 << 30, base | 1 << 30 | 1 << 22]);
        }
        // fmla, fmls, fmul by element: .2s, .4s and s with index H:L, .2d and d with index H.
        for opcode in [0x1000, 0x5000, 0x9000] {
            for base in [0x0f80_0000, 0x4f80_0000, 0x5f80_0000] {
                for (h, l) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    shapes.insert(base | opcode | h << 11 | l << 21);
                }
            }
            for base in [0x4fc0_0000, 0x5fc0_0000] {
                for h in 0..2 {
                    shapes.insert(base | opcode | h << 11);
                }
            }
        }
        shapes
    }

    #[test]
    fn words_cover_exactly_the_listed_shapes() {
        let special = special_units().map(|u| *u.last().unwrap());
        for seen in [
            words().map(shape).collect::<BTreeSet<u32>>(),
            special.map(shape).collect(),
        ] {
            let expected = expected_shapes();
            let extra: Vec<String> = seen.difference(&expected).map(|w| format!("{w:#010x}")).collect();
            let missing: Vec<String> = expected.difference(&seen).map(|w| format!("{w:#010x}")).collect();
            assert_eq!((extra, missing), (Vec::new(), Vec::new()));
        }
        // 6 operations in 3 arrangements; 3 by element with 4 + 4 + 2 + 4 + 2 indexes.
        assert_eq!(expected_shapes().len(), 18 + 48);
    }

    #[test]
    fn words_use_every_register_and_overlap_their_destination() {
        for by_element in [false, true] {
            let (mut rd, mut rn, mut rm) = (0u32, 0u32, 0u32);
            let (mut over_n, mut over_m) = (BTreeSet::new(), BTreeSet::new());
            for w in words().filter(|&w| is_by_element(w) == by_element) {
                let (d, n, m) = (w & 31, (w >> 5) & 31, (w >> 16) & 31);
                rd |= 1 << d;
                rn |= 1 << n;
                rm |= 1 << m;
                if d == n {
                    over_n.insert(shape(w));
                }
                if d == m {
                    over_m.insert(shape(w));
                }
            }
            assert_eq!((rd, rn, rm), (u32::MAX, u32::MAX, u32::MAX));
            // Every shape, also with the element register as the destination.
            let shapes = expected_shapes()
                .into_iter()
                .filter(|&w| is_by_element(w) == by_element);
            let shapes: BTreeSet<u32> = shapes.collect();
            assert_eq!(over_n, shapes);
            assert_eq!(over_m, shapes);
        }
    }

    /// The three operands of a unit's word, as `movz`, `movk` and `dup` set them.
    fn operands(unit: &[u32]) -> (u32, [u128; 3]) {
        let (word, setup) = unit.split_last().unwrap();
        let (mut x17, mut v) = (0u64, [None; 32]);
        for &w in setup {
            let (imm, hw) = (u64::from((w >> 5) & 0xffff), 16 * ((w >> 21) & 3));
            if w & 0xff80_001f == 0xd280_0011 {
                x17 = imm << hw;
            } else if w & 0xff80_001f == 0xf280_0011 {
                x17 = x17 & !(0xffff << hw) | imm << hw;
            } else {
                assert_eq!(w & 0xffff_ffe0, 0x4e08_0e20, "{w:#010x}: not dup v.2d, x17");
                let r = (w & 31) as usize;
                assert!(v[r].is_none(), "{unit:08x?}: v{r} set twice");
                v[r] = Some(u128::from(x17) << 64 | u128::from(x17));
            }
        }
        let regs = [word & 31, (word >> 5) & 31, (word >> 16) & 31];
        (*word, regs.map(|r| v[r as usize].expect("set by this unit")))
    }

    /// `s`ignalling or `q`uiet NaN, `i`nfinity, `z`ero or another `n`umber.
    fn class(bits: u64, double: bool) -> char {
        let (exp, frac) = if double {
            ((bits >> 52) & 0x7ff, bits & ((1 << 52) - 1))
        } else {
            ((bits >> 23) & 0xff, bits & ((1 << 23) - 1))
        };
        let quiet = if double { 1 << 51 } else { 1 << 22 };
        match (exp == if double { 0x7ff } else { 0xff }, frac) {
            (true, 0) => 'i',
            (true, _) if frac & quiet != 0 => 'q',
            (true, _) => 's',
            (false, 0) if exp == 0 => 'z',
            _ => 'n',
        }
    }

    #[test]
    fn special_units_are_infinity_times_zero_or_have_two_or_three_nans() {
        let (mut infinity_times_zero, mut nans) = (BTreeSet::new(), BTreeSet::new());
        let mut signs = BTreeSet::new();
        for unit in special_units() {
            let (w, [d, n, m]) = operands(&unit);
            let double = w & (1 << 22) != 0;
            let esize = if double { 64 } else { 32 };
            let element = is_by_element(w).then(|| {
                let h = (w >> 11) & 1;
                if double { h } else { h << 1 | ((w >> 21) & 1) }
            });
            // Only FMLA and FMLS read `Vd`.
            let fma = match element {
                Some(_) => w & 0xf000 != 0x9000,
                None => w & 0xfc00 == 0xcc00,
            };
            let multiplies = fma || element.is_some() || w & 0xfc00 == 0xdc00;
            let lane = |v: u128, i: u32| (v >> (i * esize)) as u64 & (u64::MAX >> (64 - esize));
            for i in 0..128 / esize {
                let (d, n, m) = (lane(d, i), lane(n, i), lane(m, element.unwrap_or(i)));
                let classes = [class(d, double), class(n, double), class(m, double)];
                match classes {
                    [addend, 'i', 'z'] | [addend, 'z', 'i'] => {
                        assert!(multiplies, "{w:#010x}");
                        let addend = if fma { addend } else { '-' };
                        infinity_times_zero.insert((fma, element.is_some(), double, addend));
                    }
                    _ => {
                        let is_nan = |c| matches!(c, 'q' | 's');
                        let count = classes[usize::from(!fma)..].iter().filter(|&&c| is_nan(c)).count();
                        assert!(count >= 2, "{unit:08x?}: {classes:?}");
                        let classes = if fma { classes } else { ['-', classes[1], classes[2]] };
                        nans.insert((double, classes.map(|c| if is_nan(c) || c == '-' { c } else { 'n' })));
                        for (c, bits) in classes.iter().zip([d, n, m]) {
                            if is_nan(*c) {
                                signs.insert((double, *c, bits >> (esize - 1)));
                            }
                        }
                    }
                }
            }
        }
        // FMUL three same, FMUL by element, FMLA/FMLS three same and by element;
        // the latter with a quiet, a signalling and no NaN addend.
        let mut expected = BTreeSet::new();
        for double in [false, true] {
            expected.extend([(false, false, double, '-'), (false, true, double, '-')]);
            for element in [false, true] {
                expected.extend(['q', 's', 'i', 'z', 'n'].map(|addend| (true, element, double, addend)));
            }
        }
        assert_eq!(infinity_times_zero, expected);
        let mut expected = BTreeSet::new();
        for double in [false, true] {
            for n in ['q', 's'] {
                for m in ['q', 's'] {
                    expected.insert((double, ['-', n, m]));
                    for d in ['q', 's', 'n'] {
                        expected.insert((double, [d, n, m]));
                    }
                }
                for d in ['q', 's'] {
                    expected.extend([(double, [d, n, 'n']), (double, [d, 'n', n])]);
                }
            }
        }
        assert_eq!(nans, expected);
        // Both kinds of NaN of both signs, in both precisions.
        assert_eq!(signs.len(), 8, "{signs:?}");
    }

    #[test]
    fn register_halves_hold_every_edge_and_numbers_of_every_exponent_range() {
        let mut rng = SplitMix64(3);
        let (mut s, mut d) = (BTreeSet::new(), BTreeSet::new());
        let (mut s_exps, mut d_exps) = (BTreeSet::new(), BTreeSet::new());
        let mut random = 0;
        for _ in 0..100_000 {
            match register_half(&mut rng) {
                (value, 0) => {
                    d.insert(value);
                    s.extend([(0, value as u32), (1, (value >> 32) as u32)]);
                }
                (value, S_VARY) => s_exps.extend([(value >> 23) & 0xff, (value >> 55) & 0xff]),
                (value, D_VARY) => {
                    d_exps.insert((value >> 52) & 0x7ff);
                }
                (_, mask) => {
                    assert_eq!(mask, u64::MAX);
                    random += 1;
                }
            }
        }
        assert!(D_EDGES.iter().all(|v| d.contains(v)));
        assert!(
            S_EDGES
                .iter()
                .all(|&v| [0, 1].iter().all(|&lane| s.contains(&(lane, v))))
        );
        let near = |bases: [u64; 3]| bases.into_iter().flat_map(|b| b - 4..=b + 4).collect::<BTreeSet<u64>>();
        assert_eq!(s_exps, near([64, 127, 190]));
        assert_eq!(d_exps, near([512, 1023, 1534]));
        assert!(random > 20_000);
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        let same = |op: usize, q, sz, rm, rn, rd| {
            let (u, a, opcode) = THREE_SAME[op];
            three_same(q, u, (a << 1) | sz, opcode, rm, rn, rd)
        };
        assert_eq!(same(0, 0, 0, 3, 2, 1), 0x0e23_d441); // fadd v1.2s, v2.2s, v3.2s
        assert_eq!(same(1, 1, 0, 29, 30, 31), 0x4ebd_d7df); // fsub v31.4s, v30.4s, v29.4s
        assert_eq!(same(2, 1, 1, 6, 5, 4), 0x6e66_fca4); // fdiv v4.2d, v5.2d, v6.2d
        assert_eq!(same(3, 0, 0, 9, 8, 7), 0x2e29_dd07); // fmul v7.2s, v8.2s, v9.2s
        assert_eq!(same(4, 1, 0, 12, 11, 10), 0x4e2c_cd6a); // fmla v10.4s, v11.4s, v12.4s
        assert_eq!(same(5, 1, 1, 31, 16, 0), 0x4eff_ce00); // fmls v0.2d, v16.2d, v31.2d
        assert_eq!(by_element(Some(0), false, 0b0001, 0, 3, 2, 1), 0x0f83_1041); // fmla v1.2s, v2.2s, v3.s[0]
        assert_eq!(by_element(Some(0), false, 0b0101, 1, 16, 5, 4), 0x0fb0_50a4); // fmls v4.2s, v5.2s, v16.s[1]
        assert_eq!(by_element(Some(1), false, 0b1001, 2, 31, 28, 31), 0x4f9f_9b9f); // fmul v31.4s, v28.4s, v31.s[2]
        assert_eq!(by_element(Some(1), false, 0b0001, 3, 17, 7, 6), 0x4fb1_18e6); // fmla v6.4s, v7.4s, v17.s[3]
        assert_eq!(by_element(Some(1), true, 0b0101, 0, 9, 8, 7), 0x4fc9_5107); // fmls v7.2d, v8.2d, v9.d[0]
        assert_eq!(by_element(Some(1), true, 0b1001, 1, 30, 11, 10), 0x4fde_996a); // fmul v10.2d, v11.2d, v30.d[1]
        assert_eq!(by_element(None, false, 0b1001, 3, 20, 13, 12), 0x5fb4_99ac); // fmul s12, s13, v20.s[3]
        assert_eq!(by_element(None, false, 0b0001, 1, 4, 3, 2), 0x5fa4_1062); // fmla s2, s3, v4.s[1]
        assert_eq!(by_element(None, true, 0b0101, 1, 21, 15, 14), 0x5fd5_59ee); // fmls d14, d15, v21.d[1]
        assert_eq!(by_element(None, true, 0b1001, 0, 2, 1, 0), 0x5fc2_9020); // fmul d0, d1, v2.d[0]
        let mut unit = Vec::new();
        set_vector(&mut unit, 5, 0x7fc0_beef_ff80_0001);
        // movz x17, #1; movk x17, #0xff80, lsl #16; movk x17, #0xbeef, lsl #32;
        // movk x17, #0x7fc0, lsl #48; dup v5.2d, x17
        assert_eq!(unit, [0xd280_0031, 0xf2bf_f011, 0xf2d7_ddf1, 0xf2ef_f811, 0x4e08_0e25]);
        unit.clear();
        set_vector(&mut unit, 31, 0);
        // movz x17, #0; dup v31.2d, x17
        assert_eq!(unit, [0xd280_0011, 0x4e08_0e3f]);
    }
}
