//! Regression tests for instruction classes added from instruction-fuzzer coverage gaps
//! (`docs/verify/insn-fuzzer`). Encodings were assembled with clang and checked with objdump; expected
//! values are hand-computed from the Arm ARM pseudocode and agree with the Apple Silicon results the
//! fuzzer compared against.

use super::registers::FPSR_QC;
use super::{Cpu, StepResult};
use crate::mmu::{Memory, Permission};

fn run1(word: u32, set: &[(usize, u128)]) -> Cpu {
    let mut mmu = Memory::new();
    let mut cpu = Cpu::new();
    mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    mmu.write_u32(0x1000, word).unwrap();
    cpu.regs.pc = 0x1000;
    for &(r, v) in set {
        cpu.regs.v[r] = v;
    }
    assert!(matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)));
    cpu
}

#[test]
fn integer_three_same_classes() {
    // sqadd v0.16b, v1.16b, v2.16b: lane0 0x7f+1 saturates to 0x7f (QC), lane1 0x10+0x20
    let c = run1(0x4e22_0c20, &[(1, 0x107f), (2, 0x2001)]);
    assert_eq!(c.regs.v[0], 0x307f);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // sqadd without saturation leaves QC clear
    let c = run1(0x4e22_0c20, &[(1, 0x10), (2, 0x20)]);
    assert_eq!((c.regs.v[0], c.regs.fpsr & FPSR_QC), (0x30, 0));
    // uqsub v3.8h, v4.8h, v5.8h: 5-9 -> 0, 0x100-1 = 0xff
    let c = run1(0x6e65_2c83, &[(4, 5 | 0x100 << 16), (5, 9 | 1 << 16)]);
    assert_eq!(c.regs.v[3], 0x00ff_0000);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // sqrdmulh v6.4s: min*min saturates to 0x7fffffff, 0x40000000^2 -> 0x20000000
    let c = run1(
        0x6ea8_b4e6,
        &[
            (7, 0x8000_0000 | 0x4000_0000 << 32),
            (8, 0x8000_0000 | 0x4000_0000 << 32),
        ],
    );
    assert_eq!(c.regs.v[6], 0x7fff_ffff | 0x2000_0000 << 32);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // srshl v9.2d: 5 shifted by -1 rounds to 3; 3 shifted left by 4 is 48
    let c = run1(0x4eeb_5549, &[(10, 5 | 3 << 64), (11, 0xff | 4 << 64)]);
    assert_eq!(c.regs.v[9], 3 | 48 << 64);
    // mla v12.4s: 10 + 3*4
    let c = run1(0x4eae_95ac, &[(12, 10), (13, 3), (14, 4)]);
    assert_eq!(c.regs.v[12], 22);
    // pmul v15.8b: carry-less 3*3 = 5
    let c = run1(0x2e31_9e0f, &[(16, 3), (17, 3)]);
    assert_eq!(c.regs.v[15], 5);
    // uhadd v18.16b: (255+255)>>1 = 255, (1+2)>>1 = 1
    let c = run1(0x6e34_0672, &[(19, 0x01ff), (20, 0x02ff)]);
    assert_eq!(c.regs.v[18], 0x01ff);
    // scalar sqadd b0, b1, b2 zeroes the rest of v0
    let c = run1(0x5e22_0c20, &[(0, u128::MAX), (1, 0x7f), (2, 1)]);
    assert_eq!(c.regs.v[0], 0x7f);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
}

#[test]
fn integer_two_reg_misc_classes() {
    // suqadd v0.16b: 127 + 1 saturates to 0x7f (QC); -1 + 3 = 2
    let c = run1(0x4e20_3820, &[(0, 0xff7f), (1, 0x0301)]);
    assert_eq!(c.regs.v[0], 0x027f);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // usqadd v2.8h: 5 + (-16) clamps to 0 (QC); 1 + 2 = 3
    let c = run1(0x6e60_3862, &[(2, 5 | 1 << 16), (3, 0xfff0 | 2 << 16)]);
    assert_eq!(c.regs.v[2], 0x0003_0000);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // cls v4.4s: 0x00ffffff has 7 redundant sign bits, 0xffffffff has 31
    let c = run1(0x4ea0_48a4, &[(5, 0x00ff_ffff | 0xffff_ffff << 32)]);
    assert_eq!(c.regs.v[4], 7 | 31 << 32 | 31u128 << 64 | 31u128 << 96); // the zero upper lanes give 31 too
    // clz v6.8b: 0x10 -> 3, 0 -> 8 (the 8b form zeroes the upper half)
    let c = run1(0x2e20_48e6, &[(7, 0x0010)]);
    assert_eq!(c.regs.v[6], 0x0808_0808_0808_0803); // zero lanes give 8
    // rbit v8.16b: 0x01 -> 0x80, 0x0f -> 0xf0
    let c = run1(0x6e60_5928, &[(9, 0x0f01)]);
    assert_eq!(c.regs.v[8], 0xf080);
    // sqabs v10.2d: i64::MIN saturates (QC), -5 -> 5
    let c = run1(
        0x4ee0_796a,
        &[(11, 0x8000_0000_0000_0000 | (-5i64 as u64 as u128) << 64)],
    );
    assert_eq!(c.regs.v[10], 0x7fff_ffff_ffff_ffff | 5u128 << 64);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // sqneg v12.4s: 5 -> -5, no saturation
    let c = run1(0x6ea0_79ac, &[(13, 5)]);
    assert_eq!((c.regs.v[12], c.regs.fpsr & FPSR_QC), (0xffff_fffb, 0));
    // shll v14.8h, v15.8b, #8
    let c = run1(0x2e21_39ee, &[(15, 0x0281)]);
    assert_eq!(c.regs.v[14], 0x0200_8100);
    // sqabs b16, b17: -128 -> 127 (QC), upper bits of v16 cleared
    let c = run1(0x5e20_7a30, &[(16, u128::MAX), (17, 0x80)]);
    assert_eq!(c.regs.v[16], 0x7f);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
}

