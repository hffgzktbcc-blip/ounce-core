//! What `stateful` adds to `structured`: exclusives, `FPCR` changes and scalar
//! FP.
//!
//! Real hardware may fail any store-exclusive spuriously, so a retry loop keeps
//! its status in `w16`, which the digest never takes, and can run any number of
//! times: its ALU word reads only the loaded values and registers the loop does
//! not write, sets no flags, and is the only word inside the pair that is not an
//! exclusive, a compare or a branch.

use crate::r#gen::SplitMix64;
use crate::structured::{Unit, move_wide, two_destinations};

/// One scalar `S` or `D` FP word.
pub(crate) fn fp_unit(rng: &mut SplitMix64) -> Unit {
    let ftype = rng.below(2);
    let (rm, rn, rd) = (rng.below(8), rng.below(8), rng.below(8));
    vec![match rng.below(9) {
        0 => fp2(ftype, rng.below(4), rm, rn, rd),
        1 => fp1(ftype, FSQRT, rn, rd),
        2 => fmadd(ftype, rng.below(2), rng.below(2), rm, rng.below(8), rn, rd),
        3 => fcmp(ftype, rng.below(2), rm, rn),
        4 => fcsel(ftype, rm, rng.below(16), rn, rd),
        // The source size is `ftype`, so the destination is the other one.
        5 => fp1(ftype, if ftype == 0 { FCVT_TO_D } else { FCVT_TO_S }, rn, rd),
        6 => fp1(ftype, FRINTI, rn, rd),
        7 => scvtf(rng.below(2), ftype, rng.src(), rd),
        _ => fcvtzs(rng.below(2), ftype, rn, rng.dst()),
    }]
}

/// Sets `FPCR` to one of the 16 `RMode`, `FZ` and `DN` combinations; every pass
/// starts at 0.
pub(crate) fn fpcr_unit(mode: u32) -> Unit {
    // movz x16, #(mode << 6), lsl #16; msr fpcr, x16
    vec![move_wide(1, 2, 1, mode << 6, 16), 0xd51b_4410]
}

/// The registers and size of one retry loop.
struct Retry {
    unit: Unit,
    pair: bool,
    size: u32,
    rn: u32,
    /// Stored: `rt`, and `rt2` in a pair.
    rt: u32,
    rt2: u32,
}

/// `loop: ld(a)xr; <alu>; st(l)xr w16; cbnz w16, loop`
fn retry_loop(rng: &mut SplitMix64, pair: bool) -> Retry {
    let rn = rng.below(3);
    // A pair is of W or X registers, where `size` is 2 or 3.
    let size = if pair { 2 + rng.below(2) } else { rng.below(4) };
    let (load, load2) = if pair { two_destinations(rng) } else { (rng.dst(), 31) };
    // The result is stored; it is not a loaded register, so the other operand
    // only has to differ from it.
    let result = loop {
        let d = rng.dst();
        if d != load && d != load2 {
            break d;
        }
    };
    let other = loop {
        let s = rng.src();
        if s != result {
            break s;
        }
    };
    let loaded = if pair && rng.below(2) == 1 { load2 } else { load };
    let sf = rng.below(2);
    let amount = rng.below(if sf == 0 { 32 } else { 64 });
    let alu = alu(rng.below(5), sf, rng.below(3), other, amount, loaded, result);
    let (acquire, release) = (rng.below(2), rng.below(2));
    let (ld, st) = if pair {
        (
            ldxp(size - 2, acquire, load, load2, rn),
            stxp(size - 2, release, 16, result, load2, rn),
        )
    } else {
        (ldx(size, acquire, load, rn), stx(size, release, 16, result, rn))
    };
    Retry {
        unit: vec![ld, alu, st, cbnz_w16(3)],
        pair,
        size,
        rn,
        rt: result,
        rt2: load2,
    }
}

/// A retry loop, single or pair.
pub(crate) fn retry_unit(rng: &mut SplitMix64, pair: bool) -> Unit {
    retry_loop(rng, pair).unit
}

