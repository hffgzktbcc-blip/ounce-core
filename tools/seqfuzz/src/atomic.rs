//! What the `atomic` profile draws besides integer words and forward branches:
//! LSE atomics, and load-acquire and store-release.
//!
//! Every access stays in the 256 scratch bytes and inside one aligned 16-byte
//! block, aligned or not: with FEAT_LSE2 a misaligned one is defined there and
//! faults only if it crosses a block. No word writes `x0`, `x1` or `x2`, SP is
//! 16-byte aligned wherever it is a base, and `CASP` names even registers only,
//! so no word is UNDEFINED or unpredictable.

use crate::r#gen::SplitMix64;
use crate::structured::{Unit, logical_imm};
use crate::vector::{fold_base, point, within};

/// Where an access of `len` bytes starts in the scratch bytes: inside one
/// aligned 16-byte block, half the time at a multiple of `len`. Half the blocks
/// are those `x0`, `x1` and `x2` point to, which the integer loads and stores
/// also use.
fn spot(rng: &mut SplitMix64, len: u32) -> i32 {
    let block = if rng.below(2) == 0 {
        64 * rng.below(3)
    } else {
        16 * rng.below(16)
    };
    let offset = if rng.below(2) == 0 {
        len * rng.below(u64::from(16 / len))
    } else {
        rng.below(u64::from(17 - len))
    };
    (block + offset) as i32
}

/// A destination that is not in `avoid`, to hold an address.
fn general(rng: &mut SplitMix64, avoid: &[u32]) -> u32 {
    loop {
        let r = rng.dst();
        if !avoid.contains(&r) {
            return r;
        }
    }
}

/// A base for `len` bytes at no offset, and the words that set it: `x0`, `x1`
/// or `x2` as they are, or `x17`, a register not in `avoid` or SP pointed there.
fn address(rng: &mut SplitMix64, len: u32, avoid: &[u32]) -> (u32, Unit) {
    let rn = match rng.below(4) {
        0 => return (rng.below(3), Vec::new()),
        1 => general(rng, avoid),
        2 => 17,
        _ => 31,
    };
    let at = if rn == 31 {
        16 * within(rng, 0, 15)
    } else {
        spot(rng, len)
    };
    (rn, point(rng, rn, at))
}

/// The same for an access at `base + imm`, `imm` in `-256..=255`.
fn offset_address(rng: &mut SplitMix64, len: u32) -> (u32, Unit, i32) {
    let rn = match rng.below(4) {
        0 => {
            let r = rng.below(3);
            return (r, Vec::new(), spot(rng, len) - 64 * r as i32);
        }
        1 => general(rng, &[]),
        2 => 17,
        _ => 31,
    };
    let at = spot(rng, len);
    // SP is a multiple of 16 in the scratch bytes; any of them is within reach.
    let base = if rn == 31 {
        16 * within(rng, 0, 15)
    } else {
        at - within(rng, -256, 255)
    };
    (rn, point(rng, rn, base), at - base)
}

/// A register to read: `x0..x15`, or XZR one time in eight.
fn source(rng: &mut SplitMix64) -> u32 {
    if rng.below(8) == 0 { 31 } else { rng.src() }
}

/// A register to write: `x3..x15`, or XZR one time in `of`.
fn destination(rng: &mut SplitMix64, of: u64) -> u32 {
    if rng.below(of) == 0 { 31 } else { rng.dst() }
}

/// `LD<op>`, `ST<op>` or `SWP`, of any size and ordering.
pub(crate) fn rmw_unit(rng: &mut SplitMix64) -> Unit {
    let (size, op) = (rng.below(4), rng.below(9));
    let (a, r) = (rng.below(2), rng.below(2));
    let (rn, mut unit) = address(rng, 1 << size, &[]);
    let rs = source(rng);
    let rt = destination(rng, 4);
    unit.push(lse(size, a, r, op, rs, rn, rt));
    fold_base(rng, &mut unit, rn);
    unit
}

/// What a unit does to the value it loaded before comparing with it.
#[derive(Clone, Copy)]
enum Compare {
    /// No load: compare with what the register holds.
    Held,
    /// As loaded: the store happens.
    Loaded,
    /// Junk above the element, which the compare does not see.
    Junk,
    /// One bit of the element flipped: no store.
    Flipped,
}

fn compare(rng: &mut SplitMix64) -> Compare {
    use Compare::{Flipped, Held, Junk, Loaded};
    [Held, Loaded, Junk, Flipped][rng.below(4) as usize]
}

/// The word that changes `x<rs>`, loaded from an element of `bits` bits.
fn perturb(rng: &mut SplitMix64, how: Compare, rs: u32, bits: u32) -> Option<u32> {
    match how {
        Compare::Junk if bits < 64 => Some(junk(rs, rng.src(), bits)),
        Compare::Flipped => Some(flip(rs, rng.below(u64::from(bits)))),
        _ => None,
    }
}

/// `CAS`, three times in four after a load of what it compares with.
pub(crate) fn cas_unit(rng: &mut SplitMix64) -> Unit {
    let size = rng.below(4);
    let (l, o0) = (rng.below(2), rng.below(2));
    let how = compare(rng);
    let held = matches!(how, Compare::Held);
    // A load needs a register, which is then not the base.
    let rs = if held { destination(rng, 8) } else { rng.dst() };
    let avoid = [rs];
    let (rn, mut unit) = address(rng, 1 << size, if held { &[] } else { &avoid });
    if !held {
        unit.push(current(size, rs, rn));
        unit.extend(perturb(rng, how, rs, 8 << size));
    }
    let rt = source(rng);
    unit.push(cas(size, l, o0, rs, rn, rt));
    fold_base(rng, &mut unit, rn);
    unit
}