#[test]
fn by_element_dot_and_fmulx_classes() {
    // mul v0.4s, v1.4s, v2.s[3]
    let c = run1(
        0x4fa2_8820,
        &[(1, 1 | 2 << 32 | 3u128 << 64 | 4u128 << 96), (2, 5u128 << 96)],
    );
    assert_eq!(c.regs.v[0], 5 | 10 << 32 | 15u128 << 64 | 20u128 << 96);
    // mla v3.8h, v4.8h, v5.h[7]: 1 + 2*3
    let c = run1(0x6f75_0883, &[(3, 1), (4, 2), (5, 3u128 << 112)]);
    assert_eq!(c.regs.v[3], 7);
    // sqdmulh v6.4s, v7.4s, v8.s[1]: min * min saturates (QC)
    let c = run1(0x4fa8_c0e6, &[(7, 0x8000_0000), (8, 0x8000_0000u128 << 32)]);
    assert_eq!(c.regs.v[6], 0x7fff_ffff);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // smull v9.4s, v10.4h, v11.h[2]: -2*5, 3*5
    let c = run1(0x0f6b_a149, &[(10, 0xfffe | 3 << 16), (11, 5u128 << 32)]);
    assert_eq!(c.regs.v[9], 0xffff_fff6 | 15 << 32);
    // umull2 v12.2d, v13.4s, v14.s[1]: upper half of v13 only
    let c = run1(
        0x6fae_a1ac,
        &[(13, 0x8000_0000u128 << 64 | 2u128 << 96), (14, 0x10u128 << 32)],
    );
    assert_eq!(c.regs.v[12], 0x8_0000_0000 | 0x20u128 << 64);
    // sqdmull s15, h16, v7.h[1]: 0x8000 * 0x8000 * 2 saturates (QC)
    let c = run1(0x5f57_b20f, &[(16, 0x8000), (7, 0x8000u128 << 16), (15, u128::MAX)]);
    assert_eq!(c.regs.v[15], 0x7fff_ffff);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
    // sdot v18.4s, v19.16b, v20.4b[1]: 5 + (1+2+3+4); lane1 = -1
    let c = run1(
        0x4fb4_e272,
        &[(18, 5), (19, 0x0101_0101 | 0xffu128 << 32), (20, 0x0403_0201u128 << 32)],
    );
    assert_eq!(c.regs.v[18], 15 | 0xffff_ffffu128 << 32);
    // udot v21.2s, v22.8b, v23.4b[0]: 255*1, 4 bytes of 1 against 1,2,3,4 = 10
    let c = run1(0x2f97_e2d5, &[(22, 0xff | 0x0101_0101u128 << 32), (23, 0x0403_0201)]);
    assert_eq!(c.regs.v[21], 255 | 10 << 32);
    // sdot v24.4s, v25.16b, v26.16b (vector form)
    let c = run1(0x4e9a_9738, &[(25, 2), (26, 3)]);
    assert_eq!(c.regs.v[24], 6);
    // fmulx v27.4s: 0 * inf = +2.0, -0 * inf = -2.0
    let c = run1(
        0x4e3d_df9b,
        &[(28, 0x8000_0000u128 << 32), (29, 0x7f80_0000 | 0x7f80_0000u128 << 32)],
    );
    assert_eq!(c.regs.v[27], 0x4000_0000 | 0xc000_0000u128 << 32);
    // fmulx v30.2d, v31.2d, v1.d[1]: 1.5 * inf = inf, 0 * inf = 2.0
    let c = run1(
        0x6fc1_9bfe,
        &[(31, 0x3ff8_0000_0000_0000), (1, 0x7ff0_0000_0000_0000u128 << 64)],
    );
    assert_eq!(c.regs.v[30], 0x7ff0_0000_0000_0000 | 0x4000_0000_0000_0000u128 << 64);
}

