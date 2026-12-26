//! The SVE floating-point forms and `PFIRST` that Arm's SVE maths library uses (#648). Each expected value is what
//! QEMU 8.2.2 (`qemu-aarch64 -cpu max,sve128=on`) gives for the same word and inputs with `FPCR` and `FPSR` clear;
//! `scripts/verify/sve_math_routines.sh` compares the library itself with real Arm hardware. The words are GNU `as`
//! output.

use super::sve;
use super::*;
use crate::mmu::Memory;

struct Case {
    name: &'static str,
    word: u32,
    z: [u128; 3],
    p0: u16,
    z0: u128,
    p1: u16,
    fpsr: u64,
}

#[rustfmt::skip]
const CASES: &[Case] = &[
    // fmla z0.s, z1.s, z2.s[1]
    Case { name: "fmla_s", word: 0x64AA0020, z: [0x4100000040400000_c02000003fc00000, 0x40000000bfa00000_408000003f000000, 0x41f0000041a00000_4040000041200000], p0: 0xffff, z0: 0x41600000bf400000_4118000040400000, p1: 0x0000, fpsr: 0x0 },
    // fmls z0.d, z1.d, z2.d[1]
    Case { name: "fmls_d", word: 0x64F20420, z: [0x8000000000000000_4022000000000000, 0x0000000000000000_4000000000000000, 0x4008000000000000_4059000000000000], p0: 0xffff, z0: 0x8000000000000000_4008000000000000, p1: 0x0000, fpsr: 0x0 },
    // fmul z0.h, z1.h, z2.h[5]
    Case { name: "fmul_h", word: 0x646A2020, z: [0x0000000000000000_0000000000000000, 0xbc00420000007c00_3800c00040003c00, 0x0000000044000000_0000000000000000], p0: 0xffff, z0: 0xc4004a0000007c00_4000c80048004400, p1: 0x0000, fpsr: 0x0 },
    // fabd z0.s, p0/m, z0.s, z1.s
    Case { name: "fabd_s", word: 0x65888020, z: [0x4100000040400000_c02000003fc00000, 0x40000000bfa00000_408000003f000000, 0x0000000000000000_0000000000000000], p0: 0x1011, z0: 0x40c0000040400000_40d000003f800000, p1: 0x0000, fpsr: 0x0 },
    // fabd z0.s, p0/m, z0.s, z1.s
    Case { name: "fabd_s_special", word: 0x65888020, z: [0x40e000007f800001_000000007f800000, 0x7fc0000140000000_0000000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7fc000017fc00001_000000007f800000, p1: 0x0000, fpsr: 0x1 },
    // fdiv z0.d, p0/m, z0.d, z1.d
    Case { name: "fdiv_d", word: 0x65CD8020, z: [0x8000000000000000_4022000000000000, 0x0000000000000000_4000000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7ff8000000000000_4012000000000000, p1: 0x0000, fpsr: 0x1 },
    // fdivr z0.s, p0/m, z0.s, z1.s
    Case { name: "fdivr_s", word: 0x658C8020, z: [0x4100000040400000_c02000003fc00000, 0x40000000bfa00000_408000003f000000, 0x0000000000000000_0000000000000000], p0: 0x0110, z0: 0x41000000bed55555_bfcccccd3fc00000, p1: 0x0000, fpsr: 0x10 },
    // fsubr z0.s, p0/m, z0.s, z1.s
    Case { name: "fsubr_s", word: 0x65838020, z: [0x4100000040400000_c02000003fc00000, 0x40000000bfa00000_408000003f000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xc0c00000c0880000_40d00000bf800000, p1: 0x0000, fpsr: 0x0 },
    // fmulx z0.s, p0/m, z0.s, z1.s
    Case { name: "fmulx_s", word: 0x658A8020, z: [0x40e000007f800001_000000007f800000, 0x7fc0000140000000_0000000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7fc000017fc00001_0000000040000000, p1: 0x0000, fpsr: 0x1 },
    // fscale z0.s, p0/m, z0.s, z1.s
    Case { name: "fscale_s", word: 0x65898020, z: [0x3f80000040400000_c02000003fc00000, 0x80000000000000c8_fffffffe00000003, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x000000007f800000_bf20000041400000, p1: 0x0000, fpsr: 0x1c },
    // fscale z0.d, p0/m, z0.d, z1.d
    Case { name: "fscale_d", word: 0x65C98020, z: [0x3ff0000000000000_3ff8000000000000, 0x00000000000007d0_fffffffffffffbd0, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7ff0000000000000_0000000000000006, p1: 0x0000, fpsr: 0x14 },
    // facge p1.s, p0/z, z0.s, z1.s
    Case { name: "facge_s", word: 0x6581C011, z: [0xc08000007fc00001_3f800000c0000000, 0x408000003f800000_c00000003f800000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xc08000007fc00001_3f800000c0000000, p1: 0x1001, fpsr: 0x1 },
    // facgt p1.s, p0/z, z0.s, z1.s
    Case { name: "facgt_s", word: 0x6581E011, z: [0xc08000007fc00001_3f800000c0000000, 0x408000003f800000_c00000003f800000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xc08000007fc00001_3f800000c0000000, p1: 0x0001, fpsr: 0x1 },
    // fcmuo p1.s, p0/z, z0.s, z1.s
    Case { name: "fcmuo_s", word: 0x6581C001, z: [0x40e000007f800001_000000007f800000, 0x7fc0000140000000_0000000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x40e000007f800001_000000007f800000, p1: 0x1100, fpsr: 0x1 },
    // frinta z0.s, p0/m, z1.s
    Case { name: "frinta_s", word: 0x6584A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x800000003f800000_c040000040400000, p1: 0x0000, fpsr: 0x0 },
    // frintn z0.s, p0/m, z1.s
    Case { name: "frintn_s", word: 0x6580A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x800000003f800000_c000000040000000, p1: 0x0000, fpsr: 0x0 },
    // frintz z0.s, p0/m, z1.s
    Case { name: "frintz_s", word: 0x6583A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x8000000000000000_c000000040000000, p1: 0x0000, fpsr: 0x0 },
    // frintx z0.s, p0/m, z1.s
    Case { name: "frintx_s", word: 0x6586A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x800000003f800000_c000000040000000, p1: 0x0000, fpsr: 0x10 },
    // frinti z0.s, p0/m, z1.s
    Case { name: "frinti_s", word: 0x6587A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x800000003f800000_c000000040000000, p1: 0x0000, fpsr: 0x0 },
    // frintp z0.s, p0/m, z1.s
    Case { name: "frintp_s", word: 0x6581A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x800000003f800000_c000000040400000, p1: 0x0000, fpsr: 0x0 },
    // frintm z0.s, p0/m, z1.s
    Case { name: "frintm_s", word: 0x6582A020, z: [0x4100000040400000_c02000003fc00000, 0xbe8000003f400000_c020000040200000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xbf80000000000000_c040000040000000, p1: 0x0000, fpsr: 0x0 },
    // frinta z0.s, p0/m, z1.s
    Case { name: "frinta_s_special", word: 0x6584A020, z: [0x4100000040400000_c02000003fc00000, 0x4b00000180000000_7f8000007f800001, 0x0000000000000000_0000000000000000], p0: 0x0111, z0: 0x4100000080000000_7f8000007fc00001, p1: 0x0000, fpsr: 0x1 },
    // frintn z0.d, p0/m, z1.d
    Case { name: "frintn_d", word: 0x65C0A020, z: [0x8000000000000000_4022000000000000, 0xc00c000000000000_4004000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xc010000000000000_4000000000000000, p1: 0x0000, fpsr: 0x0 },
    // frecpe z0.s, z1.s
    Case { name: "frecpe_s", word: 0x658E3020, z: [0x0000000000000000_0000000000000000, 0x7f800000bf000000_0000000040400000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x00000000bfff8000_7f8000003eaa8000, p1: 0x0000, fpsr: 0x2 },
    // frsqrte z0.d, z1.d
    Case { name: "frsqrte_d", word: 0x65CF3020, z: [0x0000000000000000_0000000000000000, 0xbff0000000000000_4000000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7ff8000000000000_3fe6900000000000, p1: 0x0000, fpsr: 0x1 },
    // frecps z0.s, z1.s, z2.s
    Case { name: "frecps_s", word: 0x65821820, z: [0x0000000000000000_0000000000000000, 0xc040000040000000_7f8000003fc00000, 0x4080000040000000_000000003f000000], p0: 0xffff, z0: 0x41600000c0000000_400000003fa00000, p1: 0x0000, fpsr: 0x0 },
    // frsqrts z0.d, z1.d, z2.d
    Case { name: "frsqrts_d", word: 0x65C21C20, z: [0x0000000000000000_0000000000000000, 0x7ff0000000000000_3ff8000000000000, 0x0000000000000000_3fe0000000000000], p0: 0xffff, z0: 0x3ff8000000000000_3ff2000000000000, p1: 0x0000, fpsr: 0x0 },
    // ftmad z0.s, z0.s, z1.s, #0
    Case { name: "ftmad_s_0", word: 0x65908020, z: [0x0000000000000000_4000000040000000, 0xbf8000003f800000_bf0000003f000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x3f8000003f800000_4000000040000000, p1: 0x0000, fpsr: 0x0 },
    // ftmad z0.d, z0.d, z1.d, #0
    Case { name: "ftmad_d_0", word: 0x65D08020, z: [0x4000000000000000_4000000000000000, 0xbfe0000000000000_3fe0000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x4000000000000000_4000000000000000, p1: 0x0000, fpsr: 0x0 },
    // ftmad z0.s, z0.s, z1.s, #3
    Case { name: "ftmad_s_3", word: 0x65938020, z: [0x0000000000000000_4000000040000000, 0xbf8000003f800000_bf0000003f000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0xbab60705b95008b9_3f7fa4fc3f7ff2ff, p1: 0x0000, fpsr: 0x10 },
    // ftmad z0.d, z0.d, z1.d, #3
    Case { name: "ftmad_d_3", word: 0x65D38020, z: [0x4000000000000000_4000000000000000, 0xbfe0000000000000_3fe0000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x3feff49f49f49f63_3feffe5fe5fe646d, p1: 0x0000, fpsr: 0x10 },
    // ftmad z0.s, z0.s, z1.s, #5
    Case { name: "ftmad_s_5", word: 0x65958020, z: [0x0000000000000000_4000000040000000, 0xbf8000003f800000_bf0000003f000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x0000000000000000_3f8000003f800000, p1: 0x0000, fpsr: 0x0 },
    // ftmad z0.d, z0.d, z1.d, #5
    Case { name: "ftmad_d_5", word: 0x65D58020, z: [0x4000000000000000_4000000000000000, 0xbfe0000000000000_3fe0000000000000, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x3fefffff6c0d846c_3feffffff28d0ea5, p1: 0x0000, fpsr: 0x10 },
    // ftmad z0.h, z0.h, z1.h, #1
    Case { name: "ftmad_h_1", word: 0x65518020, z: [0x4000400040004000_4000400040004000, 0xbc003c00bc003c00_b8003800b8003800, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x3e003f553e003f55_38003aab38003aab, p1: 0x0000, fpsr: 0x10 },
    // ftsmul z0.s, z1.s, z2.s
    Case { name: "ftsmul_s", word: 0x65820C20, z: [0x0000000000000000_0000000000000000, 0x7fc0000140000000_c040000040400000, 0x0000000100000003_0000000100000000], p0: 0xffff, z0: 0x7fc00001c0800000_c110000041100000, p1: 0x0000, fpsr: 0x0 },
    // ftsmul z0.d, z1.d, z2.d
    Case { name: "ftsmul_d", word: 0x65C20C20, z: [0x0000000000000000_0000000000000000, 0xc008000000000000_4008000000000000, 0x0000000000000002_0000000000000001], p0: 0xffff, z0: 0x4022000000000000_c022000000000000, p1: 0x0000, fpsr: 0x0 },
    // ftssel z0.s, z1.s, z2.s
    Case { name: "ftssel_s", word: 0x04A2B020, z: [0x0000000000000000_0000000000000000, 0x40a0000040000000_c040000040400000, 0x0000000300000002_0000000100000000], p0: 0xffff, z0: 0xbf800000c0000000_3f80000040400000, p1: 0x0000, fpsr: 0x0 },
    // ftssel z0.d, z1.d, z2.d
    Case { name: "ftssel_d", word: 0x04E2B020, z: [0x0000000000000000_0000000000000000, 0x4014000000000000_4008000000000000, 0x0000000000000002_0000000000000001], p0: 0xffff, z0: 0xc014000000000000_3ff0000000000000, p1: 0x0000, fpsr: 0x0 },
    // fexpa z0.s, z1.s
    Case { name: "fexpa_s", word: 0x04A0B820, z: [0x0000000000000000_0000000000000000, 0x00003fbf00000001_00003fa000003f80, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x7f7d3e0c000164d2_7f3504f37f000000, p1: 0x0000, fpsr: 0x0 },
    // fexpa z0.d, z1.d
    Case { name: "fexpa_d", word: 0x04E0B820, z: [0x0000000000000000_0000000000000000, 0x000000000001003f_000000000000ffc1, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x400fa7c1819e90d8_3ff02c9a3e778061, p1: 0x0000, fpsr: 0x0 },
    // fexpa z0.h, z1.h
    Case { name: "fexpa_h", word: 0x0460B820, z: [0x0000000000000000_0000000000000000, 0x003f0020001f0000_01ff000101f001e0, 0x0000000000000000_0000000000000000], p0: 0xffff, z0: 0x07d4040003d40000_3fd400163da83c00, p1: 0x0000, fpsr: 0x0 },
];

#[test]
fn sve_maths_forms_match_the_reference() {
    let mut wrong = Vec::new();
    for vl in [16_u16, 32] {
        for c in CASES {
            let Some(op) = sve::decode(c.word) else {
                wrong.push(format!("{}: {:#010x} does not decode", c.name, c.word));
                continue;
            };
            let mut cpu = Cpu::new();
            let mut mem = Memory::new();
            cpu.regs.set_vl_bytes(vl);
            // Every 128-bit segment gets the same inputs, so every segment must give the same result.
            let high = |v: u128| if vl == 32 { v } else { 0 };
            for (i, z) in c.z.iter().enumerate() {
                cpu.regs.write_z(i as u8, [*z, high(*z)]);
            }
            cpu.regs.write_p(0, u32::from(c.p0) * 0x1_0001);
            sve::exec(&mut cpu, &mut mem, op).unwrap();
            let upper = high(c.z0);
            let p1 = u32::from(c.p1) * if vl == 32 { 0x1_0001 } else { 1 };
            let got = (cpu.regs.read_z(0), cpu.regs.read_p(1), u64::from(cpu.regs.fpsr));
            if got != ([c.z0, upper], p1, c.fpsr) {
                wrong.push(format!(
                    "{} vl {vl}: got {got:x?}, want {:x?}",
                    c.name,
                    ([c.z0, upper], p1, c.fpsr)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `pfirst p1.b, p0, p1.b`: the first active element becomes true; the flags are those of `PTEST`.
#[test]
fn pfirst_sets_the_first_active_element() {
    for (pg, pdn, result, nzcv) in [
        (0x0110_u32, 0x0100_u32, 0x0110_u32, 0x8_u32),
        (0x0000, 0x0022, 0x0022, 0x6),
        (0x8001, 0x0000, 0x0001, 0xA),
        (0xFFFF, 0xFFFF, 0xFFFF, 0x8),
    ] {
        let mut cpu = Cpu::new();
        let mut mem = Memory::new();
        cpu.regs.write_p(0, pg);
        cpu.regs.write_p(1, pdn);
        let op = sve::decode(0x2558_C001).expect("pfirst does not decode");
        sve::exec(&mut cpu, &mut mem, op).unwrap();
        let p = &cpu.regs.pstate;
        let flags = [p.n, p.z, p.c, p.v].iter().fold(0, |acc, f| acc << 1 | u32::from(*f));
        assert_eq!((cpu.regs.read_p(1), flags), (result, nzcv), "pg {pg:#x} pdn {pdn:#x}");
    }
}

/// Every entry of the `FEXPA` and `FTMAD` tables, as one FNV-1a digest each of what the reference gives: `FEXPA` for
/// each index with the exponent bits zero, and `FTMAD` with a zero `Zdn` and `Zm` of +0.0 (entries 0 to 7) or -0.0
/// (entries 8 to 15), which leaves the coefficient itself.
#[test]
fn exponential_and_trigonometric_tables_match_the_reference() {
    let digest = |values: &[u64]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            })
    };
    let run = |word: u32, z0: u128, z1: u128| {
        let mut cpu = Cpu::new();
        let mut mem = Memory::new();
        cpu.regs.write_z(0, [z0, 0]);
        cpu.regs.write_z(1, [z1, 0]);
        sve::exec(&mut cpu, &mut mem, sve::decode(word).expect("does not decode")).unwrap();
        cpu.regs.read_z(0)[0]
    };
    #[rustfmt::skip]
    let tables: [(u32, u64, u32, u32, u64, u64); 3] = [
        (16, 32, 0x0460B820, 0x65508020, 0x98750c2d789b9be8, 0x77d1174ad3682356),
        (32, 64, 0x04A0B820, 0x65908020, 0xa800ebe2b0798459, 0x060200d30dab45f3),
        (64, 64, 0x04E0B820, 0x65D08020, 0xfb796f96d534be91, 0x42f70a65bd1378d8),
    ];
    for (bits, indexes, fexpa, ftmad, fexpa_digest, ftmad_digest) in tables {
        let low = |v: u128| (v as u64) & (u64::MAX >> (64 - bits));
        let powers: Vec<u64> = (0..indexes).map(|i| low(run(fexpa, 0, u128::from(i)))).collect();
        assert_eq!(digest(&powers), fexpa_digest, "fexpa {bits}");
        // `ftmad z0, z0, z1, #imm`: the immediate is in bits [18:16].
        let coefficients: Vec<u64> = (0..16_u32)
            .map(|i| {
                low(run(
                    ftmad | (i % 8) << 16,
                    0,
                    u128::from(u64::from(i / 8) << (bits - 1)),
                ))
            })
            .collect();
        assert_eq!(digest(&coefficients), ftmad_digest, "ftmad {bits}");
    }
}

/// Words that the immediate-form tests once listed as not implemented.
#[test]
fn words_once_not_implemented_decode_to_their_forms() {
    use super::softfp::BinOp;
    use super::sve::{FpCmpOp, SveOp};
    for (word, op) in [
        // ftmad z0.s, z0.s, z1.s, #0
        (
            0x6590_8020,
            SveOp::Ftmad {
                zdn: 0,
                zm: 1,
                esize: 2,
                imm: 0,
            },
        ),
        // fcmuo p1.s, p0/z, z1.s, z2.s
        (
            0x6582_C021,
            SveOp::FpCmp {
                pd: 1,
                pg: 0,
                zn: 1,
                zm: 2,
                esize: 2,
                op: FpCmpOp::Uo,
            },
        ),
        // fdiv z0.s, p0/m, z0.s, z1.s
        (
            0x658D_8020,
            SveOp::PredFp {
                zdn: 0,
                pg: 0,
                zm: 1,
                esize: 2,
                op: BinOp::Div,
            },
        ),
    ] {
        assert_eq!(sve::decode(word), Some(op), "{word:#010x}");
    }
}