/// `CASP` of a `W` or `X` pair, loaded first like `cas_unit`'s value. A flip is
/// in either register, so half the pairs that miss differ in one half only.
pub(crate) fn casp_unit(rng: &mut SplitMix64) -> Unit {
    let x = rng.below(2);
    let (l, o0) = (rng.below(2), rng.below(2));
    // (x4, x5) to (x14, x15): x3 is odd, and the pair is written.
    let rs = 4 + 2 * rng.below(6);
    // (x0, x1) to (x14, x15), or (x30, xzr).
    let rt = if rng.below(8) == 0 { 30 } else { 2 * rng.below(8) };
    let how = compare(rng);
    let held = matches!(how, Compare::Held);
    let avoid = [rs, rs + 1];
    let (rn, mut unit) = address(rng, 8 << x, if held { &[] } else { &avoid });
    if !held {
        unit.push(current_pair(x, rs, rs + 1, rn));
        let half = rs + rng.below(2);
        unit.extend(perturb(rng, how, half, 32 << x));
    }
    unit.push(casp(x, l, o0, rs, rn, rt));
    fold_base(rng, &mut unit, rn);
    unit
}

/// `LDAR`, `STLR`, `LDLAR` or `STLLR`; `LDAPR`; or `LDAPUR` and `STLUR`.
pub(crate) fn ordered_unit(rng: &mut SplitMix64) -> Unit {
    let size = rng.below(4);
    let (rn, mut unit, word) = match rng.below(4) {
        0 | 1 => {
            let (load, o0) = (rng.below(2), rng.below(2));
            let (rn, unit) = address(rng, 1 << size, &[]);
            let rt = if load == 1 { destination(rng, 8) } else { source(rng) };
            (rn, unit, ordered(size, load, o0, rn, rt))
        }
        2 => {
            let (rn, unit) = address(rng, 1 << size, &[]);
            (rn, unit, ldapr(size, rn, destination(rng, 8)))
        }
        _ => {
            // Store, load, and the signed loads to X and to W that `size` has.
            let opc = rng.below([4, 4, 3, 2][size as usize]);
            let (rn, unit, imm) = offset_address(rng, 1 << size);
            let rt = if opc == 0 { source(rng) } else { destination(rng, 8) };
            (rn, unit, rcpc2(size, opc, imm, rn, rt))
        }
    };
    unit.push(word);
    fold_base(rng, &mut unit, rn);
    unit
}

// Encodings. `templates_match_gas` pins each against GNU `as`.

/// `LD<op>`, `ST<op>` (`rt` 31) or `SWP` of `1 << size` bytes; `a` acquires and
/// `r` releases. `op` 0 to 7 is `ADD`, `CLR`, `EOR`, `SET`, `SMAX`, `SMIN`,
/// `UMAX`, `UMIN`; 8 is `SWP`, the `o3` bit.
fn lse(size: u32, a: u32, r: u32, op: u32, rs: u32, rn: u32, rt: u32) -> u32 {
    0x3820_0000 | (size << 30) | (a << 23) | (r << 22) | (rs << 16) | (op << 12) | (rn << 5) | rt
}

/// `CAS` of `1 << size` bytes; `l` acquires and `o0` releases.
fn cas(size: u32, l: u32, o0: u32, rs: u32, rn: u32, rt: u32) -> u32 {
    0x08a0_7c00 | (size << 30) | (l << 22) | (rs << 16) | (o0 << 15) | (rn << 5) | rt
}

/// `CASP` of two `W` (`x` 0) or `X` registers.
fn casp(x: u32, l: u32, o0: u32, rs: u32, rn: u32, rt: u32) -> u32 {
    0x0820_7c00 | (x << 30) | (l << 22) | (rs << 16) | (o0 << 15) | (rn << 5) | rt
}

/// `LDAR` or `STLR`; with `o0` 0, `LDLAR` or `STLLR` (FEAT_LOR).
fn ordered(size: u32, load: u32, o0: u32, rn: u32, rt: u32) -> u32 {
    0x089f_7c00 | (size << 30) | (load << 22) | (o0 << 15) | (rn << 5) | rt
}

/// `LDAPR` (FEAT_LRCPC).
fn ldapr(size: u32, rn: u32, rt: u32) -> u32 {
    0x38bf_c000 | (size << 30) | (rn << 5) | rt
}

/// FEAT_LRCPC2: `STLUR` (`opc` 0), `LDAPUR` (1), or `LDAPURS*` to `X` (2) or `W` (3).
fn rcpc2(size: u32, opc: u32, imm: i32, rn: u32, rt: u32) -> u32 {
    let imm9 = imm as u32 & 0x1ff;
    0x1900_0000 | (size << 30) | (opc << 22) | (imm9 << 12) | (rn << 5) | rt
}

/// `LDR` of `1 << size` bytes from `[x<rn>]`, aligned or not.
fn current(size: u32, rt: u32, rn: u32) -> u32 {
    0x3940_0000 | (size << 30) | (rn << 5) | rt
}