fn run1_fpcr(word: u32, fpcr: u32, set: &[(usize, u128)]) -> Cpu {
    let mut mmu = Memory::new();
    let mut cpu = Cpu::new();
    mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    mmu.write_u32(0x1000, word).unwrap();
    cpu.regs.pc = 0x1000;
    cpu.regs.fpcr = fpcr;
    for &(r, v) in set {
        cpu.regs.v[r] = v;
    }
    assert!(matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)), "{word:#x}");
    cpu
}

#[test]
fn fcvtxn_round_to_odd() {
    const IXC: u32 = 1 << 4;
    const OFC: u32 = 1 << 2;
    const UFC: u32 = 1 << 3;
    const IOC: u32 = 1;
    let d2 = |a: u64, b: u64| a as u128 | (b as u128) << 64;
    // fcvtxn v0.2s, v1.2d. Lane 0 is an exact 1.5; lane 1 is inexact and round-to-nearest would
    // round up to the even single 0x3f800002. Round-to-odd stays on the odd neighbour 0x3f800001.
    // 1 + 2^-23 + 2^-24 + 2^-52 sits just above the single midpoint, so nearest rounds up.
    let c = run1(0x2e61_6820, &[(1, d2(0x3FF8_0000_0000_0000, 0x3FF0_0000_3000_0001))]);
    assert_eq!(c.regs.v[0], 0x3fc0_0000 | 0x3f80_0001u128 << 32);
    assert_eq!(c.regs.fpsr & (IXC | OFC | UFC | IOC), IXC);

    // fcvtxn2 keeps the low half of Vd. Round-to-odd overflow is the largest finite single,
    // for 2^128 and for the double just below it. A negative overflow keeps the sign.
    let keep = 0x1111_2222_3333_4444u128;
    let c = run1(
        0x6e61_6820,
        &[(0, keep), (1, d2(0x47F0_0000_0000_0000, 0x47EF_FFFF_FFFF_FFFF))],
    );
    assert_eq!(c.regs.v[0], keep | (0x7f7f_ffffu128 | 0x7f7f_ffffu128 << 32) << 64);
    assert_eq!(c.regs.fpsr & (OFC | IXC), OFC | IXC);
    let c = run1(0x2e61_6820, &[(1, d2(0xC7F0_0000_0000_0000, 0x47F0_0000_0000_0001))]);
    assert_eq!(c.regs.v[0], 0xff7f_ffff | 0x7f7f_ffffu128 << 32);

    // scalar fcvtxn s0, d1: denormal 2^-140 is exact (0x0200); the rest of Vd is cleared.
    let c = run1(0x7e61_6820, &[(0, u128::MAX), (1, 0x3730_0000_0000_0000)]);
    assert_eq!((c.regs.v[0], c.regs.fpsr), (0x0200, 0));
    // 2^-150 is below the smallest single and inexact: the odd result is the smallest denormal.
    let c = run1(0x7e61_6820, &[(0, u128::MAX), (1, 0x3690_0000_0000_0000)]);
    assert_eq!(c.regs.v[0], 1);
    assert_eq!(c.regs.fpsr & (UFC | IXC), UFC | IXC);

    // ±0, ±inf, and a signalling NaN whose retained payload bit survives (quieted).
    let c = run1(0x2e61_6820, &[(1, d2(0, 0x8000_0000_0000_0000))]);
    assert_eq!(c.regs.v[0], 0x8000_0000u128 << 32);
    let c = run1(0x2e61_6820, &[(1, d2(0x7FF0_0000_0000_0000, 0xFFF0_0000_0000_0000))]);
    assert_eq!(c.regs.v[0], 0x7f80_0000 | 0xff80_0000u128 << 32);
    let c = run1(0x7e61_6820, &[(1, 0x7FF0_0000_2000_0000)]);
    assert_eq!(c.regs.v[0], 0x7fc0_0001);
    assert_eq!(c.regs.fpsr & IOC, IOC);
    // FPCR.RMode toward zero does not change round-to-odd; DN replaces the NaN with the default.
    let rz = 3 << 22;
    let c = run1_fpcr(0x7e61_6820, rz, &[(1, 0x3FF0_0000_3000_0001)]);
    assert_eq!(c.regs.v[0], 0x3f80_0001);
    let c = run1_fpcr(0x7e61_6820, 1 << 25, &[(1, 0x7FF0_0000_2000_0000)]);
    assert_eq!(c.regs.v[0], 0x7fc0_0000);
    // FZ flushes the exact denormal result to zero.
    let c = run1_fpcr(0x7e61_6820, 1 << 24, &[(1, 0x3730_0000_0000_0000)]);
    assert_eq!(c.regs.v[0], 0);
    assert_eq!(c.regs.fpsr & UFC, UFC);
}