/// `loop: ldaxr; cmp; b.ne out; stlxr w16; cbnz w16, loop; out:`. Half the
/// time the expected value is loaded first, so the store runs.
pub(crate) fn compare_swap_unit(rng: &mut SplitMix64) -> Unit {
    let rn = rng.below(3);
    let size = rng.below(4);
    let old = rng.dst();
    let preload = rng.below(2) == 1;
    let expected = loop {
        let r = if preload { rng.dst() } else { rng.src() };
        if r != old {
            break r;
        }
    };
    let new = rng.src();
    let mut unit = Vec::new();
    if preload {
        unit.push(current(size, expected, rn));
    }
    unit.extend([
        ldx(size, 1, old, rn),
        cmp(u32::from(size == 3), old, expected),
        0x5400_0061, // b.ne .+12
        stx(size, 1, 16, new, rn),
        cbnz_w16(4),
    ]);
    unit
}

/// A store-exclusive that must fail, its status 1 in a register: after
/// `CLREX`, or after a retry loop's successful store.
pub(crate) fn failing_unit(rng: &mut SplitMix64) -> Unit {
    let pair = rng.below(2) == 1;
    let after_loop = rng.below(2) == 1;
    let retry = retry_loop(rng, pair);
    let Retry {
        pair,
        size,
        rn,
        rt,
        rt2,
        ..
    } = retry;
    let status = loop {
        let r = rng.dst();
        if r != rt && r != rt2 {
            break r;
        }
    };
    let release = rng.below(2);
    let store = if pair {
        stxp(size - 2, release, status, rt, rt2, rn)
    } else {
        stx(size, release, status, rt, rn)
    };
    let mut unit = retry.unit;
    if !after_loop {
        // ld(a)xr; clrex
        unit.truncate(1);
        unit.push(0xd503_3f5f);
    }
    unit.push(store);
    unit
}

// Encodings. `templates_match_gas` pins each against GNU `as`.

/// `LDXR` or `LDAXR` of `1 << size` bytes.
fn ldx(size: u32, acquire: u32, rt: u32, rn: u32) -> u32 {
    0x085f_7c00 | (size << 30) | (acquire << 15) | (rn << 5) | rt
}

/// `STXR` or `STLXR` of `1 << size` bytes, status in `w<rs>`.
fn stx(size: u32, release: u32, rs: u32, rt: u32, rn: u32) -> u32 {
    0x0800_7c00 | (size << 30) | (release << 15) | (rs << 16) | (rn << 5) | rt
}

/// `LDXP` or `LDAXP` of two `W` (`x` 0) or `X` registers.
fn ldxp(x: u32, acquire: u32, rt: u32, rt2: u32, rn: u32) -> u32 {
    0x887f_0000 | (x << 30) | (acquire << 15) | (rt2 << 10) | (rn << 5) | rt
}

/// `STXP` or `STLXP`.
fn stxp(x: u32, release: u32, rs: u32, rt: u32, rt2: u32, rn: u32) -> u32 {
    0x8820_0000 | (x << 30) | (release << 15) | (rs << 16) | (rt2 << 10) | (rn << 5) | rt
}

/// `LDR` of `1 << size` bytes from `[x<rn>]`.
fn current(size: u32, rt: u32, rn: u32) -> u32 {
    0x3940_0000 | (size << 30) | (rn << 5) | rt
}

/// `CMP` (shifted register, no shift).
fn cmp(sf: u32, rn: u32, rm: u32) -> u32 {
    0x6b00_001f | (sf << 31) | (rm << 16) | (rn << 5)
}

/// `ADD`, `SUB`, `AND`, `ORR`, `EOR` (`op` 0 to 4), shifted register, no flags.
fn alu(op: u32, sf: u32, shift: u32, rm: u32, amount: u32, rn: u32, rd: u32) -> u32 {
    let base = [0x0b00_0000, 0x4b00_0000, 0x0a00_0000, 0x2a00_0000, 0x4a00_0000][op as usize];
    base | (sf << 31) | (shift << 22) | (rm << 16) | (amount << 10) | (rn << 5) | rd
}

/// `cbnz w16`, `words` back.
fn cbnz_w16(words: u32) -> u32 {
    0x3500_0010 | ((words.wrapping_neg() & 0x7_ffff) << 5)
}

/// `FMUL`, `FDIV`, `FADD`, `FSUB` (`op` 0 to 3); `ftype` 0 is `S`, 1 is `D`.
fn fp2(ftype: u32, op: u32, rm: u32, rn: u32, rd: u32) -> u32 {
    0x1e20_0800 | (ftype << 22) | (rm << 16) | (op << 12) | (rn << 5) | rd
}