/// `LDP` of two `W` (`x` 0) or `X` registers from `[x<rn>]`.
fn current_pair(x: u32, rt: u32, rt2: u32, rn: u32) -> u32 {
    0x2940_0000 | (x << 31) | (rt2 << 10) | (rn << 5) | rt
}

/// `orr x<rd>, x<rd>, x<rm>, lsl #amount`
fn junk(rd: u32, rm: u32, amount: u32) -> u32 {
    0xaa00_0000 | (rm << 16) | (amount << 10) | (rd << 5) | rd
}

/// `eor x<rd>, x<rd>, #(1 << bit)`
fn flip(rd: u32, bit: u32) -> u32 {
    logical_imm(1, 2, 1, (64 - bit) % 64, 0, rd, rd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The scratch bytes' address in the ELF.
    const DATA: u64 = 0x50_0000;

    type Maker = fn(&mut SplitMix64) -> Unit;

    /// Each unit kind, with the families of access it can hold.
    const MAKERS: [(Maker, &[&str]); 4] = [
        (rmw_unit, &["rmw"]),
        (cas_unit, &["cas"]),
        (casp_unit, &["casp"]),
        (ordered_unit, &["ordered", "ldapr", "rcpc2"]),
    ];

    /// The one atomic or ordered access of a unit, as the model saw it.
    #[derive(Clone, Debug)]
    struct Access {
        word: u32,
        /// `rmw`, `cas`, `casp`, `ordered`, `ldapr` or `rcpc2`.
        family: &'static str,
        /// `x`, `x17`, `sp` or `general`.
        base: &'static str,
        /// Scratch offset and length in bytes.
        at: u64,
        len: u64,
        /// Whether a `CAS` or `CASP` found what it compared with.
        hit: bool,
    }

    /// What the unit did before its access, for `CAS` and `CASP`.
    #[derive(Default)]
    struct Before {
        loaded: bool,
        junk: bool,
        flipped: Option<u32>,
    }

    /// Registers and scratch bytes, for every word a unit may hold.
    struct Machine {
        x: [u64; 31],
        sp: u64,
        mem: [u8; 256],
        /// Bit n: the unit wrote `x<n>`; bit 31: it set SP.
        set: u32,
    }

    impl Machine {
        fn new(seed: u64) -> Self {
            let mut rng = SplitMix64(seed);
            let mut x = [0; 31];
            x.iter_mut().for_each(|r| *r = rng.next());
            (x[0], x[1], x[2]) = (DATA, DATA + 64, DATA + 128);
            let mut mem = [0; 256];
            mem.iter_mut().for_each(|b| *b = rng.next() as u8);
            Machine {
                x,
                sp: rng.next(),
                mem,
                set: 0,
            }
        }

        /// Register 31 as zero.
        fn read(&self, r: u32) -> u64 {
            if r == 31 { 0 } else { self.x[r as usize] }
        }

        /// Writes `x<r>`; `x0..x2` are bases of later units, so never.
        fn write(&mut self, r: u32, value: u64) {
            assert!(r > 2, "write to base x{r}");
            if r != 31 {
                self.x[r as usize] = value;
                self.set |= 1 << r;
            }
        }

        fn load(&self, at: u64, len: u64) -> u64 {
            (0..len)
                .rev()
                .fold(0, |v, i| v << 8 | u64::from(self.mem[(at + i) as usize]))
        }

        fn store(&mut self, at: u64, len: u64, value: u64) {
            for i in 0..len {
                self.mem[(at + i) as usize] = (value >> (8 * i)) as u8;
            }
        }

        /// The base of an access of `len` bytes at `Xn|SP + imm`, and where it
        /// starts in the scratch bytes. It must be a base the unit may use, and
        /// the bytes must lie in one aligned 16-byte block of the scratch area.
        fn address(&self, rn: u32, imm: i64, len: u64, word: u32) -> (&'static str, u64) {
            let (base, value) = match rn {
                0..=2 => ("x", self.x[rn as usize]),
                31 => {
                    assert!(self.set & (1 << 31) != 0, "{word:#010x}: sp not set in this unit");
                    assert_eq!(self.sp % 16, 0, "{word:#010x}: unaligned sp as a base");
                    ("sp", self.sp)
                }
                _ => {
                    assert!(self.set & (1 << rn) != 0, "{word:#010x}: x{rn} not set in this unit");
                    (if rn == 17 { "x17" } else { "general" }, self.x[rn as usize])
                }
            };
            let at = value.wrapping_add(imm as u64).wrapping_sub(DATA);
            assert!(at <= 256 - len, "{word:#010x}: access at {at:#x}");
            assert!(at % 16 + len <= 16, "{word:#010x}: {len} bytes at {at} cross a block");
            (base, at)
        }

        /// Runs a unit and returns its access.
        fn run(&mut self, unit: &[u32]) -> (Access, Before) {
            let mut access = None;
            let mut before = Before::default();
            for &w in unit {
                let (rt, rn, rs) = (w & 31, (w >> 5) & 31, (w >> 16) & 31);
                let size = w >> 30;
                let len = 1u64 << size;
                let mask = u64::MAX >> (64 - 8 * len);
                let found = |family, (base, at): (&'static str, u64), len, hit| Access {
                    word: w,
                    family,
                    base,
                    at,
                    len,
                    hit,
                };
                let mut next = None;
                if w & 0xbf80_0000 == 0x9100_0000 {
                    // add/sub (immediate), 64-bit, no flags; register 31 is SP.
                    let imm = u64::from((w >> 10) & 0xfff) << if w & (1 << 22) == 0 { 0 } else { 12 };
                    let from = if rn == 31 {
                        assert!(self.set & (1 << 31) != 0, "{w:#010x}: sp read before set");
                        self.sp
                    } else {
                        self.x[rn as usize]
                    };
                    let value = if w & (1 << 30) == 0 {
                        from.wrapping_add(imm)
                    } else {
                        from.wrapping_sub(imm)
                    };
                    if rt == 31 {
                        assert!(rn <= 2, "{w:#010x}: sp from x{rn}");
                        self.sp = value;
                        self.set |= 1 << 31;
                    } else {
                        assert!(rn <= 2 || rn == 31, "{w:#010x}: from x{rn}");
                        self.write(rt, value);
                    }
                } else if w & 0xffff_0000 == 0xca11_0000 {
                    // eor x<d>, x<d>, x17
                    assert!(access.is_some() && self.set & (1 << 17) != 0, "{unit:08x?}: fold");
                    assert!(rt == rn && (3..=15).contains(&rt), "{w:#010x}");
                    self.write(rt, self.read(rt) ^ self.x[17]);
                } else if w & 0xffe0_0000 == 0xaa00_0000 {
                    // orr x<d>, x<d>, x<m>, lsl #n
                    assert!(rt == rn && access.is_none(), "{w:#010x}");
                    before.junk = true;
                    self.write(rt, self.read(rt) | self.read(rs) << ((w >> 10) & 63));
                } else if w & 0xffc0_fc00 == 0xd240_0000 {
                    // eor x<d>, x<d>, #(1 << bit)
                    assert!(rt == rn && access.is_none(), "{w:#010x}");
                    let bit = (64 - ((w >> 16) & 63)) % 64;
                    before.flipped = Some(bit);
                    self.write(rt, self.read(rt) ^ 1 << bit);
                } else if w & 0x3fff_fc00 == 0x3940_0000 {
                    // ldr{b,h} w, ldr w, ldr x: offset 0
                    let (_, at) = self.address(rn, 0, len, w);
                    assert!(access.is_none(), "{w:#010x}");
                    before.loaded = true;
                    self.write(rt, self.load(at, len));
                } else if w & 0x7fff_8000 == 0x2940_0000 {
                    // ldp w or x: offset 0
                    let elem = 4 << (w >> 31);
                    let (_, at) = self.address(rn, 0, 2 * elem, w);
                    let rt2 = (w >> 10) & 31;
                    assert!(access.is_none() && rt != rt2, "{w:#010x}");
                    before.loaded = true;
                    let second = self.load(at + elem, elem);
                    self.write(rt, self.load(at, elem));
                    self.write(rt2, second);
                } else if w & 0x3f20_0c00 == 0x3820_0000 {
                    let (base, at) = self.address(rn, 0, len, w);
                    let (a, r) = ((w >> 23) & 1, (w >> 22) & 1);
                    let (o3, opc) = ((w >> 15) & 1, (w >> 12) & 7);
                    let old = self.load(at, len);
                    let ldapr = o3 == 1 && opc == 4;
                    if ldapr {
                        assert_eq!((rs, a, r), (31, 1, 0), "{w:#010x}: LDAPR");
                    } else {
                        assert!(o3 == 0 || opc == 0, "{w:#010x}: o3 and opc");
                        let operand = self.read(rs) & mask;
                        let sext = |v: u64| ((v << (64 - 8 * len)) as i64) >> (64 - 8 * len);
                        let new = match (o3, opc) {
                            (0, 0) => old.wrapping_add(operand),
                            (0, 1) => old & !operand,
                            (0, 2) => old ^ operand,
                            (0, 3) => old | operand,
                            (0, 4) => sext(old).max(sext(operand)) as u64,
                            (0, 5) => sext(old).min(sext(operand)) as u64,
                            (0, 6) => old.max(operand),
                            (0, 7) => old.min(operand),
                            _ => operand,
                        };
                        self.store(at, len, new & mask);
                    }
                    if rt != 31 {
                        self.write(rt, old);
                    }
                    let family = if ldapr { "ldapr" } else { "rmw" };
                    next = Some(found(family, (base, at), len, false));
                } else if w & 0x3fa0_7c00 == 0x08a0_7c00 {
                    let (base, at) = self.address(rn, 0, len, w);
                    let old = self.load(at, len);
                    let hit = old == self.read(rs) & mask;
                    if hit {
                        self.store(at, len, self.read(rt));
                    }
                    if rs != 31 {
                        self.write(rs, old);
                    }
                    next = Some(found("cas", (base, at), len, hit));
                } else if w & 0xbfa0_7c00 == 0x0820_7c00 {
                    let elem = 4u64 << ((w >> 30) & 1);
                    let elem_mask = u64::MAX >> (64 - 8 * elem);
                    let (base, at) = self.address(rn, 0, 2 * elem, w);
                    // An odd register is UNDEFINED.
                    assert!(rs % 2 == 0 && rt % 2 == 0, "{w:#010x}: odd register");
                    let second = |r: u32| if r == 30 { 31 } else { r + 1 };
                    let old = [self.load(at, elem), self.load(at + elem, elem)];
                    let hit = old == [self.read(rs) & elem_mask, self.read(second(rs)) & elem_mask];
                    if hit {
                        let new = [self.read(rt), self.read(second(rt))];
                        self.store(at, elem, new[0]);
                        self.store(at + elem, elem, new[1]);
                    }
                    self.write(rs, old[0]);
                    self.write(rs + 1, old[1]);
                    next = Some(found("casp", (base, at), 2 * elem, hit));
                } else if w & 0x3fbf_7c00 == 0x089f_7c00 {
                    let (base, at) = self.address(rn, 0, len, w);
                    if w & (1 << 22) == 0 {
                        self.store(at, len, self.read(rt));
                    } else if rt != 31 {
                        self.write(rt, self.load(at, len));
                    }
                    next = Some(found("ordered", (base, at), len, false));
                } else if w & 0x3f20_0c00 == 0x1900_0000 {
                    let imm = i64::from((w << 11) as i32 >> 23);
                    let (base, at) = self.address(rn, imm, len, w);
                    let opc = (w >> 22) & 3;
                    // LDAPURSW has no W form, and 64 bits have nothing to extend.
                    assert!(!(size == 2 && opc == 3 || size == 3 && opc >= 2), "{w:#010x}");
                    if opc == 0 {
                        self.store(at, len, self.read(rt));
                    } else if rt != 31 {
                        let v = self.load(at, len);
                        let signed = ((v << (64 - 8 * len)) as i64 >> (64 - 8 * len)) as u64;
                        self.write(
                            rt,
                            match opc {
                                1 => v,
                                2 => signed,
                                _ => signed & 0xffff_ffff,
                            },
                        );
                    }
                    next = Some(found("rcpc2", (base, at), len, false));
                } else {
                    panic!("{unit:08x?}: {w:#010x}: unexpected word");
                }
                if next.is_some() {
                    assert!(access.is_none(), "{unit:08x?}: two accesses");
                    access = next;
                }
            }
            let access = access.unwrap_or_else(|| panic!("{unit:08x?}: no access"));
            (access, before)
        }
    }

    /// Many units of every kind.
    fn units() -> impl Iterator<Item = (usize, Unit)> {
        MAKERS.into_iter().enumerate().flat_map(|(i, (make, _))| {
            let mut rng = SplitMix64(i as u64 + 1);
            (0..200_000).map(move |_| (i, make(&mut rng)))
        })
    }

    /// Each unit, its access and what happened before it.
    fn accesses() -> impl Iterator<Item = (Unit, Access, Before)> {
        units().enumerate().map(|(n, (kind, unit))| {
            let (access, before) = Machine::new(n as u64).run(&unit);
            assert!(MAKERS[kind].1.contains(&access.family), "{unit:08x?}");
            (unit, access, before)
        })
    }

    /// The access word with `Rs`, `Rn`, `Rt` and the `LDAPUR` offset cleared.
    fn shape(a: &Access) -> u32 {
        a.word
            & if a.family == "rcpc2" {
                !0x001f_f3ff
            } else {
                !0x001f_03ff
            }
    }

    /// Every encoding the profile draws, from the Arm ARM's tables.
    fn expected_shapes() -> BTreeSet<u32> {
        let mut shapes = BTreeSet::new();
        for size in 0..4u32 {
            let size_bits = size << 30;
            // LDADD, LDCLR, LDEOR, LDSET, LDSMAX, LDSMIN, LDUMAX, LDUMIN, then SWP (o3).
            for op in [0, 0x1000, 0x2000, 0x3000, 0x4000, 0x5000, 0x6000, 0x7000, 0x8000] {
                // Plain, L, A, AL.
                for order in [0, 0x0040_0000, 0x0080_0000, 0x00c0_0000] {
                    shapes.insert(0x3820_0000 | size_bits | order | op);
                }
            }
            shapes.insert(0x38a0_c000 | size_bits); // ldapr
            for l in [0, 0x0040_0000] {
                for o0 in [0, 0x8000] {
                    shapes.insert(0x08a0_7c00 | size_bits | l | o0); // cas
                    shapes.insert(0x0880_7c00 | size_bits | l | o0); // stllr, stlr, ldlar, ldar
                }
            }
        }
        for x in [0, 0x4000_0000] {
            for l in [0, 0x0040_0000] {
                for o0 in [0, 0x8000] {
                    shapes.insert(0x0820_7c00 | x | l | o0); // casp
                }
            }
        }
        // STLUR, LDAPUR, then the signed loads to X and to W, per size.
        for (size, opcs) in [(0u32, 4u32), (1, 4), (2, 3), (3, 2)] {
            for opc in 0..opcs {
                shapes.insert(0x1900_0000 | (size << 30) | (opc << 22));
            }
        }
        shapes
    }

    #[test]
    fn accesses_cover_exactly_the_listed_encodings() {
        let seen: BTreeSet<u32> = accesses().map(|(_, a, _)| shape(&a)).collect();
        let expected = expected_shapes();
        assert_eq!(expected.len(), 201);
        let extra: Vec<String> = seen.difference(&expected).map(|w| format!("{w:#010x}")).collect();
        let missing: Vec<String> = expected.difference(&seen).map(|w| format!("{w:#010x}")).collect();
        assert_eq!((extra, missing), (Vec::new(), Vec::new()));
    }

    /// The model also checks every access: in the scratch bytes, inside one
    /// 16-byte block, from a base its own unit set.
    #[test]
    fn every_offset_within_a_block_and_both_ends_are_reached() {
        let mut reach: BTreeMap<(&str, u64), (BTreeSet<u64>, u64, u64)> = BTreeMap::new();
        for (_, a, _) in accesses() {
            let r = reach.entry((a.family, a.len)).or_insert((BTreeSet::new(), u64::MAX, 0));
            r.0.insert(a.at % 16);
            (r.1, r.2) = (r.1.min(a.at), r.2.max(a.at + a.len));
        }
        let keys: Vec<(&str, u64)> = reach.keys().copied().collect();
        let mut expected = Vec::new();
        for family in ["cas", "casp", "ldapr", "ordered", "rcpc2", "rmw"] {
            let lens: &[u64] = if family == "casp" { &[8, 16] } else { &[1, 2, 4, 8] };
            expected.extend(lens.iter().map(|&len| (family, len)));
        }
        assert_eq!(keys, expected);
        for ((family, len), (offsets, lowest, highest)) in reach {
            let all: BTreeSet<u64> = (0..=16 - len).collect();
            assert_eq!(offsets, all, "{family} of {len}");
            assert_eq!((lowest, highest), (0, 256), "{family} of {len}");
        }
    }

    #[test]
    fn every_family_uses_every_base() {
        let seen: BTreeSet<(&str, &str)> = accesses().map(|(_, a, _)| (a.family, a.base)).collect();
        let mut expected = BTreeSet::new();
        for family in ["cas", "casp", "ldapr", "ordered", "rcpc2", "rmw"] {
            expected.extend(["x", "x17", "sp", "general"].map(|base| (family, base)));
        }
        assert_eq!(seen, expected);
    }

    #[test]
    fn x17_and_sp_bases_are_folded_and_sp_is_read_first() {
        for (unit, a, _) in accesses() {
            if a.base == "x17" || a.base == "sp" {
                let fold = unit.last().unwrap();
                assert_eq!(fold & 0xffff_0000, 0xca11_0000, "{unit:08x?}: base not folded");
            }
            if a.base == "sp" {
                // add x17, sp, #0
                assert_eq!(unit[unit.len() - 2], 0x9100_03f1, "{unit:08x?}: sp not read");
            }
        }
    }

    /// A compare after a load hits unless one bit was flipped; junk above the
    /// element does not stop it.
    #[test]
    fn compares_hit_and_miss_as_built() {
        let mut hits = BTreeSet::new();
        let mut junked = BTreeSet::new();
        let mut flipped = BTreeSet::new();
        let mut unloaded = BTreeSet::new();
        for (unit, a, before) in accesses() {
            if a.family != "cas" && a.family != "casp" {
                assert!(
                    !before.loaded && !before.junk && before.flipped.is_none(),
                    "{unit:08x?}"
                );
                continue;
            }
            if !before.loaded {
                assert!(!before.junk && before.flipped.is_none(), "{unit:08x?}");
                unloaded.insert((a.family, a.len));
                continue;
            }
            assert_eq!(a.hit, before.flipped.is_none(), "{unit:08x?}");
            hits.insert((a.family, a.len, a.hit));
            if before.junk {
                junked.insert((a.family, a.len));
            }
            if let Some(bit) = before.flipped {
                flipped.insert((a.family, a.len, bit));
            }
        }
        let widths = [
            ("cas", 1),
            ("cas", 2),
            ("cas", 4),
            ("cas", 8),
            ("casp", 8),
            ("casp", 16),
        ];
        assert_eq!(
            hits,
            widths
                .into_iter()
                .flat_map(|(f, l)| [(f, l, false), (f, l, true)])
                .collect()
        );
        // An X or an X pair leaves no room above.
        assert_eq!(
            junked,
            BTreeSet::from([("cas", 1), ("cas", 2), ("cas", 4), ("casp", 8)])
        );
        assert_eq!(unloaded, BTreeSet::from(widths));
        // Every bit of the element, or of either register of a pair.
        let bits: BTreeSet<(&str, u64, u32)> = widths
            .into_iter()
            .flat_map(|(f, l)| {
                let each = if f == "casp" { l * 4 } else { l * 8 };
                (0..each as u32).map(move |bit| (f, l, bit))
            })
            .collect();
        assert_eq!(flipped, bits);
    }

    #[test]
    fn register_31_and_register_overlaps_appear() {
        let mut seen = BTreeSet::new();
        for (_, a, before) in accesses() {
            let (rt, rn, rs) = (a.word & 31, (a.word >> 5) & 31, (a.word >> 16) & 31);
            let general = a.base == "general";
            let cases: &[(&str, bool)] = match a.family {
                "rmw" => &[
                    ("rmw rt=xzr", rt == 31),
                    ("rmw rs=xzr", rs == 31),
                    ("rmw rs=rn", general && rs == rn),
                    ("rmw rt=rn", general && rt == rn),
                    ("rmw rs=rt", rs == rt && rt != 31),
                ],
                "cas" => &[
                    ("cas rs=xzr", rs == 31),
                    ("cas rt=xzr", rt == 31),
                    ("cas rs=rn without load", general && rs == rn && !before.loaded),
                    ("cas rt=rn", general && rt == rn),
                    ("cas rs=rt", rs == rt),
                ],
                // Rt 30 is (x30, xzr).
                "casp" => &[
                    ("casp rt=x30", rt == 30),
                    ("casp rn in rs pair without load", general && (rn == rs || rn == rs + 1)),
                    ("casp rn in rt pair", general && (rn == rt || rn == rt + 1)),
                    ("casp rs=rt", rs == rt),
                ],
                _ => &[("other rt=xzr", rt == 31), ("other rt=rn", general && rt == rn)],
            };
            seen.extend(cases.iter().filter(|c| c.1).map(|c| c.0));
        }
        assert_eq!(seen.len(), 5 + 5 + 4 + 2, "{seen:?}");
    }

    #[test]
    fn unscaled_offsets_reach_both_limits() {
        let mut range = (i32::MAX, i32::MIN);
        let mut bits = 0;
        for (_, a, _) in accesses().filter(|(_, a, _)| a.family == "rcpc2") {
            let imm = (a.word << 11) as i32 >> 23;
            range = (range.0.min(imm), range.1.max(imm));
            bits |= (a.word >> 12) & 0x1ff;
        }
        assert_eq!((range, bits), ((-256, 255), 0x1ff));
    }

    /// Words recorded from GNU `as`.
    #[test]
    fn templates_match_gas() {
        assert_eq!(lse(0, 0, 0, 0, 2, 0, 4), 0x3822_0004); // ldaddb w2, w4, [x0]
        assert_eq!(lse(1, 1, 0, 1, 5, 1, 6), 0x78a5_1026); // ldclrah w5, w6, [x1]
        assert_eq!(lse(2, 0, 1, 2, 7, 2, 8), 0xb867_2048); // ldeorl w7, w8, [x2]
        assert_eq!(lse(3, 1, 1, 3, 9, 17, 10), 0xf8e9_322a); // ldsetal x9, x10, [x17]
        assert_eq!(lse(3, 1, 0, 4, 3, 31, 3), 0xf8a3_43e3); // ldsmaxa x3, x3, [sp]
        assert_eq!(lse(0, 0, 1, 5, 15, 5, 31), 0x386f_50bf); // stsminlb w15, [x5]
        assert_eq!(lse(1, 1, 1, 6, 31, 12, 11), 0x78ff_618b); // ldumaxalh wzr, w11, [x12]
        assert_eq!(lse(3, 0, 0, 7, 0, 14, 13), 0xf820_71cd); // ldumin x0, x13, [x14]
        assert_eq!(lse(2, 0, 0, 8, 1, 3, 2), 0xb821_8062); // swp w1, w2, [x3]
        assert_eq!(lse(0, 1, 0, 8, 4, 6, 5), 0x38a4_80c5); // swpab w4, w5, [x6]
        assert_eq!(lse(1, 0, 1, 8, 7, 9, 8), 0x7867_8128); // swplh w7, w8, [x9]
        assert_eq!(lse(3, 1, 1, 8, 10, 12, 11), 0xf8ea_818b); // swpal x10, x11, [x12]
        assert_eq!(lse(2, 0, 0, 0, 3, 4, 31), 0xb823_009f); // stadd w3, [x4]
        assert_eq!(lse(1, 0, 1, 0, 3, 4, 31), 0x7863_009f); // staddlh w3, [x4]
        assert_eq!(lse(2, 1, 0, 0, 1, 0, 31), 0xb8a1_001f); // ldadda w1, wzr, [x0]
        assert_eq!(lse(3, 1, 0, 8, 2, 31, 31), 0xf8a2_83ff); // swpa x2, xzr, [sp]
        assert_eq!(lse(3, 1, 1, 0, 31, 0, 31), 0xf8ff_001f); // ldaddal xzr, xzr, [x0]
        assert_eq!(cas(0, 0, 0, 2, 0, 4), 0x08a2_7c04); // casb w2, w4, [x0]
        assert_eq!(cas(1, 1, 0, 5, 1, 6), 0x48e5_7c26); // casah w5, w6, [x1]
        assert_eq!(cas(2, 0, 1, 7, 2, 8), 0x88a7_fc48); // casl w7, w8, [x2]
        assert_eq!(cas(3, 1, 1, 9, 17, 10), 0xc8e9_fe2a); // casal x9, x10, [x17]
        assert_eq!(cas(3, 0, 0, 3, 31, 3), 0xc8a3_7fe3); // cas x3, x3, [sp]
        assert_eq!(cas(0, 1, 1, 31, 5, 11), 0x08ff_fcab); // casalb wzr, w11, [x5]
        assert_eq!(cas(1, 0, 1, 12, 13, 31), 0x48ac_fdbf); // caslh w12, wzr, [x13]
        assert_eq!(casp(0, 0, 0, 4, 0, 0), 0x0824_7c00); // casp w4, w5, w0, w1, [x0]
        assert_eq!(casp(0, 1, 0, 6, 31, 30), 0x0866_7ffe); // caspa w6, w7, w30, wzr, [sp]
        assert_eq!(casp(1, 0, 1, 8, 17, 2), 0x4828_fe22); // caspl x8, x9, x2, x3, [x17]
        assert_eq!(casp(1, 1, 1, 14, 5, 30), 0x486e_fcbe); // caspal x14, x15, x30, xzr, [x5]
        assert_eq!(casp(0, 1, 1, 10, 10, 10), 0x086a_fd4a); // caspal w10, w11, w10, w11, [x10]
        assert_eq!(ordered(0, 1, 1, 0, 3), 0x08df_fc03); // ldarb w3, [x0]
        assert_eq!(ordered(1, 1, 1, 1, 4), 0x48df_fc24); // ldarh w4, [x1]
        assert_eq!(ordered(2, 1, 1, 2, 5), 0x88df_fc45); // ldar w5, [x2]
        assert_eq!(ordered(3, 1, 1, 31, 6), 0xc8df_ffe6); // ldar x6, [sp]
        assert_eq!(ordered(0, 0, 1, 17, 7), 0x089f_fe27); // stlrb w7, [x17]
        assert_eq!(ordered(1, 0, 1, 9, 31), 0x489f_fd3f); // stlrh wzr, [x9]
        assert_eq!(ordered(2, 0, 1, 10, 8), 0x889f_fd48); // stlr w8, [x10]
        assert_eq!(ordered(3, 0, 1, 12, 11), 0xc89f_fd8b); // stlr x11, [x12]
        assert_eq!(ordered(0, 1, 0, 0, 3), 0x08df_7c03); // ldlarb w3, [x0]
        assert_eq!(ordered(3, 1, 0, 31, 6), 0xc8df_7fe6); // ldlar x6, [sp]
        assert_eq!(ordered(1, 0, 0, 17, 7), 0x489f_7e27); // stllrh w7, [x17]
        assert_eq!(ordered(2, 0, 0, 10, 8), 0x889f_7d48); // stllr w8, [x10]
        assert_eq!(ordered(3, 1, 1, 0, 31), 0xc8df_fc1f); // ldar xzr, [x0]
        assert_eq!(ldapr(0, 0, 3), 0x38bf_c003); // ldaprb w3, [x0]
        assert_eq!(ldapr(1, 31, 4), 0x78bf_c3e4); // ldaprh w4, [sp]
        assert_eq!(ldapr(2, 17, 5), 0xb8bf_c225); // ldapr w5, [x17]
        assert_eq!(ldapr(3, 15, 31), 0xf8bf_c1ff); // ldapr xzr, [x15]
        assert_eq!(rcpc2(0, 0, 0, 0, 5), 0x1900_0005); // stlurb w5, [x0]
        assert_eq!(rcpc2(0, 1, -256, 1, 6), 0x1950_0026); // ldapurb w6, [x1, #-256]
        assert_eq!(rcpc2(0, 2, 255, 2, 7), 0x198f_f047); // ldapursb x7, [x2, #255]
        assert_eq!(rcpc2(0, 3, 16, 31, 8), 0x19c1_03e8); // ldapursb w8, [sp, #16]
        assert_eq!(rcpc2(1, 0, -1, 17, 9), 0x591f_f229); // stlurh w9, [x17, #-1]
        assert_eq!(rcpc2(1, 1, 1, 3, 31), 0x5940_107f); // ldapurh wzr, [x3, #1]
        assert_eq!(rcpc2(1, 2, -17, 4, 10), 0x599e_f08a); // ldapursh x10, [x4, #-17]
        assert_eq!(rcpc2(1, 3, 100, 5, 11), 0x59c6_40ab); // ldapursh w11, [x5, #100]
        assert_eq!(rcpc2(2, 0, -128, 6, 31), 0x9918_00df); // stlur wzr, [x6, #-128]
        assert_eq!(rcpc2(2, 1, 3, 7, 12), 0x9940_30ec); // ldapur w12, [x7, #3]
        assert_eq!(rcpc2(2, 2, -3, 8, 13), 0x999f_d10d); // ldapursw x13, [x8, #-3]
        assert_eq!(rcpc2(3, 0, 248, 9, 14), 0xd90f_812e); // stlur x14, [x9, #248]
        assert_eq!(rcpc2(3, 1, 0, 31, 15), 0xd940_03ef); // ldapur x15, [sp]
        assert_eq!(current(0, 5, 0), 0x3940_0005); // ldrb w5, [x0]
        assert_eq!(current(1, 6, 17), 0x7940_0226); // ldrh w6, [x17]
        assert_eq!(current(2, 7, 31), 0xb940_03e7); // ldr w7, [sp]
        assert_eq!(current(3, 8, 9), 0xf940_0128); // ldr x8, [x9]
        assert_eq!(current_pair(0, 4, 5, 0), 0x2940_1404); // ldp w4, w5, [x0]
        assert_eq!(current_pair(1, 14, 15, 31), 0xa940_3fee); // ldp x14, x15, [sp]
        assert_eq!(junk(5, 9, 8), 0xaa09_20a5); // orr x5, x5, x9, lsl #8
        assert_eq!(junk(6, 6, 16), 0xaa06_40c6); // orr x6, x6, x6, lsl #16
        assert_eq!(junk(15, 0, 32), 0xaa00_81ef); // orr x15, x15, x0, lsl #32
        assert_eq!(flip(3, 0), 0xd240_0063); // eor x3, x3, #1
        assert_eq!(flip(4, 7), 0xd279_0084); // eor x4, x4, #0x80
        assert_eq!(flip(5, 15), 0xd271_00a5); // eor x5, x5, #0x8000
        assert_eq!(flip(6, 31), 0xd261_00c6); // eor x6, x6, #0x80000000
        assert_eq!(flip(7, 63), 0xd241_00e7); // eor x7, x7, #0x8000000000000000
    }
}