#[test]
fn fmov_vector_half_immediate() {
    let rep16 = |h: u128| h | h << 16 | h << 32 | h << 48;
    // fmov v29.8h, #-0.21093750: imm8 0xCB expands to 0xB2C0 in every lane
    let c = run1(0x4f06_fd7d, &[(29, u128::MAX)]);
    assert_eq!(c.regs.v[29], rep16(0xB2C0) | rep16(0xB2C0) << 64);
    // fmov v17.4h, #11.0 zeroes the upper 64 bits (Q = 0)
    let c = run1(0x0f01_fcd1, &[(17, u128::MAX)]);
    assert_eq!(c.regs.v[17], rep16(0x4980));
    // imm8 = 0x70 is 1.0h (0x3C00). fmov v0.8h, #1.0 fills both halves.
    let c = run1(0x4f03_fe00, &[(0, u128::MAX)]);
    assert_eq!(c.regs.v[0], rep16(0x3C00) | rep16(0x3C00) << 64);
    // fmov v1.4h, #1.0 keeps only the low four lanes
    let c = run1(0x0f03_fe01, &[(1, u128::MAX)]);
    assert_eq!(c.regs.v[1], rep16(0x3C00));
}

#[test]
fn fcadd_rotations() {
    // n = 1+2i, m = 3+4i. #90 is -3+5i, #270 is 5-1i.
    let n = 0x3f80_0000u128 | 0x4000_0000u128 << 32;
    let m = 0x4040_0000u128 | 0x4080_0000u128 << 32;
    let rot90 = 0xc040_0000u128 | 0x40a0_0000u128 << 32;
    let rot270 = 0x40a0_0000u128 | 0xbf80_0000u128 << 32;
    // fcadd v0.2s, v1.2s, v2.2s, #90
    let c = run1(0x2e82_e420, &[(1, n), (2, m)]);
    assert_eq!(c.regs.v[0], rot90);
    // #270
    let c = run1(0x2e82_f420, &[(1, n), (2, m)]);
    assert_eq!(c.regs.v[0], rot270);
    // .4S repeats the pair in the high half
    let c = run1(0x6e82_e420, &[(1, n | n << 64), (2, m | m << 64)]);
    assert_eq!(c.regs.v[0], rot90 | rot90 << 64);
    // .2D, #270
    let nd = 0x3ff0_0000_0000_0000u128 | 0x4000_0000_0000_0000u128 << 64;
    let md = 0x4008_0000_0000_0000u128 | 0x4010_0000_0000_0000u128 << 64;
    let c = run1(0x6ec2_f420, &[(1, nd), (2, md)]);
    assert_eq!(c.regs.v[0], 0x4014_0000_0000_0000u128 | 0xbff0_0000_0000_0000u128 << 64);
    // NaN imag of m is sign-flipped by FPNeg before the add. Payload stays. imag is 2+3.
    let c = run1(0x2e82_e420, &[(1, n), (2, 0x4040_0000u128 | 0x7fc0_0001u128 << 32)]);
    assert_eq!(c.regs.v[0], 0xffc0_0001 | 0x40a0_0000u128 << 32);
    // The Apple Silicon mismatch: a negative NaN in m.im comes back positive.
    let c = run1(0x2e82_e420, &[(1, 0x3f80_0000), (2, 0xfff8_0000u128 << 32)]);
    assert_eq!(c.regs.v[0], 0x7ff8_0000);
    // #270 flips the sign of a NaN in m.re into the imag lane.
    let c = run1(0x2e82_f420, &[(1, 0x3f80_0000), (2, 0xfff8_0000)]);
    assert_eq!(c.regs.v[0], 0x3f80_0000 | 0x7ff8_0000u128 << 32);
}

#[test]
fn sqrdmlah_sqrdmlsh_three_same() {
    // sqrdmlah v0.4h, v1.4h, v2.4h: 5 + rounded high half of 128*128 is 6, no saturation.
    // Q = 0 leaves the upper 64 bits clear.
    let c = run1(0x2e42_8420, &[(0, 5 | u128::MAX << 64), (1, 128), (2, 128)]);
    assert_eq!(c.regs.v[0], 6);
    assert_eq!(c.regs.fpsr & FPSR_QC, 0);

    // sqrdmlah v0.8h: lane 0 saturates (0x7fff + high half of min*min), lane 4 rounds 5 → 6.
    let acc = 0x7fffu128 | 5u128 << 64;
    let ab = 0x8000u128 | 128u128 << 64;
    let c = run1(0x6e42_8420, &[(0, acc), (1, ab), (2, ab)]);
    assert_eq!(c.regs.v[0], 0x7fff | 6u128 << 64);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);

    // sqrdmlah v0.4s: min*min into i32::MAX saturates, QC set.
    let c = run1(0x6e82_8420, &[(0, 0x7fff_ffff), (1, 0x8000_0000), (2, 0x8000_0000)]);
    assert_eq!(c.regs.v[0], 0x7fff_ffff);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);

    // sqrdmlsh v0.4h: 0x1000 - high half of 0x2000*0x3000 = 0x400, QC clear.
    let c = run1(0x2e42_8c20, &[(0, 0x1000), (1, 0x2000), (2, 0x3000)]);
    assert_eq!((c.regs.v[0], c.regs.fpsr & FPSR_QC), (0x400, 0));
    // subtracting min*min-scale positives from i16::MIN saturates to 0x8000.
    let c = run1(0x2e42_8c20, &[(0, 0x8000), (1, 0x7fff), (2, 0x7fff)]);
    assert_eq!(c.regs.v[0], 0x8000);
    assert_ne!(c.regs.fpsr & FPSR_QC, 0);
}