const FSQRT: u32 = 3;
const FCVT_TO_S: u32 = 4;
const FCVT_TO_D: u32 = 5;
const FRINTI: u32 = 15;

/// One-source FP; `ftype` is the source's size.
fn fp1(ftype: u32, opcode: u32, rn: u32, rd: u32) -> u32 {
    0x1e20_4000 | (ftype << 22) | (opcode << 15) | (rn << 5) | rd
}

/// `FMADD`, `FMSUB`, `FNMADD`, `FNMSUB` by `o1` and `o0`.
fn fmadd(ftype: u32, o1: u32, o0: u32, rm: u32, ra: u32, rn: u32, rd: u32) -> u32 {
    0x1f00_0000 | (ftype << 22) | (o1 << 21) | (rm << 16) | (o0 << 15) | (ra << 10) | (rn << 5) | rd
}

/// `FCMP` with `v<rm>`, or with 0.0 if `zero`, which needs Rm = 0.
fn fcmp(ftype: u32, zero: u32, rm: u32, rn: u32) -> u32 {
    let rm = if zero == 1 { 0 } else { rm };
    0x1e20_2000 | (ftype << 22) | (rm << 16) | (rn << 5) | (zero << 3)
}

fn fcsel(ftype: u32, rm: u32, cond: u32, rn: u32, rd: u32) -> u32 {
    0x1e20_0c00 | (ftype << 22) | (rm << 16) | (cond << 12) | (rn << 5) | rd
}

/// `SCVTF` from `W` (`sf` 0) or `X`.
fn scvtf(sf: u32, ftype: u32, rn: u32, rd: u32) -> u32 {
    0x1e22_0000 | (sf << 31) | (ftype << 22) | (rn << 5) | rd
}

