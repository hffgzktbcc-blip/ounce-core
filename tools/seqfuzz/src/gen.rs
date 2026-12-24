//! Seeded A64 sequence generator.
//!
//! Only the encodings listed here are emitted, so no word is UNDEFINED or
//! unpredictable. Destinations are `x3..x15` or `v0..v7`, sources `x0..x15` or
//! `v0..v7`; `x0..x2` are only read, and serve as load/store bases.

/// `len` instruction words, fully determined by `seed` and `len` on every host.
/// Branches only go forward, at most to index `len`.
pub fn generate(seed: u64, len: usize) -> Vec<u32> {
    let mut rng = SplitMix64(seed);
    (0..len).map(|i| word(&mut rng, (len - i) as u64)).collect()
}

pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value in `0..n`; `n` is tiny, so the modulo bias does not matter.
    pub(crate) fn below(&mut self, n: u64) -> u32 {
        (self.next() % n) as u32
    }

    pub(crate) fn dst(&mut self) -> u32 {
        3 + self.below(13)
    }

    pub(crate) fn src(&mut self) -> u32 {
        self.below(16)
    }

    fn vreg(&mut self) -> u32 {
        self.below(8)
    }
}

/// One instruction; `left` counts the slots from this one to the end.
pub(crate) fn word(rng: &mut SplitMix64, left: u64) -> u32 {
    let class = rng.below(13);
    let sf = rng.below(2) << 31;
    // Rn and Rm in their usual fields.
    let rn = rng.src() << 5;
    let rm = rng.src() << 16;
    match class {
        // ADD/ADDS/SUB/SUBS (shifted register): LSL, LSR or ASR.
        0 => {
            let op_s = rng.below(4) << 29;
            let shift = rng.below(3) << 22;
            let imm6 = rng.below(if sf == 0 { 32 } else { 64 }) << 10;
            0x0b00_0000 | sf | op_s | shift | rm | imm6 | rn | rng.dst()
        }
        // AND/ORR/EOR/ANDS (shifted register).
        1 => {
            let opc = rng.below(4) << 29;
            let shift = rng.below(4) << 22;
            let imm6 = rng.below(if sf == 0 { 32 } else { 64 }) << 10;
            0x0a00_0000 | sf | opc | shift | rm | imm6 | rn | rng.dst()
        }
        // ADC/ADCS/SBC/SBCS.
        2 => 0x1a00_0000 | sf | (rng.below(4) << 29) | rm | rn | rng.dst(),
        // MADD/MSUB.
        3 => {
            let o0 = rng.below(2) << 15;
            let ra = rng.src() << 10;
            0x1b00_0000 | sf | rm | o0 | ra | rn | rng.dst()
        }
        // SMULH/UMULH: 64-bit only, Ra = 31.
        4 => 0x9b40_7c00 | (rng.below(2) << 23) | rm | rn | rng.dst(),
        // CSEL/CSINC.
        5 => {
            let cond = rng.below(16) << 12;
            let inc = rng.below(2) << 10;
            0x1a80_0000 | sf | rm | cond | inc | rn | rng.dst()
        }
        // CCMP (register).
        6 => {
            let cond = rng.below(16) << 12;
            0x7a40_0000 | sf | rm | cond | rn | rng.below(16)
        }
        // RBIT, REV16, REV32/REV, CLZ; opc 11 (64-bit REV) has no W form.
        7 => {
            let opcode = rng.below(5);
            let sf = if opcode == 3 { 1 << 31 } else { sf };
            0x5ac0_0000 | sf | (opcode << 10) | rn | rng.dst()
        }
        // UDIV/SDIV and LSLV/LSRV/ASRV/RORV.
        8 => {
            let opcode = [2, 3, 8, 9, 10, 11][rng.below(6) as usize] << 10;
            0x1ac0_0000 | sf | rm | opcode | rn | rng.dst()
        }
        // B.cond, CBZ, CBNZ: a short hop forward.
        9 => {
            let imm19 = (1 + rng.below(left.min(8))) << 5;
            match rng.below(3) {
                0 => 0x5400_0000 | imm19 | rng.below(16),
                op => 0x3400_0000 | sf | ((op - 1) << 24) | imm19 | rng.src(),
            }
        }
        // LDR/STR (B, H, W, X), unsigned offset 0..=56 from x0, x1 or x2.
        10 | 11 => {
            let size = rng.below(4);
            let load = rng.below(2);
            let imm12 = rng.below(u64::from(56u32 >> size) + 1) << 10;
            let base = rng.below(3) << 5;
            let rt = if load == 1 { rng.dst() } else { rng.src() };
            0x3900_0000 | (size << 30) | (load << 22) | imm12 | base | rt
        }
        // FMUL, FDIV, FADD, FSUB (scalar double).
        _ => {
            let opcode = rng.below(4) << 12;
            let (vm, vn) = (rng.vreg() << 16, rng.vreg() << 5);
            0x1e60_0800 | vm | opcode | vn | rng.vreg()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_words() {
        assert_eq!(generate(7, 48), generate(7, 48));
        assert_ne!(generate(7, 48), generate(8, 48));
        assert_eq!(generate(7, 48).len(), 48);
    }

    #[test]
    fn branches_stay_inside() {
        for seed in 0..500 {
            for (i, w) in generate(seed, 48).iter().enumerate() {
                let b_cond = w & 0xff00_0010 == 0x5400_0000;
                let cb = w & 0x7e00_0000 == 0x3400_0000;
                if b_cond || cb {
                    let off = (((w >> 5) & 0x7ffff) as i64) << 45 >> 45;
                    assert!(off > 0 && i as i64 + off <= 48, "seed {seed} at {i}: {off}");
                }
            }
        }
    }

    #[test]
    fn memory_access_uses_scratch_bases_only() {
        for seed in 0..500 {
            for w in generate(seed, 48) {
                if w & 0x3b00_0000 == 0x3900_0000 {
                    assert!((w >> 5) & 31 <= 2, "seed {seed}: {w:#010x}");
                    let offset = ((w >> 10) & 0xfff) << (w >> 30);
                    assert!(offset <= 56, "seed {seed}: {w:#010x}");
                }
            }
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Shape {
        /// Rd, Rn, Rm.
        Three,
        /// Rd, Rn, Rm, Ra.
        Four,
        /// Rd, Rn, Rm with Ra fixed at 31.
        MulHigh,
        /// Rd, Rn.
        Two,
        /// Rn, Rm; no destination.
        Compare,
        /// No register.
        BranchCond,
        /// Rt read.
        BranchReg,
        Load,
        Store,
        Float,
    }

    /// (name, mask, value, operand shape) for every encoding the generator may emit.
    const CLASSES: &[(&str, u32, u32, Shape)] = &[
        ("add", 0x7f20_0000, 0x0b00_0000, Shape::Three),
        ("adds", 0x7f20_0000, 0x2b00_0000, Shape::Three),
        ("sub", 0x7f20_0000, 0x4b00_0000, Shape::Three),
        ("subs", 0x7f20_0000, 0x6b00_0000, Shape::Three),
        ("and", 0x7f20_0000, 0x0a00_0000, Shape::Three),
        ("orr", 0x7f20_0000, 0x2a00_0000, Shape::Three),
        ("eor", 0x7f20_0000, 0x4a00_0000, Shape::Three),
        ("ands", 0x7f20_0000, 0x6a00_0000, Shape::Three),
        ("adc", 0x7fe0_fc00, 0x1a00_0000, Shape::Three),
        ("adcs", 0x7fe0_fc00, 0x3a00_0000, Shape::Three),
        ("sbc", 0x7fe0_fc00, 0x5a00_0000, Shape::Three),
        ("sbcs", 0x7fe0_fc00, 0x7a00_0000, Shape::Three),
        ("madd", 0x7fe0_8000, 0x1b00_0000, Shape::Four),
        ("msub", 0x7fe0_8000, 0x1b00_8000, Shape::Four),
        ("smulh", 0xffe0_8000, 0x9b40_0000, Shape::MulHigh),
        ("umulh", 0xffe0_8000, 0x9bc0_0000, Shape::MulHigh),
        ("csel", 0x7fe0_0c00, 0x1a80_0000, Shape::Three),
        ("csinc", 0x7fe0_0c00, 0x1a80_0400, Shape::Three),
        ("ccmp", 0x7fe0_0c10, 0x7a40_0000, Shape::Compare),
        ("rbit", 0x7fff_fc00, 0x5ac0_0000, Shape::Two),
        ("rev16", 0x7fff_fc00, 0x5ac0_0400, Shape::Two),
        ("rev-opc10", 0x7fff_fc00, 0x5ac0_0800, Shape::Two),
        ("rev-opc11", 0x7fff_fc00, 0x5ac0_0c00, Shape::Two),
        ("clz", 0x7fff_fc00, 0x5ac0_1000, Shape::Two),
        ("udiv", 0x7fe0_fc00, 0x1ac0_0800, Shape::Three),
        ("sdiv", 0x7fe0_fc00, 0x1ac0_0c00, Shape::Three),
        ("lslv", 0x7fe0_fc00, 0x1ac0_2000, Shape::Three),
        ("lsrv", 0x7fe0_fc00, 0x1ac0_2400, Shape::Three),
        ("asrv", 0x7fe0_fc00, 0x1ac0_2800, Shape::Three),
        ("rorv", 0x7fe0_fc00, 0x1ac0_2c00, Shape::Three),
        ("b.cond", 0xff00_0010, 0x5400_0000, Shape::BranchCond),
        ("cbz", 0x7f00_0000, 0x3400_0000, Shape::BranchReg),
        ("cbnz", 0x7f00_0000, 0x3500_0000, Shape::BranchReg),
        ("str", 0x3fc0_0000, 0x3900_0000, Shape::Store),
        ("ldr", 0x3fc0_0000, 0x3940_0000, Shape::Load),
        ("fmul", 0xffe0_fc00, 0x1e60_0800, Shape::Float),
        ("fdiv", 0xffe0_fc00, 0x1e60_1800, Shape::Float),
        ("fadd", 0xffe0_fc00, 0x1e60_2800, Shape::Float),
        ("fsub", 0xffe0_fc00, 0x1e60_3800, Shape::Float),
    ];

    /// Index into `CLASSES` of the single class `w` belongs to.
    fn class_of(w: u32) -> usize {
        let hits: Vec<usize> = (0..CLASSES.len())
            .filter(|&c| w & CLASSES[c].1 == CLASSES[c].2)
            .collect();
        assert_eq!(hits.len(), 1, "{w:#010x} matches {} classes", hits.len());
        hits[0]
    }

    fn words() -> impl Iterator<Item = u32> {
        (0..500).flat_map(|seed| generate(seed, 48))
    }

    #[test]
    fn every_word_is_in_an_allowed_class() {
        // Per class: which of the four values of bits 31..30 were seen.
        let mut seen = vec![[false; 4]; CLASSES.len()];
        for w in words() {
            seen[class_of(w)][(w >> 30) as usize] = true;
        }
        for (&(name, _, _, shape), top) in CLASSES.iter().zip(seen) {
            let w_form = top[0] || top[1];
            let x_form = top[2] || top[3];
            match (name, shape) {
                // Bits 31..30 are the access size: B, H, W, X.
                (_, Shape::Load | Shape::Store) => {
                    assert_eq!(top, [true; 4], "{name}: sizes emitted");
                }
                // 64-bit only.
                ("smulh" | "umulh" | "rev-opc11", _) => assert!(x_form, "{name} never emitted"),
                // No sf bit.
                (_, Shape::BranchCond | Shape::Float) => {
                    assert!(w_form || x_form, "{name} never emitted");
                }
                _ => assert!(w_form && x_form, "{name}: W {w_form}, X {x_form}"),
            }
        }
    }

    #[test]
    fn registers_stay_in_range() {
        for w in words() {
            let (rd, rn, rm, ra) = (w & 31, (w >> 5) & 31, (w >> 16) & 31, (w >> 10) & 31);
            let dst = |r: u32| assert!((3..=15).contains(&r), "{w:#010x}: destination {r}");
            let src = |r: u32| assert!(r <= 15, "{w:#010x}: source {r}");
            match CLASSES[class_of(w)].3 {
                Shape::Three => {
                    dst(rd);
                    src(rn);
                    src(rm);
                }
                Shape::Four => {
                    dst(rd);
                    src(rn);
                    src(rm);
                    src(ra);
                }
                Shape::MulHigh => {
                    dst(rd);
                    src(rn);
                    src(rm);
                    assert_eq!(ra, 31, "{w:#010x}");
                }
                Shape::Two => {
                    dst(rd);
                    src(rn);
                }
                Shape::Compare => {
                    src(rn);
                    src(rm);
                }
                Shape::BranchCond => {}
                Shape::BranchReg => src(rd),
                Shape::Load => {
                    dst(rd);
                    src(rn);
                }
                Shape::Store => {
                    src(rd);
                    src(rn);
                }
                Shape::Float => {
                    for r in [rd, rn, rm] {
                        assert!(r <= 7, "{w:#010x}: v{r}");
                    }
                }
            }
        }
    }

    #[test]
    fn no_undefined_or_writeback_forms() {
        for w in words() {
            let name = CLASSES[class_of(w)].0;
            let sf = w >> 31;
            let imm6 = (w >> 10) & 63;
            match name {
                "add" | "adds" | "sub" | "subs" => {
                    assert_ne!((w >> 22) & 3, 3, "{w:#010x}: reserved shift");
                    assert!(sf == 1 || imm6 < 32, "{w:#010x}: W shift {imm6}");
                }
                "and" | "orr" | "eor" | "ands" => {
                    assert!(sf == 1 || imm6 < 32, "{w:#010x}: W shift {imm6}");
                }
                "rev-opc11" => assert_eq!(sf, 1, "{w:#010x}: W form of REV opc=11"),
                "smulh" | "umulh" => assert_eq!((w >> 10) & 31, 31, "{w:#010x}"),
                _ => {}
            }
            // Anything in the load/store space must be the unsigned-offset integer form.
            if w & 0x0a00_0000 == 0x0800_0000 {
                assert_eq!(w & 0x3f00_0000, 0x3900_0000, "{w:#010x}: addressing form");
                assert!((w >> 22) & 3 <= 1, "{w:#010x}: opc");
            }
        }
    }
}