#[test]
fn scalar_fmulx_zero_times_infinity_and_lane0_only() {
    // fmulx s3, s0, s1: +0 * +inf = +2, and the rest of v3 is cleared
    let c = run1(0x5e21_dc03, &[(3, u128::MAX), (0, 0), (1, 0x7f80_0000)]);
    assert_eq!(c.regs.v[3], 0x4000_0000);
    // fmulx s3, s0, s1: -0 * +inf = -2
    let c = run1(0x5e21_dc03, &[(3, u128::MAX), (0, 0x8000_0000), (1, 0x7f80_0000)]);
    assert_eq!(c.regs.v[3], 0xc000_0000);
    // fmulx s3, s0, s1: 1.5 * 2 = 3. Upper bits of the sources must not leak into v3.
    let c = run1(
        0x5e21_dc03,
        &[
            (3, u128::MAX),
            (0, 0x3fc0_0000 | 0x7f80_0000u128 << 32),
            (1, 0x4000_0000 | 0x7fc0_0000u128 << 32),
        ],
    );
    assert_eq!(c.regs.v[3], 0x4040_0000);
    // fmulx d3, d0, d1: +0 * +inf = +2.0, upper 64 bits cleared
    let c = run1(0x5e61_dc03, &[(3, u128::MAX), (0, 0), (1, 0x7ff0_0000_0000_0000)]);
    assert_eq!(c.regs.v[3], 0x4000_0000_0000_0000);
    // fmulx d3, d0, d1: -0 * +inf = -2.0
    let c = run1(
        0x5e61_dc03,
        &[(3, u128::MAX), (0, 1u128 << 63), (1, 0x7ff0_0000_0000_0000)],
    );
    assert_eq!(c.regs.v[3], 0xc000_0000_0000_0000);
    // fmulx d3, d0, d1: 1.5 * 4 = 6
    let c = run1(0x5e61_dc03, &[(0, 0x3ff8_0000_0000_0000), (1, 0x4010_0000_0000_0000)]);
    assert_eq!(c.regs.v[3], 0x4018_0000_0000_0000);
}

fn v4(l: [u32; 4]) -> u128 {
    l[0] as u128 | (l[1] as u128) << 32 | (l[2] as u128) << 64 | (l[3] as u128) << 96
}

#[test]
fn fp_round_convert_estimate_classes() {
    // frintn v0.4s: ties to even (2.5 -> 2, -2.5 -> -2, 0.5 -> 0, 1.5 -> 2)
    let c = run1(
        0x4e21_8820,
        &[(1, v4([0x4020_0000, 0xc020_0000, 0x3f00_0000, 0x3fc0_0000]))],
    );
    assert_eq!(c.regs.v[0], v4([0x4000_0000, 0xc000_0000, 0, 0x4000_0000]));
    // frinta v4.4s: ties away from zero (3, -3, 1, 2)
    let c = run1(
        0x6e21_88a4,
        &[(5, v4([0x4020_0000, 0xc020_0000, 0x3f00_0000, 0x3fc0_0000]))],
    );
    assert_eq!(c.regs.v[4], v4([0x4040_0000, 0xc040_0000, 0x3f80_0000, 0x4000_0000]));
    // frintp v2.2d: -0.5 -> -0.0, 1.2 -> 2.0
    let c = run1(
        0x4ee1_8862,
        &[(3, 0xbfe0_0000_0000_0000 | 0x3ff3_3333_3333_3333u128 << 64)],
    );
    assert_eq!(c.regs.v[2], 0x8000_0000_0000_0000 | 0x4000_0000_0000_0000u128 << 64);
    // frint32z v6.4s: 2.7 -> 2.0, 2^32 and NaN -> -2^31, -1.5 -> -1.0
    let c = run1(
        0x4e21_e8e6,
        &[(7, v4([0x402c_cccd, 0x4f80_0000, 0xbfc0_0000, 0x7fc0_0000]))],
    );
    assert_eq!(c.regs.v[6], v4([0x4000_0000, 0xcf00_0000, 0xbf80_0000, 0xcf00_0000]));
    // fcvtns v8.4s: 2.5 -> 2, 3.5 -> 4, -2.5 -> -2, 1e10 saturates
    let c = run1(
        0x4e21_a928,
        &[(9, v4([0x4020_0000, 0x4060_0000, 0xc020_0000, 0x5015_02f9]))],
    );
    assert_eq!(c.regs.v[8], v4([2, 4, 0xffff_fffe, 0x7fff_ffff]));
    // fcvtau v10.2d: 2.5 -> 3, -1.0 -> 0
    let c = run1(
        0x6e61_c96a,
        &[(11, 0x4004_0000_0000_0000 | 0xbff0_0000_0000_0000u128 << 64)],
    );
    assert_eq!(c.regs.v[10], 3);
    // fcvtps v12.4s: 1.1 -> 2, -1.1 -> -1, 0 -> 0, NaN -> 0
    let c = run1(0x4ea1_a9ac, &[(13, v4([0x3f8c_cccd, 0xbf8c_cccd, 0, 0x7fc0_0000]))]);
    assert_eq!(c.regs.v[12], v4([2, 0xffff_ffff, 0, 0]));
    // estimates; expected values are what Apple Silicon returned for these inputs
    // frecpe v14.4s: 1.0, 3.0, 0.0, -2.0
    let c = run1(0x4ea1_d9ee, &[(15, v4([0x3f80_0000, 0x4040_0000, 0, 0xc000_0000]))]);
    assert_eq!(c.regs.v[14], v4([0x3f7f_8000, 0x3eaa_8000, 0x7f80_0000, 0xbeff_8000]));
    // frsqrte v16.4s: 1.0, 3.0, 4.0, 0.25
    let c = run1(
        0x6ea1_da30,
        &[(17, v4([0x3f80_0000, 0x4040_0000, 0x4080_0000, 0x3e80_0000]))],
    );
    assert_eq!(c.regs.v[16], v4([0x3f7f_8000, 0x3f13_8000, 0x3eff_8000, 0x3fff_8000]));
    // urecpe v18.4s
    let c = run1(
        0x4ea1_ca72,
        &[(19, v4([0x8000_0000, 0xc000_0000, 0x4000_0000, 0x00ff_ffff]))],
    );
    assert_eq!(c.regs.v[18], v4([0xff80_0000, 0xaa80_0000, 0xffff_ffff, 0xffff_ffff]));
    // ursqrte v20.4s
    let c = run1(
        0x6ea1_cab4,
        &[(21, v4([0x8000_0000, 0xc000_0000, 0x4000_0000, 0x00ff_ffff]))],
    );
    assert_eq!(c.regs.v[20], v4([0xb480_0000, 0x9380_0000, 0xff80_0000, 0xffff_ffff]));
}