/// `FCVTZS` to `W` (`sf` 0) or `X`.
fn fcvtzs(sf: u32, ftype: u32, rn: u32, rd: u32) -> u32 {
    0x1e38_0000 | (sf << 31) | (ftype << 22) | (rn << 5) | rd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MAX_LEN;
    use crate::structured::{Profile, Unit, build_profile, generate_units};

    const CLREX: u32 = 0xd503_3f5f;
    const MSR_FPCR_X16: u32 = 0xd51b_4410;

    fn units(seed: u64) -> Vec<Unit> {
        generate_units(Profile::Stateful, seed, 48)
    }

    fn all_units() -> impl Iterator<Item = Unit> {
        (0..500).flat_map(units)
    }

    /// An exclusive access, decoded.
    #[derive(Debug, Clone, Copy)]
    struct Access {
        load: bool,
        pair: bool,
        /// log2 of one register's bytes.
        size: u32,
        rs: u32,
        rt: u32,
        rt2: u32,
        rn: u32,
    }

    fn access(w: u32) -> Option<Access> {
        if w & 0x3f00_0000 != 0x0800_0000 {
            return None;
        }
        // o2 (bit 23) clear: exclusive. o1 (bit 21): pair.
        assert_eq!(w & 0x0080_0000, 0, "{w:#010x}: not an exclusive");
        let load = w & 0x0040_0000 != 0;
        let pair = w & 0x0020_0000 != 0;
        let (rs, rt2, rn, rt) = ((w >> 16) & 31, (w >> 10) & 31, (w >> 5) & 31, w & 31);
        assert!(!load || rs == 31, "{w:#010x}: Rs of a load");
        assert!(pair || rt2 == 31, "{w:#010x}: Rt2 of a single");
        assert!(!pair || w >> 31 == 1, "{w:#010x}: pair sizes are W and X");
        Some(Access {
            load,
            pair,
            size: w >> 30,
            rs,
            rt,
            rt2,
            rn,
        })
    }

    fn is_exclusive_unit(unit: &[u32]) -> bool {
        unit.iter().any(|&w| access(w).is_some())
    }

    fn exclusive_units() -> impl Iterator<Item = Unit> {
        all_units().filter(|u| is_exclusive_unit(u))
    }

    #[test]
    fn exclusive_pairs_are_well_formed() {
        // loads and stores by (pair, size, load, acquire or release)
        let mut seen = std::collections::BTreeSet::new();
        for unit in exclusive_units() {
            // The open load-exclusive.
            let mut open: Option<Access> = None;
            let mut last: Option<Access> = None;
            for &w in &unit {
                let Some(a) = access(w) else {
                    if open.is_some() && w != CLREX {
                        // Only ALU words, compares and branches inside the pair:
                        // no load, store or system instruction.
                        assert!(w & 0x0a00_0000 != 0x0800_0000, "{unit:08x?}: memory");
                        assert!(w & 0xffc0_0000 != 0xd500_0000, "{unit:08x?}: system");
                    }
                    if w == CLREX {
                        open = None;
                    }
                    continue;
                };
                seen.insert((a.pair, a.size, a.load, (w >> 15) & 1));
                assert!(a.rn <= 2, "{unit:08x?}: base");
                assert!(a.rt <= 15 && (!a.pair || a.rt2 <= 15), "{unit:08x?}: data");
                if a.load {
                    assert!(open.is_none(), "{unit:08x?}: two loads");
                    assert!(a.rt >= 3, "{unit:08x?}: loads a base");
                    if a.pair {
                        assert!(a.rt2 >= 3 && a.rt != a.rt2, "{unit:08x?}: load pair");
                    }
                    open = Some(a);
                    last = Some(a);
                } else {
                    let l = last.expect("a store-exclusive follows a load in its unit");
                    assert_eq!(
                        (a.pair, a.size, a.rn),
                        (l.pair, l.size, l.rn),
                        "{unit:08x?}: mismatched"
                    );
                    assert!(a.rs != a.rt && a.rs != a.rn, "{unit:08x?}: status overlaps");
                    assert!(!a.pair || a.rs != a.rt2, "{unit:08x?}: status overlaps");
                    assert!(a.rs == 16 || (3..=15).contains(&a.rs), "{unit:08x?}: status");
                    open = None;
                }
            }
        }
        // LDXR, LDAXR, STXR, STLXR of B, H, W, X, and the pairs of W, X.
        assert_eq!(seen.len(), 4 * 2 * 2 + 2 * 2 * 2, "{seen:?}");
    }

    struct Machine {
        x: [u64; 17],
        nzcv: u32,
        mem: [u8; 256],
        monitor: Option<u64>,
    }

    impl Machine {
        fn new(seed: u64) -> Self {
            let mut rng = crate::r#gen::SplitMix64(seed);
            let mut x = [0; 17];
            x.iter_mut().for_each(|r| *r = rng.next());
            (x[0], x[1], x[2]) = (0, 64, 128);
            let mut mem = [0; 256];
            mem.iter_mut().enumerate().for_each(|(i, b)| *b = i as u8 ^ 0x5a);
            Machine {
                x,
                nzcv: 0,
                mem,
                monitor: None,
            }
        }

        fn load(&self, at: u64, bytes: u64) -> u64 {
            (0..bytes)
                .rev()
                .fold(0, |v, i| v << 8 | u64::from(self.mem[(at + i) as usize]))
        }

        /// Runs one exclusive unit, failing `spurious` store-exclusives that
        /// would have succeeded. Returns the statuses of those not forced.
        fn run(&mut self, unit: &[u32], mut spurious: u32) -> Vec<u64> {
            let mut statuses = Vec::new();
            let mut pc = 0i64;
            for _ in 0..100 {
                let Some(&w) = unit.get(pc as usize) else {
                    assert_eq!(pc, unit.len() as i64, "{unit:08x?}: left the unit");
                    return statuses;
                };
                let (rd, rn, rm) = (w as usize & 31, (w >> 5) as usize & 31, (w >> 16) as usize & 31);
                let sf = w >> 31;
                let width = |v: u64| if sf == 0 { v & 0xffff_ffff } else { v };
                let offset = i64::from((w >> 5) & 0x7_ffff) << 45 >> 45;
                let mut next = pc + 1;
                if let Some(a) = access(w) {
                    let at = self.x[a.rn as usize];
                    let bytes = 1u64 << a.size;
                    if a.load {
                        self.x[a.rt as usize] = self.load(at, bytes);
                        if a.pair {
                            self.x[a.rt2 as usize] = self.load(at + bytes, bytes);
                        }
                        self.monitor = Some(at);
                    } else {
                        let held = self.monitor.take() == Some(at);
                        let forced = held && spurious > 0;
                        spurious -= u32::from(forced);
                        let ok = held && !forced;
                        if ok {
                            let regs = if a.pair { vec![a.rt, a.rt2] } else { vec![a.rt] };
                            for (i, r) in regs.into_iter().enumerate() {
                                for b in 0..bytes {
                                    self.mem[(at + i as u64 * bytes + b) as usize] =
                                        (self.x[r as usize] >> (8 * b)) as u8;
                                }
                            }
                        }
                        self.x[a.rs as usize] = u64::from(!ok);
                        if !forced {
                            statuses.push(u64::from(!ok));
                        }
                    }
                } else if w == CLREX {
                    self.monitor = None;
                } else if w & 0x3f40_0000 == 0x3940_0000 {
                    assert_eq!((w >> 10) & 0xfff, 0, "{w:#010x}");
                    self.x[rd] = self.load(self.x[rn], 1 << (w >> 30));
                } else if w & 0x7f20_001f == 0x6b00_001f {
                    let (a, b) = (width(self.x[rn]), width(self.x[rm]));
                    let top = if sf == 0 { 31 } else { 63 };
                    let r = width(a.wrapping_sub(b));
                    let v = ((a ^ b) & (a ^ r)) >> top & 1;
                    self.nzcv = ((r >> top) as u32) << 3 | u32::from(r == 0) << 2 | u32::from(a >= b) << 1 | v as u32;
                } else if w == 0x5400_0061 {
                    if self.nzcv & 4 == 0 {
                        next = pc + offset;
                    }
                } else if w & 0xff00_001f == 0x3500_0010 {
                    if self.x[16] as u32 != 0 {
                        next = pc + offset;
                    }
                } else {
                    let (a, b) = (width(self.x[rn]), width(self.x[rm]));
                    let amount = (w >> 10) & 63;
                    let bits = 32 << sf;
                    assert!(amount < bits, "{w:#010x}");
                    let b = match (w >> 22) & 3 {
                        0 => b << amount,
                        1 => b >> amount,
                        2 if sf == 0 => ((b as u32 as i32) >> amount) as u64,
                        2 => ((b as i64) >> amount) as u64,
                        _ => panic!("{w:#010x}: shift"),
                    };
                    let b = width(b);
                    let r = match w & 0x7f20_0000 {
                        0x0b00_0000 => a.wrapping_add(b),
                        0x4b00_0000 => a.wrapping_sub(b),
                        0x0a00_0000 => a & b,
                        0x2a00_0000 => a | b,
                        0x4a00_0000 => a ^ b,
                        _ => panic!("{w:#010x}: word in an exclusive unit"),
                    };
                    self.x[rd] = width(r);
                }
                pc = next;
            }
            panic!("{unit:08x?}: does not end");
        }
    }

    #[test]
    fn retry_is_idempotent() {
        let mut compares = [0; 2];
        for (i, unit) in exclusive_units().enumerate() {
            let run = |spurious| {
                let mut m = Machine::new(i as u64);
                let statuses = m.run(&unit, spurious);
                m.x[16] = 0;
                (m.x, m.nzcv, m.mem, statuses)
            };
            assert_eq!(run(0), run(3), "{unit:08x?}");
            if unit.contains(&0x5400_0061) {
                compares[usize::from(Machine::new(i as u64).run(&unit, 0).is_empty())] += 1;
            }
        }
        assert!(
            compares[0] > 0 && compares[1] > 0,
            "compare-and-swap stored and skipped: {compares:?}"
        );
    }

    #[test]
    fn bare_store_exclusive_must_fail() {
        let (mut after_clrex, mut after_store) = (0, 0);
        for unit in exclusive_units() {
            for (i, &w) in unit.iter().enumerate() {
                let Some(a) = access(w).filter(|a| !a.load) else {
                    continue;
                };
                if a.rs == 16 {
                    // A retry status is never folded: it stays in w16.
                    continue;
                }
                let before = unit[..i]
                    .iter()
                    .rev()
                    .find(|&&p| p == CLREX || access(p).is_some() || p >> 24 == 0x35);
                let before = *before.unwrap_or_else(|| panic!("{unit:08x?}: nothing before the bare store"));
                if before == CLREX {
                    after_clrex += 1;
                } else {
                    // The retry loop's `cbnz`, so its store-exclusive succeeded.
                    assert_eq!(before >> 24, 0x35, "{unit:08x?}");
                    after_store += 1;
                }
                let mut m = Machine::new(1);
                assert_eq!(m.run(&unit, 0).last(), Some(&1), "{unit:08x?}");
            }
        }
        assert!(after_clrex > 0 && after_store > 0, "{after_clrex} {after_store}");
    }

    #[test]
    fn fpcr_values_are_the_16_modes() {
        let mut seen = std::collections::BTreeSet::new();
        for unit in all_units() {
            for (i, &w) in unit.iter().enumerate() {
                if w & 0xffff_ffe0 == 0xd51b_4400 {
                    assert_eq!((w, i, unit.len()), (MSR_FPCR_X16, 1, 2), "{unit:08x?}");
                    let movz = unit[0];
                    assert_eq!(movz & 0xffe0_001f, 0xd2a0_0010, "{unit:08x?}: movz x16, lsl #16");
                    let value = ((movz >> 5) & 0xffff) << 16;
                    assert_eq!(value & !0x03c0_0000, 0, "{value:#x}");
                    seen.insert(value);
                }
            }
        }
        assert_eq!(seen.len(), 16);
    }

    /// The code words of an ELF.
    fn text(elf: &[u8]) -> impl Iterator<Item = u32> {
        let len = u64::from_le_bytes(elf[96..104].try_into().unwrap()) as usize;
        let (words, _) = elf[176..len].as_chunks::<4>();
        words.iter().map(|&c| u32::from_le_bytes(c))
    }

    #[test]
    fn fpsr_mode_follows_seed_parity() {
        for seed in 0..40 {
            let words = units(seed).concat();
            let elf = build_profile(Profile::Stateful, seed, &words);
            let clears = text(&elf).any(|w| w == 0xd51b_443f); // msr fpsr, xzr
            assert_eq!(clears, seed % 2 == 1, "seed {seed}");
            for other in [Profile::Basic, Profile::Structured] {
                let elf = build_profile(other, seed, &[]);
                assert!(text(&elf).all(|w| w & 0xffff_ffc0 != 0xd51b_4400), "seed {seed}");
            }
        }
    }

    #[test]
    fn stateful_max_len_fits() {
        let longest = (0..100).map(|seed| {
            let units = generate_units(Profile::Stateful, seed, MAX_LEN);
            assert_eq!(units.concat().len(), MAX_LEN);
            let elf = build_profile(Profile::Stateful, seed, &units.concat());
            let len = u64::from_le_bytes(elf[96..104].try_into().unwrap());
            assert!(len <= 8192, "seed {seed}: {len}");
            len
        });
        // The other profiles' 4 KiB would not do.
        assert!(longest.max() > Some(4096));
    }

    #[test]
    fn units_fill_len_and_branches_end_on_units() {
        for len in (1..=64).chain([MAX_LEN]) {
            for seed in 0..20 {
                let units = generate_units(Profile::Stateful, seed, len);
                assert_eq!(units.concat().len(), len, "seed {seed} len {len}");
                assert_eq!(units, generate_units(Profile::Stateful, seed, len));
            }
        }
        for seed in 0..500 {
            let units = units(seed);
            let mut starts = vec![0i64];
            units
                .iter()
                .for_each(|u| starts.push(starts[starts.len() - 1] + u.len() as i64));
            for (i, unit) in units.iter().enumerate() {
                for (j, &w) in unit.iter().enumerate() {
                    let imm = |lo: u32, bits: u32| i64::from(w >> lo) << (64 - bits) >> (64 - bits);
                    let off = if w >> 24 == 0x54 || w & 0x7e00_0000 == 0x3400_0000 {
                        imm(5, 19)
                    } else if w & 0x7e00_0000 == 0x3600_0000 {
                        imm(5, 14)
                    } else if w & 0x7c00_0000 == 0x1400_0000 {
                        imm(0, 26)
                    } else {
                        continue;
                    };
                    let target = starts[i] + j as i64 + off;
                    let inside = target >= starts[i] && target < starts[i + 1];
                    assert!(
                        inside || (off > 0 && starts.contains(&target)),
                        "seed {seed} unit {i}: {target}"
                    );
                }
            }
        }
    }

    /// (mask, value) of every FP word `stateful` adds.
    const FP: &[(&str, u32, u32)] = &[
        ("fmul", 0xffa0_fc00, 0x1e20_0800),
        ("fdiv", 0xffa0_fc00, 0x1e20_1800),
        ("fadd", 0xffa0_fc00, 0x1e20_2800),
        ("fsub", 0xffa0_fc00, 0x1e20_3800),
        ("fsqrt", 0xffbf_fc00, 0x1e21_c000),
        ("fcvt d,s", 0xffff_fc00, 0x1e22_c000),
        ("fcvt s,d", 0xffff_fc00, 0x1e62_4000),
        ("frinti", 0xffbf_fc00, 0x1e27_c000),
        ("fmadd", 0xffa0_8000, 0x1f00_0000),
        ("fmsub", 0xffa0_8000, 0x1f00_8000),
        ("fnmadd", 0xffa0_8000, 0x1f20_0000),
        ("fnmsub", 0xffa0_8000, 0x1f20_8000),
        ("fcmp", 0xffa0_fc1f, 0x1e20_2000),
        ("fcmp 0", 0xffbf_fc1f, 0x1e20_2008),
        ("fcsel", 0xffa0_0c00, 0x1e20_0c00),
        ("scvtf", 0x7fbf_fc00, 0x1e22_0000),
        ("fcvtzs", 0x7fbf_fc00, 0x1e38_0000),
    ];

    #[test]
    fn every_fp_word_appears_in_both_sizes() {
        let mut seen = vec![[false; 2]; FP.len()];
        for unit in all_units().filter(|u| u.len() == 1) {
            let w = unit[0];
            for (i, &(name, mask, value)) in FP.iter().enumerate() {
                if w & mask == value {
                    seen[i][((w >> 22) & 1) as usize] = true;
                    // Vector registers stay in v0..v7, integer destinations in x3..x15.
                    let (rd, rn) = (w & 31, (w >> 5) & 31);
                    match name {
                        "scvtf" => assert!(rd <= 7 && rn <= 15, "{w:#010x}"),
                        "fcvtzs" => assert!((3..=15).contains(&rd) && rn <= 7, "{w:#010x}"),
                        "fcmp" | "fcmp 0" => assert!(rn <= 7 && (w >> 16) & 31 <= 7, "{w:#010x}"),
                        _ => assert!(rd <= 7 && rn <= 7, "{w:#010x}"),
                    }
                }
            }
        }
        for (&(name, ..), sizes) in FP.iter().zip(seen) {
            match name {
                "fcvt d,s" => assert!(sizes[0], "{name}"),
                "fcvt s,d" => assert!(sizes[1], "{name}"),
                _ => assert_eq!(sizes, [true; 2], "{name}"),
            }
        }
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        assert_eq!(ldx(0, 0, 5, 0), 0x085f_7c05); // ldxrb w5, [x0]
        assert_eq!(ldx(1, 1, 6, 1), 0x485f_fc26); // ldaxrh w6, [x1]
        assert_eq!(ldx(2, 0, 7, 2), 0x885f_7c47); // ldxr w7, [x2]
        assert_eq!(ldx(3, 1, 8, 0), 0xc85f_fc08); // ldaxr x8, [x0]
        assert_eq!(stx(0, 0, 16, 9, 1), 0x0810_7c29); // stxrb w16, w9, [x1]
        assert_eq!(stx(1, 1, 16, 10, 2), 0x4810_fc4a); // stlxrh w16, w10, [x2]
        assert_eq!(stx(2, 0, 16, 11, 0), 0x8810_7c0b); // stxr w16, w11, [x0]
        assert_eq!(stx(3, 1, 3, 12, 1), 0xc803_fc2c); // stlxr w3, x12, [x1]
        assert_eq!(ldxp(0, 0, 5, 6, 2), 0x887f_1845); // ldxp w5, w6, [x2]
        assert_eq!(ldxp(1, 1, 7, 8, 0), 0xc87f_a007); // ldaxp x7, x8, [x0]
        assert_eq!(stxp(0, 0, 16, 9, 10, 1), 0x8830_2829); // stxp w16, w9, w10, [x1]
        assert_eq!(stxp(1, 1, 4, 11, 12, 2), 0xc824_b04b); // stlxp w4, x11, x12, [x2]
        assert_eq!(current(0, 5, 0), 0x3940_0005); // ldrb w5, [x0]
        assert_eq!(current(3, 9, 2), 0xf940_0049); // ldr x9, [x2]
        assert_eq!(cmp(0, 5, 9), 0x6b09_00bf); // cmp w5, w9
        assert_eq!(cmp(1, 15, 3), 0xeb03_01ff); // cmp x15, x3
        assert_eq!(alu(0, 0, 0, 5, 0, 4, 3), 0x0b05_0083); // add w3, w4, w5
        assert_eq!(alu(1, 1, 0, 8, 63, 7, 6), 0xcb08_fce6); // sub x6, x7, x8, lsl #63
        assert_eq!(alu(2, 0, 1, 11, 31, 10, 9), 0x0a4b_7d49); // and w9, w10, w11, lsr #31
        assert_eq!(alu(3, 1, 2, 14, 1, 13, 12), 0xaa8e_05ac); // orr x12, x13, x14, asr #1
        assert_eq!(alu(4, 1, 0, 1, 0, 0, 15), 0xca01_000f); // eor x15, x0, x1
        assert_eq!(cbnz_w16(3), 0x35ff_ffb0); // cbnz w16, .-12
        assert_eq!(fp2(0, 0, 2, 1, 0), 0x1e22_0820); // fmul s0, s1, s2
        assert_eq!(fp2(1, 1, 5, 4, 3), 0x1e65_1883); // fdiv d3, d4, d5
        assert_eq!(fp2(0, 2, 0, 7, 6), 0x1e20_28e6); // fadd s6, s7, s0
        assert_eq!(fp2(1, 3, 3, 2, 1), 0x1e63_3841); // fsub d1, d2, d3
        assert_eq!(fp1(0, FSQRT, 5, 4), 0x1e21_c0a4); // fsqrt s4, s5
        assert_eq!(fp1(1, FSQRT, 7, 6), 0x1e61_c0e6); // fsqrt d6, d7
        assert_eq!(fp1(0, FCVT_TO_D, 2, 1), 0x1e22_c041); // fcvt d1, s2
        assert_eq!(fp1(1, FCVT_TO_S, 4, 3), 0x1e62_4083); // fcvt s3, d4
        assert_eq!(fp1(0, FRINTI, 6, 5), 0x1e27_c0c5); // frinti s5, s6
        assert_eq!(fp1(1, FRINTI, 0, 7), 0x1e67_c007); // frinti d7, d0
        assert_eq!(fmadd(0, 0, 0, 3, 4, 2, 1), 0x1f03_1041); // fmadd s1, s2, s3, s4
        assert_eq!(fmadd(1, 0, 1, 7, 0, 6, 5), 0x1f47_80c5); // fmsub d5, d6, d7, d0
        assert_eq!(fmadd(0, 1, 0, 3, 4, 2, 1), 0x1f23_1041); // fnmadd s1, s2, s3, s4
        assert_eq!(fmadd(1, 1, 1, 7, 0, 6, 5), 0x1f67_80c5); // fnmsub d5, d6, d7, d0
        assert_eq!(fcmp(0, 0, 2, 1), 0x1e22_2020); // fcmp s1, s2
        assert_eq!(fcmp(1, 1, 0, 3), 0x1e60_2068); // fcmp d3, #0.0
        assert_eq!(fcsel(0, 6, 1, 5, 4), 0x1e26_1ca4); // fcsel s4, s5, s6, ne
        assert_eq!(fcsel(1, 1, 15, 0, 7), 0x1e61_fc07); // fcsel d7, d0, d1, nv
        assert_eq!(scvtf(0, 0, 15, 2), 0x1e22_01e2); // scvtf s2, w15
        assert_eq!(scvtf(1, 1, 14, 3), 0x9e62_01c3); // scvtf d3, x14
        assert_eq!(scvtf(1, 0, 1, 2), 0x9e22_0022); // scvtf s2, x1
        assert_eq!(fcvtzs(0, 0, 6, 5), 0x1e38_00c5); // fcvtzs w5, s6
        assert_eq!(fcvtzs(1, 1, 0, 7), 0x9e78_0007); // fcvtzs x7, d0
        assert_eq!(fcvtzs(1, 0, 1, 3), 0x9e38_0023); // fcvtzs x3, s1
        assert_eq!(fpcr_unit(15), [0xd2a0_7810, MSR_FPCR_X16]); // movz x16, #960, lsl #16; msr fpcr, x16
    }
}