#[test]
fn fp_recip_step_classes() {
    // inputs: n = [2.0, 0.0, NaN, f32::MAX], m = [3.0, inf, 1.0, -2.0]; expected values are what Apple Silicon returned
    let n = v4([0x4000_0000, 0, 0x7fc0_0001, 0x7f7f_ffff]);
    let m = v4([0x4040_0000, 0x7f80_0000, 0x3f80_0000, 0xc000_0000]);
    // frecps v22.4s, v23.4s, v24.4s: 2 - 6, 0*inf -> 2.0, NaN with its sign flipped, overflow to inf
    let c = run1(0x4e38_fef6, &[(23, n), (24, m)]);
    assert_eq!(c.regs.v[22], v4([0xc080_0000, 0x4000_0000, 0xffc0_0001, 0x7f80_0000]));
    // frsqrts v25.4s, v26.4s, v27.4s: (3 - 6) / 2, 0*inf -> 1.5, NaN flipped, (3 + 2*MAX) / 2 does not overflow
    let c = run1(0x4ebb_ff59, &[(26, n), (27, m)]);
    assert_eq!(c.regs.v[25], v4([0xbfc0_0000, 0x3fc0_0000, 0xffc0_0001, 0x7f7f_ffff]));
}

const RP: u32 = 1 << 22;
const RM: u32 = 2 << 22;
const IXC: u32 = 0x10;

/// Found by running the fuzzer under FPCR RMode/FZ/DN: the scalar SCVTF/UCVTF forms ignored FPCR.RMode, and some scalar
/// ops raised (or missed) exception flags at FPCR 0.
#[test]
fn scalar_convert_honours_rmode_and_flags() {
    // ucvtf s0, s1 with 16777219 (a tie between 16777218 and 16777220)
    let n = 16_777_219u128;
    assert_eq!(run1_fpcr(0x7e21_d820, 0, &[(1, n)]).regs.v[0], 0x4b80_0002); // ties to even
    assert_eq!(run1_fpcr(0x7e21_d820, RM, &[(1, n)]).regs.v[0], 0x4b80_0001); // round down
    assert_eq!(run1_fpcr(0x7e21_d820, RP, &[(1, n)]).regs.v[0], 0x4b80_0002);
    assert_eq!(run1_fpcr(0x7e21_d820, 0, &[(1, n)]).regs.fpsr & 0x9f, IXC);
    // scvtf d2, d3 with 2^53 + 1
    let n = (1u128 << 53) + 1;
    assert_eq!(run1_fpcr(0x5e61_d862, RP, &[(3, n)]).regs.v[2], 0x4340_0000_0000_0001);
    assert_eq!(run1_fpcr(0x5e61_d862, RM, &[(3, n)]).regs.v[2], 0x4340_0000_0000_0000);
}

#[test]
fn fabd_scalar_raises_inexact_at_default_fpcr() {
    // fabd s4, s5, s6: 1.0 - 1e-30 is inexact
    let c = run1_fpcr(0x7ea6_d4a4, 0, &[(5, 0x3f80_0000), (6, 0x0da2_4260)]);
    assert_eq!(c.regs.v[4], 0x3f80_0000);
    assert_eq!(c.regs.fpsr & 0x9f, IXC);
}

#[test]
fn scalar_fp_by_element_ignores_unread_lanes_for_flags() {
    // fmul s7, s8, v9.s[0]: lane 1 of s8 (inf) times lane 0 of v9 (0.0) would be IOC if computed
    let c = run1_fpcr(0x5f89_9107, 0, &[(8, 0x3f80_0000 | 0x7f80_0000u128 << 32), (9, 0)]);
    assert_eq!(c.regs.v[7], 0);
    assert_eq!(c.regs.fpsr & 0x9f, 0);
}

#[test]
fn frint32z_raises_inexact() {
    // frint32z v6.4s: 1.5 -> 1.0, IXC; an out-of-range lane is IOC only for that lane
    let c = run1_fpcr(0x4e21_e8e6, 0, &[(7, v4([0x3fc0_0000, 0, 0, 0]))]);
    assert_eq!(c.regs.v[6] as u32, 0x3f80_0000);
    assert_eq!(c.regs.fpsr & 0x9f, IXC);
}

// Scalar FRECPE/FRSQRTE/FRECPS/FRSQRTS and FRINT32*/FRINT64* (#359). Expected values and flags are what an
// Apple M3 returned at FPCR 0 for the same inputs (docs/verify/fp-workload). Each writes lane 0 and zeroes the rest.
#[test]
fn scalar_recip_estimate_flags_come_from_lane_zero_only() {
    // frecpe s4, s5: 1.0 -> 0x3f7f8000 with no flags (an unread zero lane would raise DZC)
    let c = run1_fpcr(
        0x5ea1_d8a4,
        0,
        &[(4, u128::MAX), (5, 0x3f80_0000 | 0xffff_ffffu128 << 32)],
    );
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x3f7f_8000, 0));
    // frecpe s4, s5: +0 -> +inf, DZC; a signalling NaN -> quiet NaN, IOC
    let c = run1_fpcr(0x5ea1_d8a4, 0, &[(5, 0)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x7f80_0000, 0x02));
    let c = run1_fpcr(0x5ea1_d8a4, 0, &[(5, 0x7f80_0001)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x7fc0_0001, 0x01));
    // frsqrte d4, d5: 1.0 -> 0x3feff00000000000; -1.0 -> default NaN, IOC
    let c = run1_fpcr(0x7ee1_d8a4, 0, &[(5, 0x3ff0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x3fef_f000_0000_0000, 0));
    let c = run1_fpcr(0x7ee1_d8a4, 0, &[(5, 0xbff0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x7ff8_0000_0000_0000, 0x01));
}

#[test]
fn scalar_recip_and_rsqrt_steps() {
    // frecps d4, d5, d6: 2 - 0*inf = 2.0, 2 - 1*inf = -inf, no flags (fused, 0*inf is special-cased)
    let c = run1_fpcr(0x5e66_fca4, 0, &[(5, 0), (6, 0x7ff0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x4000_0000_0000_0000, 0));
    let c = run1_fpcr(
        0x5e66_fca4,
        0,
        &[(5, 0x3ff0_0000_0000_0000), (6, 0x7ff0_0000_0000_0000)],
    );
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0xfff0_0000_0000_0000, 0));
    // frsqrts d4, d5, d6: (3 - 0*inf)/2 = 1.5, (3 - 1*1)/2 = 1.0
    let c = run1_fpcr(0x5ee6_fca4, 0, &[(5, 0), (6, 0x7ff0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x3ff8_0000_0000_0000, 0));
    let c = run1_fpcr(
        0x5ee6_fca4,
        0,
        &[(5, 0x3ff0_0000_0000_0000), (6, 0x3ff0_0000_0000_0000)],
    );
    assert_eq!(c.regs.v[4], 0x3ff0_0000_0000_0000);
}

#[test]
fn scalar_frint32z_and_frint64x() {
    // frint32z d4, d5: 1.5 -> 1.0 (IXC); 2^63 is out of int32 range -> -2^31 as a double, IOC
    let c = run1_fpcr(0x1e68_40a4, 0, &[(5, 0x3ff8_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x3ff0_0000_0000_0000, IXC));
    let c = run1_fpcr(0x1e68_40a4, 0, &[(5, 0x43e0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0xc1e0_0000_0000_0000, 0x01));
    // frint64x d4, d5: 1.5 -> 2.0 (ties to even, IXC); 2^63 is out of int64 range -> -2^63, IOC
    let c = run1_fpcr(0x1e69_c0a4, 0, &[(5, 0x3ff8_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0x4000_0000_0000_0000, IXC));
    let c = run1_fpcr(0x1e69_c0a4, 0, &[(5, 0x43e0_0000_0000_0000)]);
    assert_eq!((c.regs.v[4], c.regs.fpsr & 0x9f), (0xc3e0_0000_0000_0000, 0x01));
}

/// Unallocated load/store encodings the memory fuzzer found the decoder accepting: the host raised SIGILL on every
/// one of these classes (`docs/verify/insn-fuzzer/README.md`, "Memory and SVE predicate families"). Neighbouring valid
/// encodings must keep decoding.
#[test]
fn unallocated_load_store_encodings_are_rejected() {
    use super::Instruction;
    use super::decoder::decode;
    let undefined = |w: u32| matches!(decode(w), Instruction::Undefined { .. });
    for (w, why) in [
        (0x38e9_a8e6, "LDRSB register offset, option 101"),
        (0xf826_8838, "STR X register offset, option 100"),
        (0xb876_99d6, "LDR W register offset, option 100"),
        (0x3860_0800, "LDRB register offset, option 000"),
        (0xb8f6_eb19, "size 10 opc 11 register offset"),
        (0xf9c0_0000, "size 11 opc 11 unsigned offset"),
        (0xb9c0_0000, "size 10 opc 11 unsigned offset"),
        (0xb8c0_0000, "size 10 opc 11 unscaled"),
        (0xf8c0_0400, "size 11 opc 11 post-index"),
        (0xf880_0c00, "PRFM pre-index (only PRFUM and PRFM register exist)"),
        (0xf880_0400, "PRFM post-index"),
        (
            0xf8a0_9800,
            "PRFM register offset, option 100 (nightly-fuzz mem: host SIGILL)",
        ),
        (0xf8a0_2800, "PRFM register offset, option 001"),
        (0xf8a0_0800, "PRFM register offset, option 000"),
    ] {
        assert!(undefined(w), "{w:#010x} ({why}) must be UNDEFINED");
    }
    // LDNP with opc 01 (there is no non-temporal LDPSW): LDNP W/X forms below stay valid.
    assert!(undefined(0x6840_0000), "LDNP opc 01");
    for (w, what) in [
        (0xa840_0400, "LDNP X0, X1, [X0]"),
        (0x2840_0400, "LDNP W0, W1, [X0]"),
        (0x6940_0400, "LDPSW signed offset"),
        (0xb980_0000, "LDRSW unsigned offset"),
        (0xf880_0000, "PRFUM"),
        (0xf8a0_6800, "PRFM register offset"),
        (0xf940_0000, "LDR X0, [X0]"),
        (0xf860_6800, "LDR X0, [X0, X0]"),
        (0xf860_c800, "LDR X0, [X0, W0, SXTW]"),
    ] {
        assert!(!undefined(w), "{w:#010x} ({what}) must still decode");
    }
}

/// The example words printed by the two failing nightly-fuzz runs of seed 20261205, family=mem (issue #867): the host
/// raised SIGILL and the decoder of those runs accepted them. All are register-offset words: option<1> == 0, or size 1x with opc 11 (five of them).
#[test]
fn issue_867_nightly_words_are_undefined() {
    use super::Instruction;
    use super::decoder::decode;
    for w in [
        0x3838_ba74,
        0x383d_a871,
        0x3863_a90e,
        0x3870_298a,
        0x3874_083f,
        0x387e_b808,
        0x38a0_385c,
        0x38aa_09dd,
        0x38e9_9ad9,
        0x38e9_a8e6,
        0x38f7_1b47,
        0x7821_38d4,
        0x7824_b95c,
        0x782a_a8fd,
        0x7838_8987,
        0x786e_2b86,
        0x7873_9824,
        0x787a_885a,
        0x787d_390e,
        0x78a0_a90c,
        0x78a3_0b9f,
        0x78b4_983c,
        0x78bd_895b,
        0x78e1_9b7d,
        0x78e2_0a15,
        0x78f3_38e0,
        0x78fc_b889,
        0x78fe_183d,
        0xb826_bb47,
        0xb838_a8c3,
        0xb839_1a04,
        0xb83f_9b51,
        0xb863_39bc,
        0xb866_29ea,
        0xb86d_bb93,
        0xb876_99d6,
        0xb87f_a859,
        0xb8a0_98f9,
        0xb8ab_0936,
        0xb8b9_1bbd,
        0xb8ea_0bdc,
        0xb8ed_5891,
        0xb8f3_49fe,
        0xb8f6_683e,
        0xb8f6_eb19,
        0xb8f8_ab66,
        0xf826_8838,
        0xf82a_ab4c,
        0xf82e_ba2f,
        0xf83c_0b0d,
        0xf864_0aca,
        0xf870_aa37,
        0xf874_3841,
        0xf8a3_3b69,
        0xf8a4_1a36,
        0xf8a8_98b7,
        0xf8ac_2baf,
        0xf8ae_89b7,
        0xf8b0_ab9e,
        0xf8b8_b913,
        0xf8bd_094a,
        0xf8f3_3ade,
        0xf8f6_4a3e,
        0xf8fb_1abb,
    ] {
        assert!(
            matches!(decode(w), Instruction::Undefined { .. }),
            "{w:#010x} must be UNDEFINED"
        );
    }
}
