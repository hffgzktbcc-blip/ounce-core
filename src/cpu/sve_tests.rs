//! SVE auto-vectorisation subset (128-bit VL): decoding and execution across all software tiers.
//!
//! Covers the unpredicated SVE auto-vectorisation instructions from #648:
//! - `RDVL`, `CNTB`/`CNTH`/`CNTW`/`CNTD`
//! - `LDR Zt, [Xn|SP, #simm9, MUL VL]`, `STR Zt, [Xn|SP, #simm9, MUL VL]`
//! - Unpredicated `ADD`/`SUB Zd.<T>, Zn.<T>, Zm.<T>` (`.B`/`.H`/`.S`/`.D`)
//! - Unpredicated `FADD`/`FSUB`/`FMUL Zd.<T>, Zn.<T>, Zm.<T>` (`.H`/`.S`/`.D`)
//!
//! Expected values come from the Arm Architecture Reference Manual (128-bit SVE VL = 16 bytes)
//! and IEEE-754 / Arm `softfp` semantics. `AT_HWCAP` does not advertise SVE yet.

use super::sve::SveOp;
use super::*;
use crate::mmu::{Memory, Permission};

fn run_program(tier: u8, code: &[u32], setup: impl FnOnce(&mut Cpu, &mut Memory)) -> (Cpu, Memory) {
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE_EXECUTE);
    for (i, &w) in code.iter().enumerate() {
        mem.write_u32(0x1000 + 4 * i as u64, w).unwrap();
    }
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x1000;
    setup(&mut cpu, &mut mem);
    match tier {
        1 => loop {
            if let StepResult::Svc(0) = cpu.step(&mut mem).unwrap() {
                break;
            }
        },
        3 => {
            let mut t3 = Tier3JitEngine::new();
            loop {
                match t3.run_slice(&mut cpu, &mut mem, 4096).1 {
                    BlockExit::Svc { svc_id: 0 } => break,
                    BlockExit::Fault { pc } => panic!("unexpected tier3 fault at {pc:#x}"),
                    _ => {}
                }
            }
        }
        #[cfg(feature = "native-jit")]
        4 => {
            let mut t4 = Tier4JitEngine::with_threshold(1);
            loop {
                match t4.run_slice(&mut cpu, &mut mem, 4096).1 {
                    BlockExit::Svc { svc_id: 0 } => break,
                    BlockExit::Fault { pc } => panic!("unexpected tier4 fault at {pc:#x}"),
                    _ => {}
                }
            }
        }
        _ => unreachable!(),
    }
    (cpu, mem)
}

fn tiers() -> &'static [u8] {
    if cfg!(feature = "native-jit") {
        &[1, 3, 4]
    } else {
        &[1, 3]
    }
}

#[test]
fn sve_decode_and_unimplemented_neighbours() {
    assert_eq!(
        decoder::decode(0x04BF_504B),
        Instruction::Sve(SveOp::Rdvl { rd: 11, imm6: 2 })
    );
    assert_eq!(
        decoder::decode(0x04BF_57E0),
        Instruction::Sve(SveOp::Rdvl { rd: 0, imm6: -1 })
    );
    assert_eq!(
        decoder::decode(0x0460_E3EA),
        Instruction::Sve(SveOp::Cnt {
            rd: 10,
            esize: 1,
            pattern: 31,
            mul: 1
        })
    );
    assert_eq!(
        decoder::decode(0x8580_4582),
        Instruction::Sve(SveOp::LdrZ {
            zt: 2,
            rn: 12,
            simm9: 1
        })
    );
    assert_eq!(
        decoder::decode(0xE580_41A0),
        Instruction::Sve(SveOp::StrZ {
            zt: 0,
            rn: 13,
            simm9: 0
        })
    );
    assert_eq!(
        decoder::decode(0x04A0_0020),
        Instruction::Sve(SveOp::Add {
            zd: 0,
            zn: 1,
            zm: 0,
            esize: 2
        })
    );
    assert_eq!(
        decoder::decode(0x6581_0000),
        Instruction::Sve(SveOp::Fadd {
            zd: 0,
            zn: 0,
            zm: 1,
            esize: 2
        })
    );

    // Neighbouring unimplemented SVE/SME encodings must remain Unimplemented.
    for raw in [
        0x04C0_3000u32, // SADDV with esize=3 (.d) is undefined
        0xA55F_4000,    // LD1W with Rm=31 in scalar+scalar form is undefined
        0x6500_0000,    // FADD with size=0 (invalid)
        0xC008_0000,    // SME ZERO
        0x0522_7820,    // ZIP/UZP/TRN with opc=6 (unallocated)
        0x0522_7C20,    // ZIP/UZP/TRN with opc=7 (unallocated)
        0x05A2_0020,    // ZIP1 Zd.Q (F64MM, not implemented)
        0x0522_5820,    // predicate ZIP/UZP/TRN with opc=6 (unallocated)
        0x0522_5C20,    // predicate ZIP/UZP/TRN with opc=7 (unallocated)
        0x0530_4030,    // PUNPKLO with bit 4 set (unallocated; neighbours predicate REV)
        0x05E0_0C20,    // the constructive EXT slot with bits 23:22 = 11 (unallocated)
        0x0522_3420,    // next to TBL (bits 15:10 = 001101, unallocated in Armv9.0)
        0x0523_3420,    // the same with Zm = 3
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, source register, result)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length. The source is Zn
/// (or Pn for `PUNPK*`), the result Zd (or Pd); both registers 0 and 1 are loaded with the source.
#[rustfmt::skip]
const UNPACK_ROWS: &[(u32, u128, u128)] = &[
    // sunpklo z0.h, z1.b
    (0x05703820, 0x80017ffffedc0123ff007f8001fe8081, 0xffff0000007fff800001fffeff80ff81),
    // sunpklo z0.h, z1.b
    (0x05703820, 0x7f80ff001234567880000000fffffffe, 0xff80000000000000fffffffffffffffe),
    // sunpklo z0.h, z0.b
    (0x05703800, 0xff8180ffece8575b7f007f80fe017f7f, 0x007f0000007fff80fffe0001007f007f),
    // sunpklo z0.s, z1.h
    (0x05b03820, 0x80017ffffedc0123ff007f8001fe8081, 0xffffff0000007f80000001feffff8081),
    // sunpklo z0.s, z1.h
    (0x05b03820, 0x7f80ff001234567880000000fffffffe, 0xffff800000000000fffffffffffffffe),
    // sunpklo z0.s, z0.h
    (0x05b03800, 0xff8180ffece8575b7f007f80fe017f7f, 0x00007f0000007f80fffffe0100007f7f),
    // sunpklo z0.d, z1.s
    (0x05f03820, 0x80017ffffedc0123ff007f8001fe8081, 0xffffffffff007f800000000001fe8081),
    // sunpklo z0.d, z1.s
    (0x05f03820, 0x7f80ff001234567880000000fffffffe, 0xffffffff80000000fffffffffffffffe),
    // sunpklo z0.d, z0.s
    (0x05f03800, 0xff8180ffece8575b7f007f80fe017f7f, 0x000000007f007f80fffffffffe017f7f),
    // sunpkhi z0.h, z1.b
    (0x05713820, 0x80017ffffedc0123ff007f8001fe8081, 0xff800001007ffffffffeffdc00010023),
    // sunpkhi z0.h, z1.b
    (0x05713820, 0x7f80ff001234567880000000fffffffe, 0x007fff80ffff00000012003400560078),
    // sunpkhi z0.h, z0.b
    (0x05713800, 0xff8180ffece8575b7f007f80fe017f7f, 0xffffff81ff80ffffffecffe80057005b),
    // sunpkhi z0.s, z1.h
    (0x05b13820, 0x80017ffffedc0123ff007f8001fe8081, 0xffff800100007ffffffffedc00000123),
    // sunpkhi z0.s, z1.h
    (0x05b13820, 0x7f80ff001234567880000000fffffffe, 0x00007f80ffffff000000123400005678),
    // sunpkhi z0.s, z0.h
    (0x05b13800, 0xff8180ffece8575b7f007f80fe017f7f, 0xffffff81ffff80ffffffece80000575b),
    // sunpkhi z0.d, z1.s
    (0x05f13820, 0x80017ffffedc0123ff007f8001fe8081, 0xffffffff80017ffffffffffffedc0123),
    // sunpkhi z0.d, z1.s
    (0x05f13820, 0x7f80ff001234567880000000fffffffe, 0x000000007f80ff000000000012345678),
    // sunpkhi z0.d, z0.s
    (0x05f13800, 0xff8180ffece8575b7f007f80fe017f7f, 0xffffffffff8180ffffffffffece8575b),
    // uunpklo z0.h, z1.b
    (0x05723820, 0x80017ffffedc0123ff007f8001fe8081, 0x00ff0000007f0080000100fe00800081),
    // uunpklo z0.h, z1.b
    (0x05723820, 0x7f80ff001234567880000000fffffffe, 0x008000000000000000ff00ff00ff00fe),
    // uunpklo z0.h, z0.b
    (0x05723800, 0xff8180ffece8575b7f007f80fe017f7f, 0x007f0000007f008000fe0001007f007f),
    // uunpklo z0.s, z1.h
    (0x05b23820, 0x80017ffffedc0123ff007f8001fe8081, 0x0000ff0000007f80000001fe00008081),
    // uunpklo z0.s, z1.h
    (0x05b23820, 0x7f80ff001234567880000000fffffffe, 0x00008000000000000000ffff0000fffe),
    // uunpklo z0.s, z0.h
    (0x05b23800, 0xff8180ffece8575b7f007f80fe017f7f, 0x00007f0000007f800000fe0100007f7f),
    // uunpklo z0.d, z1.s
    (0x05f23820, 0x80017ffffedc0123ff007f8001fe8081, 0x00000000ff007f800000000001fe8081),
    // uunpklo z0.d, z1.s
    (0x05f23820, 0x7f80ff001234567880000000fffffffe, 0x000000008000000000000000fffffffe),
    // uunpklo z0.d, z0.s
    (0x05f23800, 0xff8180ffece8575b7f007f80fe017f7f, 0x000000007f007f8000000000fe017f7f),
    // uunpkhi z0.h, z1.b
    (0x05733820, 0x80017ffffedc0123ff007f8001fe8081, 0x00800001007f00ff00fe00dc00010023),
    // uunpkhi z0.h, z1.b
    (0x05733820, 0x7f80ff001234567880000000fffffffe, 0x007f008000ff00000012003400560078),
    // uunpkhi z0.h, z0.b
    (0x05733800, 0xff8180ffece8575b7f007f80fe017f7f, 0x00ff0081008000ff00ec00e80057005b),
    // uunpkhi z0.s, z1.h
    (0x05b33820, 0x80017ffffedc0123ff007f8001fe8081, 0x0000800100007fff0000fedc00000123),
    // uunpkhi z0.s, z1.h
    (0x05b33820, 0x7f80ff001234567880000000fffffffe, 0x00007f800000ff000000123400005678),
    // uunpkhi z0.s, z0.h
    (0x05b33800, 0xff8180ffece8575b7f007f80fe017f7f, 0x0000ff81000080ff0000ece80000575b),
    // uunpkhi z0.d, z1.s
    (0x05f33820, 0x80017ffffedc0123ff007f8001fe8081, 0x0000000080017fff00000000fedc0123),
    // uunpkhi z0.d, z1.s
    (0x05f33820, 0x7f80ff001234567880000000fffffffe, 0x000000007f80ff000000000012345678),
    // uunpkhi z0.d, z0.s
    (0x05f33800, 0xff8180ffece8575b7f007f80fe017f7f, 0x00000000ff8180ff00000000ece8575b),
    // punpklo p0.h, p1.b
    (0x05304020, 0xffff, 0x5555),
    // punpklo p0.h, p1.b
    (0x05304020, 0x0000, 0x0000),
    // punpklo p0.h, p1.b
    (0x05304020, 0x00ff, 0x5555),
    // punpklo p0.h, p1.b
    (0x05304020, 0xff00, 0x0000),
    // punpklo p0.h, p1.b
    (0x05304020, 0xa5c3, 0x5005),
    // punpklo p0.h, p1.b
    (0x05304020, 0x8001, 0x0001),
    // punpklo p0.h, p1.b
    (0x05304020, 0x5a3c, 0x0550),
    // punpklo p0.h, p0.b
    (0x05304000, 0xc3a5, 0x4411),
    // punpkhi p0.h, p1.b
    (0x05314020, 0xffff, 0x5555),
    // punpkhi p0.h, p1.b
    (0x05314020, 0x0000, 0x0000),
    // punpkhi p0.h, p1.b
    (0x05314020, 0x00ff, 0x0000),
    // punpkhi p0.h, p1.b
    (0x05314020, 0xff00, 0x5555),
    // punpkhi p0.h, p1.b
    (0x05314020, 0xa5c3, 0x4411),
    // punpkhi p0.h, p1.b
    (0x05314020, 0x8001, 0x4000),
    // punpkhi p0.h, p1.b
    (0x05314020, 0x5a3c, 0x1144),
    // punpkhi p0.h, p0.b
    (0x05314000, 0xc3a5, 0x5005),
];

#[test]
fn sve_unpack_matches_qemu_on_all_tiers() {
    for &(word, src, expected) in UNPACK_ROWS {
        let predicate = word & 0xFF00_0000 == 0x0500_0000 && word & 0x0000_FC00 == 0x0000_4000;
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                for r in 0..2 {
                    cpu.regs.write_q(r, src);
                    cpu.regs.p[r as usize] = src as u16;
                }
            });
            let got = if predicate {
                u128::from(cpu.regs.p[0])
            } else {
                cpu.regs.read_q(0)
            };
            assert_eq!(got, expected, "tier {tier} word {word:08x} src {src:032x}");
        }
    }
}

#[test]
fn sve_unpack_decode_and_unimplemented_neighbours() {
    assert_eq!(
        decoder::decode(0x05F2_3820), // uunpklo z0.d, z1.s
        Instruction::Sve(SveOp::Unpack {
            zd: 0,
            zn: 1,
            esize: 3,
            unsigned: true,
            hi: false
        })
    );
    assert_eq!(
        decoder::decode(0x0531_41EF), // punpkhi p15.h, p15.b
        Instruction::Sve(SveOp::PredUnpack {
            pd: 15,
            pn: 15,
            hi: true
        })
    );
    for raw in [
        0x0530_3820u32, // SUNPKLO with a .B destination (unallocated)
        0x0533_3820,    // UUNPKHI with a .B destination (unallocated)
        0x0532_4020,    // PUNPK with bit 17 set (unallocated)
        0x0530_4230,    // PUNPK with bits 9 and 4 set (unallocated)
        0x0570_4020,    // PUNPK with size 1 (unallocated)
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

#[test]
fn sve_pr6_permute_decode_and_exact_encoding_space() {
    use super::sve::PermKind::{Trn1, Trn2, Uzp1, Uzp2, Zip1, Zip2};
    // Words checked with `clang -march=armv9-a+f64mm` and `llvm-objdump`.
    for (raw, zn, esize, kind) in [
        (0x0522_6020u32, 1, 0, Zip1), // zip1 z0.b, z1.b, z2.b
        (0x05A2_6420, 1, 2, Zip2),    // zip2 z0.s, z1.s, z2.s
        (0x0562_6820, 1, 1, Uzp1),    // uzp1 z0.h, z1.h, z2.h
        (0x05A2_6C20, 1, 2, Uzp2),    // uzp2 z0.s, z1.s, z2.s
        (0x05A2_7020, 1, 2, Trn1),    // trn1 z0.s, z1.s, z2.s
        (0x05E2_7420, 1, 3, Trn2),    // trn2 z0.d, z1.d, z2.d
    ] {
        assert_eq!(
            decoder::decode(raw),
            Instruction::Sve(SveOp::Perm {
                zd: 0,
                zn,
                zm: 2,
                esize,
                kind
            }),
            "{raw:08x}"
        );
    }
    for (raw, esize, kind) in [
        (0x0522_4020u32, 0, Zip1), // zip1 p0.b, p1.b, p2.b
        (0x05A2_4420, 2, Zip2),    // zip2 p0.s, p1.s, p2.s
        (0x0562_4820, 1, Uzp1),    // uzp1 p0.h, p1.h, p2.h
        (0x05E2_4C20, 3, Uzp2),    // uzp2 p0.d, p1.d, p2.d
        (0x0522_5020, 0, Trn1),    // trn1 p0.b, p1.b, p2.b
        (0x05A2_5420, 2, Trn2),    // trn2 p0.s, p1.s, p2.s
    ] {
        assert_eq!(
            decoder::decode(raw),
            Instruction::Sve(SveOp::PermPred {
                pd: 0,
                pn: 1,
                pm: 2,
                esize,
                kind
            }),
            "{raw:08x}"
        );
    }
    assert_eq!(
        decoder::decode(0x0520_0C20),
        Instruction::Sve(SveOp::Ext { zdn: 0, zm: 1, imm: 3 })
    ); // ext z0.b, z0.b, z1.b, #3
    assert_eq!(
        decoder::decode(0x053F_1FA3),
        Instruction::Sve(SveOp::Ext {
            zdn: 3,
            zm: 29,
            imm: 255
        })
    ); // ext z3.b, z3.b, z29.b, #255
    assert_eq!(
        decoder::decode(0x05A2_3020),
        Instruction::Sve(SveOp::Tbl {
            zd: 0,
            zn: 1,
            zm: 2,
            esize: 2
        })
    ); // tbl z0.s, {z1.s}, z2.s
    assert_eq!(
        decoder::decode(0x05B8_3820),
        Instruction::Sve(SveOp::Rev { zd: 0, zn: 1, esize: 2 })
    ); // rev z0.s, z1.s
    assert_eq!(
        decoder::decode(0x0574_4020),
        Instruction::Sve(SveOp::RevPred { pd: 0, pn: 1, esize: 1 })
    ); // rev p0.h, p1.h

    // Every word in each permute encoding class decodes to exactly that class (nothing earlier
    // in the decoder shadows it) and the unallocated opc 6/7 words of ZIP/UZP/TRN stay rejected.
    let classes: [(u32, u32); 6] = [
        (0xFF20_E000, 0x0520_6000),
        (0xFF30_E210, 0x0520_4000),
        (0xFFE0_E000, 0x0520_0000),
        (0xFF20_FC00, 0x0520_3000),
        (0xFF3F_FC00, 0x0538_3800),
        (0xFF3F_FE10, 0x0534_4000),
    ];
    for (class, &(mask, value)) in classes.iter().enumerate() {
        let free = !mask;
        let mut sub = 0u32;
        loop {
            let raw = value | sub;
            let unallocated = class < 2 && ((raw >> 10) & 7) >= 6;
            let got = match decoder::decode(raw) {
                Instruction::Sve(op) => Some(op),
                _ => None,
            };
            let ok = match (class, got) {
                (0, Some(SveOp::Perm { .. }))
                | (1, Some(SveOp::PermPred { .. }))
                | (2, Some(SveOp::Ext { .. }))
                | (3, Some(SveOp::Tbl { .. }))
                | (4, Some(SveOp::Rev { .. }))
                | (5, Some(SveOp::RevPred { .. })) => !unallocated,
                (_, None) => unallocated,
                _ => false,
            };
            assert!(ok, "class {class} word {raw:08x} decoded as {got:?}");
            // Next subset of the free bits.
            sub = sub.wrapping_sub(free) & free;
            if sub == 0 {
                break;
            }
        }
    }
}

#[test]
fn sve_rdvl_and_cnt_all_tiers() {
    // rdvl x11, #2; rdvl x0, #-1; rdvl xzr, #2; cnth x10, all; cntb x1, mul3; cntw x2, vl8; cntd x3, pow2, mul #4; svc #0
    let code = [
        0x04BF_504B, // rdvl x11, #2 -> 32
        0x04BF_57E0, // rdvl x0, #-1 -> -16
        0x04BF_505F, // rdvl xzr, #2 -> no-op
        0x0460_E3EA, // cnth x10, all -> 8
        0x0420_E3C1, // cntb x1, mul3 -> 15
        0x04A0_E102, // cntw x2, vl8 -> 0 (VL=128 only has 4x 32-bit lanes)
        0x04E3_E003, // cntd x3, pow2, mul #4 -> 2 * 4 = 8
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |_, _| {});
        assert_eq!(cpu.regs.x[11], 32, "tier {tier}");
        assert_eq!(cpu.regs.x[0], (-16i64) as u64, "tier {tier}");
        assert_eq!(cpu.regs.x[10], 8, "tier {tier}");
        assert_eq!(cpu.regs.x[1], 15, "tier {tier}");
        assert_eq!(cpu.regs.x[2], 0, "tier {tier}");
        assert_eq!(cpu.regs.x[3], 8, "tier {tier}");
    }
}

#[test]
fn sve_ldr_str_add_sub_all_tiers() {
    // Load z0 from [x0], z1 from [x0, #1, mul vl], add z2.s, z0.s, z1.s, sub z3.b, z0.b, z1.b,
    // str z2 at [sp, #-1, mul vl], str z3 at [sp], svc #0
    let code = [
        0x8580_4000, // ldr z0, [x0]
        0x8580_4401, // ldr z1, [x0, #1, mul vl]
        0x04A1_0002, // add z2.s, z0.s, z1.s
        0x0421_0403, // sub z3.b, z0.b, z1.b
        0xE5BF_5FE2, // str z2, [sp, #-1, mul vl]  (imm6h=0x3f, imm3l=7 -> simm9=-1, rn=31)
        0xE580_43E3, // str z3, [sp]
        0xD400_0001, // svc #0
    ];
    let v0: u128 = 0x0000_0004_0000_0003_0000_0002_FFFF_FFFF;
    let v1: u128 = 0x0000_0010_0000_0020_0000_0030_0000_0002;
    let want_add_s: u128 = 0x0000_0014_0000_0023_0000_0032_0000_0001;
    let want_sub_b: u128 = {
        let mut out = 0u128;
        for i in 0..16 {
            let a = (v0 >> (8 * i)) as u8;
            let b = (v1 >> (8 * i)) as u8;
            out |= u128::from(a.wrapping_sub(b)) << (8 * i);
        }
        out
    };

    for &tier in tiers() {
        let (cpu, mem) = run_program(tier, &code, |cpu, mem| {
            cpu.regs.x[0] = 0x2000;
            cpu.regs.sp = 0x2400;
            mem.write_u64(0x2000, v0 as u64).unwrap();
            mem.write_u64(0x2008, (v0 >> 64) as u64).unwrap();
            mem.write_u64(0x2010, v1 as u64).unwrap();
            mem.write_u64(0x2018, (v1 >> 64) as u64).unwrap();
        });
        assert_eq!(cpu.regs.v[2], want_add_s, "tier {tier}");
        assert_eq!(cpu.regs.v[3], want_sub_b, "tier {tier}");
        let lo_sp_m1 = mem.read_u64(0x2400 - 16).unwrap() as u128;
        let hi_sp_m1 = mem.read_u64(0x2400 - 8).unwrap() as u128;
        assert_eq!(lo_sp_m1 | (hi_sp_m1 << 64), want_add_s, "tier {tier}");
        let lo_sp = mem.read_u64(0x2400).unwrap() as u128;
        let hi_sp = mem.read_u64(0x2408).unwrap() as u128;
        assert_eq!(lo_sp | (hi_sp << 64), want_sub_b, "tier {tier}");
    }
}

#[test]
fn sve_fp_fadd_fsub_fmul_all_tiers() {
    // fadd z2.s, z0.s, z1.s (0x6581_0002)
    // fsub z3.s, z0.s, z1.s (0x6581_0403)
    // fmul z4.s, z0.s, z1.s (0x6581_0804)
    // fadd z5.d, z0.d, z1.d (0x65C1_0005)
    // fmul z6.h, z0.h, z1.h (0x6541_0806)
    let code = [
        0x6581_0002,
        0x6581_0403,
        0x6581_0804,
        0x65C1_0005,
        0x6541_0806,
        0xD400_0001,
    ];
    let pack_f32 = |lanes: [f32; 4]| -> u128 {
        lanes
            .iter()
            .enumerate()
            .fold(0u128, |acc, (i, &v)| acc | (u128::from(v.to_bits()) << (32 * i)))
    };
    let a_s = [1.5f32, -2.0, 0.25, 10.0];
    let b_s = [2.5f32, 3.0, 0.5, -0.5];
    let want_fadd_s = pack_f32([4.0, 1.0, 0.75, 9.5]);
    let want_fsub_s = pack_f32([-1.0, -5.0, -0.25, 10.5]);
    let want_fmul_s = pack_f32([3.75, -6.0, 0.125, -5.0]);

    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.v[0] = pack_f32(a_s);
            cpu.regs.v[1] = pack_f32(b_s);
        });
        assert_eq!(cpu.regs.v[2], want_fadd_s, "fadd.s tier {tier}");
        assert_eq!(cpu.regs.v[3], want_fsub_s, "fsub.s tier {tier}");
        assert_eq!(cpu.regs.v[4], want_fmul_s, "fmul.s tier {tier}");
        // Verify fadd.d on exact f64 lane values and fmul.h on exact f16 lane values.
        let (cpu_dh, _) = run_program(tier, &[0x65C1_0005, 0x6541_0806, 0xD400_0001], |cpu, _| {
            cpu.regs.v[0] = u128::from(1.5f64.to_bits()) | (u128::from((-2.25f64).to_bits()) << 64);
            cpu.regs.v[1] = u128::from(2.5f64.to_bits()) | (u128::from(4.75f64.to_bits()) << 64);
        });
        assert_eq!(
            cpu_dh.regs.v[5],
            u128::from(4.0f64.to_bits()) | (u128::from(2.5f64.to_bits()) << 64),
            "fadd.d tier {tier}"
        );
        // fmul.h on lane 3 (bits 48..63: 0x3FF8 = 1.5? Wait: 1.5f64 = 0x3FF8_0000_0000_0000 -> top 16 bits 0x3FF8; 2.5f64 = 0x4004_0000_0000_0000 -> top 16 bits 0x4004)
        let (cpu_h, _) = run_program(tier, &[0x6541_0806, 0xD400_0001], |cpu, _| {
            cpu.regs.v[0] = 0x3E00_0000_0000_0000_0000_0000_0000_3C00; // f16: 1.0 in lane 0, 1.5 in lane 7
            cpu.regs.v[1] = 0x4000_0000_0000_0000_0000_0000_0000_4200; // f16: 3.0 in lane 0, 2.0 in lane 7
        });
        // 1.0 * 3.0 = 3.0 (0x4200) in lane 0; 1.5 * 2.0 = 3.0 (0x4200) in lane 7
        assert_eq!(
            cpu_h.regs.v[6], 0x4200_0000_0000_0000_0000_0000_0000_4200,
            "fmul.h tier {tier}"
        );
    }
}

#[test]
fn sve_compiler_autovec_add_f32_sequence_all_tiers() {
    // Exact SVE vector loop emitted by `zig cc -target aarch64-linux-musl -mcpu=generic+sve -O3` for 8 f32 elements:
    // cnth x10; rdvl x11, #2; ldr z0, [x12]; ldr z1, [x13]; ldr z2, [x12, #1, mul vl]; ldr z3, [x13, #1, mul vl];
    // fadd z0.s, z0.s, z1.s; fadd z1.s, z2.s, z3.s; str z0, [x13]; str z1, [x13, #1, mul vl]; svc #0
    let code = [
        0x0460_E3EA, // cnth x10
        0x04BF_504B, // rdvl x11, #2
        0x8580_4180, // ldr z0, [x12]
        0x8580_41A1, // ldr z1, [x13]
        0x8580_4582, // ldr z2, [x12, #1, mul vl]
        0x8580_45A3, // ldr z3, [x13, #1, mul vl]
        0x6581_0000, // fadd z0.s, z0.s, z1.s
        0x6583_0041, // fadd z1.s, z2.s, z3.s
        0xE580_41A0, // str z0, [x13]
        0xE580_45A1, // str z1, [x13, #1, mul vl]
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, mem) = run_program(tier, &code, |cpu, mem| {
            cpu.regs.x[12] = 0x2000; // b
            cpu.regs.x[13] = 0x2100; // a (in-out)
            for i in 0..8u32 {
                let a_val = (i + 1) as f32;
                let b_val = ((i + 1) * 10) as f32;
                mem.write_u32(0x2100 + 4 * u64::from(i), a_val.to_bits()).unwrap();
                mem.write_u32(0x2000 + 4 * u64::from(i), b_val.to_bits()).unwrap();
            }
        });
        assert_eq!(cpu.regs.x[10], 8, "tier {tier}");
        assert_eq!(cpu.regs.x[11], 32, "tier {tier}");
        for i in 0..8u32 {
            let got = f32::from_bits(mem.read_u32(0x2100 + 4 * u64::from(i)).unwrap());
            let want = ((i + 1) * 11) as f32;
            assert_eq!(got, want, "lane {i} tier {tier}");
        }
    }
}

/// `(word, x0, x1, result predicate, NZCV)` for `WHILEWR`/`WHILERW p0, x0, x1` (and x30, XZR below), recorded from
/// `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const WHILE_HAZARD_ROWS: &[(u32, u64, u64, u16, u8)] = &[
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000100, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000101, 0x0001, 0xa),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000102, 0x0003, 0xa),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x000010000000010f, 0x7fff, 0xa),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000110, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000164, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x00001000000000ff, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x00001000000000fd, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x00001000000000f0, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000107, 0x007f, 0xa),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x00001000000000f9, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x0000100000000111, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x00001000000000ef, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000100000000100, 0x8000100000000100, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000000000000000, 0xfffffffffffffff0, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0xfffffffffffffff0, 0x0000000000000000, 0xffff, 0x8),
    // whilewr p0.b, x0, x1
    (0x25213000, 0x0000000000000000, 0x8000000000000000, 0xffff, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000100, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000102, 0x0001, 0xa),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000105, 0x0005, 0xa),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x000010000000010e, 0x1555, 0xa),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000110, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000001c8, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000000fe, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000000f9, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000000f0, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000107, 0x0015, 0xa),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000000f9, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x0000100000000111, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x00001000000000ef, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000100000000100, 0x8000100000000100, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000000000000000, 0xfffffffffffffff0, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0xfffffffffffffff0, 0x0000000000000000, 0x5555, 0x8),
    // whilewr p0.h, x0, x1
    (0x25613000, 0x0000000000000000, 0x8000000000000000, 0x5555, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000100, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000104, 0x0001, 0xa),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x000010000000010a, 0x0011, 0xa),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x000010000000010c, 0x0111, 0xa),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000110, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000290, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x00001000000000fc, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x00001000000000f2, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x00001000000000f0, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000107, 0x0001, 0xa),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x00001000000000f9, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x0000100000000111, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x00001000000000ef, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000100000000100, 0x8000100000000100, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000000000000000, 0xfffffffffffffff0, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0xfffffffffffffff0, 0x0000000000000000, 0x1111, 0x8),
    // whilewr p0.s, x0, x1
    (0x25a13000, 0x0000000000000000, 0x8000000000000000, 0x1111, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000100, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000108, 0x0001, 0xa),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000114, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000108, 0x0001, 0xa),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000110, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000420, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x00001000000000f8, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x00001000000000e4, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x00001000000000f0, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x0000100000000111, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x00001000000000ef, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000100000000100, 0x8000100000000100, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000000000000000, 0xfffffffffffffff0, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0xfffffffffffffff0, 0x0000000000000000, 0x0101, 0x8),
    // whilewr p0.d, x0, x1
    (0x25e13000, 0x0000000000000000, 0x8000000000000000, 0x0101, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000100, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000101, 0x0001, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000102, 0x0003, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x000010000000010f, 0x7fff, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000110, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000164, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x00001000000000ff, 0x0001, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x00001000000000fd, 0x0007, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x00001000000000f0, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000107, 0x007f, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x00001000000000f9, 0x007f, 0xa),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x0000100000000111, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x00001000000000ef, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000100000000100, 0x8000100000000100, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000000000000000, 0xfffffffffffffff0, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0xfffffffffffffff0, 0x0000000000000000, 0xffff, 0x8),
    // whilerw p0.b, x0, x1
    (0x25213010, 0x0000000000000000, 0x8000000000000000, 0xffff, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000100, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000102, 0x0001, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000105, 0x0005, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x000010000000010e, 0x1555, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000110, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000001c8, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000000fe, 0x0001, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000000f9, 0x0015, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000000f0, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000107, 0x0015, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000000f9, 0x0015, 0xa),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x0000100000000111, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x00001000000000ef, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000100000000100, 0x8000100000000100, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000000000000000, 0xfffffffffffffff0, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0xfffffffffffffff0, 0x0000000000000000, 0x5555, 0x8),
    // whilerw p0.h, x0, x1
    (0x25613010, 0x0000000000000000, 0x8000000000000000, 0x5555, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000100, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000104, 0x0001, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x000010000000010a, 0x0011, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x000010000000010c, 0x0111, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000110, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000290, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x00001000000000fc, 0x0001, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x00001000000000f2, 0x0111, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x00001000000000f0, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000107, 0x0001, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x00001000000000f9, 0x0001, 0xa),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x0000100000000111, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x00001000000000ef, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000100000000100, 0x8000100000000100, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000000000000000, 0xfffffffffffffff0, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0xfffffffffffffff0, 0x0000000000000000, 0x1111, 0x8),
    // whilerw p0.s, x0, x1
    (0x25a13010, 0x0000000000000000, 0x8000000000000000, 0x1111, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000100, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000108, 0x0001, 0xa),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000114, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000108, 0x0001, 0xa),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000110, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000420, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x00001000000000f8, 0x0001, 0xa),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x00001000000000e4, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x00001000000000f0, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x0000100000000111, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x00001000000000ef, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000100000000100, 0x8000100000000100, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000000000000000, 0xfffffffffffffff0, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0xfffffffffffffff0, 0x0000000000000000, 0x0101, 0x8),
    // whilerw p0.d, x0, x1
    (0x25e13010, 0x0000000000000000, 0x8000000000000000, 0x0101, 0x8),
];

fn run_while_hazard(word: u32, x0: u64, x1: u64, expected: u16, nzcv: u8) {
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
            cpu.regs.x[0] = x0;
            cpu.regs.x[1] = x1;
        });
        let f = cpu.regs.pstate;
        let got = (u8::from(f.n) << 3) | (u8::from(f.z) << 2) | (u8::from(f.c) << 1) | u8::from(f.v);
        assert_eq!(
            (cpu.regs.p[0], got),
            (expected, nzcv),
            "tier {tier} word {word:08x} x0 {x0:#x} x1 {x1:#x}"
        );
    }
}

#[test]
fn sve_whilewr_whilerw_match_qemu_on_all_tiers() {
    for &(word, x0, x1, expected, nzcv) in WHILE_HAZARD_ROWS {
        run_while_hazard(word, x0, x1, expected, nzcv);
    }
}

/// Pointers closer than one element apart but not equal. The Arm pseudocode divides the distance by the element size
/// and rounds down, so the distance is 0 (or -1) elements and every element is active. `qemu-aarch64` 8.2.2 answers
/// none active here, so these expected values are written from the pseudocode, not recorded from it.
#[test]
fn sve_whilewr_whilerw_with_pointers_under_one_element_apart_are_all_active() {
    let base = 0x1000_0000_0100u64;
    for (esize, bytes, all) in [(1u32, 2u64, 0x5555u16), (2, 4, 0x1111), (3, 8, 0x0101)] {
        for word in [0x2521_3000u32, 0x2521_3010] {
            let word = word | (esize << 22);
            for delta in [1, bytes - 1] {
                run_while_hazard(word, base, base + delta, all, 0x8);
                run_while_hazard(word, base + delta, base, all, 0x8);
            }
        }
    }
}

#[test]
fn sve_whilewr_whilerw_register_31_is_the_zero_register() {
    for (word, expected, nzcv) in [
        (0x253F_33C0u32, 0xFFFF, 0x8u8), // whilewr p0.b, x30, xzr: 0 - 5 is behind, all active
        (0x253F_33D0, 0x001F, 0xA),      // whilerw p0.b, x30, xzr: 5 bytes apart
        (0x2525_33E0, 0x001F, 0xA),      // whilewr p0.b, xzr, x5
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                cpu.regs.x[5] = 5;
                cpu.regs.x[30] = 5;
                cpu.regs.sp = 0x2000;
            });
            let f = cpu.regs.pstate;
            let got = (u8::from(f.n) << 3) | (u8::from(f.z) << 2) | (u8::from(f.c) << 1) | u8::from(f.v);
            assert_eq!((cpu.regs.p[0], got), (expected, nzcv), "tier {tier} word {word:08x}");
        }
    }
}

#[test]
fn sve_whilewr_whilerw_decode_and_unimplemented_neighbours() {
    // The decrementing forms next door: whilege p1.b, w0, w1 and whilehi p1.b, x0, x1.
    for (raw, sf, unsigned, eq) in [(0x2521_0001u32, false, false, false), (0x2521_1811, true, true, true)] {
        assert_eq!(
            decoder::decode(raw),
            Instruction::Sve(SveOp::While {
                pd: 1,
                rn: 0,
                rm: 1,
                esize: 0,
                sf,
                unsigned,
                eq,
                down: true
            })
        );
    }
    assert_eq!(
        decoder::decode(0x25FF_33DF), // whilerw p15.d, x30, xzr
        Instruction::Sve(SveOp::WhileHazard {
            pd: 15,
            rn: 30,
            rm: 31,
            esize: 3,
            read_after_write: true
        })
    );
    for raw in [
        0x2521_3400u32, // bit 10 set (unallocated)
        0x2521_3800,    // bit 11 set (unallocated)
        0x2521_3C00,    // bits 11 and 10 set (unallocated)
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

#[test]
fn sve_ptrue_ptrues_and_while_all_tiers() {
    // ptrue p0.b (0x2518_e3e0); ptrue p1.h, vl4 (0x2558_e081); ptrue p2.s (0x2598_e3e2);
    // ptrue p3.d, pow2 (0x25d8_e003); ptrues p4.s, vl8 (0x2599_e104 -> all false: Z=1, C=1)
    let code_ptrue = [
        0x2518_E3E0,
        0x2558_E081,
        0x2598_E3E2,
        0x25D8_E003,
        0x2599_E104,
        0xD400_0001,
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code_ptrue, |_, _| {});
        assert_eq!(cpu.regs.p[0], 0xFFFF, "p0.b all tier {tier}");
        assert_eq!(cpu.regs.p[1], 0x0055, "p1.h vl4 tier {tier}");
        assert_eq!(cpu.regs.p[2], 0x1111, "p2.s all tier {tier}");
        assert_eq!(cpu.regs.p[3], 0x0101, "p3.d pow2 tier {tier}");
        assert_eq!(cpu.regs.p[4], 0x0000, "p4.s vl8 tier {tier}");
        assert!(!cpu.regs.pstate.n && cpu.regs.pstate.z && cpu.regs.pstate.c && !cpu.regs.pstate.v);

        // ptrues p0.s, all (0x2599_e3e0): N=1, Z=0, C=0, V=0
        let (cpu_s, _) = run_program(tier, &[0x2599_E3E0, 0xD400_0001], |_, _| {});
        assert_eq!(cpu_s.regs.p[0], 0x1111);
        assert!(cpu_s.regs.pstate.n && !cpu_s.regs.pstate.z && !cpu_s.regs.pstate.c && !cpu_s.regs.pstate.v);

        // whilelt p0.s, w1, w2 (0x25a2_0420): 1 < 3 => 2 active lanes (0x0011), N=1, Z=0, C=1, V=0
        let (cpu_w1, _) = run_program(tier, &[0x25A2_0420, 0xD400_0001], |cpu, _| {
            cpu.regs.x[1] = 1;
            cpu.regs.x[2] = 3;
        });
        assert_eq!(cpu_w1.regs.p[0], 0x0011, "whilelt 1..3 tier {tier}");
        assert!(cpu_w1.regs.pstate.n && !cpu_w1.regs.pstate.z && cpu_w1.regs.pstate.c && !cpu_w1.regs.pstate.v);

        // whilelt p0.s, w1, w2: 0 < 10 => all 4 lanes active (0x1111), N=1, Z=0, C=0, V=0
        let (cpu_w2, _) = run_program(tier, &[0x25A2_0420, 0xD400_0001], |cpu, _| {
            cpu.regs.x[1] = 0;
            cpu.regs.x[2] = 10;
        });
        assert_eq!(cpu_w2.regs.p[0], 0x1111);
        assert!(cpu_w2.regs.pstate.n && !cpu_w2.regs.pstate.z && !cpu_w2.regs.pstate.c && !cpu_w2.regs.pstate.v);

        // whilele p2.h, x5, x6 (0x2566_14b2): at i64::MAX <= i64::MAX the running operand wraps to i64::MIN, which is still <= i64::MAX, so every
        // lane is active (0x5555, N=1, Z=0, C=0). Real Neoverse-N2 hardware does this (nightly-fuzz run 47621872126,
        // e.g. word 0x25221c9b: host p11=0xffff, NZCV 0x8); the emulator used to stop at one lane.
        let (cpu_w3, _) = run_program(tier, &[0x2566_14B2, 0xD400_0001], |cpu, _| {
            cpu.regs.x[5] = i64::MAX as u64;
            cpu.regs.x[6] = i64::MAX as u64;
        });
        assert_eq!(cpu_w3.regs.p[2], 0x5555, "whilele i64::MAX boundary tier {tier}");
        assert!(cpu_w3.regs.pstate.n && !cpu_w3.regs.pstate.z && !cpu_w3.regs.pstate.c && !cpu_w3.regs.pstate.v);

        // whilels p3.d, w7, w8 (0x25e8_0cf3): unsigned u32::MAX <= u32::MAX wraps at 32 bits to 0 <= u32::MAX => both lanes (0x0101)
        let (cpu_w4, _) = run_program(tier, &[0x25E8_0CF3, 0xD400_0001], |cpu, _| {
            cpu.regs.x[7] = u64::from(u32::MAX);
            cpu.regs.x[8] = u64::from(u32::MAX);
        });
        assert_eq!(cpu_w4.regs.p[3], 0x0101, "whilels u32::MAX boundary tier {tier}");

        // whilelo p1.b, x3, x4 (0x2524_1c61): 5 < 5 => 0 lanes, Z=1, C=1
        let (cpu_w5, _) = run_program(tier, &[0x2524_1C61, 0xD400_0001], |cpu, _| {
            cpu.regs.x[3] = 5;
            cpu.regs.x[4] = 5;
        });
        assert_eq!(cpu_w5.regs.p[1], 0x0000);
        assert!(!cpu_w5.regs.pstate.n && cpu_w5.regs.pstate.z && cpu_w5.regs.pstate.c && !cpu_w5.regs.pstate.v);
    }
}

#[test]
fn sve_addvl_addpl_and_dup_all_tiers() {
    // addvl sp, sp, #-2 (0x043f_57df); addvl x0, x1, #3 (0x0421_5060);
    // addpl sp, sp, #-1 (0x047f_57ff); addpl x2, x3, #4 (0x0463_5082);
    // mov z1.s, s0 (0x0524_2001); dup z2.s, z3.s[3] (0x053c_2062); dup z4.d, z5.d[1] (0x0538_20a4);
    // dup z6.b, z7.b[15] (0x053f_20e6); dup z8.h, z9.h[7] (0x053e_2128);
    // dup z10.b, w1 (0x0520_382a); dup z11.h, w2 (0x0560_384b); dup z12.s, w3 (0x05a0_386c);
    // dup z13.d, x4 (0x05e0_388d); dup z14.s, wsp (0x05a0_3bee)
    let code = [
        0x043F_57DF,
        0x0421_5060,
        0x047F_57FF,
        0x0463_5082,
        0x0524_2001,
        0x053C_2062,
        0x0538_20A4,
        0x053F_20E6,
        0x053E_2128,
        0x0520_382A,
        0x0560_384B,
        0x05A0_386C,
        0x05E0_388D,
        0x05A0_3BEE,
        0xD400_0001,
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.sp = 0x4000;
            cpu.regs.x[1] = 0x1000;
            cpu.regs.x[2] = 0xBEEF_1234;
            cpu.regs.x[3] = 0xCAFE_BABE;
            cpu.regs.x[4] = 0x1122_3344_5566_7788;
            cpu.regs.v[0] = u128::from(2.5f32.to_bits());
            cpu.regs.v[3] = u128::from(0xDEAD_BEEFu32) << 96;
            cpu.regs.v[5] = u128::from(0x0123_4567_89AB_CDEFu64) << 64;
            cpu.regs.v[7] = u128::from(0xA5u8) << 120;
            cpu.regs.v[9] = u128::from(0x5A3Cu16) << 112;
        });
        assert_eq!(cpu.regs.sp, 0x4000 - 32 - 2, "addvl/addpl sp tier {tier}");
        assert_eq!(cpu.regs.x[0], 0x1000 + 48, "addvl x0 tier {tier}");
        assert_eq!(cpu.regs.x[2], 0xCAFE_BABE + 8, "addpl x2 tier {tier}");
        let b25 = u128::from(2.5f32.to_bits());
        assert_eq!(cpu.regs.v[1], b25 | (b25 << 32) | (b25 << 64) | (b25 << 96));
        let d3 = u128::from(0xDEAD_BEEFu32);
        assert_eq!(cpu.regs.v[2], d3 | (d3 << 32) | (d3 << 64) | (d3 << 96));
        let q5 = u128::from(0x0123_4567_89AB_CDEFu64);
        assert_eq!(cpu.regs.v[4], q5 | (q5 << 64));
        assert_eq!(cpu.regs.v[6], u128::from_le_bytes([0xA5; 16]));
        let mut h9 = [0u8; 16];
        for chunk in h9.chunks_exact_mut(2) {
            chunk.copy_from_slice(&0x5A3Cu16.to_le_bytes());
        }
        assert_eq!(cpu.regs.v[8], u128::from_le_bytes(h9));
        // x[1] = 0x1000 -> low byte 0x00; wait x[1] is overwritten by addvl x0, x1, #3? No, x1 is still 0x1000 (low byte 0x00).
        assert_eq!(cpu.regs.v[10], 0);
        // x[2] was updated to 0xCAFE_BABE + 8 = 0xCAFE_BAC6 -> low u16 = 0xBAC6
        let mut h11 = [0u8; 16];
        for chunk in h11.chunks_exact_mut(2) {
            chunk.copy_from_slice(&0xBAC6u16.to_le_bytes());
        }
        assert_eq!(cpu.regs.v[11], u128::from_le_bytes(h11));
        let w3 = u128::from(0xCAFE_BABEu32);
        assert_eq!(cpu.regs.v[12], w3 | (w3 << 32) | (w3 << 64) | (w3 << 96));
        let d4 = u128::from(0x1122_3344_5566_7788u64);
        assert_eq!(cpu.regs.v[13], d4 | (d4 << 64));
        let sp_w = u128::from(0x3FDEu32);
        assert_eq!(
            cpu.regs.v[14],
            sp_w | (sp_w << 32) | (sp_w << 64) | (sp_w << 96),
            "dup wsp reads sp"
        );
    }
}

#[test]
fn sve_ld1_st1_predicated_and_unmapped_inactive_lanes_all_tiers() {
    // Only [0x2FF8..0x3000) (last 8 bytes of page 0x2000) is mapped; 0x3000.. is unmapped!
    // p0 = 0x0011 (first 2x 32-bit lanes active).
    // ld1w {z0.s}, p0/z, [x0] (0xa540_a000) from 0x2FF8 -> must NOT fault on inactive lanes 2..3, zeros upper 64 bits.
    // ld1b {z1.b}, p1/z, [x1, x2] (0xa402_4021)
    // st1w {z0.s}, p0, [x3, x4, lsl #2] (0xe544_4860) to 0x2FF8 -> must NOT fault on inactive lanes 2..3.
    // st1b {z1.b}, p1, [sp, #1, mul vl] (0xe401_e3e1)
    let code = [
        0xA540_A000, // ld1w {z0.s}, p0/z, [x0]
        0xA402_4421, // ld1b {z1.b}, p1/z, [x1, x2]
        0xE544_4060, // st1w {z0.s}, p0, [x3, x4, lsl #2]
        0xE401_E7E1, // st1b {z1.b}, p1, [sp, #1, mul vl]
        0xD400_0001,
    ];
    for &tier in tiers() {
        let (cpu, mem) = run_program(tier, &code, |cpu, mem| {
            // Note: run_program maps 0x1000..0x3000, so 0x2FF8..0x3000 is the very end of mapped RAM!
            cpu.regs.p[0] = 0x0011; // 2 .s lanes active
            cpu.regs.p[1] = 0x0005; // bytes 0 and 2 active
            cpu.regs.x[0] = 0x2FF8;
            mem.write_u32(0x2FF8, 0x1122_3344).unwrap();
            mem.write_u32(0x2FFC, 0x5566_7788).unwrap();
            cpu.regs.v[0] = u128::MAX; // must be zeroed in inactive lanes

            cpu.regs.x[1] = 0x2F00;
            cpu.regs.x[2] = 0x10;
            mem.write_u32(0x2F10, 0xDDCC_BBAA).unwrap();

            cpu.regs.x[3] = 0x2FE8;
            cpu.regs.x[4] = 4; // 0x2FE8 + (4 << 2) = 0x2FF8
            cpu.regs.sp = 0x2E00;
            mem.write_u32(0x2E10, 0x9999_9999).unwrap();
        });
        assert_eq!(
            cpu.regs.v[0], 0x5566_7788_1122_3344u128,
            "ld1w zero-merges inactive lanes tier {tier}"
        );
        assert_eq!(
            cpu.regs.v[1], 0x00CC_00AAu128,
            "ld1b zero-merges inactive lanes tier {tier}"
        );
        assert_eq!(mem.read_u32(0x2FF8).unwrap(), 0x1122_3344);
        assert_eq!(mem.read_u32(0x2FFC).unwrap(), 0x5566_7788);
        // st1b only overwrote bytes 0 (0xAA) and 2 (0xCC), leaving bytes 1 and 3 (0x99) untouched!
        assert_eq!(mem.read_u32(0x2E10).unwrap(), 0x99CC_99AA);
    }
}

#[test]
fn sve_predicated_fp_fma_and_inactive_fpsr_all_tiers() {
    // fadd z0.s, p0/m, z0.s, z1.s (0x6580_8020)
    // fmad z2.s, p0/m, z1.s, z3.s (0x65a3_8022) -> z2 = z2 * z1 + z3
    // fmla z4.s, p0/m, z1.s, z3.s (0x65a3_0024) -> z4 = z4 + z1 * z3
    // fmls z5.s, p0/m, z1.s, z3.s (0x65a3_2025) -> z5 = z5 - z1 * z3
    // fnmla z6.s, p0/m, z1.s, z3.s (0x65a3_4026) -> z6 = -z6 - z1 * z3
    // fnmls z7.s, p0/m, z1.s, z3.s (0x65a3_6027) -> z7 = -z7 + z1 * z3
    let code = [
        0x6580_8020,
        0x65A3_8022,
        0x65A3_0024,
        0x65A3_2025,
        0x65A3_4026,
        0x65A3_6027,
        0xD400_0001,
    ];
    let pack = |lanes: [f32; 4]| -> u128 {
        lanes
            .iter()
            .enumerate()
            .fold(0u128, |acc, (i, &v)| acc | (u128::from(v.to_bits()) << (32 * i)))
    };
    let snan = f32::from_bits(0x7FA0_0001);
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.p[0] = 0x0101; // lanes 0 and 2 active; lanes 1 and 3 inactive!
            cpu.regs.fpsr = 0;
            cpu.regs.v[0] = pack([1.0, 99.0, 2.0, 77.0]);
            cpu.regs.v[1] = pack([2.0, snan, 3.0, snan]); // sNaN in inactive lanes must NOT raise IOC!
            cpu.regs.v[2] = pack([4.0, 11.0, 5.0, 22.0]);
            cpu.regs.v[3] = pack([10.0, 0.0, 20.0, 0.0]);
            cpu.regs.v[4] = pack([1.0, 33.0, 2.0, 44.0]);
            cpu.regs.v[5] = pack([30.0, 55.0, 70.0, 66.0]);
            cpu.regs.v[6] = pack([1.0, 77.0, 2.0, 88.0]);
            cpu.regs.v[7] = pack([1.0, 99.0, 2.0, 111.0]);
        });
        assert_eq!(cpu.regs.fpsr & 1, 0, "inactive sNaN must not set FPSR.IOC tier {tier}");
        assert_eq!(cpu.regs.v[0], pack([3.0, 99.0, 5.0, 77.0]), "fadd.s p/m tier {tier}");
        // z2 = z2 * z1 + z3: lane0 = 4*2+10=18, lane1=11 (merged), lane2 = 5*3+20=35, lane3=22
        assert_eq!(cpu.regs.v[2], pack([18.0, 11.0, 35.0, 22.0]), "fmad.s tier {tier}");
        // z4 = z4 + z1 * z3: lane0 = 1+20=21, lane2 = 2+60=62
        assert_eq!(cpu.regs.v[4], pack([21.0, 33.0, 62.0, 44.0]), "fmla.s tier {tier}");
        // z5 = z5 - z1 * z3: lane0 = 30-20=10, lane2 = 70-60=10
        assert_eq!(cpu.regs.v[5], pack([10.0, 55.0, 10.0, 66.0]), "fmls.s tier {tier}");
        // z6 = -z6 - z1 * z3: lane0 = -21, lane2 = -62
        assert_eq!(cpu.regs.v[6], pack([-21.0, 77.0, -62.0, 88.0]), "fnmla.s tier {tier}");
        // z7 = -z7 + z1 * z3: lane0 = 19, lane2 = 58
        assert_eq!(cpu.regs.v[7], pack([19.0, 99.0, 58.0, 111.0]), "fnmls.s tier {tier}");
    }
}

#[test]
fn sve_predicated_int_mla_mad_and_uaddv_saddv_all_tiers() {
    // add z0.s, p0/m, z0.s, z1.s (0x0480_0020)
    // mla z2.s, p0/m, z4.s, z3.s (0x0483_4082) -> z2 = z2 + z4 * z3
    // mad z5.s, p0/m, z4.s, z3.s (0x0484_c065) -> z5 = z5 * z4 + z3
    // msb z6.s, p0/m, z4.s, z3.s (0x0484_e066) -> z6 = z3 - z6 * z4
    // uaddv d8, p1, z7.b (0x0401_24e8)
    // saddv d9, p1, z7.b (0x0400_24e9)
    let code = [
        0x0480_0020,
        0x0483_4082,
        0x0484_C065,
        0x0484_E066,
        0x0401_24E8,
        0x0400_24E9,
        0xD400_0001,
    ];
    let pack32 = |lanes: [i32; 4]| -> u128 {
        lanes
            .iter()
            .enumerate()
            .fold(0u128, |acc, (i, &v)| acc | (u128::from(v as u32) << (32 * i)))
    };
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.p[0] = 0x1011; // lanes 0, 1, 3 active; lane 2 inactive
            cpu.regs.p[1] = 0x0007; // 3 active bytes
            cpu.regs.v[0] = pack32([10, 20, 30, 40]);
            cpu.regs.v[1] = pack32([1, 2, 3, 4]);
            cpu.regs.v[2] = pack32([100, 200, 300, 400]);
            cpu.regs.v[3] = pack32([2, 3, 4, 5]);
            cpu.regs.v[4] = pack32([10, 20, 30, 40]);
            cpu.regs.v[5] = pack32([3, 4, 5, 6]);
            cpu.regs.v[6] = pack32([1, 2, 99, 3]);
            // z7 bytes: [-1 (0xFF), 2, -3 (0xFD), 100 (inactive)]
            cpu.regs.v[7] = u128::from_le_bytes([0xFF, 2, 0xFD, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        });
        assert_eq!(cpu.regs.v[0], pack32([11, 22, 30, 44]), "add.s p/m tier {tier}");
        assert_eq!(cpu.regs.v[2], pack32([120, 260, 300, 600]), "mla.s p/m tier {tier}");
        assert_eq!(cpu.regs.v[5], pack32([32, 83, 5, 245]), "mad.s p/m tier {tier}");
        assert_eq!(cpu.regs.v[6], pack32([-8, -37, 99, -115]), "msb.s p/m tier {tier}");
        // uaddv: 255 + 2 + 253 = 510 (upper 64 bits cleared)
        assert_eq!(cpu.regs.v[8], 510u128, "uaddv.b tier {tier}");
        // saddv: -1 + 2 + -3 = -2 (i64 -> u64)
        assert_eq!(cpu.regs.v[9], (-2i64 as u64) as u128, "saddv.b tier {tier}");
    }
}

#[test]
fn sve_tail_predicated_saxpy_kernel_all_tiers() {
    // 6-element f32 saxpy: y[i] = 2.5 * x[i] + y[i], using whilelo + ld1w + fmad + st1w + incw(add x4, x4, #4).
    // x0 = x_ptr, x1 = y_ptr, x2 = n (6), x4 = idx (0), z1.s = broadcast(2.5)
    // loop (pc = 0x1004):
    //   0x1004: whilelo p0.s, x4, x2     (0x25a2_1c80)
    //   0x1008: ld1w {z2.s}, p0/z, [x0, x4, lsl #2] (0xa544_4802)
    //   0x100C: ld1w {z3.s}, p0/z, [x1, x4, lsl #2] (0xa544_4823)
    //   0x1010: fmad z2.s, p0/m, z1.s, z3.s         (0x65a3_8022)
    //   0x1014: st1w {z2.s}, p0, [x1, x4, lsl #2]   (0xe544_4822)
    //   0x1018: add x4, x4, #4                      (0x9100_1084)
    //   0x101C: cmp x4, x2                          (0xeb02_009f)
    //   0x1020: b.lo 0x1004                         (0x54ff_ff23)
    //   0x1024: svc #0                              (0xd400_0001)
    let code = [
        0x0524_2001, // mov z1.s, s0
        0x25A2_1C80, // whilelo p0.s, x4, x2
        0xA544_4002, // ld1w {z2.s}, p0/z, [x0, x4, lsl #2]
        0xA544_4023, // ld1w {z3.s}, p0/z, [x1, x4, lsl #2]
        0x65A3_8022, // fmad z2.s, p0/m, z1.s, z3.s
        0xE544_4022, // st1w {z2.s}, p0, [x1, x4, lsl #2]
        0x9100_1084, // add x4, x4, #4
        0xEB02_009F, // cmp x4, x2
        0x54FF_FF23, // b.lo -0x1c (to 0x1004)
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (_, mem) = run_program(tier, &code, |cpu, mem| {
            cpu.regs.v[0] = u128::from(2.5f32.to_bits());
            cpu.regs.x[0] = 0x2000;
            cpu.regs.x[1] = 0x2100;
            cpu.regs.x[2] = 6;
            cpu.regs.x[4] = 0;
            for i in 0..6u32 {
                mem.write_u32(0x2000 + 4 * u64::from(i), (i as f32).to_bits()).unwrap();
                mem.write_u32(0x2100 + 4 * u64::from(i), ((10 + i) as f32).to_bits())
                    .unwrap();
            }
        });
        for i in 0..6u32 {
            let got = f32::from_bits(mem.read_u32(0x2100 + 4 * u64::from(i)).unwrap());
            let want = 2.5 * (i as f32) + ((10 + i) as f32);
            assert_eq!(got, want, "lane {i} tier {tier}");
        }
    }
}

#[test]
fn sve_pr3_inc_dec_index_sel_movprfx_bitwise_shifts_execute_across_all_tiers() {
    // Tests INCB/INCW/DECW, INDEX (imm/imm, reg/reg), SEL, MOVPRFX (unpred & /Z),
    // unpredicated AND/ORR/EOR/BIC, predicated ORR, and LSL/LSR/ASR #imm.
    let code = [
        0x0430_E3E0, // incb x0 (+16)
        0x04B2_E082, // incw x2, vl4, mul #3 (+12)
        0x04B0_E7E6, // decw x6 (-4)
        0x04A2_4020, // index z0.s, #1, #2 -> [1, 3, 5, 7]
        0x04E2_4C21, // index z1.d, x1, x2
        0x2598_E000, // ptrue p0.s (all 4 lanes)
        0x0490_2002, // movprfx z2.s, p0/z, z0.s
        0x0480_0002, // add z2.s, p0/m, z2.s, z0.s -> [2, 6, 10, 14]
        0x0443_8062, // lsl z2.s, p0/m, z2.s, #3 -> [16, 48, 80, 112]
        0x0441_83A2, // lsr z2.s, p0/m, z2.s, #3 -> [2, 6, 10, 14]
        0x0421_3003, // and z3.d, z0.d, z1.d
        0x0461_3004, // orr z4.d, z0.d, z1.d
        0x04A1_3005, // eor z5.d, z0.d, z1.d
        0x04E1_3006, // bic z6.d, z0.d, z1.d
        0x25A5_1C81, // whilelo p1.s, x4, x5 (lanes 0,1)
        0x05A2_C407, // sel z7.s, p1, z0.s, z2.s -> [1, 3, 10, 14]
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.x[0] = 100;
            cpu.regs.x[1] = 10;
            cpu.regs.x[2] = 0;
            cpu.regs.x[4] = 0;
            cpu.regs.x[5] = 2;
            cpu.regs.x[6] = 20;
        });
        assert_eq!(cpu.regs.x[0], 116, "tier {tier}");
        assert_eq!(cpu.regs.x[2], 12, "tier {tier}");
        assert_eq!(cpu.regs.x[6], 16, "tier {tier}");
        let z0 = cpu.regs.read_q(0);
        assert_eq!(z0 as u32, 1);
        assert_eq!((z0 >> 32) as u32, 3);
        assert_eq!((z0 >> 64) as u32, 5);
        assert_eq!((z0 >> 96) as u32, 7);
        let z1 = cpu.regs.read_q(1);
        assert_eq!(z1 as u64, 10);
        assert_eq!((z1 >> 64) as u64, 22);
        assert_eq!(cpu.regs.read_q(3), z0 & z1, "tier {tier}");
        assert_eq!(cpu.regs.read_q(4), z0 | z1, "tier {tier}");
        assert_eq!(cpu.regs.read_q(5), z0 ^ z1, "tier {tier}");
        assert_eq!(cpu.regs.read_q(6), z0 & !z1, "tier {tier}");
        let z7 = cpu.regs.read_q(7);
        assert_eq!(z7 as u32, 1);
        assert_eq!((z7 >> 32) as u32, 3);
        assert_eq!((z7 >> 64) as u32, 10);
        assert_eq!((z7 >> 96) as u32, 14);
    }
}

/// `(word, Zdn before, Zdn after)` recorded with `qemu-aarch64` 8.2.2 (`-cpu max,sve128=on`).
const COUNT_VEC_ROWS: &[(u32, u128, u128)] = &[
    // inch z0.h
    (
        0x0470c3e0,
        0x7ff07fff80008007ffefffff00000005,
        0x7ff880078008800ffff700070008000d,
    ),
    // inch z0.h, pow2, mul #16
    (
        0x047fc000,
        0x7ff07fff80008007ffefffff00000005,
        0x8070807f80808087006f007f00800085,
    ),
    // dech z0.h, mul3, mul #3
    (
        0x0472c7c0,
        0x7ff07fff80008007ffefffff00000005,
        0x7fde7fed7fee7ff5ffddffedffeefff3,
    ),
    // dech z0.h, vl32
    (
        0x0470c540,
        0x7ff07fff80008007ffefffff00000005,
        0x7ff07fff80008007ffefffff00000005,
    ),
    // incw z0.s
    (
        0x04b0c3e0,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff4800000090000000200000007,
    ),
    // incw z0.s, vl3, mul #7
    (
        0x04b6c060,
        0x7ffffff080000005fffffffe00000003,
        0x800000058000001a0000001300000018,
    ),
    // decw z0.s, mul4, mul #2
    (
        0x04b1c7a0,
        0x7ffffff080000005fffffffe00000003,
        0x7fffffe87ffffffdfffffff6fffffffb,
    ),
    // decw z0.s, #14
    (
        0x04b0c5c0,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff080000005fffffffe00000003,
    ),
    // incd z0.d, all, mul #16
    (
        0x04ffc3e0,
        0x7ffffffffffffff08000000000000005,
        0x80000000000000108000000000000025,
    ),
    (
        0x04ffc3e0,
        0xfffffffffffffffd0000000000000002,
        0x000000000000001d0000000000000022,
    ),
    // incd z0.d, vl1
    (
        0x04f0c020,
        0x7ffffffffffffff08000000000000005,
        0x7ffffffffffffff18000000000000006,
    ),
    (
        0x04f0c020,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffe0000000000000003,
    ),
    // decd z0.d
    (
        0x04f0c7e0,
        0x7ffffffffffffff08000000000000005,
        0x7fffffffffffffee8000000000000003,
    ),
    (
        0x04f0c7e0,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffb0000000000000000,
    ),
    // decd z0.d, vl2, mul #5
    (
        0x04f4c440,
        0x7ffffffffffffff08000000000000005,
        0x7fffffffffffffe67ffffffffffffffb,
    ),
    (
        0x04f4c440,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffff3fffffffffffffff8,
    ),
    // sqinch z0.h
    (
        0x0460c3e0,
        0x7ff07fff80008007ffefffff00000005,
        0x7ff87fff8008800ffff700070008000d,
    ),
    // sqinch z0.h, mul3, mul #16
    (
        0x046fc3c0,
        0x7ff07fff80008007ffefffff00000005,
        0x7fff7fff80608067004f005f00600065,
    ),
    // sqincw z0.s
    (
        0x04a0c3e0,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff4800000090000000200000007,
    ),
    // sqincw z0.s, vl1, mul #3
    (
        0x04a2c020,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff3800000080000000100000006,
    ),
    // sqincd z0.d, all, mul #16
    (
        0x04efc3e0,
        0x7ffffffffffffff08000000000000005,
        0x7fffffffffffffff8000000000000025,
    ),
    (
        0x04efc3e0,
        0xfffffffffffffffd0000000000000002,
        0x000000000000001d0000000000000022,
    ),
    // sqincd z0.d, vl4
    (
        0x04e0c080,
        0x7ffffffffffffff08000000000000005,
        0x7ffffffffffffff08000000000000005,
    ),
    (
        0x04e0c080,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffd0000000000000002,
    ),
    // uqinch z0.h
    (
        0x0460c7e0,
        0x7ff07fff80008007ffefffff00000005,
        0x7ff880078008800ffff7ffff0008000d,
    ),
    // uqinch z0.h, mul3, mul #16
    (
        0x046fc7c0,
        0x7ff07fff80008007ffefffff00000005,
        0x8050805f80608067ffffffff00600065,
    ),
    // uqincw z0.s
    (
        0x04a0c7e0,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff480000009ffffffff00000007,
    ),
    // uqincw z0.s, vl1, mul #3
    (
        0x04a2c420,
        0x7ffffff080000005fffffffe00000003,
        0x7ffffff380000008ffffffff00000006,
    ),
    // uqincd z0.d, all, mul #16
    (
        0x04efc7e0,
        0x7ffffffffffffff08000000000000005,
        0x80000000000000108000000000000025,
    ),
    (
        0x04efc7e0,
        0xfffffffffffffffd0000000000000002,
        0xffffffffffffffff0000000000000022,
    ),
    // uqincd z0.d, vl4
    (
        0x04e0c480,
        0x7ffffffffffffff08000000000000005,
        0x7ffffffffffffff08000000000000005,
    ),
    (
        0x04e0c480,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffd0000000000000002,
    ),
    // sqdech z0.h
    (
        0x0460cbe0,
        0x7ff07fff80008007ffefffff00000005,
        0x7fe87ff780008000ffe7fff7fff8fffd,
    ),
    // sqdech z0.h, mul3, mul #16
    (
        0x046fcbc0,
        0x7ff07fff80008007ffefffff00000005,
        0x7f907f9f80008000ff8fff9fffa0ffa5,
    ),
    // sqdecw z0.s
    (
        0x04a0cbe0,
        0x7ffffff080000005fffffffe00000003,
        0x7fffffec80000001fffffffaffffffff,
    ),
    // sqdecw z0.s, vl1, mul #3
    (
        0x04a2c820,
        0x7ffffff080000005fffffffe00000003,
        0x7fffffed80000002fffffffb00000000,
    ),
    // sqdecd z0.d, all, mul #16
    (
        0x04efcbe0,
        0x7ffffffffffffff08000000000000005,
        0x7fffffffffffffd08000000000000000,
    ),
    (
        0x04efcbe0,
        0xfffffffffffffffd0000000000000002,
        0xffffffffffffffddffffffffffffffe2,
    ),
    // sqdecd z0.d, vl4
    (
        0x04e0c880,
        0x7ffffffffffffff08000000000000005,
        0x7ffffffffffffff08000000000000005,
    ),
    (
        0x04e0c880,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffd0000000000000002,
    ),
    // uqdech z0.h
    (
        0x0460cfe0,
        0x7ff07fff80008007ffefffff00000005,
        0x7fe87ff77ff87fffffe7fff700000000,
    ),
    // uqdech z0.h, mul3, mul #16
    (
        0x046fcfc0,
        0x7ff07fff80008007ffefffff00000005,
        0x7f907f9f7fa07fa7ff8fff9f00000000,
    ),
    // uqdecw z0.s
    (
        0x04a0cfe0,
        0x7ffffff080000005fffffffe00000003,
        0x7fffffec80000001fffffffa00000000,
    ),
    // uqdecw z0.s, vl1, mul #3
    (
        0x04a2cc20,
        0x7ffffff080000005fffffffe00000003,
        0x7fffffed80000002fffffffb00000000,
    ),
    // uqdecd z0.d, all, mul #16
    (
        0x04efcfe0,
        0x7ffffffffffffff08000000000000005,
        0x7fffffffffffffd07fffffffffffffe5,
    ),
    (
        0x04efcfe0,
        0xfffffffffffffffd0000000000000002,
        0xffffffffffffffdd0000000000000000,
    ),
    // uqdecd z0.d, vl4
    (
        0x04e0cc80,
        0x7ffffffffffffff08000000000000005,
        0x7ffffffffffffff08000000000000005,
    ),
    (
        0x04e0cc80,
        0xfffffffffffffffd0000000000000002,
        0xfffffffffffffffd0000000000000002,
    ),
];

/// `(word, Xdn before, Xdn after)` from the same `qemu-aarch64`; a `w0` operand is a 32-bit operation.
const COUNT_SAT_ROWS: &[(u32, u64, u64)] = &[
    // sqincb x0
    (0x0430f3e0, 0x0000000000000000, 0x0000000000000010),
    (0x0430f3e0, 0x7ffffffffffffff5, 0x7fffffffffffffff),
    (0x0430f3e0, 0x8000000000000003, 0x8000000000000013),
    (0x0430f3e0, 0xfffffffffffffff7, 0x0000000000000007),
    // sqincb x0, w0
    (0x0420f3e0, 0x1234567800000002, 0x0000000000000012),
    (0x0420f3e0, 0x123456787ffffff5, 0x000000007fffffff),
    (0x0420f3e0, 0x1234567880000003, 0xffffffff80000013),
    (0x0420f3e0, 0xfedcba98fffffff7, 0x0000000000000007),
    // uqincb x0, pow2, mul #3
    (0x0432f400, 0x0000000000000000, 0x0000000000000030),
    (0x0432f400, 0x7ffffffffffffff5, 0x8000000000000025),
    (0x0432f400, 0x8000000000000003, 0x8000000000000033),
    (0x0432f400, 0xfffffffffffffff7, 0xffffffffffffffff),
    // uqincb w0, pow2, mul #3
    (0x0422f400, 0x1234567800000002, 0x0000000000000032),
    (0x0422f400, 0x123456787ffffff5, 0x0000000080000025),
    (0x0422f400, 0x1234567880000003, 0x0000000080000033),
    (0x0422f400, 0xfedcba98fffffff7, 0x00000000ffffffff),
    // sqdecb x0, mul3
    (0x0430fbc0, 0x0000000000000000, 0xfffffffffffffff1),
    (0x0430fbc0, 0x7ffffffffffffff5, 0x7fffffffffffffe6),
    (0x0430fbc0, 0x8000000000000003, 0x8000000000000000),
    (0x0430fbc0, 0xfffffffffffffff7, 0xffffffffffffffe8),
    // sqdecb x0, w0, mul3
    (0x0420fbc0, 0x1234567800000002, 0xfffffffffffffff3),
    (0x0420fbc0, 0x123456787ffffff5, 0x000000007fffffe6),
    (0x0420fbc0, 0x1234567880000003, 0xffffffff80000000),
    (0x0420fbc0, 0xfedcba98fffffff7, 0xffffffffffffffe8),
    // uqdecb x0, all, mul #16
    (0x043fffe0, 0x0000000000000000, 0x0000000000000000),
    (0x043fffe0, 0x7ffffffffffffff5, 0x7ffffffffffffef5),
    (0x043fffe0, 0x8000000000000003, 0x7fffffffffffff03),
    (0x043fffe0, 0xfffffffffffffff7, 0xfffffffffffffef7),
    // uqdecb w0, all, mul #16
    (0x042fffe0, 0x1234567800000002, 0x0000000000000000),
    (0x042fffe0, 0x123456787ffffff5, 0x000000007ffffef5),
    (0x042fffe0, 0x1234567880000003, 0x000000007fffff03),
    (0x042fffe0, 0xfedcba98fffffff7, 0x00000000fffffef7),
    // sqinch x0
    (0x0470f3e0, 0x0000000000000000, 0x0000000000000008),
    (0x0470f3e0, 0x7ffffffffffffff5, 0x7ffffffffffffffd),
    (0x0470f3e0, 0x8000000000000003, 0x800000000000000b),
    (0x0470f3e0, 0xfffffffffffffff7, 0xffffffffffffffff),
    // sqinch x0, w0
    (0x0460f3e0, 0x1234567800000002, 0x000000000000000a),
    (0x0460f3e0, 0x123456787ffffff5, 0x000000007ffffffd),
    (0x0460f3e0, 0x1234567880000003, 0xffffffff8000000b),
    (0x0460f3e0, 0xfedcba98fffffff7, 0xffffffffffffffff),
    // uqinch x0, pow2, mul #3
    (0x0472f400, 0x0000000000000000, 0x0000000000000018),
    (0x0472f400, 0x7ffffffffffffff5, 0x800000000000000d),
    (0x0472f400, 0x8000000000000003, 0x800000000000001b),
    (0x0472f400, 0xfffffffffffffff7, 0xffffffffffffffff),
    // uqinch w0, pow2, mul #3
    (0x0462f400, 0x1234567800000002, 0x000000000000001a),
    (0x0462f400, 0x123456787ffffff5, 0x000000008000000d),
    (0x0462f400, 0x1234567880000003, 0x000000008000001b),
    (0x0462f400, 0xfedcba98fffffff7, 0x00000000ffffffff),
    // sqdech x0, mul3
    (0x0470fbc0, 0x0000000000000000, 0xfffffffffffffffa),
    (0x0470fbc0, 0x7ffffffffffffff5, 0x7fffffffffffffef),
    (0x0470fbc0, 0x8000000000000003, 0x8000000000000000),
    (0x0470fbc0, 0xfffffffffffffff7, 0xfffffffffffffff1),
    // sqdech x0, w0, mul3
    (0x0460fbc0, 0x1234567800000002, 0xfffffffffffffffc),
    (0x0460fbc0, 0x123456787ffffff5, 0x000000007fffffef),
    (0x0460fbc0, 0x1234567880000003, 0xffffffff80000000),
    (0x0460fbc0, 0xfedcba98fffffff7, 0xfffffffffffffff1),
    // uqdech x0, all, mul #16
    (0x047fffe0, 0x0000000000000000, 0x0000000000000000),
    (0x047fffe0, 0x7ffffffffffffff5, 0x7fffffffffffff75),
    (0x047fffe0, 0x8000000000000003, 0x7fffffffffffff83),
    (0x047fffe0, 0xfffffffffffffff7, 0xffffffffffffff77),
    // uqdech w0, all, mul #16
    (0x046fffe0, 0x1234567800000002, 0x0000000000000000),
    (0x046fffe0, 0x123456787ffffff5, 0x000000007fffff75),
    (0x046fffe0, 0x1234567880000003, 0x000000007fffff83),
    (0x046fffe0, 0xfedcba98fffffff7, 0x00000000ffffff77),
    // sqincw x0
    (0x04b0f3e0, 0x0000000000000000, 0x0000000000000004),
    (0x04b0f3e0, 0x7ffffffffffffff5, 0x7ffffffffffffff9),
    (0x04b0f3e0, 0x8000000000000003, 0x8000000000000007),
    (0x04b0f3e0, 0xfffffffffffffff7, 0xfffffffffffffffb),
    // sqincw x0, w0
    (0x04a0f3e0, 0x1234567800000002, 0x0000000000000006),
    (0x04a0f3e0, 0x123456787ffffff5, 0x000000007ffffff9),
    (0x04a0f3e0, 0x1234567880000003, 0xffffffff80000007),
    (0x04a0f3e0, 0xfedcba98fffffff7, 0xfffffffffffffffb),
    // uqincw x0, pow2, mul #3
    (0x04b2f400, 0x0000000000000000, 0x000000000000000c),
    (0x04b2f400, 0x7ffffffffffffff5, 0x8000000000000001),
    (0x04b2f400, 0x8000000000000003, 0x800000000000000f),
    (0x04b2f400, 0xfffffffffffffff7, 0xffffffffffffffff),
    // uqincw w0, pow2, mul #3
    (0x04a2f400, 0x1234567800000002, 0x000000000000000e),
    (0x04a2f400, 0x123456787ffffff5, 0x0000000080000001),
    (0x04a2f400, 0x1234567880000003, 0x000000008000000f),
    (0x04a2f400, 0xfedcba98fffffff7, 0x00000000ffffffff),
    // sqdecw x0, mul3
    (0x04b0fbc0, 0x0000000000000000, 0xfffffffffffffffd),
    (0x04b0fbc0, 0x7ffffffffffffff5, 0x7ffffffffffffff2),
    (0x04b0fbc0, 0x8000000000000003, 0x8000000000000000),
    (0x04b0fbc0, 0xfffffffffffffff7, 0xfffffffffffffff4),
    // sqdecw x0, w0, mul3
    (0x04a0fbc0, 0x1234567800000002, 0xffffffffffffffff),
    (0x04a0fbc0, 0x123456787ffffff5, 0x000000007ffffff2),
    (0x04a0fbc0, 0x1234567880000003, 0xffffffff80000000),
    (0x04a0fbc0, 0xfedcba98fffffff7, 0xfffffffffffffff4),
    // uqdecw x0, all, mul #16
    (0x04bfffe0, 0x0000000000000000, 0x0000000000000000),
    (0x04bfffe0, 0x7ffffffffffffff5, 0x7fffffffffffffb5),
    (0x04bfffe0, 0x8000000000000003, 0x7fffffffffffffc3),
    (0x04bfffe0, 0xfffffffffffffff7, 0xffffffffffffffb7),
    // uqdecw w0, all, mul #16
    (0x04afffe0, 0x1234567800000002, 0x0000000000000000),
    (0x04afffe0, 0x123456787ffffff5, 0x000000007fffffb5),
    (0x04afffe0, 0x1234567880000003, 0x000000007fffffc3),
    (0x04afffe0, 0xfedcba98fffffff7, 0x00000000ffffffb7),
    // sqincd x0
    (0x04f0f3e0, 0x0000000000000000, 0x0000000000000002),
    (0x04f0f3e0, 0x7ffffffffffffff5, 0x7ffffffffffffff7),
    (0x04f0f3e0, 0x8000000000000003, 0x8000000000000005),
    (0x04f0f3e0, 0xfffffffffffffff7, 0xfffffffffffffff9),
    // sqincd x0, w0
    (0x04e0f3e0, 0x1234567800000002, 0x0000000000000004),
    (0x04e0f3e0, 0x123456787ffffff5, 0x000000007ffffff7),
    (0x04e0f3e0, 0x1234567880000003, 0xffffffff80000005),
    (0x04e0f3e0, 0xfedcba98fffffff7, 0xfffffffffffffff9),
    // uqincd x0, pow2, mul #3
    (0x04f2f400, 0x0000000000000000, 0x0000000000000006),
    (0x04f2f400, 0x7ffffffffffffff5, 0x7ffffffffffffffb),
    (0x04f2f400, 0x8000000000000003, 0x8000000000000009),
    (0x04f2f400, 0xfffffffffffffff7, 0xfffffffffffffffd),
    // uqincd w0, pow2, mul #3
    (0x04e2f400, 0x1234567800000002, 0x0000000000000008),
    (0x04e2f400, 0x123456787ffffff5, 0x000000007ffffffb),
    (0x04e2f400, 0x1234567880000003, 0x0000000080000009),
    (0x04e2f400, 0xfedcba98fffffff7, 0x00000000fffffffd),
    // sqdecd x0, mul3
    (0x04f0fbc0, 0x0000000000000000, 0x0000000000000000),
    (0x04f0fbc0, 0x7ffffffffffffff5, 0x7ffffffffffffff5),
    (0x04f0fbc0, 0x8000000000000003, 0x8000000000000003),
    (0x04f0fbc0, 0xfffffffffffffff7, 0xfffffffffffffff7),
    // sqdecd x0, w0, mul3
    (0x04e0fbc0, 0x1234567800000002, 0x0000000000000002),
    (0x04e0fbc0, 0x123456787ffffff5, 0x000000007ffffff5),
    (0x04e0fbc0, 0x1234567880000003, 0xffffffff80000003),
    (0x04e0fbc0, 0xfedcba98fffffff7, 0xfffffffffffffff7),
    // uqdecd x0, all, mul #16
    (0x04ffffe0, 0x0000000000000000, 0x0000000000000000),
    (0x04ffffe0, 0x7ffffffffffffff5, 0x7fffffffffffffd5),
    (0x04ffffe0, 0x8000000000000003, 0x7fffffffffffffe3),
    (0x04ffffe0, 0xfffffffffffffff7, 0xffffffffffffffd7),
    // uqdecd w0, all, mul #16
    (0x04efffe0, 0x1234567800000002, 0x0000000000000000),
    (0x04efffe0, 0x123456787ffffff5, 0x000000007fffffd5),
    (0x04efffe0, 0x1234567880000003, 0x000000007fffffe3),
    (0x04efffe0, 0xfedcba98fffffff7, 0x00000000ffffffd7),
];

#[test]
fn sve_element_count_vector_and_saturating_forms_match_qemu_on_all_tiers() {
    for &tier in tiers() {
        for &(word, before, after) in COUNT_VEC_ROWS {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| cpu.regs.v[0] = before);
            assert_eq!(cpu.regs.v[0], after, "{word:#010x} on {before:#034x}, tier {tier}");
        }
        for &(word, before, after) in COUNT_SAT_ROWS {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| cpu.regs.x[0] = before);
            assert_eq!(cpu.regs.x[0], after, "{word:#010x} on {before:#018x}, tier {tier}");
        }
    }
}

#[test]
fn sve_element_count_register_31_is_the_zero_register() {
    for &tier in tiers() {
        // uqdecd xzr; sqincb xzr, wzr: the result is discarded and SP keeps its value.
        let (cpu, _) = run_program(tier, &[0x04F0_FFFF, 0x0420_F3FF, SVC0], |cpu, _| cpu.regs.sp = 0x2000);
        assert_eq!(cpu.regs.sp, 0x2000, "tier {tier}");
        assert!(cpu.regs.x.iter().all(|&x| x == 0), "tier {tier}");
    }
}

#[test]
fn sve_element_count_decode_and_unimplemented_neighbours() {
    assert_eq!(
        decoder::decode(0x04FF_C122), // incd z2.d, vl16, mul #16
        Instruction::Sve(SveOp::CountVec {
            zdn: 2,
            esize: 3,
            pattern: 9,
            mul: 16,
            dec: false,
            saturate: None
        })
    );
    assert_eq!(
        decoder::decode(0x0460_CFE9), // uqdech z9.h
        Instruction::Sve(SveOp::CountVec {
            zdn: 9,
            esize: 1,
            pattern: 31,
            mul: 1,
            dec: true,
            saturate: Some(true)
        })
    );
    assert_eq!(
        decoder::decode(0x0463_F085), // sqinch x5, w5, vl4, mul #4
        Instruction::Sve(SveOp::CountSat {
            rdn: 5,
            esize: 1,
            pattern: 4,
            mul: 4,
            dec: false,
            unsigned: false,
            sf: false
        })
    );
    // Each of these is SIGILL under qemu-aarch64: `.B` vector forms, and the holes beside the allocated opcodes.
    for raw in [
        0x0420_C000u32,
        0x0420_C400,
        0x0420_CC00,
        0x0430_C000,
        0x0430_C800,
        0x0470_C800,
        0x04B0_CC00,
        0x04F0_CA00,
        0x0460_D000,
        0x0470_D000,
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, Zdn, Zm or Zn, Pg, result)` for predicated data processing on z0 with z1 under p0, recorded from
/// `qemu-aarch64` 8.2.2 at a 128-bit vector length.
fn check_data_rows(rows: &[(u32, u128, u128, u16, u128)]) {
    for &(word, z0, z1, p0, expected) in rows {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                cpu.regs.write_q(0, z0);
                cpu.regs.write_q(1, z1);
                cpu.regs.p[0] = p0;
            });
            assert_eq!(
                cpu.regs.read_q(0),
                expected,
                "tier {tier} word {word:08x} z0 {z0:032x} z1 {z1:032x} p0 {p0:04x}"
            );
        }
    }
}

#[rustfmt::skip]
const PRED_SHIFT_ROWS: &[(u32, u128, u128, u16, u128)] = &[
    // asr z0.b, p0/m, z0.b, z1.b
    (0x04108020, 0x80017ffffedc0123ff007f8081fe8081, 0x0001020307080910ff80040506010700, 0xffff, 0x80001fffffff0000ff0007fcfeffff81),
    // asr z0.h, p0/m, z0.h, z1.h
    (0x04508020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000f0010001180000007ffff, 0xffff, 0x80013fffffff0000ffff0000ff03ffff),
    // asr z0.s, p0/m, z0.s, z1.s
    (0x04908020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0xffff, 0xc000bfffffffffffffffffffffffffff),
    // asr z0.d, p0/m, z0.d, z1.d
    (0x04d08020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000000000003f0000000000000040, 0xffff, 0xffffffffffffffffffffffffffffffff),
    // asr z0.s, p0/m, z0.s, z1.s
    (0x04908020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0x0101, 0x80017fffffffffffff007f80ffffffff),
    // lsr z0.b, p0/m, z0.b, z1.b
    (0x04118020, 0x80017ffffedc0123ff007f8081fe8081, 0x0001020307080910ff80040506010700, 0xffff, 0x80001f1f0100000000000704027f0181),
    // lsr z0.h, p0/m, z0.h, z1.h
    (0x04518020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000f0010001180000007ffff, 0xffff, 0x80013fff000100000000000001030000),
    // lsr z0.s, p0/m, z0.s, z1.s
    (0x04918020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0xffff, 0x4000bfff000000010000000000000000),
    // lsr z0.d, p0/m, z0.d, z1.d
    (0x04d18020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000000000003f0000000000000040, 0xffff, 0x00000000000000010000000000000000),
    // lsr z0.s, p0/m, z0.s, z1.s
    (0x04918020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0x0101, 0x80017fff00000001ff007f8000000000),
    // lsl z0.b, p0/m, z0.b, z1.b
    (0x04138020, 0x80017ffffedc0123ff007f8081fe8081, 0x0001020307080910ff80040506010700, 0xffff, 0x8002fcf8000000000000f00040fc0081),
    // lsl z0.h, p0/m, z0.h, z1.h
    (0x04538020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000f0010001180000007ffff, 0xffff, 0x8001fffe0000000000000000ff000000),
    // lsl z0.s, p0/m, z0.s, z1.s
    (0x04938020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0xffff, 0x0002fffe800000000000000000000000),
    // lsl z0.d, p0/m, z0.d, z1.d
    (0x04d38020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000000000003f0000000000000040, 0xffff, 0x80000000000000000000000000000000),
    // lsl z0.s, p0/m, z0.s, z1.s
    (0x04938020, 0x80017ffffedc0123ff007f8081fe8081, 0x000000010000001f00000020ffffffff, 0x0101, 0x80017fff80000000ff007f8000000000),
    // asrr z0.b, p0/m, z0.b, z1.b
    (0x04148020, 0x0001020307080910ff80040506010700, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x80001fffffff0000ff0007fcfeffff81),
    // asrr z0.h, p0/m, z0.h, z1.h
    (0x04548020, 0x00000001000f0010001180000007ffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x80013fffffff0000ffff0000ff03ffff),
    // asrr z0.s, p0/m, z0.s, z1.s
    (0x04948020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0xc000bfffffffffffffffffffffffffff),
    // asrr z0.d, p0/m, z0.d, z1.d
    (0x04d48020, 0x000000000000003f0000000000000040, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0xffffffffffffffffffffffffffffffff),
    // asrr z0.s, p0/m, z0.s, z1.s
    (0x04948020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0101, 0x00000001ffffffff00000020ffffffff),
    // lsrr z0.b, p0/m, z0.b, z1.b
    (0x04158020, 0x0001020307080910ff80040506010700, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x80001f1f0100000000000704027f0181),
    // lsrr z0.h, p0/m, z0.h, z1.h
    (0x04558020, 0x00000001000f0010001180000007ffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x80013fff000100000000000001030000),
    // lsrr z0.s, p0/m, z0.s, z1.s
    (0x04958020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x4000bfff000000010000000000000000),
    // lsrr z0.d, p0/m, z0.d, z1.d
    (0x04d58020, 0x000000000000003f0000000000000040, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x00000000000000010000000000000000),
    // lsrr z0.s, p0/m, z0.s, z1.s
    (0x04958020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0101, 0x00000001000000010000002000000000),
    // lslr z0.b, p0/m, z0.b, z1.b
    (0x04178020, 0x0001020307080910ff80040506010700, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x8002fcf8000000000000f00040fc0081),
    // lslr z0.h, p0/m, z0.h, z1.h
    (0x04578020, 0x00000001000f0010001180000007ffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x8001fffe0000000000000000ff000000),
    // lslr z0.s, p0/m, z0.s, z1.s
    (0x04978020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x0002fffe800000000000000000000000),
    // lslr z0.d, p0/m, z0.d, z1.d
    (0x04d78020, 0x000000000000003f0000000000000040, 0x80017ffffedc0123ff007f8081fe8081, 0xffff, 0x80000000000000000000000000000000),
    // lslr z0.s, p0/m, z0.s, z1.s
    (0x04978020, 0x000000010000001f00000020ffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0101, 0x00000001800000000000002000000000),
    // asr z0.b, p0/m, z0.b, z1.d
    (0x04188020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0xf0000ffffffb0004ff0000ffffffffff),
    // asr z0.b, p0/m, z0.b, z1.d
    (0x04188020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0xff0100ffffff0023ff000080ffffffff),
    // asr z0.h, p0/m, z0.h, z1.d
    (0x04588020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0xf0000fffffdb0024ffff0000ffffffff),
    // asr z0.h, p0/m, z0.h, z1.d
    (0x04588020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x80010000ffff0123ffff7f80ffc0ffc0),
    // asr z0.s, p0/m, z0.s, z1.d
    (0x04988020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0xf0002fffffdb8024ffffffffffffffff),
    // asr z0.s, p0/m, z0.s, z1.d
    (0x04988020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0xfffffffffedc0123ff007f80ffc0ff40),
    // lsr z0.b, p0/m, z0.b, z1.d
    (0x04198020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x10000f1f1f1b00040000000000000000),
    // lsr z0.b, p0/m, z0.b, z1.d
    (0x04198020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x00010000000000230000008000000000),
    // lsr z0.h, p0/m, z0.h, z1.d
    (0x04598020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x10000fff1fdb00240000000000000000),
    // lsr z0.h, p0/m, z0.h, z1.d
    (0x04598020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x8001000000000123007f7f8000400040),
    // lsr z0.s, p0/m, z0.s, z1.d
    (0x04998020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x10002fff1fdb80240000000100000001),
    // lsr z0.s, p0/m, z0.s, z1.d
    (0x04998020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x00000000fedc0123ff007f800040ff40),
    // lsl z0.b, p0/m, z0.b, z1.d
    (0x041b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x0008f8f8f0e008180000000000000000),
    // lsl z0.b, p0/m, z0.b, z1.d
    (0x041b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x00010000000000230000008000000000),
    // lsl z0.h, p0/m, z0.h, z1.d
    (0x045b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x0008fff8f6e009180000000000000000),
    // lsl z0.h, p0/m, z0.h, z1.d
    (0x045b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x800100000000012300007f80fc000200),
    // lsl z0.s, p0/m, z0.s, z1.d
    (0x049b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x0000000000000003000000000000001f, 0xffff, 0x000bfff8f6e009180000000080000000),
    // lsl z0.s, p0/m, z0.s, z1.d
    (0x049b8020, 0x80017ffffedc0123ff007f8081fe8081, 0x00000001000000000000000000000009, 0xbeef, 0x00000000fedc0123ff007f80fd010200),
];

#[test]
fn sve_predicated_shifts_by_vector_match_qemu_on_all_tiers() {
    check_data_rows(PRED_SHIFT_ROWS);
}

#[test]
fn sve_predicated_shifts_by_vector_unallocated_forms_stay_unimplemented() {
    for raw in [
        0x0492_8020u32, // opc 010
        0x0496_8020,    // opc 110
        0x04D8_8020,    // wide ASR with .D lanes
        0x049C_8020,    // a reversed wide form
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

#[rustfmt::skip]
const PRED_DIVIDE_ROWS: &[(u32, u128, u128, u16, u128)] = &[
    // sdiv z0.s, p0/m, z0.s, z1.s
    (0x04940020, 0x800000000000000780000000fffffff9, 0xffffffff000000020000000000000003, 0xffff, 0x800000000000000300000000fffffffe),
    // sdiv z0.s, p0/m, z0.s, z1.s
    (0x04940020, 0x8000000000000000ffffffffffffffff, 0xffffffffffffffff0000000000000000, 0xffff, 0x80000000000000000000000000000000),
    // sdiv z0.s, p0/m, z0.s, z1.s
    (0x04940020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0x0111, 0x80017fff00000000000000003f00bfbf),
    // sdiv z0.d, p0/m, z0.d, z1.d
    (0x04d40020, 0x800000000000000780000000fffffff9, 0xffffffff000000020000000000000003, 0xffff, 0x0000000080000000d5555555aaaaaaa9),
    // sdiv z0.d, p0/m, z0.d, z1.d
    (0x04d40020, 0x8000000000000000ffffffffffffffff, 0xffffffffffffffff0000000000000000, 0xffff, 0x80000000000000000000000000000000),
    // sdiv z0.d, p0/m, z0.d, z1.d
    (0x04d40020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0x0111, 0xffffffffffffffff0000000000000000),
    // udiv z0.s, p0/m, z0.s, z1.s
    (0x04950020, 0x800000000000000780000000fffffff9, 0xffffffff000000020000000000000003, 0xffff, 0x00000000000000030000000055555553),
    // udiv z0.s, p0/m, z0.s, z1.s
    (0x04950020, 0x8000000000000000ffffffffffffffff, 0xffffffffffffffff0000000000000000, 0xffff, 0x00000000000000000000000000000000),
    // udiv z0.s, p0/m, z0.s, z1.s
    (0x04950020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0x0111, 0x80017fff0000000d0000000100000000),
    // udiv z0.d, p0/m, z0.d, z1.d
    (0x04d50020, 0x800000000000000780000000fffffff9, 0xffffffff000000020000000000000003, 0xffff, 0x00000000000000002aaaaaaafffffffd),
    // udiv z0.d, p0/m, z0.d, z1.d
    (0x04d50020, 0x8000000000000000ffffffffffffffff, 0xffffffffffffffff0000000000000000, 0xffff, 0x00000000000000000000000000000000),
    // udiv z0.d, p0/m, z0.d, z1.d
    (0x04d50020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0x0111, 0x00000000000000010000000000000001),
    // sdivr z0.s, p0/m, z0.s, z1.s
    (0x04960020, 0xffffffff000000020000000000000003, 0x800000000000000780000000fffffff9, 0xffff, 0x800000000000000300000000fffffffe),
    // sdivr z0.s, p0/m, z0.s, z1.s
    (0x04960020, 0xffffffffffffffff0000000000000000, 0x8000000000000000ffffffffffffffff, 0xffff, 0x80000000000000000000000000000000),
    // sdivr z0.s, p0/m, z0.s, z1.s
    (0x04960020, 0x7f80ff001234567880000000fffffffe, 0x80017ffffedc0123ff007f8081fe8081, 0x0111, 0x7f80ff0000000000000000003f00bfbf),
    // sdivr z0.d, p0/m, z0.d, z1.d
    (0x04d60020, 0xffffffff000000020000000000000003, 0x800000000000000780000000fffffff9, 0xffff, 0x0000000080000000d5555555aaaaaaa9),
    // sdivr z0.d, p0/m, z0.d, z1.d
    (0x04d60020, 0xffffffffffffffff0000000000000000, 0x8000000000000000ffffffffffffffff, 0xffff, 0x80000000000000000000000000000000),
    // sdivr z0.d, p0/m, z0.d, z1.d
    (0x04d60020, 0x7f80ff001234567880000000fffffffe, 0x80017ffffedc0123ff007f8081fe8081, 0x0111, 0xffffffffffffffff0000000000000000),
    // udivr z0.s, p0/m, z0.s, z1.s
    (0x04970020, 0xffffffff000000020000000000000003, 0x800000000000000780000000fffffff9, 0xffff, 0x00000000000000030000000055555553),
    // udivr z0.s, p0/m, z0.s, z1.s
    (0x04970020, 0xffffffffffffffff0000000000000000, 0x8000000000000000ffffffffffffffff, 0xffff, 0x00000000000000000000000000000000),
    // udivr z0.s, p0/m, z0.s, z1.s
    (0x04970020, 0x7f80ff001234567880000000fffffffe, 0x80017ffffedc0123ff007f8081fe8081, 0x0111, 0x7f80ff000000000d0000000100000000),
    // udivr z0.d, p0/m, z0.d, z1.d
    (0x04d70020, 0xffffffff000000020000000000000003, 0x800000000000000780000000fffffff9, 0xffff, 0x00000000000000002aaaaaaafffffffd),
    // udivr z0.d, p0/m, z0.d, z1.d
    (0x04d70020, 0xffffffffffffffff0000000000000000, 0x8000000000000000ffffffffffffffff, 0xffff, 0x00000000000000000000000000000000),
    // udivr z0.d, p0/m, z0.d, z1.d
    (0x04d70020, 0x7f80ff001234567880000000fffffffe, 0x80017ffffedc0123ff007f8081fe8081, 0x0111, 0x00000000000000010000000000000001),
    // subr z0.b, p0/m, z0.b, z1.b
    (0x04030020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f800114585555810081807e017f7d),
    // subr z0.b, p0/m, z0.b, z1.b
    (0x04030020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc0123ffff8081ffffff82),
    // subr z0.h, p0/m, z0.h, z1.h
    (0x04430020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f7f0113585555810080807e017f7d),
    // subr z0.h, p0/m, z0.h, z1.h
    (0x04430020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc0123ffff7f8181ff8082),
    // subr z0.s, p0/m, z0.s, z1.s
    (0x04830020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f7f011358555580ff80807e017f7d),
    // subr z0.s, p0/m, z0.s, z1.s
    (0x04830020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc0123ff007f8181fe8082),
    // subr z0.d, p0/m, z0.d, z1.d
    (0x04c30020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f7f001358555580ff80807e017f7d),
    // subr z0.d, p0/m, z0.d, z1.d
    (0x04c30020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x00017ffffedc0123ff007f8081fe8082),
    // sabd z0.b, p0/m, z0.b, z1.b
    (0x040c0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff818001145855557f007f807e017f7d),
    // sabd z0.b, p0/m, z0.b, z1.b
    (0x040c0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000002240123ffff807fff01ff7e),
    // sabd z0.h, p0/m, z0.h, z1.h
    (0x044c0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f80ff135855557f007f807e017f7d),
    // sabd z0.h, p0/m, z0.h, z1.h
    (0x044c0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000001240123ffff7f817e017f7e),
    // sabd z0.s, p0/m, z0.s, z1.s
    (0x048c0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f7f01135855557f007f807e017f7d),
    // sabd z0.s, p0/m, z0.s, z1.s
    (0x048c0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x800000000123fedd00ff807f7e017f7e),
    // sabd z0.d, p0/m, z0.d, z1.d
    (0x04cc0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xff7f7f00135855557f007f7f81fe8083),
    // sabd z0.d, p0/m, z0.d, z1.d
    (0x04cc0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x00017ffffedc012300ff807f7e017f7e),
    // uabd z0.b, p0/m, z0.b, z1.b
    (0x040d0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x017f80ffeca855557f007f807e017f7d),
    // uabd z0.b, p0/m, z0.b, z1.b
    (0x040d0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc0123ffff807fff01ff7e),
    // uabd z0.h, p0/m, z0.h, z1.h
    (0x044d0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00817f01eca855557f007f807e017f7d),
    // uabd z0.h, p0/m, z0.h, z1.h
    (0x044d0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc0123ffff807f7e017f7e),
    // uabd z0.s, p0/m, z0.s, z1.s
    (0x048d0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x008080ffeca7aaab7f007f807e017f7d),
    // uabd z0.s, p0/m, z0.s, z1.s
    (0x048d0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000fedc012300ff807f7e017f7e),
    // uabd z0.d, p0/m, z0.d, z1.d
    (0x04cd0020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x008080ffeca7aaab7f007f7f81fe8083),
    // uabd z0.d, p0/m, z0.d, z1.d
    (0x04cd0020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x00017ffffedc012300ff807f7e017f7e),
    // smulh z0.b, p0/m, z0.b, z1.b
    (0x04120020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xc0ffff00fff800100000000000000000),
    // smulh z0.b, p0/m, z0.b, z1.b
    (0x04120020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000000000000ffffff00ff00ff00),
    // smulh z0.h, p0/m, z0.h, z1.h
    (0x04520020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xc040ff80ffeb00620080000000000000),
    // smulh z0.h, p0/m, z0.h, z1.h
    (0x04520020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000000000000ffffffff00000000),
    // smulh z0.s, p0/m, z0.s, z1.s
    (0x04920020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xc0403fc0ffeb3c62007fc04000000000),
    // smulh z0.s, p0/m, z0.s, z1.s
    (0x04920020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x80000000000000000000000000000000),
    // smulh z0.d, p0/m, z0.d, z1.d
    (0x04d20020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0xc0403fc174d48180007fc03fbe013f40),
    // smulh z0.d, p0/m, z0.d, z1.d
    (0x04d20020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x3fff40000091ff6e0000000000000000),
    // umulh z0.b, p0/m, z0.b, z1.b
    (0x04130020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x3f007e00112c00107f00000080fd7f7f),
    // umulh z0.b, p0/m, z0.b, z1.b
    (0x04130020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000000000000ffff7e7ffffdff80),
    // umulh z0.h, p0/m, z0.h, z1.h
    (0x04530020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x3fc07f7f121f00627f80000081fd807f),
    // umulh z0.h, p0/m, z0.h, z1.h
    (0x04530020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000000000000ffff7f7f81fd8080),
    // umulh z0.s, p0/m, z0.s, z1.s
    (0x04930020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x3fc13ec0121f92da7f803fc081fe807f),
    // umulh z0.s, p0/m, z0.s, z1.s
    (0x04930020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x8000000000000000ff007f7f81fe8080),
    // umulh z0.d, p0/m, z0.d, z1.d
    (0x04d30020, 0x80017ffffedc0123ff007f8081fe8081, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x3fc13ec18708d7f87f803fc13fffbfbf),
    // umulh z0.d, p0/m, z0.d, z1.d
    (0x04d30020, 0x8000000000000000ffffffffffffffff, 0x80017ffffedc0123ff007f8081fe8081, 0x0f35, 0x4000bfffff6e0091ff007f8081fe8080),
];

#[test]
fn sve_predicated_divide_and_multiply_high_match_qemu_on_all_tiers() {
    check_data_rows(PRED_DIVIDE_ROWS);
}

#[test]
fn sve_predicated_byte_and_halfword_divides_stay_unimplemented() {
    for raw in [
        0x0414_0020u32, // SDIV .B
        0x0455_0020,    // UDIV .H
        0x0416_0020,    // SDIVR .B
        0x0457_0020,    // UDIVR .H
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// The bytes the load tables were recorded with, over the data page at 0x2000.
fn fill_data_page(mem: &mut Memory) {
    for b in 0..4096u64 {
        mem.write_u8(0x2000 + b, ((b * 167 + 13) ^ (b >> 6)) as u8).unwrap();
    }
}

/// Runs one load or store with an unmapped base and reports whether it faulted.
fn faults_at_unmapped_base(word: u32, p0: u16) -> bool {
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    mem.write_u32(0x1000, word).unwrap();
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x1000;
    cpu.regs.write_x(0, 0x9_0000);
    cpu.regs.p[0] = p0;
    cpu.step(&mut mem).is_err()
}

/// The z0 to z3 that the multi-register tables store.
const STRUCT_SOURCE: [u128; 4] = [
    0x0f0e0d0c_0b0a0908_07060504_03020100,
    0x1f1e1d1c_1b1a1918_17161514_13121110,
    0x2f2e2d2c_2b2a2928_27262524_23222120,
    0x3f3e3d3c_3b3a3938_37363534_33323130,
];

/// `(word, x0 offset into the data page, x1, p0, z0 to z3)`, recorded like the other load table.
#[rustfmt::skip]
const STRUCT_LOAD_ROWS: &[(u32, u64, u64, u16, [u128; 4])] = &[
    // ld2b {z0.b, z1.b}, p0/z, [x0]
    (0xa420e000, 1027, 0x0, 0xffff, [0x8456e8ba4c1ed06234c6982afc8e4012, 0x2bfd8f4113a57709db6d3ff18355e7b9, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2b {z0.b, z1.b}, p0/z, [x0, #2, mul vl]
    (0xa421e000, 1027, 0x0, 0x1d3b, [0x0000009a2cfe00420000780adc0020f2, 0x00000021f38500e900001fd16300c799, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2b {z0.b, z1.b}, p0/z, [x0, #-4, mul vl]
    (0xa42ee000, 1027, 0x0, 0xffff, [0xdb8937e593410fbd6b19c77523d19f4d, 0x7422d09e4cfaa85604b2602edc8a38e6, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2b {z0.b, z1.b}, p0/z, [x0, x1]
    (0xa421c000, 1025, 0x5, 0xffff, [0x992bfd8f4113a57709db6d3ff18355e7, 0x20f28456e8ba4c1ed06234c6982afc8e, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2b {z0.b, z1.b}, p0/z, [x0, x1]
    (0xa421c000, 1025, 0xfffffffffffffff9, 0x8421, [0xa5000000003f00000000b9000000002c, 0x4c00000000c6000000004000000000c5, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2h {z0.h, z1.h}, p0/z, [x0]
    (0xa4a0e000, 1027, 0x0, 0xffff, [0xfd5641baa51e09626dc6f12a558eb912, 0x2b848fe8134c77d0db343f9883fce740, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2h {z0.h, z1.h}, p0/z, [x0, #2, mul vl]
    (0xa4a1e000, 1027, 0x0, 0x1d3b, [0x0000219a85fee9420000d10a000099f2, 0x00006fc8f32c57b000001f780000c720, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2h {z0.h, z1.h}, p0/z, [x0, #-4, mul vl]
    (0xa4aee000, 1027, 0x0, 0xffff, [0x22899ee5fa4156bdb2192e758ad1e64d, 0x74dbd0374c93a80f046b60c7dc23389f, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2h {z0.h, z1.h}, p0/z, [x0, x1, lsl #1]
    (0xa4a1c000, 1025, 0x5, 0xffff, [0x356e99f2fd5641baa51e09626dc6f12a, 0x63dcc7202b848fe8134c77d0db343f98, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2h {z0.h, z1.h}, p0/z, [x0, x1, lsl #1]
    (0xa4a1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x00000000558e0000000000000000369d, 0x0000000083fc000000000000000088ef, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2w {z0.s, z1.s}, p0/z, [x0]
    (0xa520e000, 1027, 0x0, 0xffff, [0x8fe841ba77d009623f98f12ae740b912, 0x2b84fd56134ca51edb346dc683fc558e, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2w {z0.s, z1.s}, p0/z, [x0, #2, mul vl]
    (0xa521e000, 1027, 0x0, 0x1d3b, [0x6fc8219a57b0e9421f78d10ac72099f2, 0x0a65dc36f32c85febb144da663dc356e, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2w {z0.s, z1.s}, p0/z, [x0, #-4, mul vl]
    (0xa52ee000, 1027, 0x0, 0xffff, [0xd0379ee5a80f56bd60c72e75389fe64d, 0x74db22894c93fa41046bb219dc238ad1, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2w {z0.s, z1.s}, p0/z, [x0, x1, lsl #2]
    (0xa521c000, 1025, 0x5, 0xffff, [0x4da61f78356ec720fd568fe8a51e77d0, 0xe942bb14d10a63dc99f22b8441ba134c, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2w {z0.s, z1.s}, p0/z, [x0, x1, lsl #2]
    (0xa521c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000000000006ab1187f, 0x0000000000000000000000000e55bc03, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2d {z0.d, z1.d}, p0/z, [x0]
    (0xa5a0e000, 1027, 0x0, 0xffff, [0x134ca51e77d0096283fc558ee740b912, 0x2b84fd568fe841badb346dc63f98f12a, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2d {z0.d, z1.d}, p0/z, [x0, #2, mul vl]
    (0xa5a1e000, 1027, 0x0, 0x1d3b, [0xf32c85fe57b0e94263dc356ec72099f2, 0x0a65dc366fc8219abb144da61f78d10a, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2d {z0.d, z1.d}, p0/z, [x0, #-4, mul vl]
    (0xa5aee000, 1027, 0x0, 0xffff, [0x4c93fa41a80f56bddc238ad1389fe64d, 0x74db2289d0379ee5046bb21960c72e75, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2d {z0.d, z1.d}, p0/z, [x0, x1, lsl #3]
    (0xa5a1c000, 1025, 0x5, 0xffff, [0xdc366fc8219af32c4da61f78d10a63dc, 0x144fa60178d30a6585fe57b0e942bb14, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld2d {z0.d, z1.d}, p0/z, [x0, x1, lsl #3]
    (0xa5a1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000b21960c72e75dc23, 0x0000000000000000fa41a80f56bd046b, 0x00000000000000000000000000000003, 0x00000000000000000000000000000004]),
    // ld3b {z0.b, z1.b, z2.b}, p0/z, [x0]
    (0xa440e000, 1027, 0x0, 0xffff, [0x4d78636e99848fbaa5d0dbc6f1fce712, 0x141f0a35202b56414c77626d98838eb9, 0xbba6d1dcc7f2fde8131e09343f2a5540, 0x00000000000000000000000000000004]),
    // ld3b {z0.b, z1.b, z2.b}, p0/z, [x0, #3, mul vl]
    (0xa441e000, 1027, 0x0, 0x1d3b, [0x000000dfc8f500eb00000a3621005742, 0x00000064919a00b00000d3dcc800fee9, 0x0000000d36230059000078656f0085b0, 0x00000000000000000000000000000004]),
    // ld3b {z0.b, z1.b, z2.b}, p0/z, [x0, #-6, mul vl]
    (0xa44ee000, 1027, 0x0, 0xffff, [0xb2c7dcd1e6fbf1041b2e25384f42596c, 0x6b60758a9f94a8bfb2c9dcd3e6fdf007, 0x04192e23384d42566d60778a8194abbe, 0x00000000000000000000000000000004]),
    // ld3b {z0.b, z1.b, z2.b}, p0/z, [x0, x1]
    (0xa441c000, 1025, 0x5, 0xffff, [0x424d78636e99848fbaa5d0dbc6f1fce7, 0xe9141f0a35202b56414c77626d98838e, 0xb0bba6d1dcc7f2fde8131e09343f2a55, 0x00000000000000000000000000000004]),
    // ld3b {z0.b, z1.b, z2.b}, p0/z, [x0, x1]
    (0xa441c000, 1025, 0xfffffffffffffff9, 0x8421, [0x6e00000000a500000000fc000000002c, 0x35000000004c000000008300000000c5, 0xdc0000000013000000002a000000007e, 0x00000000000000000000000000000004]),
    // ld3h {z0.h, z1.h, z2.h}, p0/z, [x0]
    (0xa4c0e000, 1027, 0x0, 0xffff, [0x1f78356e2b8441ba77d06dc683fcb912, 0x4da663dc99f28fe8a51edb34f12ae740, 0xbb14d10ac720fd56134c09623f98558e, 0x00000000000000000000000000000004]),
    // ld3h {z0.h, z1.h, z2.h}, p0/z, [x0, #3, mul vl]
    (0xa4c1e000, 1027, 0x0, 0x1d3b, [0x000064df9af5b0eb0000dc360000e942, 0x0000d20dc823fe5900000a65000057b0, 0x0000007b36912c87000078d3000085fe, 0x00000000000000000000000000000004]),
    // ld3h {z0.h, z1.h, z2.h}, p0/z, [x0, #-6, mul vl]
    (0xa4cee000, 1027, 0x0, 0xffff, [0x60c78ad194fbbf04c92ed338fd42076c, 0xb219dc23e64df1561b60258a4f9459be, 0x046b2e75389f42a86db277dc81e6abf0, 0x00000000000000000000000000000004]),
    // ld3h {z0.h, z1.h, z2.h}, p0/z, [x0, x1, lsl #1]
    (0xa4c1c000, 1025, 0x5, 0xffff, [0x57b04da663dc99f28fe8a51edb34f12a, 0x85febb14d10ac720fd56134c09623f98, 0xf32ce9421f78356e2b8441ba77d06dc6, 0x00000000000000000000000000000004]),
    // ld3h {z0.h, z1.h, z2.h}, p0/z, [x0, x1, lsl #1]
    (0xa4c1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x00000000db340000000000000000369d, 0x000000000962000000000000000088ef, 0x0000000077d00000000000000000da21, 0x00000000000000000000000000000004]),
    // ld3w {z0.s, z1.s, z2.s}, p0/z, [x0]
    (0xa540e000, 1027, 0x0, 0xffff, [0x63dc356e8fe841badb346dc6e740b912, 0x1f78d10a2b84fd5677d0096283fc558e, 0xbb144da6c72099f2134ca51e3f98f12a, 0x00000000000000000000000000000004]),
    // ld3w {z0.s, z1.s, z2.s}, p0/z, [x0, #3, mul vl]
    (0xa541e000, 1027, 0x0, 0x1d3b, [0xd20d64dffe59b0eb0a65dc3657b0e942, 0x4ea9007b9af52c87a60178d3f32c85fe, 0xea45bc173691c82342bd144f6fc8219a, 0x00000000000000000000000000000004]),
    // ld3w {z0.s, z1.s, z2.s}, p0/z, [x0, #-6, mul vl]
    (0xa54ee000, 1027, 0x0, 0xffff, [0xdc238ad1f156bf04258ad33859be076c, 0x60c72e7594fb42a8c92e77dcfd42abf0, 0x046bb219389fe64d6db21b6081e64f94, 0x00000000000000000000000000000004]),
    // ld3w {z0.s, z1.s, z2.s}, p0/z, [x0, x1, lsl #2]
    (0xa541c000, 1025, 0x5, 0xffff, [0x219af32c4da61f7899f22b84a51e77d0, 0xdc366fc8e942bb14356ec72041ba134c, 0x78d30a6585fe57b0d10a63dcfd568fe8, 0x00000000000000000000000000000004]),
    // ld3w {z0.s, z1.s, z2.s}, p0/z, [x0, x1, lsl #2]
    (0xa541c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000000000006ab1187f, 0x0000000000000000000000000e55bc03, 0x00000000000000000000000092f940a7, 0x00000000000000000000000000000004]),
    // ld3d {z0.d, z1.d, z2.d}, p0/z, [x0]
    (0xa5c0e000, 1027, 0x0, 0xffff, [0x2b84fd568fe841ba83fc558ee740b912, 0x63dc356ec72099f2db346dc63f98f12a, 0xbb144da61f78d10a134ca51e77d00962, 0x00000000000000000000000000000004]),
    // ld3d {z0.d, z1.d, z2.d}, p0/z, [x0, #3, mul vl]
    (0xa5c1e000, 1027, 0x0, 0x1d3b, [0x9af52c87fe59b0ebf32c85fe57b0e942, 0xd20d64df3691c8230a65dc366fc8219a, 0xea45bc174ea9007b42bd144fa60178d3, 0x00000000000000000000000000000004]),
    // ld3d {z0.d, z1.d, z2.d}, p0/z, [x0, #-6, mul vl]
    (0xa5cee000, 1027, 0x0, 0xffff, [0x94fb42a8f156bf04fd42abf059be076c, 0xdc238ad1389fe64d258ad33881e64f94, 0x046bb21960c72e756db21b60c92e77dc, 0x00000000000000000000000000000004]),
    // ld3d {z0.d, z1.d, z2.d}, p0/z, [x0, x1, lsl #3]
    (0xa5c1c000, 1025, 0x5, 0xffff, [0x144fa60178d30a654da61f78d10a63dc, 0x2c87fe59b0eb42bd85fe57b0e942bb14, 0x64df3691c8239af5dc366fc8219af32c, 0x00000000000000000000000000000004]),
    // ld3d {z0.d, z1.d, z2.d}, p0/z, [x0, x1, lsl #3]
    (0xa5c1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000b21960c72e75dc23, 0x0000000000000000fa41a80f56bd046b, 0x00000000000000002289d0379ee54c93, 0x00000000000000000000000000000004]),
    // ld4b {z0.b, z1.b, z2.b, z3.b}, p0/z, [x0]
    (0xa460e000, 1027, 0x0, 0xffff, [0x369afe42a60a6ef256ba1e62c62a8e12, 0xdc2185e94dd13599fd41a5096df155b9, 0x65c82cb01478dc2084e84cd03498fc40, 0x0a6ff357bb1f63c72b8f1377db3f83e7]),
    // ld4b {z0.b, z1.b, z2.b, z3.b}, p0/z, [x0, #4, mul vl]
    (0xa461e000, 1027, 0x0, 0x1d3b, [0x0000000367cb00b30000df2387004fd3, 0x000000a80c900058000064c82c001478, 0x00000071d53900e100000d91f500bd01, 0x000000167ade00860000d2369a0042a6]),
    // ld4b {z0.b, z1.b, z2.b, z3.b}, p0/z, [x0, #-8, mul vl]
    (0xa46ee000, 1027, 0x0, 0xffff, [0xa80460dc3894f06cc82480fc58b4108c, 0x42bf1b77d34fab0763df3b97f36fcb27, 0xfb56b22e8ae642be1a76d24eaa0662de, 0x94f16dc92581fd59b5118de945a11d79]),
    // ld4b {z0.b, z1.b, z2.b, z3.b}, p0/z, [x0, x1]
    (0xa461c000, 1025, 0x5, 0xffff, [0x0a6ff357bb1f63c72b8f1377db3f83e7, 0xd3369afe42a60a6ef256ba1e62c62a8e, 0x78dc2185e94dd13599fd41a5096df155, 0x0165c82cb01478dc2084e84cd03498fc]),
    // ld4b {z0.b, z1.b, z2.b, z3.b}, p0/z, [x0, x1]
    (0xa461c000, 1025, 0xfffffffffffffff9, 0x8421, [0x57000000002b000000003f000000002c, 0xfe00000000f200000000c600000000c5, 0x850000000099000000006d000000007e, 0x2c000000002000000000340000000017]),
    // ld4h {z0.h, z1.h, z2.h, z3.h}, p0/z, [x0]
    (0xa4e0e000, 1027, 0x0, 0xffff, [0x219ae942d10a99f241ba0962f12ab912, 0x6fc857b01f78c7208fe877d03f98e740, 0xdc3685fe4da6356efd56a51e6dc6558e, 0x0a65f32cbb1463dc2b84134cdb3483fc]),
    // ld4h {z0.h, z1.h, z2.h, z3.h}, p0/z, [x0, #4, mul vl]
    (0xa4e1e000, 1027, 0x0, 0x1d3b, [0x0000a80390cb58b30000c823000078d3, 0x00001671de3986e1000036910000a601, 0x000044bf0c67f42f000064df0000144f, 0x0000b2ed7ad5229d0000d20d000042bd]),
    // ld4h {z0.h, z1.h, z2.h, z3.h}, p0/z, [x0, #-8, mul vl]
    (0xa4eee000, 1027, 0x0, 0xffff, [0xbf0477dc4f94076cdf2497fc6fb4278c, 0xf156c92e81e659be1176e94ea10679de, 0x42a81b60d338abf063c83b80f358cb10, 0x94fb6db2258afd42b51a8dd245aa1d62]),
    // ld4h {z0.h, z1.h, z2.h, z3.h}, p0/z, [x0, x1, lsl #1]
    (0xa4e1c000, 1025, 0x5, 0xffff, [0x78d3219ae942d10a99f241ba0962f12a, 0xa6016fc857b01f78c7208fe877d03f98, 0x144fdc3685fe4da6356efd56a51e6dc6, 0x42bd0a65f32cbb1463dc2b84134cdb34]),
    // ld4h {z0.h, z1.h, z2.h, z3.h}, p0/z, [x0, x1, lsl #1]
    (0xa4e1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000041ba0000000000000000369d, 0x000000008fe8000000000000000088ef, 0x00000000fd560000000000000000da21, 0x000000002b8400000000000000002c73]),
    // ld4w {z0.s, z1.s, z2.s, z3.s}, p0/z, [x0]
    (0xa560e000, 1027, 0x0, 0xffff, [0x57b0e942c72099f277d00962e740b912, 0xf32c85fe63dc356e134ca51e83fc558e, 0x6fc8219a1f78d10a8fe841ba3f98f12a, 0x0a65dc36bb144da62b84fd56db346dc6]),
    // ld4w {z0.s, z1.s, z2.s, z3.s}, p0/z, [x0, #4, mul vl]
    (0xa561e000, 1027, 0x0, 0x1d3b, [0x1671a80386e158b33691c823a60178d3, 0xb2ed44bf229df42fd20d64df42bd144f, 0x2e89e05bde3990cb4ea9007bfe59b0eb, 0xc9269ff77ad50c67ea45bc179af52c87]),
    // ld4w {z0.s, z1.s, z2.s, z3.s}, p0/z, [x0, #-8, mul vl]
    (0xa56ee000, 1027, 0x0, 0xffff, [0xc92e77dc59be076ce94e97fc79de278c, 0x6db21b60fd42abf08dd23b801d62cb10, 0xf156bf0481e64f941176df24a1066fb4, 0x94fb42a8258ad338b51a63c845aaf358]),
    // ld4w {z0.s, z1.s, z2.s, z3.s}, p0/z, [x0, x1, lsl #2]
    (0xa561c000, 1025, 0x5, 0xffff, [0x144fa60185fe57b0356ec720a51e77d0, 0xb0eb42bd219af32cd10a63dc41ba134c, 0x2c87fe59dc366fc84da61f78fd568fe8, 0xc8239af578d30a65e942bb1499f22b84]),
    // ld4w {z0.s, z1.s, z2.s, z3.s}, p0/z, [x0, x1, lsl #2]
    (0xa561c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000000000006ab1187f, 0x0000000000000000000000000e55bc03, 0x00000000000000000000000092f940a7, 0x000000000000000000000000369de44b]),
    // ld4d {z0.d, z1.d, z2.d, z3.d}, p0/z, [x0]
    (0xa5e0e000, 1027, 0x0, 0xffff, [0x63dc356ec72099f283fc558ee740b912, 0xbb144da61f78d10adb346dc63f98f12a, 0xf32c85fe57b0e942134ca51e77d00962, 0x0a65dc366fc8219a2b84fd568fe841ba]),
    // ld4d {z0.d, z1.d, z2.d, z3.d}, p0/z, [x0, #4, mul vl]
    (0xa5e1e000, 1027, 0x0, 0x1d3b, [0x229df42f86e158b342bd144fa60178d3, 0x7ad50c67de3990cb9af52c87fe59b0eb, 0xb2ed44bf1671a803d20d64df3691c823, 0xc9269ff72e89e05bea45bc174ea9007b]),
    // ld4d {z0.d, z1.d, z2.d, z3.d}, p0/z, [x0, #-8, mul vl]
    (0xa5eee000, 1027, 0x0, 0xffff, [0xfd42abf059be076c1d62cb1079de278c, 0x258ad33881e64f9445aaf358a1066fb4, 0x6db21b60c92e77dc8dd23b80e94e97fc, 0x94fb42a8f156bf04b51a63c81176df24]),
    // ld4d {z0.d, z1.d, z2.d, z3.d}, p0/z, [x0, x1, lsl #3]
    (0xa5e1c000, 1025, 0x5, 0xffff, [0x2c87fe59b0eb42bd4da61f78d10a63dc, 0x64df3691c8239af585fe57b0e942bb14, 0xbc174ea9007bd20ddc366fc8219af32c, 0xf42f86e158b3ea45144fa60178d30a65]),
    // ld4d {z0.d, z1.d, z2.d, z3.d}, p0/z, [x0, x1, lsl #3]
    (0xa5e1c000, 1025, 0xfffffffffffffff9, 0x8421, [0x0000000000000000b21960c72e75dc23, 0x0000000000000000fa41a80f56bd046b, 0x00000000000000002289d0379ee54c93, 0x00000000000000006ab1187fc62d74db]),
];

/// `(word, x0 offset into the data page, x1, p0, FNV-1a of the data page afterwards)`.
#[rustfmt::skip]
const STRUCT_STORE_ROWS: &[(u32, u64, u64, u16, u64)] = &[
    // st2b {z0.b, z1.b}, p0, [x0]
    (0xe430e000, 1027, 0x0, 0xffff, 0x41ac45b7712e4965),
    // st2b {z0.b, z1.b}, p0, [x0, #2, mul vl]
    (0xe431e000, 1027, 0x0, 0x1d3b, 0xe44c3cc365055ff2),
    // st2b {z0.b, z1.b}, p0, [x0, #-4, mul vl]
    (0xe43ee000, 1027, 0x0, 0xffff, 0x83acccb81d625785),
    // st2b {z0.b, z1.b}, p0, [x0, x1]
    (0xe4216000, 1025, 0x5, 0xffff, 0x659bf91a81290305),
    // st2b {z0.b, z1.b}, p0, [x0, x1]
    (0xe4216000, 1025, 0xfffffffffffffff9, 0x8421, 0xa2d00ab176a5104b),
    // st2h {z0.h, z1.h}, p0, [x0]
    (0xe4b0e000, 1027, 0x0, 0xffff, 0x104ce864289229a5),
    // st2h {z0.h, z1.h}, p0, [x0, #2, mul vl]
    (0xe4b1e000, 1027, 0x0, 0x1d3b, 0xcccbf01ae9325455),
    // st2h {z0.h, z1.h}, p0, [x0, #-4, mul vl]
    (0xe4bee000, 1027, 0x0, 0xffff, 0xcc93f70e7f000705),
    // st2h {z0.h, z1.h}, p0, [x0, x1, lsl #1]
    (0xe4a16000, 1025, 0x5, 0xffff, 0xe7b442e37d4d7025),
    // st2h {z0.h, z1.h}, p0, [x0, x1, lsl #1]
    (0xe4a16000, 1025, 0xfffffffffffffff9, 0x8421, 0x936f47eda76cdea1),
    // st2w {z0.s, z1.s}, p0, [x0]
    (0xe530e000, 1027, 0x0, 0xffff, 0x8e0f0e9421e04725),
    // st2w {z0.s, z1.s}, p0, [x0, #2, mul vl]
    (0xe531e000, 1027, 0x0, 0x1d3b, 0xed9a28aea517f80a),
    // st2w {z0.s, z1.s}, p0, [x0, #-4, mul vl]
    (0xe53ee000, 1027, 0x0, 0xffff, 0xe525e0634d9f9b85),
    // st2w {z0.s, z1.s}, p0, [x0, x1, lsl #2]
    (0xe5216000, 1025, 0x5, 0xffff, 0xb3a22a1b4d046b05),
    // st2w {z0.s, z1.s}, p0, [x0, x1, lsl #2]
    (0xe5216000, 1025, 0xfffffffffffffff9, 0x8421, 0xfda475d8f9999ccd),
    // st2d {z0.d, z1.d}, p0, [x0]
    (0xe5b0e000, 1027, 0x0, 0xffff, 0x503c6cd6b42d4965),
    // st2d {z0.d, z1.d}, p0, [x0, #2, mul vl]
    (0xe5b1e000, 1027, 0x0, 0x1d3b, 0xc86dcb1b2c988eca),
    // st2d {z0.d, z1.d}, p0, [x0, #-4, mul vl]
    (0xe5bee000, 1027, 0x0, 0xffff, 0xc7b99af32e5a5785),
    // st2d {z0.d, z1.d}, p0, [x0, x1, lsl #3]
    (0xe5a16000, 1025, 0x5, 0xffff, 0x5eb0c0e2a6653754),
    // st2d {z0.d, z1.d}, p0, [x0, x1, lsl #3]
    (0xe5a16000, 1025, 0xfffffffffffffff9, 0x8421, 0xaee8a02aaf7d82c5),
    // st3b {z0.b, z1.b, z2.b}, p0, [x0]
    (0xe450e000, 1027, 0x0, 0xffff, 0x047ca96ca6f56c65),
    // st3b {z0.b, z1.b, z2.b}, p0, [x0, #3, mul vl]
    (0xe451e000, 1027, 0x0, 0x1d3b, 0xc5900e3a9dcc6a2d),
    // st3b {z0.b, z1.b, z2.b}, p0, [x0, #-6, mul vl]
    (0xe45ee000, 1027, 0x0, 0xffff, 0xbde7cfa16093a10a),
    // st3b {z0.b, z1.b, z2.b}, p0, [x0, x1]
    (0xe4416000, 1025, 0x5, 0xffff, 0x0521794271387b45),
    // st3b {z0.b, z1.b, z2.b}, p0, [x0, x1]
    (0xe4416000, 1025, 0xfffffffffffffff9, 0x8421, 0xb3c4aa3d943d6eb4),
    // st3h {z0.h, z1.h, z2.h}, p0, [x0]
    (0xe4d0e000, 1027, 0x0, 0xffff, 0xb7b47a7409317c75),
    // st3h {z0.h, z1.h, z2.h}, p0, [x0, #3, mul vl]
    (0xe4d1e000, 1027, 0x0, 0x1d3b, 0xdb61507cd96f108c),
    // st3h {z0.h, z1.h, z2.h}, p0, [x0, #-6, mul vl]
    (0xe4dee000, 1027, 0x0, 0xffff, 0x2073530b328a3bca),
    // st3h {z0.h, z1.h, z2.h}, p0, [x0, x1, lsl #1]
    (0xe4c16000, 1025, 0x5, 0xffff, 0x07e38b3b2c038635),
    // st3h {z0.h, z1.h, z2.h}, p0, [x0, x1, lsl #1]
    (0xe4c16000, 1025, 0xfffffffffffffff9, 0x8421, 0x501047af1f8c51df),
    // st3w {z0.s, z1.s, z2.s}, p0, [x0]
    (0xe550e000, 1027, 0x0, 0xffff, 0x5a9510eaa62ce7c5),
    // st3w {z0.s, z1.s, z2.s}, p0, [x0, #3, mul vl]
    (0xe551e000, 1027, 0x0, 0x1d3b, 0x363815fea2526c6a),
    // st3w {z0.s, z1.s, z2.s}, p0, [x0, #-6, mul vl]
    (0xe55ee000, 1027, 0x0, 0xffff, 0x903f612ced3bdd2a),
    // st3w {z0.s, z1.s, z2.s}, p0, [x0, x1, lsl #2]
    (0xe5416000, 1025, 0x5, 0xffff, 0x4e0842c38fa7bc34),
    // st3w {z0.s, z1.s, z2.s}, p0, [x0, x1, lsl #2]
    (0xe5416000, 1025, 0xfffffffffffffff9, 0x8421, 0xf9f6a3a56cf058fd),
    // st3d {z0.d, z1.d, z2.d}, p0, [x0]
    (0xe5d0e000, 1027, 0x0, 0xffff, 0x84d3ccb50490b705),
    // st3d {z0.d, z1.d, z2.d}, p0, [x0, #3, mul vl]
    (0xe5d1e000, 1027, 0x0, 0x1d3b, 0x54f5d6b026c72d2a),
    // st3d {z0.d, z1.d, z2.d}, p0, [x0, #-6, mul vl]
    (0xe5dee000, 1027, 0x0, 0xffff, 0x464dea904b5b962a),
    // st3d {z0.d, z1.d, z2.d}, p0, [x0, x1, lsl #3]
    (0xe5c16000, 1025, 0x5, 0xffff, 0x89047b00fc395224),
    // st3d {z0.d, z1.d, z2.d}, p0, [x0, x1, lsl #3]
    (0xe5c16000, 1025, 0xfffffffffffffff9, 0x8421, 0xe8c705a1e0f9458d),
    // st4b {z0.b, z1.b, z2.b, z3.b}, p0, [x0]
    (0xe470e000, 1027, 0x0, 0xffff, 0x9d6c5aaa04defa4a),
    // st4b {z0.b, z1.b, z2.b, z3.b}, p0, [x0, #4, mul vl]
    (0xe471e000, 1027, 0x0, 0x1d3b, 0xd997bcf1624e157d),
    // st4b {z0.b, z1.b, z2.b, z3.b}, p0, [x0, #-8, mul vl]
    (0xe47ee000, 1027, 0x0, 0xffff, 0x6355d3085ce387aa),
    // st4b {z0.b, z1.b, z2.b, z3.b}, p0, [x0, x1]
    (0xe4616000, 1025, 0x5, 0xffff, 0xbe891b7c88bba8eb),
    // st4b {z0.b, z1.b, z2.b, z3.b}, p0, [x0, x1]
    (0xe4616000, 1025, 0xfffffffffffffff9, 0x8421, 0x70ccef1951370b0d),
    // st4h {z0.h, z1.h, z2.h, z3.h}, p0, [x0]
    (0xe4f0e000, 1027, 0x0, 0xffff, 0x65fc2c2c74efc8ca),
    // st4h {z0.h, z1.h, z2.h, z3.h}, p0, [x0, #4, mul vl]
    (0xe4f1e000, 1027, 0x0, 0x1d3b, 0x76eb0d5f2985168d),
    // st4h {z0.h, z1.h, z2.h, z3.h}, p0, [x0, #-8, mul vl]
    (0xe4fee000, 1027, 0x0, 0xffff, 0xe52d147fa40e3f8a),
    // st4h {z0.h, z1.h, z2.h, z3.h}, p0, [x0, x1, lsl #1]
    (0xe4e16000, 1025, 0x5, 0xffff, 0x52407a34f900c6f2),
    // st4h {z0.h, z1.h, z2.h, z3.h}, p0, [x0, x1, lsl #1]
    (0xe4e16000, 1025, 0xfffffffffffffff9, 0x8421, 0xbcd833def00bda95),
    // st4w {z0.s, z1.s, z2.s, z3.s}, p0, [x0]
    (0xe570e000, 1027, 0x0, 0xffff, 0x91eaa363361e154a),
    // st4w {z0.s, z1.s, z2.s, z3.s}, p0, [x0, #4, mul vl]
    (0xe571e000, 1027, 0x0, 0x1d3b, 0x27ca63a9f8616c98),
    // st4w {z0.s, z1.s, z2.s, z3.s}, p0, [x0, #-8, mul vl]
    (0xe57ee000, 1027, 0x0, 0xffff, 0x1e9f93612fc1faca),
    // st4w {z0.s, z1.s, z2.s, z3.s}, p0, [x0, x1, lsl #2]
    (0xe5616000, 1025, 0x5, 0xffff, 0xd96df081a07092e4),
    // st4w {z0.s, z1.s, z2.s, z3.s}, p0, [x0, x1, lsl #2]
    (0xe5616000, 1025, 0xfffffffffffffff9, 0x8421, 0x81f1f32a960f60e5),
    // st4d {z0.d, z1.d, z2.d, z3.d}, p0, [x0]
    (0xe5f0e000, 1027, 0x0, 0xffff, 0xb95b70470f19d74a),
    // st4d {z0.d, z1.d, z2.d, z3.d}, p0, [x0, #4, mul vl]
    (0xe5f1e000, 1027, 0x0, 0x1d3b, 0x9bcd71280c96b698),
    // st4d {z0.d, z1.d, z2.d, z3.d}, p0, [x0, #-8, mul vl]
    (0xe5fee000, 1027, 0x0, 0xffff, 0xc6310b3c4c7e838a),
    // st4d {z0.d, z1.d, z2.d, z3.d}, p0, [x0, x1, lsl #3]
    (0xe5e16000, 1025, 0x5, 0xffff, 0x96ac255d3742a374),
    // st4d {z0.d, z1.d, z2.d, z3.d}, p0, [x0, x1, lsl #3]
    (0xe5e16000, 1025, 0xfffffffffffffff9, 0x8421, 0x6a2564cc021a4da5),
];

#[test]
fn sve_multi_register_loads_match_qemu_on_all_tiers() {
    for &(word, offset, x1, p0, expected) in STRUCT_LOAD_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, mem| {
                fill_data_page(mem);
                for (r, value) in (0..4).zip([1u128, 2, 3, 4]) {
                    cpu.regs.write_q(r, value);
                }
                cpu.regs.write_x(0, 0x2000 + offset);
                cpu.regs.write_x(1, x1);
                cpu.regs.p[0] = p0;
            });
            let got = [0, 1, 2, 3].map(|r| cpu.regs.read_q(r));
            assert_eq!(got, expected, "tier {tier} word {word:08x} offset {offset} p0 {p0:04x}");
        }
    }
}

#[test]
fn sve_multi_register_stores_match_qemu_on_all_tiers() {
    for &(word, offset, x1, p0, expected) in STRUCT_STORE_ROWS {
        for &tier in tiers() {
            let (_, mem) = run_program(tier, &[word, SVC0], |cpu, mem| {
                fill_data_page(mem);
                for (r, value) in (0..4).zip(STRUCT_SOURCE) {
                    cpu.regs.write_q(r, value);
                }
                cpu.regs.write_x(0, 0x2000 + offset);
                cpu.regs.write_x(1, x1);
                cpu.regs.p[0] = p0;
            });
            let hash = (0..4096u64).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(mem.read_u8(0x2000 + b).unwrap())).wrapping_mul(0x100_0000_01b3)
            });
            assert_eq!(
                hash, expected,
                "tier {tier} word {word:08x} offset {offset} p0 {p0:04x}"
            );
        }
    }
}

#[test]
fn sve_multi_register_lists_wrap_from_z31_to_z0() {
    // ld2b {z31.b, z0.b}, p0/z, [x0]
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[0xa420_e01f, SVC0], |cpu, mem| {
            fill_data_page(mem);
            cpu.regs.write_x(0, 0x2000);
            cpu.regs.p[0] = 1;
        });
        let byte = |b: u64| u128::from(((b * 167 + 13) ^ (b >> 6)) as u8);
        assert_eq!(
            (cpu.regs.read_q(31), cpu.regs.read_q(0)),
            (byte(0), byte(1)),
            "tier {tier}"
        );
    }
}

#[test]
fn sve_multi_register_store_that_faults_writes_nothing() {
    // st2d {z0.d, z1.d}, p0, [x0]: the second structure lies on an unmapped page.
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    mem.map_range(0x2000, 0x1000, Permission::READ_WRITE);
    mem.write_u32(0x1000, 0xe5b0_e000).unwrap();
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x1000;
    cpu.regs.write_x(0, 0x2ff0);
    cpu.regs.write_q(0, u128::MAX);
    cpu.regs.p[0] = 0xffff;
    assert!(cpu.step(&mut mem).is_err());
    assert_eq!(mem.read_u64(0x2ff0).unwrap(), 0);
    assert_eq!(mem.read_u64(0x2ff8).unwrap(), 0);
    // With only the first structure active it stores.
    cpu.regs.p[0] = 1;
    cpu.step(&mut mem).unwrap();
    assert_eq!(mem.read_u64(0x2ff0).unwrap(), u64::MAX);
}

#[test]
fn sve_multi_register_neighbours_stay_unimplemented() {
    for raw in [
        0xa410_e000u32, // ldnt1b, immediate form with bit 20 set
        0xa41f_c000,    // ldnt1b with Rm = 31
        0xe41f_6000,    // stnt1b with Rm = 31
        0xa430_e000,    // bit 20 set in an ld2b immediate form
        0xa43f_c000,    // ld2b with Rm = 31
        0xe43f_6000,    // st2b with Rm = 31
        0xa490_e000,    // ld2q (SVE2.1)
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, x0 offset into the data page, x1, Pg, Zt)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const LOAD_BROADCAST_ROWS: &[(u32, u64, u64, u16, u128)] = &[
    // ld1rb {z0.b}, p0/z, [x0]
    (0x84408000, 200, 0x0, 0xffff, 0x86868686868686868686868686868686),
    // ld1rb {z0.b}, p0/z, [x0, #63]
    (0x847f8000, 200, 0x0, 0x1d3a, 0x0000009a9a9a009a00009a9a9a009a00),
    // ld1rb {z0.h}, p0/z, [x0]
    (0x8440a000, 208, 0x0, 0xffff, 0x00be00be00be00be00be00be00be00be),
    // ld1rb {z0.h}, p0/z, [x0, #63]
    (0x847fa000, 208, 0x0, 0x1d3a, 0x000000d200d200d2000000d200000000),
    // ld1rb {z0.s}, p0/z, [x0]
    (0x8440c000, 216, 0x0, 0xffff, 0x000000f6000000f6000000f6000000f6),
    // ld1rb {z0.s}, p0/z, [x0, #63]
    (0x847fc000, 216, 0x0, 0x1d3a, 0x0000000a0000000a0000000a00000000),
    // ld1rb {z0.d}, p0/z, [x0]
    (0x8440e000, 224, 0x0, 0xffff, 0x000000000000002e000000000000002e),
    // ld1rb {z0.d}, p0/z, [x0, #63]
    (0x847fe000, 224, 0x0, 0x1d3a, 0x00000000000000420000000000000000),
    // ld1rh {z0.h}, p0/z, [x0]
    (0x84c0a000, 201, 0x0, 0xffff, 0xd02fd02fd02fd02fd02fd02fd02fd02f),
    // ld1rh {z0.h}, p0/z, [x0, #126]
    (0x84ffa000, 201, 0x0, 0x1d3a, 0x0000005b005b005b0000005b00000000),
    // ld1rh {z0.s}, p0/z, [x0]
    (0x84c0c000, 209, 0x0, 0xffff, 0x00000867000008670000086700000867),
    // ld1rh {z0.s}, p0/z, [x0, #126]
    (0x84ffc000, 209, 0x0, 0x1d3a, 0x00003893000038930000389300000000),
    // ld1rh {z0.d}, p0/z, [x0]
    (0x84c0e000, 217, 0x0, 0xffff, 0x000000000000409f000000000000409f),
    // ld1rh {z0.d}, p0/z, [x0, #126]
    (0x84ffe000, 217, 0x0, 0x1d3a, 0x00000000000070cb0000000000000000),
    // ld1rw {z0.s}, p0/z, [x0]
    (0x8540c000, 203, 0x0, 0xffff, 0x6ccb22796ccb22796ccb22796ccb2279),
    // ld1rw {z0.s}, p0/z, [x0, #252]
    (0x857fc000, 203, 0x0, 0x1d3a, 0xd42b82d9d42b82d9d42b82d900000000),
    // ld1rw {z0.d}, p0/z, [x0]
    (0x8540e000, 211, 0x0, 0xffff, 0x00000000a4035ab100000000a4035ab1),
    // ld1rw {z0.d}, p0/z, [x0, #252]
    (0x857fe000, 211, 0x0, 0x1d3a, 0x000000000c63ba110000000000000000),
    // ld1rd {z0.d}, p0/z, [x0]
    (0x85c0e000, 207, 0x0, 0xffff, 0xa4035ab10867be15a4035ab10867be15),
    // ld1rd {z0.d}, p0/z, [x0, #504]
    (0x85ffe000, 207, 0x0, 0x1d3a, 0x64c32a71d8278ed50000000000000000),
    // ld1rsb {z0.h}, p0/z, [x0]
    (0x85c0c000, 200, 0x0, 0xffff, 0xff86ff86ff86ff86ff86ff86ff86ff86),
    // ld1rsb {z0.h}, p0/z, [x0, #63]
    (0x85ffc000, 200, 0x0, 0x1d3a, 0x0000ff9aff9aff9a0000ff9a00000000),
    // ld1rsb {z0.s}, p0/z, [x0]
    (0x85c0a000, 208, 0x0, 0xffff, 0xffffffbeffffffbeffffffbeffffffbe),
    // ld1rsb {z0.s}, p0/z, [x0, #63]
    (0x85ffa000, 208, 0x0, 0x1d3a, 0xffffffd2ffffffd2ffffffd200000000),
    // ld1rsb {z0.d}, p0/z, [x0]
    (0x85c08000, 216, 0x0, 0xffff, 0xfffffffffffffff6fffffffffffffff6),
    // ld1rsb {z0.d}, p0/z, [x0, #63]
    (0x85ff8000, 216, 0x0, 0x1d3a, 0x000000000000000a0000000000000000),
    // ld1rsh {z0.s}, p0/z, [x0]
    (0x8540a000, 201, 0x0, 0xffff, 0xffffd02fffffd02fffffd02fffffd02f),
    // ld1rsh {z0.s}, p0/z, [x0, #126]
    (0x857fa000, 201, 0x0, 0x1d3a, 0x0000005b0000005b0000005b00000000),
    // ld1rsh {z0.d}, p0/z, [x0]
    (0x85408000, 209, 0x0, 0xffff, 0x00000000000008670000000000000867),
    // ld1rsh {z0.d}, p0/z, [x0, #126]
    (0x857f8000, 209, 0x0, 0x1d3a, 0x00000000000038930000000000000000),
    // ld1rsw {z0.d}, p0/z, [x0]
    (0x84c08000, 203, 0x0, 0xffff, 0x000000006ccb2279000000006ccb2279),
    // ld1rsw {z0.d}, p0/z, [x0, #252]
    (0x84ff8000, 203, 0x0, 0x1d3a, 0xffffffffd42b82d90000000000000000),
    // ld1rd {z0.d}, p0/z, [x0, #504]
    (0x85ffe000, 64, 0x0, 0x0100, 0x2e77d03982eb349d0000000000000000),
    // ld1rb {z0.b}, p0/z, [x0, #1]
    (0x84418000, 64, 0x0, 0x0000, 0x00000000000000000000000000000000),
    // ld1rqb {z0.b}, p0/z, [x0]
    (0xa4002000, 515, 0x0, 0xffff, 0xc32c75de2780e9329be44d96ff58a10a),
    // ld1rqb {z0.b}, p0/z, [x0, #-128]
    (0xa4082000, 515, 0x0, 0x0f35, 0x00000000a90e67bc0000c31800d60084),
    // ld1rqb {z0.b}, p0/z, [x0, #112]
    (0xa4072000, 515, 0x0, 0xffff, 0xd13e87ef3691f843aaf55ca70e69b01b),
    // ld1rqb {z0.b}, p0/z, [x0, x1]
    (0xa4010000, 513, 0x5, 0xffff, 0xc8117ac32c75de2780e9329be44d96ff),
    // ld1rqb {z0.b}, p0/z, [x0, x1]
    (0xa4010000, 513, 0xfffffffffffffff7, 0x8421, 0x960000000053000000001f00000000d2),
    // ld1rqh {z0.h}, p0/z, [x0]
    (0xa4802000, 515, 0x0, 0xffff, 0xc32c75de2780e9329be44d96ff58a10a),
    // ld1rqh {z0.h}, p0/z, [x0, #-128]
    (0xa4882000, 515, 0x0, 0x0f35, 0x00000000a90e67bc0000c31871d62f84),
    // ld1rqh {z0.h}, p0/z, [x0, #112]
    (0xa4872000, 515, 0x0, 0xffff, 0xd13e87ef3691f843aaf55ca70e69b01b),
    // ld1rqh {z0.h}, p0/z, [x0, x1, lsl #1]
    (0xa4810000, 513, 0x5, 0xffff, 0x0b54bd066fc8117ac32c75de2780e932),
    // ld1rqh {z0.h}, p0/z, [x0, x1, lsl #1]
    (0xa4810000, 513, 0xfffffffffffffff7, 0x8421, 0x00000000247b00000000000000009af1),
    // ld1rqw {z0.s}, p0/z, [x0]
    (0xa5002000, 515, 0x0, 0xffff, 0xc32c75de2780e9329be44d96ff58a10a),
    // ld1rqw {z0.s}, p0/z, [x0, #-128]
    (0xa5082000, 515, 0x0, 0x0f35, 0x00000000a90e67bc156ac31871d62f84),
    // ld1rqw {z0.s}, p0/z, [x0, #112]
    (0xa5072000, 515, 0x0, 0xffff, 0xd13e87ef3691f843aaf55ca70e69b01b),
    // ld1rqw {z0.s}, p0/z, [x0, x1, lsl #2]
    (0xa5010000, 513, 0x5, 0xffff, 0x81ea339ce54e97f059a20b54bd066fc8),
    // ld1rqw {z0.s}, p0/z, [x0, x1, lsl #2]
    (0xa5010000, 513, 0xfffffffffffffff7, 0x8421, 0x0000000000000000000000002a81d83f),
    // ld1rqd {z0.d}, p0/z, [x0]
    (0xa5802000, 515, 0x0, 0xffff, 0xc32c75de2780e9329be44d96ff58a10a),
    // ld1rqd {z0.d}, p0/z, [x0, #-128]
    (0xa5882000, 515, 0x0, 0x0f35, 0x4da2fb50a90e67bc156ac31871d62f84),
    // ld1rqd {z0.d}, p0/z, [x0, #112]
    (0xa5872000, 515, 0x0, 0xffff, 0xd13e87ef3691f843aaf55ca70e69b01b),
    // ld1rqd {z0.d}, p0/z, [x0, x1, lsl #3]
    (0xa5810000, 513, 0x5, 0xffff, 0x9de64fa8f15aa30c55be0760c9127bc4),
    // ld1rqd {z0.d}, p0/z, [x0, x1, lsl #3]
    (0xa5810000, 513, 0xfffffffffffffff7, 0x8421, 0x00000000000000004aa0f95eb70c65ba),
];

#[test]
fn sve_load_and_broadcast_matches_qemu_on_all_tiers() {
    for &(word, offset, x1, p0, expected) in LOAD_BROADCAST_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, mem| {
                fill_data_page(mem);
                cpu.regs.write_q(0, u128::MAX);
                cpu.regs.write_x(0, 0x2000 + offset);
                cpu.regs.write_x(1, x1);
                cpu.regs.p[0] = p0;
            });
            assert_eq!(
                cpu.regs.read_q(0),
                expected,
                "tier {tier} word {word:08x} offset {offset} p0 {p0:04x}"
            );
        }
    }
}

#[test]
fn sve_load_and_broadcast_reads_memory_only_for_an_active_lane() {
    for word in [
        0x8440_8000u32, // ld1rb {z0.b}, p0/z, [x0]
        0x85c0_e000,    // ld1rd {z0.d}, p0/z, [x0]
        0xa400_2000,    // ld1rqb {z0.b}, p0/z, [x0]
    ] {
        assert!(!faults_at_unmapped_base(word, 0), "{word:08x} with no active lane");
        assert!(faults_at_unmapped_base(word, 1), "{word:08x} with an active lane");
    }
}

#[test]
fn sve_load_and_broadcast_neighbours_stay_unimplemented() {
    for raw in [
        0xa41f_0000u32, // ld1rq with Rm = 31
        0xa420_2000,    // ld1rob (octaword, needs 256-bit vectors)
        0xa420_0000,    // ld1rob, register offset
        0xa410_2000,    // bit 20 set in the immediate form
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, z0 to z3, z0 afterwards)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const VECTOR_MUL_TABLE_ROWS: &[(u32, [u128; 4], u128)] = &[
    // mul z0.b, z1.b, z2.b
    (0x04226020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0101800000000000000000fe80000000),
    // mul z0.b, z1.b, z2.b
    (0x04226020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x0001020100fa0100ff00ff0100000000),
    // mul z0.h, z1.h, z2.h
    (0x04626020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x00018000000000000000fffe80000000),
    // mul z0.h, z1.h, z2.h
    (0x04626020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x3f01fb0100fa400040003f011c004000),
    // mul z0.s, z1.s, z2.s
    (0x04a26020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0xc000800080000000fffffffe80000000),
    // mul z0.s, z1.s, z2.s
    (0x04a26020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x7a07fb01bf004000807e3f01b0804000),
    // mul z0.d, z1.d, z2.d
    (0x04e26020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x7fff7fff800000008000000080000000),
    // mul z0.d, z1.d, z2.d
    (0x04e26020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x817c82f9bf0040000eabe3d0b0804000),
    // smulh z0.b, z1.b, z2.b
    (0x04226820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3f00c00000000000000000ff00000000),
    // smulh z0.b, z1.b, z2.b
    (0x04226820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x403f000000ff3f40ff40ff3ffffcf040),
    // smulh z0.h, z1.h, z2.h
    (0x04626820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fffc000000000000000ffff00000000),
    // smulh z0.h, z1.h, z2.h
    (0x04626820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x3f81000500013f80ffffffffff0cf000),
    // smulh z0.s, z1.s, z2.s
    (0x04a26820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fff7fffffffffffffffffff00000000),
    // smulh z0.s, z1.s, z2.s
    (0x04a26820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x3f813c84000101f9ffff3f82ff0c2450),
    // smulh z0.d, z1.d, z2.d
    (0x04e26820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fff800000004000fffffffffffffffe),
    // smulh z0.d, z1.d, z2.d
    (0x04e26820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x3f813c847907fa83ffff3f8281e07081),
    // umulh z0.b, z1.b, z2.b
    (0x04226c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3ffe3f0000000000000000017f000000),
    // umulh z0.b, z1.b, z2.b
    (0x04226c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x403f00fe00023f400040003f0f1c3040),
    // umulh z0.h, z1.h, z2.h
    (0x04626c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fff3fff00000000000000017fff0000),
    // umulh z0.h, z1.h, z2.h
    (0x04626c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x407f000500013f80017f017e0f2c3080),
    // umulh z0.s, z1.s, z2.s
    (0x04a26c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fff7fff00000000000000017fffffff),
    // umulh z0.s, z1.s, z2.s
    (0x04a26c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x407f4182000101f901803f010f2c64d0),
    // umulh z0.d, z1.d, z2.d
    (0x04e26c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x3fff80000000400000000002fffffffd),
    // umulh z0.d, z1.d, z2.d
    (0x04e26c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x407f41827b09f98301803f019200b101),
    // sqadd z0.b, z1.b, z2.b
    (0x04221020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x7ffeffff80000001ffffff0180ffffff),
    // sqadd z0.b, z1.b, z2.b
    (0x04221020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x807f03fe01017f800080007f00000080),
    // sqadd z0.h, z1.h, z2.h
    (0x04621020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x7fffffff80000001ffff00018000ffff),
    // sqadd z0.h, z1.h, z2.h
    (0x04621020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x800004fe02017fff010000fe01000100),
    // sqadd z0.s, z1.s, z2.s
    (0x04a21020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x7fffffff800000010000000180000000),
    // sqadd z0.s, z1.s, z2.s
    (0x04a21020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x800000000201ff00010100fe01010100),
    // sqadd z0.d, z1.d, z2.d
    (0x04e21020, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x7fffffffffffffff000000027fffffff),
    // sqadd z0.d, z1.d, z2.d
    (0x04e21020, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x8000000000000000010100ff01010100),
    // uqadd z0.b, z1.b, z2.b
    (0x04221420, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0xfeffffff80000001ffffffffffffffff),
    // uqadd z0.b, z1.b, z2.b
    (0x04221420, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xfffe03ff01fffefffffffffeffffffff),
    // uqadd z0.h, z1.h, z2.h
    (0x04621420, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0xfffeffff80000001ffffffffffffffff),
    // uqadd z0.h, z1.h, z2.h
    (0x04621420, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xffff04fe0201ff00ffffffffffffffff),
    // uqadd z0.s, z1.s, z2.s
    (0x04a21420, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0xfffeffff80000001ffffffffffffffff),
    // uqadd z0.s, z1.s, z2.s
    (0x04a21420, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xffffffff0201ff00ffffffffffffffff),
    // uqadd z0.d, z1.d, z2.d
    (0x04e21420, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0xfffeffff80000001ffffffffffffffff),
    // uqadd z0.d, z1.d, z2.d
    (0x04e21420, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xffffffffffffffffffffffffffffffff),
    // sqsub z0.b, z1.b, z2.b
    (0x04221820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x000080017f000001fffffffd81010101),
    // sqsub z0.b, z1.b, z2.b
    (0x04221820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x0000ff00fffb00000200fe0020407f00),
    // sqsub z0.h, z1.h, z2.h
    (0x04621820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x000080007fff0001fffffffd80010001),
    // sqsub z0.h, z1.h, z2.h
    (0x04621820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x0000ff00fffb00000200fe001f407fff),
    // sqsub z0.s, z1.s, z2.s
    (0x04a21820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x000000017ffffffffffffffd80000001),
    // sqsub z0.s, z1.s, z2.s
    (0x04a21820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xffffff00fffb00000200fe001f3f8000),
    // sqsub z0.d, z1.d, z2.d
    (0x04e21820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0000000080000001fffffffc80000001),
    // sqsub z0.d, z1.d, z2.d
    (0x04e21820, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0xfffffefffffb00000200fdff1f3f8000),
    // uqsub z0.b, z1.b, z2.b
    (0x04221c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0000010000000001fffffffd00000000),
    // uqsub z0.b, z1.b, z2.b
    (0x04221c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x0000000000fb00000000fe0000000000),
    // uqsub z0.h, z1.h, z2.h
    (0x04621c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0000000100000001fffffffd00000000),
    // uqsub z0.h, z1.h, z2.h
    (0x04621c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x00000000000000000000fe0000000000),
    // uqsub z0.s, z1.s, z2.s
    (0x04a21c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0000000100000000fffffffd00000000),
    // uqsub z0.s, z1.s, z2.s
    (0x04a21c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x00000000000000000000000000000000),
    // uqsub z0.d, z1.d, z2.d
    (0x04e21c20, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x7fff7fff8000000000000002ffffffff, 0x00000000000000000000000000000000], 0x0000000080000001fffffffc80000001),
    // uqsub z0.d, z1.d, z2.d
    (0x04e21c20, [0x00000000000000000000000000000005, 0x807f01ff00fe7f800180ff7f10204080, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000000000000000000000], 0x00000000000000000000000000000000),
    // tbl z0.b, {z1.b, z2.b}, z3.b
    (0x05232820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x807f02ff01037f80ff80017ff0e0c080, 0x000f10111f20217f80ff010203040506], 0x007f80c0800000000000000080ffffff),
    // tbx z0.b, z1.b, z3.b
    (0x05232c20, [0x11112222333344445555666677778888, 0x807f01ff00fe7f800180ff7f10204080, 0x00000000000000000000000000000000, 0x000f10111f20217f80ff010203040506], 0x808022223333444455554020107fff80),
    // tbl z0.h, {z1.h, z2.h}, z3.h
    (0x05632820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x807f02ff01037f80ff80017ff0e0c080, 0x000000070008000f0010ffff00030009], 0x00007fffc080807f00000000fffff0e0),
    // tbx z0.h, z1.h, z3.h
    (0x05632c20, [0x11112222333344445555666677778888, 0x807f01ff00fe7f800180ff7f10204080, 0x00000000000000000000000000000000, 0x000000070008000f0010ffff00030009], 0x4080807f333344445555666601808888),
    // tbl z0.s, {z1.s, z2.s}, z3.s
    (0x05a32820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000070000000800000004], 0x80000000807f02ff00000000f0e0c080),
    // tbx z0.s, z1.s, z3.s
    (0x05a32c20, [0x11112222333344445555666677778888, 0x807f01ff00fe7f800180ff7f10204080, 0x00000000000000000000000000000000, 0x00000000000000070000000800000004], 0x10204080333344445555666677778888),
    // tbl z0.d, {z1.d, z2.d}, z3.d
    (0x05e32820, [0x00000000000000000000000000000005, 0x7fff800000000001ffffffff80000000, 0x807f02ff01037f80ff80017ff0e0c080, 0x00000000000000030000000000000001], 0x807f02ff01037f807fff800000000001),
    // tbx z0.d, z1.d, z3.d
    (0x05e32c20, [0x11112222333344445555666677778888, 0x807f01ff00fe7f800180ff7f10204080, 0x00000000000000000000000000000000, 0x00000000000000030000000000000001], 0x1111222233334444807f01ff00fe7f80),
    // tbl z0.b, {z0.b, z1.b}, z0.b
    (0x05202800, [0x000f10111f20217f80ff010203040506, 0x7fff800000000001ffffffff80000000, 0x00000000000000000000000000000000, 0x00000000000000000000000000000000], 0x060000007f00000000000504030201ff),
    // tbx z0.h, z0.h, z0.h
    (0x05602c00, [0x000000070008000f0010ffff00030009, 0x00000000000000000000000000000000, 0x00000000000000000000000000000000, 0x00000000000000000000000000000000], 0x000900000008000f0010ffff00100009),
];

#[test]
fn sve_unpredicated_multiply_saturate_and_tables_match_qemu_on_all_tiers() {
    for &(word, z, expected) in VECTOR_MUL_TABLE_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                for (r, value) in (0..4).zip(z) {
                    cpu.regs.write_q(r, value);
                }
            });
            assert_eq!(cpu.regs.read_q(0), expected, "tier {tier} word {word:08x} z {z:032x?}");
        }
    }
}

#[test]
fn sve_unpredicated_multiply_neighbours_stay_unimplemented() {
    for raw in [
        0x0462_6420u32, // the PMUL slot with size .H (unallocated)
        0x0422_0820,    // opcode 000010
        0x0422_0C20,    // opcode 000011
        0x0422_7820,    // opcode 011110
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, x0, z0, z1, p0, z0 afterwards)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const COPY_SCALAR_ROWS: &[(u32, u64, u128, u128, u16, u128)] = &[
    // mov z0.b, p0/m, w0
    (0x0528a000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000000000000000000000000000, 0x1d3b, 0xdeadbe888888f0880123888888ab8888),
    // mov z0.b, p0/m, b1
    (0x05208020, 0x0, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0x8ad1, 0xfeadbeeffefefe0dfefe45fe89abcdfe),
    // mov z0.b, p0/m, b0
    (0x05208000, 0x0, 0x7f80ff001234567880000000fffffffe, 0x00000000000000000000000000000000, 0xf0f0, 0xfefefefe12345678fefefefefffffffe),
    // mov z0.h, p0/m, w0
    (0x0568a000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000000000000000000000000000, 0x1d3b, 0xdead7788778877880123778889ab7788),
    // mov z0.h, p0/m, h1
    (0x05608020, 0x0, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0x8ad1, 0xdeadbeefcafef00dfffefffe89abfffe),
    // mov z0.h, p0/m, h0
    (0x05608000, 0x0, 0x7f80ff001234567880000000fffffffe, 0x00000000000000000000000000000000, 0xf0f0, 0xfffefffe12345678fffefffefffffffe),
    // mov z0.s, p0/m, w0
    (0x05a8a000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000000000000000000000000000, 0x1d3b, 0x55667788556677885566778855667788),
    // mov z0.s, p0/m, s1
    (0x05a08020, 0x0, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0x8ad1, 0xdeadbeefcafef00dfffffffefffffffe),
    // mov z0.s, p0/m, s0
    (0x05a08000, 0x0, 0x7f80ff001234567880000000fffffffe, 0x00000000000000000000000000000000, 0xf0f0, 0xfffffffe12345678fffffffefffffffe),
    // mov z0.d, p0/m, x0
    (0x05e8a000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000000000000000000000000000, 0x1d3b, 0x11223344556677881122334455667788),
    // mov z0.d, p0/m, d1
    (0x05e08020, 0x0, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0x8ad1, 0xdeadbeefcafef00d80000000fffffffe),
    // mov z0.d, p0/m, d0
    (0x05e08000, 0x0, 0x7f80ff001234567880000000fffffffe, 0x00000000000000000000000000000000, 0xf0f0, 0x7f80ff001234567880000000fffffffe),
];

/// `(word, p0, p1, p0 afterwards, p1 afterwards)`.
#[rustfmt::skip]
const PRED_SELECT_ROWS: &[(u32, u16, u16, u16, u16)] = &[
    // sel p0.b, p0, p0.b, p1.b
    (0x25014210, 0xf0f0, 0x3c5a, 0xfcfa, 0x3c5a),
    // sel p0.b, p0, p0.b, p1.b
    (0x25014210, 0x1234, 0xffff, 0xffff, 0xffff),
    // sel p0.b, p0, p0.b, p1.b
    (0x25014210, 0xbeef, 0x0000, 0xbeef, 0x0000),
    // sel p0.b, p1, p0.b, p1.b
    (0x25014610, 0xf0f0, 0x3c5a, 0x3050, 0x3c5a),
    // sel p0.b, p1, p0.b, p1.b
    (0x25014610, 0x1234, 0xffff, 0x1234, 0xffff),
    // sel p0.b, p1, p0.b, p1.b
    (0x25014610, 0xbeef, 0x0000, 0x0000, 0x0000),
    // sel p1.b, p0, p0.b, p1.b
    (0x25014211, 0xf0f0, 0x3c5a, 0xf0f0, 0xfcfa),
    // sel p1.b, p0, p0.b, p1.b
    (0x25014211, 0x1234, 0xffff, 0x1234, 0xffff),
    // sel p1.b, p0, p0.b, p1.b
    (0x25014211, 0xbeef, 0x0000, 0xbeef, 0xbeef),
    // mov p0.b, p1/m, p1.b
    (0x25004630, 0xf0f0, 0x3c5a, 0xfcfa, 0x3c5a),
    // mov p0.b, p1/m, p1.b
    (0x25004630, 0x1234, 0xffff, 0xffff, 0xffff),
    // mov p0.b, p1/m, p1.b
    (0x25004630, 0xbeef, 0x0000, 0xbeef, 0x0000),
];

#[test]
fn sve_copy_scalar_and_predicate_select_match_qemu_on_all_tiers() {
    for &(word, x0, z0, z1, p0, expected) in COPY_SCALAR_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                cpu.regs.write_x(0, x0);
                cpu.regs.write_q(0, z0);
                cpu.regs.write_q(1, z1);
                cpu.regs.p[0] = p0;
            });
            assert_eq!(cpu.regs.read_q(0), expected, "tier {tier} word {word:08x} p0 {p0:04x}");
        }
    }
    for &(word, p0, p1, out0, out1) in PRED_SELECT_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                cpu.regs.p[0] = p0;
                cpu.regs.p[1] = p1;
            });
            assert_eq!(
                (cpu.regs.p[0], cpu.regs.p[1]),
                (out0, out1),
                "tier {tier} word {word:08x}"
            );
        }
    }
}

#[test]
fn sve_copy_from_sp_and_select_neighbours() {
    // mov z0.d, p0/m, sp
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[0x05e8_a3e0, SVC0], |cpu, _| {
            cpu.regs.sp = 0x1234_5678;
            cpu.regs.p[0] = 0x0101;
        });
        assert_eq!(cpu.regs.read_q(0), 0x1234_5678_0000_0000_1234_5678, "tier {tier}");
    }
    for raw in [
        0x2540_4210u32, // SEL with the flag-setting bit
        0x05b2_8000,    // unallocated, among the SIMD&FP copy and last-element words
        0x05a2_a000,    // unallocated, next to LASTA
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, z0 to z2, p0, z0 afterwards)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const HISTOGRAM_ROWS: &[(u32, [u128; 3], u16, u128)] = &[
    // histseg z0.b, z1.b, z2.b
    (0x4522a020, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0x0000, 0x07060607030706070603030707070606),
    // histseg z0.b, z1.b, z2.b
    (0x4522a020, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00414100820041004182820000004141], 0x0000, 0x06060603070706070707070703060306),
    // histseg z0.b, z1.b, z2.b
    (0x4522a020, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x0000, 0x0a0a06060a0a06060a0a0a0a0a0a0606),
    // histseg z0.b, z1.b, z2.b
    (0x4522a020, [0x00000000000000000000000000000005, 0x123456789abcdef00fedcba987654321, 0x00414100820041004182820000004141], 0x0000, 0x00000000000000000000000000000000),
    // histcnt z0.s, p0/z, z1.s, z2.s
    (0x45a2c020, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0xffff, 0x00000003000000020000000100000001),
    // histcnt z0.s, p0/z, z1.s, z2.s
    (0x45a2c020, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0x00000000000000000000000000000000),
    // histcnt z0.s, p0/z, z1.s, z2.s
    (0x45a2c020, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x1101, 0x00000003000000020000000000000001),
    // histcnt z0.s, p0/z, z1.s, z2.s
    (0x45a2c020, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x0110, 0x00000000000000000000000100000000),
    // histcnt z0.d, p0/z, z1.d, z2.d
    (0x45e2c020, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0xffff, 0x00000000000000010000000000000001),
    // histcnt z0.d, p0/z, z1.d, z2.d
    (0x45e2c020, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0x00000000000000000000000000000000),
    // histcnt z0.d, p0/z, z1.d, z2.d
    (0x45e2c020, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x1101, 0x00000000000000010000000000000001),
    // histcnt z0.d, p0/z, z1.d, z2.d
    (0x45e2c020, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x0110, 0x00000000000000000000000000000000),
];

/// `(word, z0 to z2, p0, p1 afterwards, NZCV)`.
#[rustfmt::skip]
const MATCH_ROWS: &[(u32, [u128; 3], u16, u16, u8)] = &[
    // match p1.b, p0/z, z1.b, z2.b
    (0x45228021, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0xffff, 0b1000),
    // match p1.b, p0/z, z1.b, z2.b
    (0x45228021, [0x00000000000000000000000000000005, 0x123456789abcdef00fedcba987654321, 0x00414100820041004182820000004141], 0xffff, 0x0000, 0b0110),
    // match p1.b, p0/z, z1.b, z2.b
    (0x45228021, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x5a5a, 0x4a50, 0b0000),
    // match p1.b, p0/z, z1.b, z2.b
    (0x45228021, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x123456789abcdef00fedcba987654321], 0x0000, 0x0000, 0b0110),
    // match p1.b, p0/z, z1.b, z2.b
    (0x45228021, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x8000, 0x8000, 0b1000),
    // match p1.h, p0/z, z1.h, z2.h
    (0x45628021, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0x1145, 0b1010),
    // match p1.h, p0/z, z1.h, z2.h
    (0x45628021, [0x00000000000000000000000000000005, 0x123456789abcdef00fedcba987654321, 0x00414100820041004182820000004141], 0xffff, 0x0000, 0b0110),
    // match p1.h, p0/z, z1.h, z2.h
    (0x45628021, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x5a5a, 0x4050, 0b1000),
    // match p1.h, p0/z, z1.h, z2.h
    (0x45628021, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x123456789abcdef00fedcba987654321], 0x0000, 0x0000, 0b0110),
    // match p1.h, p0/z, z1.h, z2.h
    (0x45628021, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x8000, 0x0000, 0b0110),
    // nmatch p1.b, p0/z, z1.b, z2.b
    (0x45228031, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0x0000, 0b0110),
    // nmatch p1.b, p0/z, z1.b, z2.b
    (0x45228031, [0x00000000000000000000000000000005, 0x123456789abcdef00fedcba987654321, 0x00414100820041004182820000004141], 0xffff, 0xffff, 0b1000),
    // nmatch p1.b, p0/z, z1.b, z2.b
    (0x45228031, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x5a5a, 0x100a, 0b1010),
    // nmatch p1.b, p0/z, z1.b, z2.b
    (0x45228031, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x123456789abcdef00fedcba987654321], 0x0000, 0x0000, 0b0110),
    // nmatch p1.b, p0/z, z1.b, z2.b
    (0x45228031, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x8000, 0x0000, 0b0110),
    // nmatch p1.h, p0/z, z1.h, z2.h
    (0x45628031, [0x00000000000000000000000000000005, 0x00414100820041004182820000004141, 0x41414182000041000000000082418241], 0xffff, 0x4410, 0b0000),
    // nmatch p1.h, p0/z, z1.h, z2.h
    (0x45628031, [0x00000000000000000000000000000005, 0x123456789abcdef00fedcba987654321, 0x00414100820041004182820000004141], 0xffff, 0x5555, 0b1000),
    // nmatch p1.h, p0/z, z1.h, z2.h
    (0x45628031, [0x00000000000000000000000000000005, 0x41414182000041000000000082418241, 0x00004141000041410000000000004141], 0x5a5a, 0x1000, 0b0010),
    // nmatch p1.h, p0/z, z1.h, z2.h
    (0x45628031, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x123456789abcdef00fedcba987654321], 0x0000, 0x0000, 0b0110),
    // nmatch p1.h, p0/z, z1.h, z2.h
    (0x45628031, [0x00000000000000000000000000000005, 0x00004141000041410000000000004141, 0x00004141000041410000000000004141], 0x8000, 0x0000, 0b0110),
];

#[test]
fn sve_histogram_and_match_match_qemu_on_all_tiers() {
    let setup = |cpu: &mut Cpu, z: [u128; 3], p0: u16| {
        for (r, value) in (0..3).zip(z) {
            cpu.regs.write_q(r, value);
        }
        cpu.regs.p[0] = p0;
        cpu.regs.p[1] = 0xa5a5;
    };
    for &(word, z, p0, expected) in HISTOGRAM_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| setup(cpu, z, p0));
            assert_eq!(
                cpu.regs.read_q(0),
                expected,
                "tier {tier} word {word:08x} z {z:032x?} p0 {p0:04x}"
            );
        }
    }
    for &(word, z, p0, expected, nzcv) in MATCH_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| setup(cpu, z, p0));
            let f = &cpu.regs.pstate;
            let flags = u8::from(f.n) << 3 | u8::from(f.z) << 2 | u8::from(f.c) << 1 | u8::from(f.v);
            assert_eq!(
                (cpu.regs.p[1], flags),
                (expected, nzcv),
                "tier {tier} word {word:08x} z {z:032x?} p0 {p0:04x}"
            );
        }
    }
}

#[test]
fn sve_histogram_and_match_unallocated_sizes_stay_unimplemented() {
    for raw in [
        0x4562_A020u32, // HISTSEG with .H
        0x4522_C020,    // HISTCNT .B
        0x4562_C020,    // HISTCNT .H
        0x45A2_8020,    // MATCH .S
        0x45E2_8020,    // MATCH .D
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, x0, z0, z1, p0, x0 afterwards, z0 afterwards)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector
/// length.
#[rustfmt::skip]
const LAST_ELEMENT_ROWS: &[(u32, u64, u128, u128, u16, u64, u128)] = &[
    // lasta w0, p0, z1.b
    (0x0520a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x80, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.b
    (0x0520a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x80, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.b
    (0x0520a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x89, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.b
    (0x0520a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x80, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta b0, p0, z1.b
    (0x05228020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000000000080),
    // lasta b0, p0, z1.b
    (0x05228020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000000000008d),
    // lasta w0, p0, z1.h
    (0x0560a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.h
    (0x0560a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.h
    (0x0560a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8b8a, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.h
    (0x0560a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta h0, p0, z1.h
    (0x05628020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000000008180),
    // lasta h0, p0, z1.h
    (0x05628020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000000008f8e),
    // lasta w0, p0, z1.s
    (0x05a0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x83828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.s
    (0x05a0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x83828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.s
    (0x05a0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta w0, p0, z1.s
    (0x05a0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x83828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta s0, p0, z1.s
    (0x05a28020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000083828180),
    // lasta s0, p0, z1.s
    (0x05a28020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000083828180),
    // lasta x0, p0, z1.d
    (0x05e0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta x0, p0, z1.d
    (0x05e0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta x0, p0, z1.d
    (0x05e0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta x0, p0, z1.d
    (0x05e0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // lasta d0, p0, z1.d
    (0x05e28020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000008786858483828180),
    // lasta d0, p0, z1.d
    (0x05e28020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000008f8e8d8c8b8a8988),
    // lastb w0, p0, z1.b
    (0x0521a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.b
    (0x0521a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8f, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.b
    (0x0521a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x88, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.b
    (0x0521a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8f, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb b0, p0, z1.b
    (0x05238020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x0000000000000000000000000000008f),
    // lastb b0, p0, z1.b
    (0x05238020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000000000008c),
    // lastb w0, p0, z1.h
    (0x0561a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.h
    (0x0561a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8f8e, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.h
    (0x0561a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.h
    (0x0561a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8f8e, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb h0, p0, z1.h
    (0x05638020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000000008f8e),
    // lastb h0, p0, z1.h
    (0x05638020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000000008d8c),
    // lastb w0, p0, z1.s
    (0x05a1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.s
    (0x05a1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.s
    (0x05a1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb w0, p0, z1.s
    (0x05a1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb s0, p0, z1.s
    (0x05a38020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x0000000000000000000000008f8e8d8c),
    // lastb s0, p0, z1.s
    (0x05a38020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000008f8e8d8c),
    // lastb x0, p0, z1.d
    (0x05e1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb x0, p0, z1.d
    (0x05e1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb x0, p0, z1.d
    (0x05e1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb x0, p0, z1.d
    (0x05e1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // lastb d0, p0, z1.d
    (0x05e38020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000008f8e8d8c8b8a8988),
    // lastb d0, p0, z1.d
    (0x05e38020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000008786858483828180),
    // clasta w0, p0, w0, z1.b
    (0x0530a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x80, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.b
    (0x0530a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x88, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.b
    (0x0530a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x89, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.b
    (0x0530a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x80, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta b0, p0, b0, z1.b
    (0x052a8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x000000000000000000000000000000ef),
    // clasta z0.b, p0, z0.b, z1.b
    (0x05288020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta b0, p0, b0, z1.b
    (0x052a8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000000000008d),
    // clasta z0.b, p0, z0.b, z1.b
    (0x05288020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8d8d8d8d8d8d8d8d8d8d8d8d8d8d8d8d),
    // clasta w0, p0, w0, z1.h
    (0x0570a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8180, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.h
    (0x0570a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.h
    (0x0570a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8b8a, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.h
    (0x0570a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x7788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta h0, p0, h0, z1.h
    (0x056a8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x0000000000000000000000000000cdef),
    // clasta z0.h, p0, z0.h, z1.h
    (0x05688020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta h0, p0, h0, z1.h
    (0x056a8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000000008f8e),
    // clasta z0.h, p0, z0.h, z1.h
    (0x05688020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8f8e8f8e8f8e8f8e8f8e8f8e8f8e8f8e),
    // clasta w0, p0, w0, z1.s
    (0x05b0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x83828180, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.s
    (0x05b0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x55667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.s
    (0x05b0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta w0, p0, w0, z1.s
    (0x05b0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x55667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta s0, p0, s0, z1.s
    (0x05aa8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000089abcdef),
    // clasta z0.s, p0, z0.s, z1.s
    (0x05a88020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta s0, p0, s0, z1.s
    (0x05aa8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000083828180),
    // clasta z0.s, p0, z0.s, z1.s
    (0x05a88020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x83828180838281808382818083828180),
    // clasta x0, p0, x0, z1.d
    (0x05f0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta x0, p0, x0, z1.d
    (0x05f0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta x0, p0, x0, z1.d
    (0x05f0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8786858483828180, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta x0, p0, x0, z1.d
    (0x05f0a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta d0, p0, d0, z1.d
    (0x05ea8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000123456789abcdef),
    // clasta z0.d, p0, z0.d, z1.d
    (0x05e88020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clasta d0, p0, d0, z1.d
    (0x05ea8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000008f8e8d8c8b8a8988),
    // clasta z0.d, p0, z0.d, z1.d
    (0x05e88020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8f8e8d8c8b8a89888f8e8d8c8b8a8988),
    // clastb w0, p0, w0, z1.b
    (0x0531a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.b
    (0x0531a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x88, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.b
    (0x0531a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x88, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.b
    (0x0531a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x8f, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb b0, p0, b0, z1.b
    (0x052b8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x000000000000000000000000000000ef),
    // clastb z0.b, p0, z0.b, z1.b
    (0x05298020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb b0, p0, b0, z1.b
    (0x052b8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000000000008c),
    // clastb z0.b, p0, z0.b, z1.b
    (0x05298020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c8c),
    // clastb w0, p0, w0, z1.h
    (0x0571a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.h
    (0x0571a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.h
    (0x0571a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8988, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.h
    (0x0571a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x7788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb h0, p0, h0, z1.h
    (0x056b8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x0000000000000000000000000000cdef),
    // clastb z0.h, p0, z0.h, z1.h
    (0x05698020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb h0, p0, h0, z1.h
    (0x056b8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000000000000000008d8c),
    // clastb z0.h, p0, z0.h, z1.h
    (0x05698020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8d8c8d8c8d8c8d8c8d8c8d8c8d8c8d8c),
    // clastb w0, p0, w0, z1.s
    (0x05b1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e8d8c, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.s
    (0x05b1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x55667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.s
    (0x05b1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb w0, p0, w0, z1.s
    (0x05b1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x55667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb s0, p0, s0, z1.s
    (0x05ab8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000000000089abcdef),
    // clastb z0.s, p0, z0.s, z1.s
    (0x05a98020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb s0, p0, s0, z1.s
    (0x05ab8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x0000000000000000000000008f8e8d8c),
    // clastb z0.s, p0, z0.s, z1.s
    (0x05a98020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x8f8e8d8c8f8e8d8c8f8e8d8c8f8e8d8c),
    // clastb x0, p0, x0, z1.d
    (0x05f1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0xffff, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb x0, p0, x0, z1.d
    (0x05f1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb x0, p0, x0, z1.d
    (0x05f1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0111, 0x8f8e8d8c8b8a8988, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb x0, p0, x0, z1.d
    (0x05f1a020, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x8000, 0x1122334455667788, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb d0, p0, d0, z1.d
    (0x05eb8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0x00000000000000000123456789abcdef),
    // clastb z0.d, p0, z0.d, z1.d
    (0x05e98020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x0000, 0x7, 0xdeadbeefcafef00d0123456789abcdef),
    // clastb d0, p0, d0, z1.d
    (0x05eb8020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x00000000000000008786858483828180),
    // clastb z0.d, p0, z0.d, z1.d
    (0x05e98020, 0x7, 0xdeadbeefcafef00d0123456789abcdef, 0x8f8e8d8c8b8a89888786858483828180, 0x1011, 0x7, 0x87868584838281808786858483828180),
];

#[test]
fn sve_last_active_element_matches_qemu_on_all_tiers() {
    for &(word, x0, z0, z1, p0, out_x0, out_z0) in LAST_ELEMENT_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                cpu.regs.write_x(0, x0);
                cpu.regs.write_q(0, z0);
                cpu.regs.write_q(1, z1);
                cpu.regs.p[0] = p0;
            });
            assert_eq!(
                (cpu.regs.read_x(0), cpu.regs.read_q(0)),
                (out_x0, out_z0),
                "tier {tier} word {word:08x} p0 {p0:04x}"
            );
        }
    }
}

/// `(word, x0 offset into the data page, base lane bits of z1 or 0, z1, p0, z0 afterwards)`, recorded from
/// `qemu-aarch64` 8.2.2 at a 128-bit vector length. With a nonzero third field z1 holds offsets into the data page
/// that become addresses.
#[rustfmt::skip]
const GATHER_ROWS: &[(u32, u64, u32, u128, u16, u128)] = &[
    // ld1b {z0.s}, p0/z, [x0, z1.s, uxtw]
    (0x84014000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0x000000db000000b9000000e7000000a4),
    // ld1b {z0.s}, p0/z, [x0, z1.s, sxtw]
    (0x84414000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x00000012000000120000000000000083),
    // ld1b {z0.s}, p0/z, [z1.s]
    (0x8420c020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x00000003000000b0000000620000001d),
    // ld1b {z0.s}, p0/z, [z1.s, #31]
    (0x843fc020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x00000000000000cb000000bb00000056),
    // ld1sb {z0.s}, p0/z, [x0, z1.s, uxtw]
    (0x84010000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0xffffffdbffffffb9ffffffe7ffffffa4),
    // ld1sb {z0.s}, p0/z, [x0, z1.s, sxtw]
    (0x84410000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x000000120000001200000000ffffff83),
    // ld1sb {z0.s}, p0/z, [z1.s]
    (0x84208020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x00000003ffffffb0000000620000001d),
    // ld1sb {z0.s}, p0/z, [z1.s, #31]
    (0x843f8020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x00000000ffffffcbffffffbb00000056),
    // ld1b {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc4014000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x00000000000000db000000000000008e),
    // ld1b {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc4414000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000000000088000000000000008e),
    // ld1b {z0.d}, p0/z, [x0, z1.d]
    (0xc441c000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x0000000000000013000000000000002c),
    // ld1b {z0.d}, p0/z, [z1.d]
    (0xc420c020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x000000000000000f0000000000000086),
    // ld1b {z0.d}, p0/z, [z1.d, #31]
    (0xc43fc020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x000000000000004900000000000000dd),
    // ld1sb {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc4010000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0xffffffffffffffdbffffffffffffff8e),
    // ld1sb {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc4410000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0xffffffffffffff88ffffffffffffff8e),
    // ld1sb {z0.d}, p0/z, [x0, z1.d]
    (0xc4418000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x0000000000000013000000000000002c),
    // ld1sb {z0.d}, p0/z, [z1.d]
    (0xc4208020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x000000000000000fffffffffffffff86),
    // ld1sb {z0.d}, p0/z, [z1.d, #31]
    (0xc43f8020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x0000000000000049ffffffffffffffdd),
    // ld1h {z0.s}, p0/z, [x0, z1.s, uxtw]
    (0x84814000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0x000062db000040b900008ee700004ba4),
    // ld1h {z0.s}, p0/z, [x0, z1.s, uxtw #1]
    (0x84a14000, 1024, 0, 0x00000011000000030000000500000000, 0xffff, 0x0000f22b00008ee700002a830000a41d),
    // ld1h {z0.s}, p0/z, [x0, z1.s, sxtw]
    (0x84c14000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x0000b9120000b9120000000000002a83),
    // ld1h {z0.s}, p0/z, [x0, z1.s, sxtw #1]
    (0x84e14000, 1024, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x000040b9000040b900000000000062db),
    // ld1h {z0.s}, p0/z, [z1.s]
    (0x84a0c020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x0000bc03000059b0000009620000a41d),
    // ld1h {z0.s}, p0/z, [z1.s, #62]
    (0x84bfc020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x000000000000a80100009af50000366f),
    // ld1sh {z0.s}, p0/z, [x0, z1.s, uxtw]
    (0x84810000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0x000062db000040b9ffff8ee700004ba4),
    // ld1sh {z0.s}, p0/z, [x0, z1.s, uxtw #1]
    (0x84a10000, 1024, 0, 0x00000011000000030000000500000000, 0xffff, 0xfffff22bffff8ee700002a83ffffa41d),
    // ld1sh {z0.s}, p0/z, [x0, z1.s, sxtw]
    (0x84c10000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0xffffb912ffffb9120000000000002a83),
    // ld1sh {z0.s}, p0/z, [x0, z1.s, sxtw #1]
    (0x84e10000, 1024, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x000040b9000040b900000000000062db),
    // ld1sh {z0.s}, p0/z, [z1.s]
    (0x84a08020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0xffffbc03000059b000000962ffffa41d),
    // ld1sh {z0.s}, p0/z, [z1.s, #62]
    (0x84bf8020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x00000000ffffa801ffff9af50000366f),
    // ld1h {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc4814000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x00000000000062db000000000000558e),
    // ld1h {z0.d}, p0/z, [x0, z1.d, uxtw #1]
    (0xc4a14000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x000000000000f22b00000000000098f1),
    // ld1h {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc4c14000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000000002188000000000000558e),
    // ld1h {z0.d}, p0/z, [x0, z1.d, sxtw #1]
    (0xc4e14000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x00000000000055bc00000000000098f1),
    // ld1h {z0.d}, p0/z, [x0, z1.d]
    (0xc4c1c000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x000000000000ba13000000000000c52c),
    // ld1h {z0.d}, p0/z, [x0, z1.d, lsl #1]
    (0xc4e1c000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0x000000000000a61f000000000000f940),
    // ld1h {z0.d}, p0/z, [z1.d]
    (0xc4a0c020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x000000000000a80f0000000000002f86),
    // ld1h {z0.d}, p0/z, [z1.d, #62]
    (0xc4bfc020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x0000000000002992000000000000b21b),
    // ld1sh {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc4810000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x00000000000062db000000000000558e),
    // ld1sh {z0.d}, p0/z, [x0, z1.d, uxtw #1]
    (0xc4a10000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0xfffffffffffff22bffffffffffff98f1),
    // ld1sh {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc4c10000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000000002188000000000000558e),
    // ld1sh {z0.d}, p0/z, [x0, z1.d, sxtw #1]
    (0xc4e10000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x00000000000055bcffffffffffff98f1),
    // ld1sh {z0.d}, p0/z, [x0, z1.d]
    (0xc4c18000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0xffffffffffffba13ffffffffffffc52c),
    // ld1sh {z0.d}, p0/z, [x0, z1.d, lsl #1]
    (0xc4e18000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0xffffffffffffa61ffffffffffffff940),
    // ld1sh {z0.d}, p0/z, [z1.d]
    (0xc4a08020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0xffffffffffffa80f0000000000002f86),
    // ld1sh {z0.d}, p0/z, [z1.d, #62]
    (0xc4bf8020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x0000000000002992ffffffffffffb21b),
    // ld1w {z0.s}, p0/z, [x0, z1.s, uxtw]
    (0x85014000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0xd00962db8ee740b9fc558ee7b9124ba4),
    // ld1w {z0.s}, p0/z, [x0, z1.s, uxtw #2]
    (0x85214000, 1024, 0, 0x00000011000000030000000500000000, 0xffff, 0x4fa60178c63f98f11e77d009124ba41d),
    // ld1w {z0.s}, p0/z, [x0, z1.s, sxtw]
    (0x85414000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0xe740b912e740b9120000000098f12a83),
    // ld1w {z0.s}, p0/z, [x0, z1.s, sxtw #2]
    (0x85614000, 1024, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x2a83fc552a83fc55000000006ec72099),
    // ld1w {z0.s}, p0/z, [z1.s]
    (0x8520c020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x0e55bc0387fe59b077d00962124ba41d),
    // ld1w {z0.s}, p0/z, [z1.s, #124]
    (0x853fc020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x0000000069c03f9659b6ef44f72e89e0),
    // ld1w {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc5014000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x00000000d00962db0000000083fc558e),
    // ld1w {z0.d}, p0/z, [x0, z1.d, uxtw #2]
    (0xc5214000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x000000004fa6017800000000ba134ca5),
    // ld1w {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc5414000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000073da21880000000083fc558e),
    // ld1w {z0.d}, p0/z, [x0, z1.d, sxtw #2]
    (0xc5614000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000041a80f5600000000ba134ca5),
    // ld1w {z0.d}, p0/z, [x0, z1.d]
    (0xc541c000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x00000000e841ba1300000000177ec52c),
    // ld1w {z0.d}, p0/z, [x0, z1.d, lsl #2]
    (0xc561c000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0x00000000174ea9000000000089d0379e),
    // ld1w {z0.d}, p0/z, [z1.d]
    (0xc520c020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x000000001571a80f0000000091c82f86),
    // ld1w {z0.d}, p0/z, [z1.d, #124]
    (0xc53fc020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x00000000e853bae50000000073da056c),
    // ld1sw {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc5010000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0xffffffffd00962dbffffffff83fc558e),
    // ld1sw {z0.d}, p0/z, [x0, z1.d, uxtw #2]
    (0xc5210000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x000000004fa60178ffffffffba134ca5),
    // ld1sw {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc5410000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000073da2188ffffffff83fc558e),
    // ld1sw {z0.d}, p0/z, [x0, z1.d, sxtw #2]
    (0xc5610000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x0000000041a80f56ffffffffba134ca5),
    // ld1sw {z0.d}, p0/z, [x0, z1.d]
    (0xc5418000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0xffffffffe841ba1300000000177ec52c),
    // ld1sw {z0.d}, p0/z, [x0, z1.d, lsl #2]
    (0xc5618000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0x00000000174ea900ffffffff89d0379e),
    // ld1sw {z0.d}, p0/z, [z1.d]
    (0xc5208020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x000000001571a80fffffffff91c82f86),
    // ld1sw {z0.d}, p0/z, [z1.d, #124]
    (0xc53f8020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0xffffffffe853bae50000000073da056c),
    // ld1d {z0.d}, p0/z, [x0, z1.d, uxtw]
    (0xc5814000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x4ca51e77d00962db3f98f12a83fc558e),
    // ld1d {z0.d}, p0/z, [x0, z1.d, uxtw #3]
    (0xc5a14000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x44bd1a73a8017ed7fe57b0e942bb144d),
    // ld1d {z0.d}, p0/z, [x0, z1.d, sxtw]
    (0xc5c14000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x177ec52c73da21883f98f12a83fc558e),
    // ld1d {z0.d}, p0/z, [x0, z1.d, sxtw #3]
    (0xc5e14000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x3881e64f94fd42abfe57b0e942bb144d),
    // ld1d {z0.d}, p0/z, [x0, z1.d]
    (0xc5c1c000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x84fd568fe841ba13a41d69b0177ec52c),
    // ld1d {z0.d}, p0/z, [x0, z1.d, lsl #3]
    (0xc5e1c000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0xb4ed4aa31871ae07a8f156bf046db21b),
    // ld1d {z0.d}, p0/z, [z1.d]
    (0xc5a0c020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0xb11a43ac1571a80f356cc33a91c82f86),
    // ld1d {z0.d}, p0/z, [z1.d, #248]
    (0xc5bfc020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x6ad13867ce359cfbf15887ee55bc1b42),
];

/// Like `GATHER_ROWS`, with the FNV-1a of the data page afterwards; z0 is the stored register.
#[rustfmt::skip]
const SCATTER_ROWS: &[(u32, u64, u32, u128, u16, u64)] = &[
    // st1b {z0.s}, p0, [x0, z1.s, uxtw]
    (0xe4418000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0xc54386402ee1399c),
    // st1b {z0.s}, p0, [x0, z1.s, sxtw]
    (0xe441c000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0xbc4be3cbcfc0e328),
    // st1b {z0.s}, p0, [z1.s]
    (0xe460a020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x5f95e3fa74181aaf),
    // st1b {z0.s}, p0, [z1.s, #31]
    (0xe47fa020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0xb62e491c9c9590e1),
    // st1b {z0.d}, p0, [x0, z1.d, uxtw]
    (0xe4018000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x00d51cc61ef9f370),
    // st1b {z0.d}, p0, [x0, z1.d, sxtw]
    (0xe401c000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x7e86fb0b69958b43),
    // st1b {z0.d}, p0, [x0, z1.d]
    (0xe401a000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0xd259272ac686ae9a),
    // st1b {z0.d}, p0, [z1.d]
    (0xe440a020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0xe93495bc99d905ca),
    // st1b {z0.d}, p0, [z1.d, #31]
    (0xe45fa020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x07bceb240dce563f),
    // st1h {z0.s}, p0, [x0, z1.s, uxtw]
    (0xe4c18000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0x67b74f888ac41f65),
    // st1h {z0.s}, p0, [x0, z1.s, uxtw #1]
    (0xe4e18000, 1024, 0, 0x00000011000000030000000500000000, 0xffff, 0xfebd6ef1cf583161),
    // st1h {z0.s}, p0, [x0, z1.s, sxtw]
    (0xe4c1c000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x2ce389af5377f511),
    // st1h {z0.s}, p0, [x0, z1.s, sxtw #1]
    (0xe4e1c000, 1024, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0xd95513bfc10bdd05),
    // st1h {z0.s}, p0, [z1.s]
    (0xe4e0a020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0x5331ed06987b01d1),
    // st1h {z0.s}, p0, [z1.s, #62]
    (0xe4ffa020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0x1ae1daf275933125),
    // st1h {z0.d}, p0, [x0, z1.d, uxtw]
    (0xe4818000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x85f2c2849e7664f9),
    // st1h {z0.d}, p0, [x0, z1.d, uxtw #1]
    (0xe4a18000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x6f9e08c0cf3d5a85),
    // st1h {z0.d}, p0, [x0, z1.d, sxtw]
    (0xe481c000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x19b90a6d2705688f),
    // st1h {z0.d}, p0, [x0, z1.d, sxtw #1]
    (0xe4a1c000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x139a0095d3e9ea9b),
    // st1h {z0.d}, p0, [x0, z1.d]
    (0xe481a000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0x0b56acd4bdc0f717),
    // st1h {z0.d}, p0, [x0, z1.d, lsl #1]
    (0xe4a1a000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0x04e3717bdb5bb5af),
    // st1h {z0.d}, p0, [z1.d]
    (0xe4c0a020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0x41f020889f925f7d),
    // st1h {z0.d}, p0, [z1.d, #62]
    (0xe4dfa020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x9a2bcfa38731264d),
    // st1w {z0.s}, p0, [x0, z1.s, uxtw]
    (0xe5418000, 1025, 0, 0x00000011000000030000000500000000, 0xffff, 0x88580d9fcd7f7ae5),
    // st1w {z0.s}, p0, [x0, z1.s, uxtw #2]
    (0xe5618000, 1024, 0, 0x00000011000000030000000500000000, 0xffff, 0x7fd134f8e6cf46e9),
    // st1w {z0.s}, p0, [x0, z1.s, sxtw]
    (0xe541c000, 1025, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x69e131dc3e614a35),
    // st1w {z0.s}, p0, [x0, z1.s, sxtw #2]
    (0xe561c000, 1024, 0, 0x0000000200000002ffffffd800000009, 0x1101, 0x1f44bf20d420eb2d),
    // st1w {z0.s}, p0, [z1.s]
    (0xe560a020, 0, 32, 0x000003e90000044c0000041300000400, 0xffff, 0xdfda9e348333ec01),
    // st1w {z0.s}, p0, [z1.s, #124]
    (0xe57fa020, 0, 32, 0x000003e90000044c0000041300000400, 0x0111, 0xf2c96db90d493a75),
    // st1w {z0.d}, p0, [x0, z1.d, uxtw]
    (0xe5018000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x03249dcbb13c6dd5),
    // st1w {z0.d}, p0, [x0, z1.d, uxtw #2]
    (0xe5218000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x7e55da401eb954d1),
    // st1w {z0.d}, p0, [x0, z1.d, sxtw]
    (0xe501c000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0xbfbc68b7364257f5),
    // st1w {z0.d}, p0, [x0, z1.d, sxtw #2]
    (0xe521c000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0xb8a6cd90458c5d3d),
    // st1w {z0.d}, p0, [x0, z1.d]
    (0xe501a000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0xc5541915ce965b0d),
    // st1w {z0.d}, p0, [x0, z1.d, lsl #2]
    (0xe521a000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0xdfdd3de606f9a8a1),
    // st1w {z0.d}, p0, [z1.d]
    (0xe540a020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0xaf42ea6d30b4f65e),
    // st1w {z0.d}, p0, [z1.d, #124]
    (0xe55fa020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0xdfa750e5bfd71ce1),
    // st1d {z0.d}, p0, [x0, z1.d, uxtw]
    (0xe5818000, 1025, 0, 0x12345678000000117777777700000006, 0xffff, 0x929ff508a7ff9295),
    // st1d {z0.d}, p0, [x0, z1.d, uxtw #3]
    (0xe5a18000, 1024, 0, 0x12345678000000117777777700000006, 0xffff, 0x21b6b5b95ed3c2b5),
    // st1d {z0.d}, p0, [x0, z1.d, sxtw]
    (0xe581c000, 1025, 0, 0x12345678fffffff57777777700000006, 0x1101, 0xd84e22580c7ae825),
    // st1d {z0.d}, p0, [x0, z1.d, sxtw #3]
    (0xe5a1c000, 1024, 0, 0x12345678fffffff57777777700000006, 0x1101, 0x3e0b16782483b935),
    // st1d {z0.d}, p0, [x0, z1.d]
    (0xe581a000, 1027, 0, 0x0000000000000017fffffffffffffff7, 0xffff, 0xbab769f532c75ff3),
    // st1d {z0.d}, p0, [x0, z1.d, lsl #3]
    (0xe5a1a000, 1024, 0, 0x0000000000000017fffffffffffffff7, 0x0101, 0x0246a5b3cb18e655),
    // st1d {z0.d}, p0, [z1.d]
    (0xe5c0a020, 0, 64, 0x00000000000005fd00000000000005dc, 0xffff, 0xce57c903644514fe),
    // st1d {z0.d}, p0, [z1.d, #248]
    (0xe5dfa020, 0, 64, 0x00000000000005fd00000000000005dc, 0x0111, 0x1383c082b6d8ff1d),
];

/// The registers and memory a gather or scatter row starts from.
fn vector_address_setup(cpu: &mut Cpu, mem: &mut Memory, z0: u128, (offset, base_bits, z1): (u64, u32, u128), p0: u16) {
    fill_data_page(mem);
    let bases = match base_bits {
        32 => z1 + 0x0000_2000_0000_2000_0000_2000_0000_2000,
        64 => z1 + 0x0000_0000_0000_2000_0000_0000_0000_2000,
        _ => z1,
    };
    cpu.regs.write_q(0, z0);
    cpu.regs.write_q(1, bases);
    cpu.regs.write_x(0, 0x2000 + offset);
    cpu.regs.p[0] = p0;
}

#[test]
fn sve_gather_loads_match_qemu_on_all_tiers() {
    for &(word, offset, base_bits, z1, p0, expected) in GATHER_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, mem| {
                vector_address_setup(cpu, mem, 0x1111, (offset, base_bits, z1), p0);
            });
            assert_eq!(
                cpu.regs.read_q(0),
                expected,
                "tier {tier} word {word:08x} z1 {z1:032x} p0 {p0:04x}"
            );
        }
    }
}

#[test]
fn sve_scatter_stores_match_qemu_on_all_tiers() {
    for &(word, offset, base_bits, z1, p0, expected) in SCATTER_ROWS {
        for &tier in tiers() {
            let (_, mem) = run_program(tier, &[word, SVC0], |cpu, mem| {
                let source = 0x8f8e_8d8c_8b8a_8988_8786_8584_8382_8180;
                vector_address_setup(cpu, mem, source, (offset, base_bits, z1), p0);
            });
            let hash = (0..4096u64).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(mem.read_u8(0x2000 + b).unwrap())).wrapping_mul(0x100_0000_01b3)
            });
            assert_eq!(hash, expected, "tier {tier} word {word:08x} z1 {z1:032x} p0 {p0:04x}");
        }
    }
}

#[test]
fn sve_scatter_store_that_faults_writes_nothing() {
    // st1d {z0.d}, p0, [z1.d]: the second lane points at an unmapped page.
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
    mem.map_range(0x2000, 0x1000, Permission::READ_WRITE);
    mem.write_u32(0x1000, 0xe5c0_a020).unwrap();
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x1000;
    cpu.regs.write_q(0, u128::MAX);
    cpu.regs.write_q(1, (0x9_0000 << 64) | 0x2000);
    cpu.regs.p[0] = 0xffff;
    assert!(cpu.step(&mut mem).is_err());
    assert_eq!(mem.read_u64(0x2000).unwrap(), 0);
    cpu.regs.p[0] = 1;
    cpu.step(&mut mem).unwrap();
    assert_eq!(mem.read_u64(0x2000).unwrap(), u64::MAX);
}

#[test]
fn sve_unallocated_gathers_stay_unimplemented() {
    // The first-faulting gathers: ldff1b {z0.s}, p0/z, [x0, z1.s, uxtw] and ldff1b {z0.d}, p0/z, [x0, z1.d].
    for raw in [0x8401_6000u32, 0xc441_e000] {
        assert!(
            matches!(
                decoder::decode(raw),
                Instruction::Sve(SveOp::Gather {
                    zt: 0,
                    msz: 0,
                    signed: false,
                    first_fault: true,
                    ..
                })
            ),
            "{raw:08x} is a first-faulting ld1b gather"
        );
    }
    for raw in [
        0x8501_0000u32, // signed word load into S lanes
        0xc581_8000,    // signed doubleword load
        0x8501_8000,    // ldnt1sw into S lanes
        0xe5c0_2000,    // stnt1d with S lanes
        0xe5c0_8000,    // st1d with S lanes, 32-bit offsets
        0xe5e0_a000,    // st1d with S lanes, vector base
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// `(word, z0 to z2, p0, z0 afterwards)`, recorded from `qemu-aarch64` 8.2.2 at a 128-bit vector length.
#[rustfmt::skip]
const BIT_REDUCTION_ROWS: &[(u32, [u128; 3], u16, u128)] = &[
    // orv b0, p0, z1.b
    (0x04182020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x000000000000000000000000000000ff),
    // orv b0, p0, z1.b
    (0x04182020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x000000000000000000000000000000ff),
    // orv b0, p0, z1.b
    (0x04182020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // orv h0, p0, z1.h
    (0x04582020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x0000000000000000000000000000ffff),
    // orv h0, p0, z1.h
    (0x04582020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000000000000000ffff),
    // orv h0, p0, z1.h
    (0x04582020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // orv s0, p0, z1.s
    (0x04982020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x000000000000000000000000ffffffff),
    // orv s0, p0, z1.s
    (0x04982020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x000000000000000000000000ffffffff),
    // orv s0, p0, z1.s
    (0x04982020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // orv d0, p0, z1.d
    (0x04d82020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x0000000000000000ff017ffffffe81a3),
    // orv d0, p0, z1.d
    (0x04d82020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000ffffffffffffffff),
    // orv d0, p0, z1.d
    (0x04d82020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // eorv b0, p0, z1.b
    (0x04192020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x0000000000000000000000000000007f),
    // eorv b0, p0, z1.b
    (0x04192020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000000000000000000c),
    // eorv b0, p0, z1.b
    (0x04192020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // eorv h0, p0, z1.h
    (0x04592020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x000000000000000000000000000081fe),
    // eorv h0, p0, z1.h
    (0x04592020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000000000000000f00c),
    // eorv h0, p0, z1.h
    (0x04592020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // eorv s0, p0, z1.s
    (0x04992020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x000000000000000000000000002381dd),
    // eorv s0, p0, z1.s
    (0x04992020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000000000000000f00c),
    // eorv s0, p0, z1.s
    (0x04992020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // eorv d0, p0, z1.d
    (0x04d92020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x00000000000000007f01007f7f2281a2),
    // eorv d0, p0, z1.d
    (0x04d92020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000000000000000f00c),
    // eorv d0, p0, z1.d
    (0x04d92020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x00000000000000000000000000000000),
    // andv b0, p0, z1.b
    (0x041a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x00000000000000000000000000000000),
    // andv b0, p0, z1.b
    (0x041a2020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x000000000000000000000000000000f3),
    // andv b0, p0, z1.b
    (0x041a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x000000000000000000000000000000ff),
    // andv h0, p0, z1.h
    (0x045a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x00000000000000000000000000000000),
    // andv h0, p0, z1.h
    (0x045a2020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x00000000000000000000000000000ff3),
    // andv h0, p0, z1.h
    (0x045a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x0000000000000000000000000000ffff),
    // andv s0, p0, z1.s
    (0x049a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x00000000000000000000000080000000),
    // andv s0, p0, z1.s
    (0x049a2020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x000000000000000000000000ffff0ff3),
    // andv s0, p0, z1.s
    (0x049a2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x000000000000000000000000ffffffff),
    // andv d0, p0, z1.d
    (0x04da2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0xffff, 0x000000000000000080007f8080dc0001),
    // andv d0, p0, z1.d
    (0x04da2020, [0x00000000000000000000000000000005, 0xfffffffffffffff3ffffffffffff0fff, 0x00000000000000000000000000000000], 0x1111, 0x0000000000000000ffffffffffff0ff3),
    // andv d0, p0, z1.d
    (0x04da2020, [0x00000000000000000000000000000005, 0x80017ffffedc0123ff007f8081fe8081, 0x00000000000000000000000000000000], 0x0000, 0x0000000000000000ffffffffffffffff),
];

fn check_vector_rows(rows: &[(u32, [u128; 3], u16, u128)]) {
    for &(word, z, p0, expected) in rows {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, SVC0], |cpu, _| {
                for (r, value) in (0..3).zip(z) {
                    cpu.regs.write_q(r, value);
                }
                cpu.regs.p[0] = p0;
            });
            assert_eq!(
                cpu.regs.read_q(0),
                expected,
                "tier {tier} word {word:08x} z {z:032x?} p0 {p0:04x}"
            );
        }
    }
}

#[test]
fn sve_bitwise_reductions_match_qemu_on_all_tiers() {
    check_vector_rows(BIT_REDUCTION_ROWS);
}

#[rustfmt::skip]
const PRED_UNARY_ROWS: &[(u32, u128, u128, u16, u128)] = &[
    // sxtb z0.h, p0/m, z1.h
    (0x0450a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x0001ffffffdc00230000ff80fffeff81),
    // sxtb z0.h, p0/m, z1.h
    (0x0450a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdead0000ffffffff0123000189abcdef),
    // sxtb z0.s, p0/m, z1.s
    (0x0490a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x000000000000007800000000fffffffe),
    // sxtb z0.s, p0/m, z1.s
    (0x0490a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xffffffff00000023ffffff8089abcdef),
    // sxtb z0.d, p0/m, z1.d
    (0x04d0a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x0000000000000023ffffffffffffff81),
    // sxtb z0.d, p0/m, z1.d
    (0x04d0a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xffffffffffffffff0123456789abcdef),
    // uxtb z0.h, p0/m, z1.h
    (0x0451a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x000100ff00dc00230000008000fe0081),
    // uxtb z0.h, p0/m, z1.h
    (0x0451a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdead000000ff00ff0123000189abcdef),
    // uxtb z0.s, p0/m, z1.s
    (0x0491a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x000000000000007800000000000000fe),
    // uxtb z0.s, p0/m, z1.s
    (0x0491a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x000000ff000000230000008089abcdef),
    // uxtb z0.d, p0/m, z1.d
    (0x04d1a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000000000230000000000000081),
    // uxtb z0.d, p0/m, z1.d
    (0x04d1a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000000000ff0123456789abcdef),
    // sxth z0.s, p0/m, z1.s
    (0x0492a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00007fff0000012300007f80ffff8081),
    // sxth z0.s, p0/m, z1.s
    (0x0492a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000ffffffff0000000189abcdef),
    // sxth z0.d, p0/m, z1.d
    (0x04d2a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x0000000000005678fffffffffffffffe),
    // sxth z0.d, p0/m, z1.d
    (0x04d2a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000001230123456789abcdef),
    // uxth z0.s, p0/m, z1.s
    (0x0493a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00007fff0000012300007f8000008081),
    // uxth z0.s, p0/m, z1.s
    (0x0493a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x000000000000ffff0000000189abcdef),
    // uxth z0.d, p0/m, z1.d
    (0x04d3a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x0000000000005678000000000000fffe),
    // uxth z0.d, p0/m, z1.d
    (0x04d3a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000001230123456789abcdef),
    // sxtw z0.d, p0/m, z1.d
    (0x04d4a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0xfffffffffedc01230000000001fe8081),
    // sxtw z0.d, p0/m, z1.d
    (0x04d4a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xffffffffffffffff0123456789abcdef),
    // uxtw z0.d, p0/m, z1.d
    (0x04d5a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000fedc01230000000001fe8081),
    // uxtw z0.d, p0/m, z1.d
    (0x04d5a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000ffffffff0123456789abcdef),
    // cls z0.b, p0/m, z1.b
    (0x0418a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00060007060106010707000006060000),
    // cls z0.b, p0/m, z1.b
    (0x0418a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbe070707f0070123070607ab07ef),
    // cls z0.h, p0/m, z1.h
    (0x0458a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00000007000200000000000f000f000e),
    // cls z0.h, p0/m, z1.h
    (0x0458a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdead0000000600060123000089abcdef),
    // cls z0.s, p0/m, z1.s
    (0x0498a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000000000060000000700000006),
    // cls z0.s, p0/m, z1.s
    (0x0498a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x0000001f0000001f0000001e89abcdef),
    // cls z0.d, p0/m, z1.d
    (0x04d8a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00000000000000000000000000000000),
    // cls z0.d, p0/m, z1.d
    (0x04d8a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000000000123456789abcdef),
    // clz z0.b, p0/m, z1.b
    (0x0419a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00070100000007020008010007000000),
    // clz z0.b, p0/m, z1.b
    (0x0419a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbe080000f0000123080708ab08ef),
    // clz z0.h, p0/m, z1.h
    (0x0459a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00010000000300010000001000000000),
    // clz z0.h, p0/m, z1.h
    (0x0459a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdead0001000000070123000189abcdef),
    // clz z0.s, p0/m, z1.s
    (0x0499a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000000000000000000000000007),
    // clz z0.s, p0/m, z1.s
    (0x0499a020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000020000000000000001f89abcdef),
    // clz z0.d, p0/m, z1.d
    (0x04d9a020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00000000000000010000000000000000),
    // clz z0.d, p0/m, z1.d
    (0x04d9a020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000000000123456789abcdef),
    // cnt z0.b, p0/m, z1.b
    (0x041aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x01010708070501030800070101070102),
    // cnt z0.b, p0/m, z1.b
    (0x041aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbe000808f0080123000100ab00ef),
    // cnt z0.h, p0/m, z1.h
    (0x045aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x0008000800050008000100000010000f),
    // cnt z0.h, p0/m, z1.h
    (0x045aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdead000f000c00040123000889abcdef),
    // cnt z0.s, p0/m, z1.s
    (0x049aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x0000001100000010000000100000000b),
    // cnt z0.s, p0/m, z1.s
    (0x049aa020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000000000200000000189abcdef),
    // cnt z0.d, p0/m, z1.d
    (0x04daa020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x000000000000001d0000000000000020),
    // cnt z0.d, p0/m, z1.d
    (0x04daa020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000000210123456789abcdef),
    // cnot z0.b, p0/m, z1.b
    (0x041ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000000000000001000000000000),
    // cnot z0.b, p0/m, z1.b
    (0x041ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbe010000f0000123010001ab01ef),
    // cnot z0.h, p0/m, z1.h
    (0x045ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00000000000000000000000100000000),
    // cnot z0.h, p0/m, z1.h
    (0x045ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdead0000000000000123000089abcdef),
    // cnot z0.s, p0/m, z1.s
    (0x049ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x00000000000000000000000000000000),
    // cnot z0.s, p0/m, z1.s
    (0x049ba020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000001000000000000000089abcdef),
    // cnot z0.d, p0/m, z1.d
    (0x04dba020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00000000000000000000000000000000),
    // cnot z0.d, p0/m, z1.d
    (0x04dba020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x00000000000000000123456789abcdef),
    // not z0.b, p0/m, z1.b
    (0x041ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x7ffe80000123fedc00ff807ffe017f7e),
    // not z0.b, p0/m, z1.b
    (0x041ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbeff0000f0000123fffeffabffef),
    // not z0.h, p0/m, z1.h
    (0x045ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x807f00ffedcba9877fffffff00000001),
    // not z0.h, p0/m, z1.h
    (0x045ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdead80000123fedc0123807f89abcdef),
    // not z0.s, p0/m, z1.s
    (0x049ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x7ffe80000123fedc00ff807ffe017f7e),
    // not z0.s, p0/m, z1.s
    (0x049ea020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xffffffff00000000fffffffe89abcdef),
    // not z0.d, p0/m, z1.d
    (0x04dea020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x807f00ffedcba9877fffffff00000001),
    // not z0.d, p0/m, z1.d
    (0x04dea020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x7ffe80000123fedc0123456789abcdef),
    // revb z0.h, p0/m, z1.h
    (0x05648020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x0180ff7fdcfe230100ff807ffe018180),
    // revb z0.h, p0/m, z1.h
    (0x05648020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdead0000ffffffff0123010089abcdef),
    // revb z0.s, p0/m, z1.s
    (0x05a48020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x00ff807f7856341200000080feffffff),
    // revb z0.s, p0/m, z1.s
    (0x05a48020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xff7f01802301dcfe807f00ff89abcdef),
    // revb z0.d, p0/m, z1.d
    (0x05e48020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x2301dcfeff7f01808180fe01807f00ff),
    // revb z0.d, p0/m, z1.d
    (0x05e48020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xffffffff000000000123456789abcdef),
    // revh z0.s, p0/m, z1.s
    (0x05a58020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x7fff80010123fedc7f80ff00808101fe),
    // revh z0.s, p0/m, z1.s
    (0x05a58020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000ffffffff0001000089abcdef),
    // revh z0.d, p0/m, z1.d
    (0x05e58020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x56781234ff007f80fffeffff00008000),
    // revh z0.d, p0/m, z1.d
    (0x05e58020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0x0123fedc7fff80010123456789abcdef),
    // revw z0.d, p0/m, z1.d
    (0x05e68020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0xfedc012380017fff01fe8081ff007f80),
    // revw z0.d, p0/m, z1.d
    (0x05e68020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xffffffff000000000123456789abcdef),
    // rbit z0.b, p0/m, z1.b
    (0x05278020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0x0180feff7f3b80c4ff00fe01807f0181),
    // rbit z0.b, p0/m, z1.b
    (0x05278020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0xdeadbe00fffff0ff0123008000ab00ef),
    // rbit z0.h, p0/m, z1.h
    (0x05678020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x01fe00ff2c481e6a00010000ffff7fff),
    // rbit z0.h, p0/m, z1.h
    (0x05678020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xdeadfffe3b7fc480012301fe89abcdef),
    // rbit z0.s, p0/m, z1.s
    (0x05a78020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0xffff, 0xfffe8001c4803b7f01fe00ff81017f80),
    // rbit z0.s, p0/m, z1.s
    (0x05a78020, 0xdeadbeefcafef00d0123456789abcdef, 0x00000000ffffffff0000000100000000, 0x1d3a, 0x00000000ffffffff8000000089abcdef),
    // rbit z0.d, p0/m, z1.d
    (0x05e78020, 0xdeadbeefcafef00d0123456789abcdef, 0x7f80ff001234567880000000fffffffe, 0xffff, 0x1e6a2c4800ff01fe7fffffff00000001),
    // rbit z0.d, p0/m, z1.d
    (0x05e78020, 0xdeadbeefcafef00d0123456789abcdef, 0x80017ffffedc0123ff007f8001fe8081, 0x1d3a, 0xc4803b7ffffe80010123456789abcdef),
    // revb z0.s, p0/m, z0.s
    (0x05a48000, 0x80017ffffedc0123ff007f8001fe8081, 0x00000000000000000000000000000000, 0x1111, 0xff7f01802301dcfe807f00ff8180fe01),
    // uxtb z0.h, p0/m, z0.h
    (0x0451a000, 0x7f80ff001234567880000000fffffffe, 0x00000000000000000000000000000000, 0x5555, 0x00800000003400780000000000ff00fe),
];

#[test]
fn sve_predicated_unary_matches_qemu_on_all_tiers() {
    check_data_rows(PRED_UNARY_ROWS);
}

#[test]
fn sve_predicated_unary_unallocated_sizes_stay_unimplemented() {
    for raw in [
        0x0410_A020u32, // SXTB .B
        0x0452_A020,    // SXTH .H
        0x0494_A020,    // SXTW .S
        0x049F_A020,    // opcode 15
        0x0524_8020,    // REVB .B
        0x0565_8020,    // REVH .H
        0x05A6_8020,    // REVW .S
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

#[test]
fn sve_pr3_pred_logic_ptest_and_int_fp_compares_match_across_tiers() {
    // Tests PTRUE, PFALSE, PTEST, ANDS/ORR/BIC/EOR on predicates, CMP* (reg & imm), and FCM*.
    let code = [
        0x2598_E000, // ptrue p0.s (0x1111)
        0x2518_E401, // pfalse p1.b (0x0000)
        0x2481_A002, // cmpeq p2.s, p0/z, z0.s, z1.s
        0x2481_8013, // cmpgt p3.s, p0/z, z0.s, z1.s
        0x2585_8004, // cmpeq p4.s, p0/z, z0.s, #5
        0x6583_6045, // fcmeq p5.s, p0/z, z2.s, z3.s
        0x6583_4056, // fcmgt p6.s, p0/z, z2.s, z3.s
        0x2543_4047, // ands p7.b, p0/z, p2.b, p3.b
        0x2550_C040, // ptest p0, p2.b
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            // z0.s = [5, 10, -2, 7], z1.s = [5, 3, -4, 9]
            let z0 = u128::from(5u32)
                | (u128::from(10u32) << 32)
                | (u128::from((-2i32) as u32) << 64)
                | (u128::from(7u32) << 96);
            let z1 = u128::from(5u32)
                | (u128::from(3u32) << 32)
                | (u128::from((-4i32) as u32) << 64)
                | (u128::from(9u32) << 96);
            cpu.regs.write_q(0, z0);
            cpu.regs.write_q(1, z1);
            // z2.s = [1.0, NaN, -0.0, 4.0], z3.s = [1.0, 1.0, +0.0, 2.0]
            let z2 = u128::from(1.0f32.to_bits())
                | (u128::from(f32::NAN.to_bits()) << 32)
                | (u128::from((-0.0f32).to_bits()) << 64)
                | (u128::from(4.0f32.to_bits()) << 96);
            let z3 = u128::from(1.0f32.to_bits())
                | (u128::from(1.0f32.to_bits()) << 32)
                | (u128::from(0.0f32.to_bits()) << 64)
                | (u128::from(2.0f32.to_bits()) << 96);
            cpu.regs.write_q(2, z2);
            cpu.regs.write_q(3, z3);
        });
        assert_eq!(cpu.regs.p[0], 0x1111, "tier {tier}");
        assert_eq!(cpu.regs.p[1], 0x0000, "tier {tier}");
        assert_eq!(cpu.regs.p[2], 0x0001, "cmpeq tier {tier}");
        assert_eq!(cpu.regs.p[3], 0x0110, "cmpgt tier {tier}");
        assert_eq!(cpu.regs.p[4], 0x0001, "cmpeq #5 tier {tier}");
        assert_eq!(cpu.regs.p[5], 0x0101, "fcmeq (+0 == -0, NaN false) tier {tier}");
        assert_eq!(cpu.regs.p[6], 0x1000, "fcmgt tier {tier}");
        assert_eq!(cpu.regs.p[7], 0x0000, "ands tier {tier}");
        assert!(cpu.regs.pstate.n, "ptest N (first active bit of p2 is 1)");
        assert!(!cpu.regs.pstate.z, "ptest Z");
        assert!(cpu.regs.pstate.c, "ptest C (last active bit of p0 is bit 12, 0 in p2)");
        assert!(!cpu.regs.pstate.v, "ptest V");
    }
}

#[test]
fn sve_pr4_predicate_save_restore_immediates_minmax_and_reduce_all_tiers() {
    // Tests LDR/STR Pt, DUP/CPY imm, ABS/NEG/SMAX/UMAX/SMIN/UMIN,
    // FABS/FNEG/FSQRT/FMAX/FMIN/FMAXNM/FMINNM, and SMAXV/UMAXV/SMINV/UMINV.
    let code = [
        0xE580_0400, // str p0, [x0, #1, mul vl] (x0 + 2)
        0x8580_0402, // ldr p2, [x0, #1, mul vl]
        0x25B8_DF60, // dup z0.s, #-5 -> [-5, -5, -5, -5]
        0x0590_40E1, // cpy z1.s, p0/m, #7 (lanes masked by p0)
        0x0496_A003, // abs z3.s, p0/m, z0.s -> [5, 5, 5, 5] on active lanes
        0x0497_A064, // neg z4.s, p0/m, z3.s -> [-5, ...]
        0x0488_0023, // smax z3.s, p0/m, z3.s, z1.s -> max(5, 7) = 7
        0x048A_0083, // smin z3.s, p0/m, z3.s, z4.s -> min(7, -5) = -5
        0x0488_20A9, // smaxv s9, p0, z5.s (z5.s = [-10, 42, -3, 19])
        0x048A_20AA, // sminv s10, p0, z5.s
        0x0489_20AB, // umaxv s11, p0, z5.s
        0x048B_20AC, // uminv s12, p0, z5.s
        0x049C_A0C6, // fabs z6.s, p0/m, z6.s (z6.s = [-4.0, 9.0, NaN, -0.0])
        0x658D_A0C7, // fsqrt z7.s, p0/m, z6.s -> [2.0, 3.0, NaN, +0.0]
        0x6584_8107, // fmaxnm z7.s, p0/m, z7.s, z8.s (z8.s = [1.0, 5.0, 11.0, -0.0])
        0x6587_8107, // fmin z7.s, p0/m, z7.s, z8.s (z7 lane2 becomes 11.0, then fmin with 11.0 -> 11.0)
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, mem) = run_program(tier, &code, |cpu, mem| {
            cpu.regs.x[0] = 0x2000;
            mem.write_u64(0x2000, 0).unwrap();
            cpu.regs.p[0] = 0x1111; // all 4 .s lanes active
            let z5 = u128::from((-10i32) as u32)
                | (u128::from(42u32) << 32)
                | (u128::from((-3i32) as u32) << 64)
                | (u128::from(19u32) << 96);
            cpu.regs.write_q(5, z5);
            let qnan = 0x7fc0_0000u32;
            let z6 = u128::from((-4.0f32).to_bits())
                | (u128::from(9.0f32.to_bits()) << 32)
                | (u128::from(qnan) << 64)
                | (u128::from((-0.0f32).to_bits()) << 96);
            cpu.regs.write_q(6, z6);
            let z8 = u128::from(1.0f32.to_bits())
                | (u128::from(5.0f32.to_bits()) << 32)
                | (u128::from(11.0f32.to_bits()) << 64)
                | (u128::from((-0.0f32).to_bits()) << 96);
            cpu.regs.write_q(8, z8);
        });
        assert_eq!(mem.read_u16(0x2002).unwrap(), 0x1111, "str p0 tier {tier}");
        assert_eq!(cpu.regs.p[2], 0x1111, "ldr p2 tier {tier}");
        assert_eq!(cpu.regs.read_q(0) as u32, (-5i32) as u32, "dup imm tier {tier}");
        assert_eq!(cpu.regs.read_q(1) as u32, 7, "cpy imm tier {tier}");
        assert_eq!(cpu.regs.read_q(3) as u32, (-5i32) as u32, "smax/smin tier {tier}");
        assert_eq!(cpu.regs.v[9] as u32, 42, "smaxv tier {tier}");
        assert_eq!(cpu.regs.v[10] as u32, (-10i32) as u32, "sminv tier {tier}");
        assert_eq!(cpu.regs.v[11] as u32, (-3i32) as u32, "umaxv tier {tier}");
        assert_eq!(cpu.regs.v[12] as u32, 19, "uminv tier {tier}");
        let z7 = cpu.regs.read_q(7);
        assert_eq!(f32::from_bits(z7 as u32), 1.0, "tier {tier}");
        assert_eq!(f32::from_bits((z7 >> 32) as u32), 5.0, "tier {tier}");
        assert_eq!(
            f32::from_bits((z7 >> 64) as u32),
            11.0,
            "fmaxnm(qNaN, 11.0)=11.0 tier {tier}"
        );
        assert_eq!(
            (z7 >> 96) as u32,
            (-0.0f32).to_bits(),
            "fmin(+0.0, -0.0)=-0.0 tier {tier}"
        );
    }
}

#[test]
fn sve_pr5_fp_reduce_cntp_compact_and_brk_all_tiers() {
    // Tests FADDV/FMAXNMV/FMINNMV/FMAXV/FMINV, CNTP, COMPACT (.s), BRKA/BRKB/BRKAS/BRKBS.
    let code = [
        0x6580_2022, // faddv s2, p0, z1.s
        0x6584_2023, // fmaxnmv s3, p0, z1.s
        0x6585_2024, // fminnmv s4, p0, z1.s
        0x6586_2025, // fmaxv s5, p0, z1.s
        0x6587_2026, // fminv s6, p0, z1.s
        0x25A0_8020, // cntp x0, p0, p1.s (p0=0x1111, p1=0x1010 -> 2 lanes)
        0x25A0_8433, // cntp x19, p1, p1.s (p1=0x1010 -> 2 lanes)
        0x05A1_8427, // compact z7.s, p1, z1.s (packs lanes 1 and 3 to lanes 0 and 1, zeroes upper)
        0x2510_4043, // brka p3.b, p0/z, p2.b (p0=0xffff, p2=0x0008 -> 0x000f)
        0x2590_4044, // brkb p4.b, p0/z, p2.b (p0=0xffff, p2=0x0008 -> 0x0007)
        0x2550_4045, // brkas p5.b, p0/z, p2.b
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            cpu.regs.p[0] = 0x1111; // all 4 .s lanes
            cpu.regs.p[1] = 0x1010; // lanes 1 and 3 active
            cpu.regs.p[2] = 0x0008; // byte 3 true
            // z1.s = [1.5, -2.0, 10.0, 4.5]
            let z1 = u128::from(1.5f32.to_bits())
                | (u128::from((-2.0f32).to_bits()) << 32)
                | (u128::from(10.0f32.to_bits()) << 64)
                | (u128::from(4.5f32.to_bits()) << 96);
            cpu.regs.write_q(1, z1);
            // Set p0 = 0xffff for BRKA/BRKB? Wait: faddv..cntp need p0=0x1111,
            // so for p0=0x1111 (bytes 0,4,8,12) and p2=0x0100 (byte 8):
            // Wait with p0=0x1111 and p2=0x0008 (byte 3 inactive in p0): both BRKA & BRKB give 0x1111!
            // That's tested cleanly, or let's use p6=0xffff? Wait brka uses p0/z = bits[13:10]=0000!
            // Using p2=0x0100 (byte 8 is active in p0=0x1111!):
            // BRKA(0x1111, 0x0100) = 0x0111 (bytes 0,4,8), BRKB(0x1111, 0x0100) = 0x0011 (bytes 0,4)!
            cpu.regs.p[2] = 0x0100;
        });
        assert_eq!(f32::from_bits(cpu.regs.v[2] as u32), 14.0, "faddv tier {tier}");
        assert_eq!(f32::from_bits(cpu.regs.v[3] as u32), 10.0, "fmaxnmv tier {tier}");
        assert_eq!(f32::from_bits(cpu.regs.v[4] as u32), -2.0, "fminnmv tier {tier}");
        assert_eq!(f32::from_bits(cpu.regs.v[5] as u32), 10.0, "fmaxv tier {tier}");
        assert_eq!(f32::from_bits(cpu.regs.v[6] as u32), -2.0, "fminv tier {tier}");
        assert_eq!(cpu.regs.x[0], 2, "cntp x0 tier {tier}");
        assert_eq!(cpu.regs.x[19], 2, "cntp x19 tier {tier}");
        let z7 = cpu.regs.read_q(7);
        assert_eq!(f32::from_bits(z7 as u32), -2.0, "compact lane 0 tier {tier}");
        assert_eq!(f32::from_bits((z7 >> 32) as u32), 4.5, "compact lane 1 tier {tier}");
        assert_eq!((z7 >> 64) as u64, 0, "compact upper zeroed tier {tier}");
        assert_eq!(cpu.regs.p[3], 0x0111, "brka tier {tier}");
        assert_eq!(cpu.regs.p[4], 0x0011, "brkb tier {tier}");
        assert_eq!(cpu.regs.p[5], 0x0111, "brkas tier {tier}");
        assert!(cpu.regs.pstate.n, "brkas N tier {tier}");
        assert!(!cpu.regs.pstate.z, "brkas Z tier {tier}");
    }
}

#[test]
fn sve_pred_shift_imm_b_h_s_d_execute_across_all_tiers() {
    // LSL/LSR/ASR Zdn.<T>, Pg/M, Zdn.<T>, #imm for every element size, with expected lanes
    // computed independently in plain Rust. Encoding per the Arm ARM: tsz:imm3 = 2*bits - shift
    // (right) or bits + shift (left), with tszh in [23:22], tszl in [9:8], imm3 in [7:5].
    const INPUT: u128 = 0x8123_4567_89AB_CDEF_F0E1_D2C3_B4A5_9687;
    let ptrue = [0x2518_E3E0u32, 0x2558_E3E0, 0x2598_E3E0, 0x25D8_E3E0];
    for esize in 0..4u32 {
        let bits = 8u32 << esize;
        let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        let lanes = 128 / bits;
        for (lu, name) in [(0b11u32, "lsl"), (0b01, "lsr"), (0b00, "asr")] {
            let shifts: Vec<u32> = if lu == 0b11 {
                vec![0, 1, bits / 2, bits - 1]
            } else {
                vec![1, bits / 2, bits - 1, bits]
            };
            for shift in shifts {
                let v = if lu == 0b11 { bits + shift } else { 2 * bits - shift };
                let (tsz, imm3) = (v >> 3, v & 7);
                let word = 0x0400_8000 | ((tsz >> 2) << 22) | (lu << 16) | ((tsz & 3) << 8) | (imm3 << 5);
                let mut expect = 0u128;
                for i in 0..lanes {
                    let a = ((INPUT >> (i * bits)) as u64) & mask;
                    let signed = ((a << (64 - bits)) as i64) >> (64 - bits);
                    let r = match lu {
                        0b11 => a.checked_shl(shift).unwrap_or(0) & mask,
                        0b01 => a >> shift.min(63),
                        _ => (signed >> shift.min(63)) as u64 & mask,
                    };
                    let r = if lu == 0b01 && shift >= 64 { 0 } else { r };
                    expect |= u128::from(r) << (i * bits);
                }
                let code = [ptrue[esize as usize], word, 0xD400_0001];
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &code, |cpu, _| cpu.regs.write_q(0, INPUT));
                    assert_eq!(
                        cpu.regs.read_q(0),
                        expect,
                        "tier {tier} {name} esize {esize} #{shift} word {word:#010x}"
                    );
                }
            }
        }
    }
}

#[test]
fn sve_asr_d_0x04c08000_shifts_by_32_across_all_tiers() {
    // 0x04c08000 = asr z0.d, p0/m, z0.d, #32 (not #64).
    let code = [0x25D8_E3E0, 0x04C0_8000, 0xD400_0001];
    let input: u128 = (0x8000_0001_FFFF_FFFFu128 << 64) | 0x7FFF_FFFF_0000_0000;
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| cpu.regs.write_q(0, input));
        let z0 = cpu.regs.read_q(0);
        assert_eq!(z0 as u64, 0x0000_0000_7FFF_FFFF, "tier {tier}");
        assert_eq!((z0 >> 64) as u64, 0xFFFF_FFFF_8000_0001, "tier {tier}");
    }
}

// ---- PR 6: ZIP/UZP/TRN, EXT, TBL and REV ----

fn pr6_vec(elems: &[u64], bits: u32) -> u128 {
    let width = (bits / 8) as usize;
    let mut bytes = [0u8; 16];
    for (i, e) in elems.iter().enumerate() {
        bytes[i * width..(i + 1) * width].copy_from_slice(&e.to_le_bytes()[..width]);
    }
    u128::from_le_bytes(bytes)
}

/// Deterministic, well-mixed element value (splitmix64) truncated to the element width.
fn pr6_val(seed: u64, i: usize, bits: u32) -> u64 {
    let mut z = seed.wrapping_add((i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    if bits == 64 { z } else { z & ((1u64 << bits) - 1) }
}

/// Reference ZIP/UZP/TRN over plain per-element arrays. `kind`: 0 zip1, 1 zip2, 2 uzp1, 3 uzp2, 4 trn1, 5 trn2.
fn pr6_model_perm(kind: u32, n: &[u64], m: &[u64]) -> Vec<u64> {
    let lanes = n.len();
    let mut d = vec![0u64; lanes];
    match kind {
        0 | 1 => {
            let start = if kind == 1 { lanes / 2 } else { 0 };
            for i in 0..lanes / 2 {
                d[2 * i] = n[start + i];
                d[2 * i + 1] = m[start + i];
            }
        }
        2 | 3 => {
            let mut concat = n.to_vec();
            concat.extend_from_slice(m);
            let first = (kind - 2) as usize;
            for (i, slot) in d.iter_mut().enumerate() {
                *slot = concat[2 * i + first];
            }
        }
        _ => {
            let off = (kind - 4) as usize;
            for i in 0..lanes / 2 {
                d[2 * i] = n[2 * i + off];
                d[2 * i + 1] = m[2 * i + off];
            }
        }
    }
    d
}

/// Predicate bits as a per-bit array (bit i = predicate bit i), then regrouped into
/// `1 << esize`-bit chunks. Each chunk is a `Vec<bool>` so no bit is canonicalised.
fn pr6_pred_chunks(p: u16, esize: u32) -> Vec<Vec<bool>> {
    let bits: Vec<bool> = (0..16).map(|i| (p >> i) & 1 == 1).collect();
    bits.chunks(1 << esize).map(|c| c.to_vec()).collect()
}

fn pr6_pred_from_chunks(chunks: &[Vec<bool>]) -> u16 {
    let mut p = 0u16;
    for (i, b) in chunks.iter().flatten().enumerate() {
        if *b {
            p |= 1 << i;
        }
    }
    p
}

fn pr6_enc_perm(opc: u32, esize: u32, zd: u32, zn: u32, zm: u32) -> u32 {
    0x0520_6000 | (esize << 22) | (zm << 16) | (opc << 10) | (zn << 5) | zd
}

fn pr6_enc_perm_pred(opc: u32, esize: u32, pd: u32, pn: u32, pm: u32) -> u32 {
    0x0520_4000 | (esize << 22) | (pm << 16) | (opc << 10) | (pn << 5) | pd
}

fn pr6_enc_ext(imm: u32, zdn: u32, zm: u32) -> u32 {
    0x0520_0000 | ((imm >> 3) << 16) | ((imm & 7) << 10) | (zm << 5) | zdn
}

fn pr6_enc_tbl(esize: u32, zd: u32, zn: u32, zm: u32) -> u32 {
    0x0520_3000 | (esize << 22) | (zm << 16) | (zn << 5) | zd
}

fn pr6_enc_rev(esize: u32, zd: u32, zn: u32) -> u32 {
    0x0538_3800 | (esize << 22) | (zn << 5) | zd
}

fn pr6_enc_rev_pred(esize: u32, pd: u32, pn: u32) -> u32 {
    0x0534_4000 | (esize << 22) | (pn << 5) | pd
}

const SVC0: u32 = 0xD400_0001;

#[test]
fn sve_pr6_zip_uzp_trn_ext_tbl_rev_all_tiers() {
    // The encoder helpers must reproduce the clang/llvm-objdump words used by the decode test.
    assert_eq!(pr6_enc_perm(0, 0, 0, 1, 2), 0x0522_6020);
    assert_eq!(pr6_enc_perm(5, 3, 0, 1, 2), 0x05E2_7420);
    assert_eq!(pr6_enc_perm_pred(2, 1, 0, 1, 2), 0x0562_4820);
    assert_eq!(pr6_enc_ext(3, 0, 1), 0x0520_0C20);
    assert_eq!(pr6_enc_tbl(2, 0, 1, 2), 0x05A2_3020);
    assert_eq!(pr6_enc_rev(2, 0, 1), 0x05B8_3820);
    assert_eq!(pr6_enc_rev_pred(1, 0, 1), 0x0574_4020);

    let kind_names = ["zip1", "zip2", "uzp1", "uzp2", "trn1", "trn2"];

    // ---- Vector ZIP/UZP/TRN: model comparison for every kind and element size ----
    for &tier in tiers() {
        for kind in 0..6u32 {
            for esize in 0..4u32 {
                let bits = 8u32 << esize;
                let lanes = (128 / bits) as usize;
                let n: Vec<u64> = (0..lanes).map(|i| pr6_val(0x1111, i, bits)).collect();
                let m: Vec<u64> = (0..lanes).map(|i| pr6_val(0x2222, i, bits)).collect();
                let want = pr6_vec(&pr6_model_perm(kind, &n, &m), bits);
                let (nv, mv) = (pr6_vec(&n, bits), pr6_vec(&m, bits));
                // Distinct destination: sources must be preserved, the old destination discarded.
                let (cpu, _) = run_program(tier, &[pr6_enc_perm(kind, esize, 0, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(0, !0u128);
                    cpu.regs.write_q(1, nv);
                    cpu.regs.write_q(2, mv);
                });
                let tag = format!("{} esize={esize} tier {tier}", kind_names[kind as usize]);
                assert_eq!(cpu.regs.read_q(0), want, "{tag}");
                assert_eq!(cpu.regs.read_q(1), nv, "{tag} zn preserved");
                assert_eq!(cpu.regs.read_q(2), mv, "{tag} zm preserved");
                // Destination aliasing Zn, and aliasing Zm.
                let (cpu, _) = run_program(tier, &[pr6_enc_perm(kind, esize, 1, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(1, nv);
                    cpu.regs.write_q(2, mv);
                });
                assert_eq!(cpu.regs.read_q(1), want, "{tag} zd==zn");
                let (cpu, _) = run_program(tier, &[pr6_enc_perm(kind, esize, 2, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(1, nv);
                    cpu.regs.write_q(2, mv);
                });
                assert_eq!(cpu.regs.read_q(2), want, "{tag} zd==zm");
                // Same register for both sources.
                let (cpu, _) = run_program(tier, &[pr6_enc_perm(kind, esize, 0, 1, 1), SVC0], |cpu, _| {
                    cpu.regs.write_q(1, nv);
                });
                assert_eq!(
                    cpu.regs.read_q(0),
                    pr6_vec(&pr6_model_perm(kind, &n, &n), bits),
                    "{tag} zn==zm"
                );
            }
        }
    }

    // ---- Vector ZIP/UZP/TRN: hand-written literal expectations ----
    let le = |b: [u8; 16]| u128::from_le_bytes(b);
    let n_b = le(core::array::from_fn(|i| 0x10 + i as u8));
    let m_b = le(core::array::from_fn(|i| 0x20 + i as u8));
    let h = |a: [u16; 8]| pr6_vec(&a.map(u64::from), 16);
    let w = |a: [u32; 4]| pr6_vec(&a.map(u64::from), 32);
    let d = |a: [u64; 2]| pr6_vec(&a, 64);
    let n_h = h([1, 2, 3, 4, 5, 6, 7, 8]);
    let m_h = h([9, 10, 11, 12, 13, 14, 15, 16]);
    let n_s = w([1, 2, 3, 4]);
    let m_s = w([5, 6, 7, 8]);
    let n_d = d([0xA0A1_A2A3_A4A5_A6A7, 0xB0B1_B2B3_B4B5_B6B7]);
    let m_d = d([0xC0C1_C2C3_C4C5_C6C7, 0xD0D1_D2D3_D4D5_D6D7]);
    #[rustfmt::skip]
    let literals: Vec<(u32, u32, u128, u128, u128)> = vec![
        // (kind, esize, zn, zm, expected)
        (0, 0, n_b, m_b, le([0x10,0x20,0x11,0x21,0x12,0x22,0x13,0x23,0x14,0x24,0x15,0x25,0x16,0x26,0x17,0x27])),
        (1, 0, n_b, m_b, le([0x18,0x28,0x19,0x29,0x1a,0x2a,0x1b,0x2b,0x1c,0x2c,0x1d,0x2d,0x1e,0x2e,0x1f,0x2f])),
        (2, 0, n_b, m_b, le([0x10,0x12,0x14,0x16,0x18,0x1a,0x1c,0x1e,0x20,0x22,0x24,0x26,0x28,0x2a,0x2c,0x2e])),
        (3, 0, n_b, m_b, le([0x11,0x13,0x15,0x17,0x19,0x1b,0x1d,0x1f,0x21,0x23,0x25,0x27,0x29,0x2b,0x2d,0x2f])),
        (4, 0, n_b, m_b, le([0x10,0x20,0x12,0x22,0x14,0x24,0x16,0x26,0x18,0x28,0x1a,0x2a,0x1c,0x2c,0x1e,0x2e])),
        (5, 0, n_b, m_b, le([0x11,0x21,0x13,0x23,0x15,0x25,0x17,0x27,0x19,0x29,0x1b,0x2b,0x1d,0x2d,0x1f,0x2f])),
        (0, 1, n_h, m_h, h([1, 9, 2, 10, 3, 11, 4, 12])),
        (1, 1, n_h, m_h, h([5, 13, 6, 14, 7, 15, 8, 16])),
        (2, 1, n_h, m_h, h([1, 3, 5, 7, 9, 11, 13, 15])),
        (3, 1, n_h, m_h, h([2, 4, 6, 8, 10, 12, 14, 16])),
        (4, 1, n_h, m_h, h([1, 9, 3, 11, 5, 13, 7, 15])),
        (5, 1, n_h, m_h, h([2, 10, 4, 12, 6, 14, 8, 16])),
        (0, 2, n_s, m_s, w([1, 5, 2, 6])),
        (1, 2, n_s, m_s, w([3, 7, 4, 8])),
        (2, 2, n_s, m_s, w([1, 3, 5, 7])),
        (3, 2, n_s, m_s, w([2, 4, 6, 8])),
        (4, 2, n_s, m_s, w([1, 5, 3, 7])),
        (5, 2, n_s, m_s, w([2, 6, 4, 8])),
        (0, 3, n_d, m_d, d([0xA0A1_A2A3_A4A5_A6A7, 0xC0C1_C2C3_C4C5_C6C7])),
        (1, 3, n_d, m_d, d([0xB0B1_B2B3_B4B5_B6B7, 0xD0D1_D2D3_D4D5_D6D7])),
        (2, 3, n_d, m_d, d([0xA0A1_A2A3_A4A5_A6A7, 0xC0C1_C2C3_C4C5_C6C7])),
        (3, 3, n_d, m_d, d([0xB0B1_B2B3_B4B5_B6B7, 0xD0D1_D2D3_D4D5_D6D7])),
        (4, 3, n_d, m_d, d([0xA0A1_A2A3_A4A5_A6A7, 0xC0C1_C2C3_C4C5_C6C7])),
        (5, 3, n_d, m_d, d([0xB0B1_B2B3_B4B5_B6B7, 0xD0D1_D2D3_D4D5_D6D7])),
    ];
    for &tier in tiers() {
        for &(kind, esize, zn, zm, want) in &literals {
            let (cpu, _) = run_program(tier, &[pr6_enc_perm(kind, esize, 3, 1, 2), SVC0], |cpu, _| {
                cpu.regs.write_q(1, zn);
                cpu.regs.write_q(2, zm);
            });
            assert_eq!(
                cpu.regs.read_q(3),
                want,
                "literal {} esize={esize} tier {tier}",
                kind_names[kind as usize]
            );
        }
    }

    // ---- Predicate ZIP/UZP/TRN: chunk model, including non-canonical (non-lane-leading) bits ----
    let pred_inputs: [(u16, u16); 4] = [(0xA3C5, 0x5E91), (0x0000, 0xFFFF), (0xFFFF, 0x0000), (0x1234, 0xABCD)];
    for &tier in tiers() {
        for kind in 0..6u32 {
            for esize in 0..4u32 {
                for &(pn, pm) in &pred_inputs {
                    let nc = pr6_pred_chunks(pn, esize);
                    let mc = pr6_pred_chunks(pm, esize);
                    // Reuse the vector model on chunk indices, then map back to the chunk contents.
                    let n_idx: Vec<u64> = (0..nc.len() as u64).collect();
                    let m_idx: Vec<u64> = (0..nc.len() as u64).map(|i| i + 100).collect();
                    let out: Vec<Vec<bool>> = pr6_model_perm(kind, &n_idx, &m_idx)
                        .iter()
                        .map(|&s| {
                            if s >= 100 {
                                mc[(s - 100) as usize].clone()
                            } else {
                                nc[s as usize].clone()
                            }
                        })
                        .collect();
                    let want = pr6_pred_from_chunks(&out);
                    let (cpu, _) = run_program(tier, &[pr6_enc_perm_pred(kind, esize, 0, 1, 2), SVC0], |cpu, _| {
                        cpu.regs.p[0] = 0xFFFF;
                        cpu.regs.p[1] = pn;
                        cpu.regs.p[2] = pm;
                    });
                    let tag = format!(
                        "p{} esize={esize} n={pn:04x} m={pm:04x} tier {tier}",
                        kind_names[kind as usize]
                    );
                    assert_eq!(cpu.regs.p[0], want, "{tag}");
                    assert_eq!((cpu.regs.p[1], cpu.regs.p[2]), (pn, pm), "{tag} sources preserved");
                    // Destination aliasing Pn.
                    let (cpu, _) = run_program(tier, &[pr6_enc_perm_pred(kind, esize, 1, 1, 2), SVC0], |cpu, _| {
                        cpu.regs.p[1] = pn;
                        cpu.regs.p[2] = pm;
                    });
                    assert_eq!(cpu.regs.p[1], want, "{tag} pd==pn");
                }
            }
        }
    }

    // ---- Predicate literals (hand-derived chunk by chunk) ----
    // (kind, esize, pn, pm, expected)
    #[rustfmt::skip]
    let pred_literals: [(u32, u32, u16, u16, u16); 15] = [
        // .b, n bits 0..7 set, m clear
        (0, 0, 0x00FF, 0x0000, 0x5555),
        (1, 0, 0x00FF, 0x0000, 0x0000),
        (2, 0, 0x00FF, 0x0000, 0x000F),
        (3, 0, 0x00FF, 0x0000, 0x000F),
        (4, 0, 0x00FF, 0x0000, 0x0055),
        // .s: nibble chunks n=[4,3,2,1] m=[D,C,B,A]
        (0, 2, 0x1234, 0xABCD, 0xC3D4),
        (1, 2, 0x1234, 0xABCD, 0xA1B2),
        (2, 2, 0x1234, 0xABCD, 0xBD24),
        (3, 2, 0x1234, 0xABCD, 0xAC13),
        (4, 2, 0x1234, 0xABCD, 0xB2D4),
        (5, 2, 0x1234, 0xABCD, 0xA1C3),
        // .d: byte chunks n=[34,12] m=[CD,AB]
        (0, 3, 0x1234, 0xABCD, 0xCD34),
        (1, 3, 0x1234, 0xABCD, 0xAB12),
        (4, 3, 0x1234, 0xABCD, 0xCD34),
        (5, 3, 0x1234, 0xABCD, 0xAB12),
    ];
    for &tier in tiers() {
        for &(kind, esize, pn, pm, want) in &pred_literals {
            let (cpu, _) = run_program(tier, &[pr6_enc_perm_pred(kind, esize, 3, 4, 5), SVC0], |cpu, _| {
                cpu.regs.p[4] = pn;
                cpu.regs.p[5] = pm;
            });
            assert_eq!(
                cpu.regs.p[3], want,
                "pred literal {} esize={esize} tier {tier}",
                kind_names[kind as usize]
            );
        }
    }

    // ---- EXT (destructive) ----
    let ext_lo = le(core::array::from_fn(|i| 0x10 + i as u8));
    let ext_hi = le(core::array::from_fn(|i| 0x20 + i as u8));
    for &tier in tiers() {
        for imm in [0u32, 1, 3, 7, 8, 14, 15, 16, 17, 31, 32, 100, 255] {
            // Model: 32-byte concatenation Zm:Zdn (Zdn low), 16 bytes starting at imm (0 if imm >= 16).
            let mut concat = ext_lo.to_le_bytes().to_vec();
            concat.extend_from_slice(&ext_hi.to_le_bytes());
            let pos = if imm >= 16 { 0 } else { imm as usize };
            let want = u128::from_le_bytes(concat[pos..pos + 16].try_into().unwrap());
            let (cpu, _) = run_program(tier, &[pr6_enc_ext(imm, 0, 1), SVC0], |cpu, _| {
                cpu.regs.write_q(0, ext_lo);
                cpu.regs.write_q(1, ext_hi);
            });
            assert_eq!(cpu.regs.read_q(0), want, "ext #{imm} tier {tier}");
            assert_eq!(cpu.regs.read_q(1), ext_hi, "ext #{imm} zm preserved, tier {tier}");
        }
        // Literals.
        let lit = |imm: u32, b: [u8; 16]| {
            let (cpu, _) = run_program(tier, &[pr6_enc_ext(imm, 0, 1), SVC0], |cpu, _| {
                cpu.regs.write_q(0, ext_lo);
                cpu.regs.write_q(1, ext_hi);
            });
            assert_eq!(
                cpu.regs.read_q(0),
                u128::from_le_bytes(b),
                "ext literal #{imm} tier {tier}"
            );
        };
        lit(0, core::array::from_fn(|i| 0x10 + i as u8));
        lit(
            3,
            [
                0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x22,
            ],
        );
        lit(
            15,
            [
                0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x2c, 0x2d, 0x2e,
            ],
        );
        lit(16, core::array::from_fn(|i| 0x10 + i as u8));
        lit(255, core::array::from_fn(|i| 0x10 + i as u8));
        // EXT with Zm == Zdn rotates the register (imm 5, bytes 0..15).
        let (cpu, _) = run_program(tier, &[pr6_enc_ext(5, 0, 0), SVC0], |cpu, _| {
            cpu.regs.write_q(0, ext_lo);
        });
        assert_eq!(
            cpu.regs.read_q(0),
            u128::from_le_bytes([
                0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x10, 0x11, 0x12, 0x13, 0x14
            ]),
            "ext rotate tier {tier}"
        );
    }

    // ---- TBL (one register) ----
    for &tier in tiers() {
        for esize in 0..4u32 {
            let bits = 8u32 << esize;
            let lanes = (128 / bits) as usize;
            let all_ones = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
            let top_plus_one = (1u64 << (bits - 1)) | 1;
            let table: Vec<u64> = (0..lanes).map(|i| pr6_val(0x3333, i, bits) | 1).collect();
            let l = lanes as u64;
            let mut idx_sets: Vec<Vec<u64>> = vec![
                (0..l).rev().collect(),                    // reversed in-range
                (0..l).map(|i| (i * 3 + 1) % l).collect(), // permuted in-range (repeats)
                (0..lanes)
                    .map(|i| [0, l - 1, l, l + 1, all_ones, top_plus_one][i % 6])
                    .collect(),
            ];
            if bits == 64 {
                // Low 32 bits would be a valid index if the index were truncated.
                idx_sets.push(vec![1 << 32, 0x8000_0000_0000_0001]);
                idx_sets.push(vec![1, u64::MAX]);
            }
            for idx in idx_sets {
                let want: Vec<u64> = idx.iter().map(|&i| if i < l { table[i as usize] } else { 0 }).collect();
                let (tv, iv) = (pr6_vec(&table, bits), pr6_vec(&idx, bits));
                let (cpu, _) = run_program(tier, &[pr6_enc_tbl(esize, 0, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(0, !0u128);
                    cpu.regs.write_q(1, tv);
                    cpu.regs.write_q(2, iv);
                });
                assert_eq!(
                    cpu.regs.read_q(0),
                    pr6_vec(&want, bits),
                    "tbl esize={esize} idx={idx:x?} tier {tier}"
                );
                // Destination aliasing the table register, and the index register.
                let (cpu, _) = run_program(tier, &[pr6_enc_tbl(esize, 1, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(1, tv);
                    cpu.regs.write_q(2, iv);
                });
                assert_eq!(
                    cpu.regs.read_q(1),
                    pr6_vec(&want, bits),
                    "tbl zd==zn esize={esize} tier {tier}"
                );
                let (cpu, _) = run_program(tier, &[pr6_enc_tbl(esize, 2, 1, 2), SVC0], |cpu, _| {
                    cpu.regs.write_q(1, tv);
                    cpu.regs.write_q(2, iv);
                });
                assert_eq!(
                    cpu.regs.read_q(2),
                    pr6_vec(&want, bits),
                    "tbl zd==zm esize={esize} tier {tier}"
                );
            }
        }
        // Literals. .s: table [1,2,3,4], index [3,2,4,0xFFFF_FFFF] -> [4,3,0,0]
        let (cpu, _) = run_program(tier, &[pr6_enc_tbl(2, 0, 1, 2), SVC0], |cpu, _| {
            cpu.regs.write_q(1, w([1, 2, 3, 4]));
            cpu.regs.write_q(2, w([3, 2, 4, 0xFFFF_FFFF]));
        });
        assert_eq!(cpu.regs.read_q(0), w([4, 3, 0, 0]), "tbl.s literal tier {tier}");
        // .b: table 0x10.., index [0,15,16,255,1,...]: out-of-range gives 0.
        let (cpu, _) = run_program(tier, &[pr6_enc_tbl(0, 0, 1, 2), SVC0], |cpu, _| {
            cpu.regs.write_q(1, ext_lo);
            cpu.regs
                .write_q(2, le([0, 15, 16, 255, 1, 14, 0x80, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        });
        assert_eq!(
            cpu.regs.read_q(0),
            le([
                0x10, 0x1f, 0, 0, 0x11, 0x1e, 0, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a
            ]),
            "tbl.b literal tier {tier}"
        );
        // .d: index 2 is out of range; high index bits count (1<<32 is not index 0).
        let (cpu, _) = run_program(tier, &[pr6_enc_tbl(3, 0, 1, 2), SVC0], |cpu, _| {
            cpu.regs.write_q(1, n_d);
            cpu.regs.write_q(2, d([1, 1 << 32]));
        });
        assert_eq!(
            cpu.regs.read_q(0),
            d([0xB0B1_B2B3_B4B5_B6B7, 0]),
            "tbl.d literal tier {tier}"
        );
    }

    // ---- REV (vector) ----
    for &tier in tiers() {
        for esize in 0..4u32 {
            let bits = 8u32 << esize;
            let lanes = (128 / bits) as usize;
            let src: Vec<u64> = (0..lanes).map(|i| pr6_val(0x4444, i, bits)).collect();
            let want: Vec<u64> = (0..lanes).map(|i| src[lanes - 1 - i]).collect();
            let sv = pr6_vec(&src, bits);
            let (cpu, _) = run_program(tier, &[pr6_enc_rev(esize, 0, 1), SVC0], |cpu, _| {
                cpu.regs.write_q(1, sv);
            });
            assert_eq!(
                cpu.regs.read_q(0),
                pr6_vec(&want, bits),
                "rev esize={esize} tier {tier}"
            );
            let (cpu, _) = run_program(tier, &[pr6_enc_rev(esize, 1, 1), SVC0], |cpu, _| {
                cpu.regs.write_q(1, sv);
            });
            assert_eq!(
                cpu.regs.read_q(1),
                pr6_vec(&want, bits),
                "rev in place esize={esize} tier {tier}"
            );
        }
        let lit = |esize: u32, src: u128, want: u128| {
            let (cpu, _) = run_program(tier, &[pr6_enc_rev(esize, 0, 1), SVC0], |cpu, _| {
                cpu.regs.write_q(1, src);
            });
            assert_eq!(cpu.regs.read_q(0), want, "rev literal esize={esize} tier {tier}");
        };
        lit(0, n_b, le(core::array::from_fn(|i| 0x1f - i as u8)));
        lit(1, n_h, h([8, 7, 6, 5, 4, 3, 2, 1]));
        lit(2, n_s, w([4, 3, 2, 1]));
        lit(3, n_d, d([0xB0B1_B2B3_B4B5_B6B7, 0xA0A1_A2A3_A4A5_A6A7]));
    }

    // ---- REV (predicate) ----
    for &tier in tiers() {
        for esize in 0..4u32 {
            for &(pn, _) in &pred_inputs {
                let mut chunks = pr6_pred_chunks(pn, esize);
                chunks.reverse();
                let want = pr6_pred_from_chunks(&chunks);
                let (cpu, _) = run_program(tier, &[pr6_enc_rev_pred(esize, 0, 1), SVC0], |cpu, _| {
                    cpu.regs.p[0] = 0xFFFF;
                    cpu.regs.p[1] = pn;
                });
                assert_eq!(cpu.regs.p[0], want, "rev p esize={esize} n={pn:04x} tier {tier}");
                assert_eq!(cpu.regs.p[1], pn, "rev p source preserved tier {tier}");
                let (cpu, _) = run_program(tier, &[pr6_enc_rev_pred(esize, 1, 1), SVC0], |cpu, _| {
                    cpu.regs.p[1] = pn;
                });
                assert_eq!(
                    cpu.regs.p[1], want,
                    "rev p in place esize={esize} n={pn:04x} tier {tier}"
                );
            }
        }
        // Literals: .b reverses all 16 bits; .s reverses nibbles; .d reverses bytes.
        for (esize, pn, want) in [
            (0u32, 0x0001u16, 0x8000u16),
            (0, 0x00FF, 0xFF00),
            (2, 0x1234, 0x4321),
            (3, 0x1234, 0x3412),
        ] {
            let (cpu, _) = run_program(tier, &[pr6_enc_rev_pred(esize, 0, 1), SVC0], |cpu, _| {
                cpu.regs.p[1] = pn;
            });
            assert_eq!(cpu.regs.p[0], want, "rev p literal esize={esize} tier {tier}");
        }
    }
}

// ---- PR 7: SCVTF / UCVTF / FCVTZS / FCVTZU / FCVT ---------------------------------------------------

fn pr7_enc(byte: u32, zd: u32, pg: u32, zn: u32) -> u32 {
    0x6500_A000 | (byte << 16) | (pg << 10) | (zn << 5) | zd
}

/// (bits[23:16], kind, destination size, source size), sizes as log2 bytes (1 = half, 2 = single, 3 = double).
/// Written from the encodings that `clang -march=armv9-a+f64mm` and `llvm-objdump` print, not from the decoder.
fn pr7_table() -> Vec<(u32, super::sve::CvtKind, u8, u8)> {
    use super::sve::CvtKind::{Fcvt, Fcvtzs, Fcvtzu, Scvtf, Ucvtf};
    vec![
        (0x52, Scvtf, 1, 1),
        (0x54, Scvtf, 1, 2),
        (0x56, Scvtf, 1, 3),
        (0x94, Scvtf, 2, 2),
        (0xD0, Scvtf, 3, 2),
        (0xD4, Scvtf, 2, 3),
        (0xD6, Scvtf, 3, 3),
        (0x53, Ucvtf, 1, 1),
        (0x55, Ucvtf, 1, 2),
        (0x57, Ucvtf, 1, 3),
        (0x95, Ucvtf, 2, 2),
        (0xD1, Ucvtf, 3, 2),
        (0xD5, Ucvtf, 2, 3),
        (0xD7, Ucvtf, 3, 3),
        (0x5A, Fcvtzs, 1, 1),
        (0x5C, Fcvtzs, 2, 1),
        (0x5E, Fcvtzs, 3, 1),
        (0x9C, Fcvtzs, 2, 2),
        (0xDC, Fcvtzs, 3, 2),
        (0xD8, Fcvtzs, 2, 3),
        (0xDE, Fcvtzs, 3, 3),
        (0x5B, Fcvtzu, 1, 1),
        (0x5D, Fcvtzu, 2, 1),
        (0x5F, Fcvtzu, 3, 1),
        (0x9D, Fcvtzu, 2, 2),
        (0xDD, Fcvtzu, 3, 2),
        (0xD9, Fcvtzu, 2, 3),
        (0xDF, Fcvtzu, 3, 3),
        (0x88, Fcvt, 1, 2),
        (0x89, Fcvt, 2, 1),
        (0xC8, Fcvt, 1, 3),
        (0xC9, Fcvt, 3, 1),
        (0xCA, Fcvt, 2, 3),
        (0xCB, Fcvt, 3, 2),
    ]
}

#[test]
fn sve_pr7_conversion_decode_and_exact_encoding_space() {
    use super::sve::CvtKind::{Fcvt, Fcvtzs, Scvtf, Ucvtf};
    // Literal words from `clang -march=armv9-a+f64mm` and `llvm-objdump`, Zd=0, Pg=1, Zn=2.
    for (raw, kind, dst, src) in [
        (0x6552_A440u32, Scvtf, 1u8, 1u8), // scvtf z0.h, p1/m, z2.h
        (0x65D0_A440, Scvtf, 3, 2),        // scvtf z0.d, p1/m, z2.s
        (0x65D4_A440, Scvtf, 2, 3),        // scvtf z0.s, p1/m, z2.d
        (0x6557_A440, Ucvtf, 1, 3),        // ucvtf z0.h, p1/m, z2.d
        (0x65DC_A440, Fcvtzs, 3, 2),       // fcvtzs z0.d, p1/m, z2.s
        (0x65D8_A440, Fcvtzs, 2, 3),       // fcvtzs z0.s, p1/m, z2.d
        (0x6588_A440, Fcvt, 1, 2),         // fcvt z0.h, p1/m, z2.s
        (0x65C9_A440, Fcvt, 3, 1),         // fcvt z0.d, p1/m, z2.h
        (0x65CA_A440, Fcvt, 2, 3),         // fcvt z0.s, p1/m, z2.d
    ] {
        assert_eq!(
            decoder::decode(raw),
            Instruction::Sve(SveOp::Cvt {
                zd: 0,
                pg: 1,
                zn: 2,
                kind,
                dst,
                src
            }),
            "{raw:08x}"
        );
    }
    // Every value of bits[23:16] with several register/predicate patterns: exactly the 34 table entries
    // decode (as the right instruction with the right fields) and no other byte is a conversion.
    // The unallocated neighbours below stay Unimplemented. BFCVT (byte 0x8A) and FCVTX (byte 0x0A) are not SveOp::Cvt;
    // the `sve2_data_processing_forms` test in `fuzz_replay` covers them.
    let table = pr7_table();
    for byte in 0..=0xFFu32 {
        for (zd, pg, zn) in [(0u32, 1u32, 2u32), (31, 7, 31), (5, 0, 17), (17, 4, 0)] {
            let raw = pr7_enc(byte, zd, pg, zn);
            let got = decoder::decode(raw);
            match table.iter().find(|e| e.0 == byte) {
                Some(&(_, kind, dst, src)) => assert_eq!(
                    got,
                    Instruction::Sve(SveOp::Cvt {
                        zd: zd as u8,
                        pg: pg as u8,
                        zn: zn as u8,
                        kind,
                        dst,
                        src
                    }),
                    "{raw:08x}"
                ),
                // Another byte is never a conversion. Some are other implemented instructions (0x4D is FSQRT).
                None => assert!(
                    !matches!(got, Instruction::Sve(SveOp::Cvt { .. })),
                    "{raw:08x} (byte {byte:02x}) decoded as a conversion"
                ),
            }
        }
    }
    assert_eq!(table.len(), 34);
    for raw in [0x654A_A440u32, 0x650B_A440, 0x6550_A440, 0x6590_A440, 0x6598_A440] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x}"
        );
    }
    // The same bytes with other bits[15:13] (the neighbouring 0x65xx_8000/0xA000 classes) are not conversions.
    for byte in 0..=0xFFu32 {
        for top in [0u32, 1, 2, 3, 4, 6, 7] {
            let raw = 0x6500_0000 | (byte << 16) | (top << 13) | 0x0440;
            assert!(
                !matches!(decoder::decode(raw), Instruction::Sve(SveOp::Cvt { .. })),
                "{raw:08x} decoded as a conversion"
            );
        }
    }
}

/// Runs one conversion (`Zd = z2`, `Pg = p1`, `Zn = z0`) on every tier; returns Zd and the FPSR flags.
fn pr7_run(tier: u8, byte: u32, zn: u128, zd: u128, pg: u16, fpcr: u32) -> (u128, u32) {
    let (cpu, _) = run_program(tier, &[pr7_enc(byte, 2, 1, 0), SVC0], |cpu, _| {
        cpu.regs.write_q(0, zn);
        cpu.regs.write_q(2, zd);
        cpu.regs.p[1] = pg;
        cpu.regs.fpcr = fpcr;
        cpu.regs.fpsr = 0;
    });
    assert_eq!(cpu.regs.read_q(0), zn, "zn preserved tier {tier}");
    assert_eq!(cpu.regs.p[1], pg, "pg preserved tier {tier}");
    (cpu.regs.read_q(2), cpu.regs.fpsr & 0x9F)
}

const PR7_A: u128 = 0xAAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA;
const IOC: u32 = 0x01;
const OFC: u32 = 0x04;
const UFC: u32 = 0x08;
const IXC: u32 = 0x10;
const RP: u32 = 1 << 22;
const RM: u32 = 2 << 22;
const RZ: u32 = 3 << 22;

#[test]
fn sve_pr7_conversions_all_tiers() {
    struct Case {
        name: &'static str,
        byte: u32,
        zn: (&'static [u64], u32),
        pg: u16,
        fpcr: u32,
        want: (&'static [u64], u32),
        flags: u32,
    }
    let c = |name, byte, zn, pg, fpcr, want, flags| Case {
        name,
        byte,
        zn,
        pg,
        fpcr,
        want,
        flags,
    };
    // Expected values are derived by hand from the Arm ARM pseudocode (FPConvert, FPToFixed, FixedToFP) and
    // IEEE 754: containers are of the wider element size, the source is the low element of a container,
    // the result is zero-extended to the container, an inactive container merges Zd (0xAA..), and the
    // predicate is tested at the wider size (bit 8 selects 64-bit container 1, bit 4 selects 32-bit container 1).
    const MERGED_AA: u64 = 0xAAAA_AAAA_AAAA_AAAA;
    let cases: Vec<Case> = vec![
        // scvtf/ucvtf d<-s: predicate 0x0102 has bit 8 (container 1 active) and bit 1 (not a .d lane bit).
        c(
            "scvtf d<-s pg at d",
            0xD0,
            (&[0xFFFF_FFFD, 0xDEAD_BEEF, 7, 0xCAFE_F00D], 32),
            0x0102,
            0,
            (&[MERGED_AA, 0x401C_0000_0000_0000], 64),
            0,
        ),
        c(
            "scvtf d<-s",
            0xD0,
            (&[0xFFFF_FFFD, 0xDEAD_BEEF, 7, 0xCAFE_F00D], 32),
            0x0101,
            0,
            (&[0xC008_0000_0000_0000, 0x401C_0000_0000_0000], 64),
            0,
        ),
        c(
            "ucvtf d<-s",
            0xD1,
            (&[0xFFFF_FFFD, 0xDEAD_BEEF, 7, 0xCAFE_F00D], 32),
            0x0101,
            0,
            (&[0x41EF_FFFF_FFA0_0000, 0x401C_0000_0000_0000], 64),
            0,
        ),
        // scvtf s<-d: result in the low 32 bits of the container, upper 32 bits zero; 2^63-1 is inexact.
        c(
            "scvtf s<-d RN",
            0xD4,
            (&[u64::MAX, i64::MAX as u64], 64),
            0x0101,
            0,
            (&[0xBF80_0000, 0x5F00_0000], 64),
            IXC,
        ),
        c(
            "scvtf s<-d RP",
            0xD4,
            (&[u64::MAX, i64::MAX as u64], 64),
            0x0101,
            RP,
            (&[0xBF80_0000, 0x5F00_0000], 64),
            IXC,
        ),
        c(
            "scvtf s<-d RM",
            0xD4,
            (&[u64::MAX, i64::MAX as u64], 64),
            0x0101,
            RM,
            (&[0xBF80_0000, 0x5EFF_FFFF], 64),
            IXC,
        ),
        c(
            "scvtf s<-d RZ",
            0xD4,
            (&[u64::MAX, i64::MAX as u64], 64),
            0x0101,
            RZ,
            (&[0xBF80_0000, 0x5EFF_FFFF], 64),
            IXC,
        ),
        // ucvtf s<-s: 2^32-1 rounds to 2^32, 2^24+1 is a tie (to even), 2^31 is exact.
        c(
            "ucvtf s<-s",
            0x95,
            (&[0xFFFF_FFFF, 16_777_217, 0, 0x8000_0000], 32),
            0x1111,
            0,
            (&[0x4F80_0000, 0x4B80_0000, 0, 0x4F00_0000], 32),
            IXC,
        ),
        // fcvtzs/fcvtzu s<-d: 1.9 -> 1 (inexact), 3e10 saturates; fcvtzu of -1.9 is 0 with IOC.
        c(
            "fcvtzs s<-d",
            0xD8,
            (&[0x3FFE_6666_6666_6666, 0x421B_F08E_B000_0000], 64),
            0x0101,
            0,
            (&[1, 0x7FFF_FFFF], 64),
            IOC | IXC,
        ),
        c(
            "fcvtzu s<-d",
            0xD9,
            (&[0xBFFE_6666_6666_6666, 0x421B_F08E_B000_0000], 64),
            0x0101,
            0,
            (&[0, 0xFFFF_FFFF], 64),
            IOC,
        ),
        // Observed on Neoverse N2 (sve-kat differential run): an FCVTZS result narrower than its 64-bit
        // container is sign-extended, so -1.9 gives 0xFFFF_FFFF_FFFF_FFFF and -3e10 saturates to
        // 0xFFFF_FFFF_8000_0000. (FCVTZU zero-extends, as above.)
        c(
            "fcvtzs s<-d negative sign-extends",
            0xD8,
            (&[0xBFFE_6666_6666_6666, 0xC21B_F08E_B000_0000], 64),
            0x0101,
            0,
            (&[0xFFFF_FFFF_FFFF_FFFF, 0xFFFF_FFFF_8000_0000], 64),
            IOC | IXC,
        ),
        // fcvtzs d<-s: NaN -> 0 (IOC), -2.5 -> -2 (IXC); the upper 32 bits of each container are ignored.
        c(
            "fcvtzs d<-s",
            0xDC,
            (&[0x7FC0_0000, 0x1234_5678, 0xC020_0000, 0x9ABC_DEF0], 32),
            0x0101,
            0,
            (&[0, 0xFFFF_FFFF_FFFF_FFFE], 64),
            IOC | IXC,
        ),
        // fcvtzs d<-h: -65504 and +inf (saturates to i64::MAX, IOC); the other halves of the container are ignored.
        c(
            "fcvtzs d<-h",
            0x5E,
            (&[0xFBFF, 0x5678, 0x1234, 0xFFFF, 0x7C00, 0xFFFF, 0xFFFF, 0xFFFF], 16),
            0x0101,
            0,
            (&[0xFFFF_FFFF_FFFF_0020, i64::MAX as u64], 64),
            IOC,
        ),
        // fcvtzu s<-h: 1.0, -1.0 (0, IOC), 65504, 0.5 (0, IXC).
        c(
            "fcvtzu s<-h",
            0x5D,
            (&[0x3C00, 0xFFFF, 0xBC00, 0xFFFF, 0x7BFF, 0xFFFF, 0x3800, 0xFFFF], 16),
            0x1111,
            0,
            (&[1, 0, 65504, 0], 32),
            IOC | IXC,
        ),
        // fcvtzs h<-h: saturation to 16 bits, NaN -> 0, -1.0, a subnormal.
        c(
            "fcvtzs h<-h",
            0x5A,
            (&[0x4248, 0xC248, 0x7BFF, 0xFBFF, 0x7E00, 0x3555, 0xBC00, 0x0001], 16),
            0x5555,
            0,
            (&[3, 0xFFFD, 0x7FFF, 0x8000, 0, 0, 0xFFFF, 0], 16),
            IOC | IXC,
        ),
        // An inactive NaN raises nothing and merges: only lane 1 (bit 4) is active.
        c(
            "fcvtzs s<-s inactive NaN",
            0x9C,
            (&[0x7FC0_0000, 0x4049_0FDB, 0x7FC0_0000, 0x8000_0000], 32),
            0x0010,
            0,
            (&[0xAAAA_AAAA, 3, 0xAAAA_AAAA, 0xAAAA_AAAA], 32),
            IXC,
        ),
        c(
            "fcvtzs d<-d all inactive",
            0xDE,
            (&[0x7FF8_0000_0000_0000, 0x7FF4_0000_0000_0000], 64),
            0x0000,
            0,
            (&[MERGED_AA, MERGED_AA], 64),
            0,
        ),
        // scvtf h<-s: 65519 rounds down to 65504, 65520 is the tie that overflows (RN), 2049 ties to even.
        c(
            "scvtf h<-s RN",
            0x54,
            (&[65519, 65520, 0xFFFF_0010, 2049], 32),
            0x1111,
            0,
            (&[0x7BFF, 0x7C00, 0xFC00, 0x6800], 32),
            OFC | IXC,
        ),
        c(
            "scvtf h<-s RZ",
            0x54,
            (&[65519, 65520, 0xFFFF_0010, 2049], 32),
            0x1111,
            RZ,
            (&[0x7BFF, 0x7BFF, 0xFBFF, 0x6800], 32),
            IXC,
        ),
        c(
            "scvtf h<-s RP",
            0x54,
            (&[2049, 0xFFFF_F7FF, 0, 5], 32),
            0x1111,
            RP,
            (&[0x6801, 0xE800, 0, 0x4500], 32),
            IXC,
        ),
        c(
            "scvtf h<-s RM",
            0x54,
            (&[2049, 0xFFFF_F7FF, 0, 5], 32),
            0x1111,
            RM,
            (&[0x6800, 0xE801, 0, 0x4500], 32),
            IXC,
        ),
        c(
            "ucvtf h<-d",
            0x57,
            (&[3, u64::MAX], 64),
            0x0101,
            0,
            (&[0x4200, 0x7C00], 64),
            OFC | IXC,
        ),
        // fcvt h<-s: overflow, a tie that underflows to zero, a quiet NaN's payload truncated.
        c(
            "fcvt h<-s",
            0x88,
            (&[0x3F80_0000, 0x477F_F000, 0x3300_0000, 0x7FC0_0001], 32),
            0x1111,
            0,
            (&[0x3C00, 0x7C00, 0, 0x7E00], 32),
            OFC | UFC | IXC,
        ),
        c(
            "fcvt h<-s sNaN inf",
            0x88,
            (&[0x7FA0_0000, 0xFFA0_0000, 0x7F80_0000, 0xFF80_0000], 32),
            0x1111,
            0,
            (&[0x7F00, 0xFF00, 0x7C00, 0xFC00], 32),
            IOC,
        ),
        // FPCR.AHP does not apply to SVE FCVT: the harness compared AHP=1 on Neoverse N2 and the IEEE half
        // format is used (infinity and NaN exist, 65520 overflows to infinity).
        c(
            "fcvt h<-s AHP ignored",
            0x88,
            (&[0x7F80_0000, 0x7FC0_0000, 0x3F80_0000, 0x477F_F000], 32),
            0x1111,
            1 << 26,
            (&[0x7C00, 0x7E00, 0x3C00, 0x7C00], 32),
            OFC | IXC,
        ),
        c(
            "fcvt s<-h AHP ignored",
            0x89,
            (&[0x7C00, 0xFFFF, 0x7E00, 0xFFFF, 0x7BFF, 0xFFFF, 0xFC00, 0xFFFF], 16),
            0x1111,
            1 << 26,
            (&[0x7F80_0000, 0x7FC0_0000, 0x477F_E000, 0xFF80_0000], 32),
            0,
        ),
        c(
            "fcvt s<-h",
            0x89,
            (&[0x3C00, 0xFFFF, 0xFE00, 0xFFFF, 0x0001, 0xFFFF, 0x7D00, 0xFFFF], 16),
            0x1111,
            0,
            (&[0x3F80_0000, 0xFFC0_0000, 0x3380_0000, 0x7FE0_0000], 32),
            IOC,
        ),
        c(
            "fcvt d<-s",
            0xCB,
            (&[0x3FC0_0000, 0xDEAD_BEEF, 0xFF80_0000, 0x1234_5678], 32),
            0x0101,
            0,
            (&[0x3FF8_0000_0000_0000, 0xFFF0_0000_0000_0000], 64),
            0,
        ),
        c(
            "fcvt d<-h",
            0xC9,
            (&[0x7BFF, 0x1111, 0x2222, 0x3333, 0xFC00, 0x4444, 0x5555, 0x6666], 16),
            0x0101,
            0,
            (&[0x40EF_FC00_0000_0000, 0xFFF0_0000_0000_0000], 64),
            0,
        ),
        c(
            "fcvt s<-d RN",
            0xCA,
            (&[0x3FF0_0000_1000_0000, 0x7E37_E43C_8800_759C], 64),
            0x0101,
            0,
            (&[0x3F80_0000, 0x7F80_0000], 64),
            OFC | IXC,
        ),
        c(
            "fcvt s<-d RP",
            0xCA,
            (&[0x3FF0_0000_1000_0000, 0x7E37_E43C_8800_759C], 64),
            0x0101,
            RP,
            (&[0x3F80_0001, 0x7F80_0000], 64),
            OFC | IXC,
        ),
        c(
            "fcvt s<-d RM",
            0xCA,
            (&[0x3FF0_0000_1000_0000, 0x7E37_E43C_8800_759C], 64),
            0x0101,
            RM,
            (&[0x3F80_0000, 0x7F7F_FFFF], 64),
            OFC | IXC,
        ),
        c(
            "fcvt s<-d RZ",
            0xCA,
            (&[0x3FF0_0000_1000_0000, 0x7E37_E43C_8800_759C], 64),
            0x0101,
            RZ,
            (&[0x3F80_0000, 0x7F7F_FFFF], 64),
            OFC | IXC,
        ),
        c(
            "fcvt h<-d",
            0xC8,
            (&[0x3FF8_0000_0000_0000, 0xFE37_E43C_8800_759C], 64),
            0x0101,
            0,
            (&[0x3E00, 0xFC00], 64),
            OFC | IXC,
        ),
    ];
    for &tier in tiers() {
        for k in &cases {
            let zn = pr6_vec(k.zn.0, k.zn.1);
            let want = pr6_vec(k.want.0, k.want.1);
            let (got, flags) = pr7_run(tier, k.byte, zn, PR7_A, k.pg, k.fpcr);
            assert_eq!(got, want, "{} tier {tier}: got {got:032x}", k.name);
            assert_eq!(flags, k.flags, "{} FPSR tier {tier}", k.name);
        }
        // Zd aliasing Zn: an inactive container keeps its source bits, an active one is replaced.
        let zn = pr6_vec(&[0xFFFF_FFFD, 0xDEAD_BEEF, 7, 0xCAFE_F00D], 32);
        let (cpu, _) = run_program(tier, &[pr7_enc(0xD0, 0, 1, 0), SVC0], |cpu, _| {
            cpu.regs.write_q(0, zn);
            cpu.regs.p[1] = 0x0100;
            cpu.regs.fpsr = 0;
        });
        assert_eq!(
            cpu.regs.read_q(0),
            pr6_vec(&[0xDEAD_BEEF_FFFF_FFFD, 0x401C_0000_0000_0000], 64),
            "scvtf d<-s zd==zn tier {tier}"
        );
    }
}

// The tests below pin behaviour the nightly-fuzz hardware comparison (family=sve) showed the emulator got wrong.

#[test]
fn sve_fcmeq_leaves_nzcv_alone() {
    // fcmeq p0.s, p1/z, z2.s, z3.s (0x6583_6440): the FP compares do not set the flags (only the CMP*/logic S forms do).
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[0x6583_6440, 0xD400_0001], |cpu, _| {
            cpu.regs.p[1] = 0xFFFF;
            cpu.regs.v[2] = u128::from(1.0f32.to_bits()) | (u128::from(2.0f32.to_bits()) << 32);
            cpu.regs.v[3] = u128::from(1.0f32.to_bits()) | (u128::from(3.0f32.to_bits()) << 32);
            cpu.regs.pstate.n = true;
            cpu.regs.pstate.c = true;
        });
        assert_eq!(
            cpu.regs.p[0], 0x1101,
            "lanes 0, 2 and 3 equal (0.0 == 0.0), tier {tier}"
        );
        let ps = cpu.regs.pstate;
        assert!(ps.n && !ps.z && ps.c && !ps.v, "flags unchanged, tier {tier}");
    }
}

#[test]
fn sve_pred_logic_flags_use_the_governing_predicate() {
    // ands p0.b, p1/z, p2.b, p3.b (0x2543_4440) with p1 = {byte 0, byte 1}, p2 = p3 = all: result = p1.
    // PredTest(mask = p1, result): N = first active element set (1), Z = 0, C = NOT last active element set (0).
    // Testing against all 16 bytes instead would give C = 1 because byte 15 is clear.
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[0x2543_4440, 0xD400_0001], |cpu, _| {
            cpu.regs.p[1] = 0x0003;
            cpu.regs.p[2] = 0xFFFF;
            cpu.regs.p[3] = 0xFFFF;
        });
        assert_eq!(cpu.regs.p[0], 0x0003, "tier {tier}");
        let ps = cpu.regs.pstate;
        assert!(ps.n && !ps.z && !ps.c && !ps.v, "tier {tier}");
    }
}

#[test]
fn sve_pred_shift_imm_decode_uses_tszl_and_rejects_vector_forms() {
    // asr z0.b, p0/m, z0.b, #8: tszh = 0, tszl = 01 (bits 9:8), imm3 = 0 => UInt(tsize:imm3) = 8, shift = 16 - 8.
    assert_eq!(
        decoder::decode(0x0400_8100),
        Instruction::Sve(SveOp::PredShiftImm {
            zdn: 0,
            pg: 0,
            esize: 0,
            shift: 8,
            kind: super::sve::ShiftKind::Asr
        })
    );
    // lsl z0.s, p0/m, z0.s, #3: tszh = 01, tszl = 00, imm3 = 3 => 32 + 3 - 32.
    assert_eq!(
        decoder::decode(0x0443_8060),
        Instruction::Sve(SveOp::PredShiftImm {
            zdn: 0,
            pg: 0,
            esize: 2,
            shift: 3,
            kind: super::sve::ShiftKind::Lsl
        })
    );
    // asr z0.b, p0/m, z0.b, z1.b (shift by vector, bit 20 set) is not an immediate shift.
    assert!(!matches!(
        decoder::decode(0x0410_8020),
        Instruction::Sve(SveOp::PredShiftImm { .. })
    ));
}

#[test]
fn sve_faddv_adds_as_a_balanced_tree() {
    // faddv s0, p1, z2.s (0x6580_2440) over [1e8, 1, -1e8, 1] is (1e8 + 1) + (-1e8 + 1) = 0 in f32 (the Arm
    // ReducePredicated pairing); adding left to right would give 1.
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[0x6580_2440, 0xD400_0001], |cpu, _| {
            cpu.regs.p[1] = 0xFFFF;
            let lanes = [1.0e8f32, 1.0, -1.0e8, 1.0];
            cpu.regs.v[2] = lanes
                .iter()
                .enumerate()
                .fold(0u128, |acc, (i, f)| acc | (u128::from(f.to_bits()) << (32 * i)));
        });
        assert_eq!(cpu.regs.v[0], 0, "tier {tier}");
    }
}
#[test]
fn sve_brk_flag_setting_merging_form_is_unallocated() {
    // BRKAS/BRKBS exist only as zeroing; the host raises SIGILL on S = 1, M = 1 (nightly-fuzz sve, run 47622062986).
    for w in [0x2550_451C_u32, 0x25D0_415C] {
        assert!(
            !matches!(decoder::decode(w), Instruction::Sve(SveOp::Brk { .. })),
            "{w:#010x}"
        );
    }
    // brkas p12.b, p1/z, p8.b (S = 1, M = 0), brka p12.b, p1/m, p8.b (S = 0, M = 1) are real.
    assert!(matches!(
        decoder::decode(0x2550_450C),
        Instruction::Sve(SveOp::Brk { .. })
    ));
    assert!(matches!(
        decoder::decode(0x2510_451C),
        Instruction::Sve(SveOp::Brk { .. })
    ));
}

// Widening loads and narrowing stores (#648 PR 8). Expected values are worked by hand from the Arm ARM
// pseudocode; the hardware comparison is docs/verify/sve-kat. Words use Pg=P0, Rn=X0, Zt=Z0.

#[test]
fn sve_widening_ld1_every_dtype_all_tiers() {
    // Memory at 0x2000 holds bytes 0x80, 0x81, ... so every sign extension is visible.
    let cases: [(u32, u128); 12] = [
        (1, 0x0087_0086_0085_0084_0083_0082_0081_0080),  // ld1b .h
        (2, 0x0000_0083_0000_0082_0000_0081_0000_0080),  // ld1b .s
        (3, 0x0000_0000_0000_0081_0000_0000_0000_0080),  // ld1b .d
        (4, 0xFFFF_FFFF_8786_8584_FFFF_FFFF_8382_8180),  // ld1sw .d
        (6, 0x0000_8786_0000_8584_0000_8382_0000_8180),  // ld1h .s
        (7, 0x0000_0000_0000_8382_0000_0000_0000_8180),  // ld1h .d
        (8, 0xFFFF_FFFF_FFFF_8382_FFFF_FFFF_FFFF_8180),  // ld1sh .d
        (9, 0xFFFF_8786_FFFF_8584_FFFF_8382_FFFF_8180),  // ld1sh .s
        (11, 0x0000_0000_8786_8584_0000_0000_8382_8180), // ld1w .d
        (12, 0xFFFF_FFFF_FFFF_FF81_FFFF_FFFF_FFFF_FF80), // ld1sb .d
        (13, 0xFFFF_FF83_FFFF_FF82_FFFF_FF81_FFFF_FF80), // ld1sb .s
        (14, 0xFF87_FF86_FF85_FF84_FF83_FF82_FF81_FF80), // ld1sb .h
    ];
    for (dtype, expected) in cases {
        let code = [0xA400_A000 | (dtype << 21), 0xD400_0001];
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &code, |cpu, mem| {
                cpu.regs.p[0] = 0xFFFF;
                cpu.regs.x[0] = 0x2000;
                for i in 0..32 {
                    mem.write_u8(0x2000 + i, 0x80 + i as u8).unwrap();
                }
            });
            assert_eq!(cpu.regs.v[0], expected, "dtype {dtype} tier {tier}");
        }
    }
}

#[test]
fn sve_widening_ld1_offsets_predicates_and_page_end_all_tiers() {
    let code = [
        0xA441_A000, // ld1b {z0.s}, p0/z, [x0, #1, mul vl]   (+4 bytes)
        0xA50F_A001, // ld1sh {z1.d}, p0/z, [x0, #-1, mul vl] (-4 bytes)
        0xA522_4002, // ld1sh {z2.s}, p0/z, [x0, x2, lsl #1]  (+6 bytes)
        0xA440_A423, // ld1b {z3.s}, p1/z, [x1]               (last two bytes of mapped memory)
        0xA5A0_A004, // ld1sb {z4.s}, p0/z, [x0]
        0xD400_0001,
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, mem| {
            cpu.regs.p[0] = 0xFFFF;
            cpu.regs.p[1] = 0x0011; // .s lanes 0 and 1 only
            cpu.regs.x[0] = 0x2004;
            cpu.regs.x[1] = 0x2FFE; // mapped memory ends at 0x3000
            cpu.regs.x[2] = 3;
            cpu.regs.v[3] = u128::MAX;
            for i in 0..32 {
                mem.write_u8(0x2000 + i, 0x80 + i as u8).unwrap();
            }
            mem.write_u8(0x2007, 0x7F).unwrap(); // a positive value must not be sign-filled
            mem.write_u16(0x2FFE, 0x2211).unwrap();
        });
        assert_eq!(cpu.regs.v[0], 0x0000_008B_0000_008A_0000_0089_0000_0088, "tier {tier}");
        assert_eq!(cpu.regs.v[1], 0xFFFF_FFFF_FFFF_8382_FFFF_FFFF_FFFF_8180, "tier {tier}");
        assert_eq!(cpu.regs.v[2], 0xFFFF_9190_FFFF_8F8E_FFFF_8D8C_FFFF_8B8A, "tier {tier}");
        assert_eq!(cpu.regs.v[3], 0x0000_0022_0000_0011, "tier {tier}");
        assert_eq!(cpu.regs.v[4], 0x0000_007F_FFFF_FF86_FFFF_FF85_FFFF_FF84, "tier {tier}");
    }
}

#[test]
fn sve_narrowing_st1_every_size_pair_all_tiers() {
    // (msz, esize, bytes written, expected little-endian value)
    let cases: [(u32, u32, usize, u64); 6] = [
        (0, 1, 8, 0x0E0C_0A08_0604_0200), // st1b .h
        (0, 2, 4, 0x0C08_0400),           // st1b .s
        (0, 3, 2, 0x0800),                // st1b .d
        (1, 2, 8, 0x0D0C_0908_0504_0100), // st1h .s
        (1, 3, 4, 0x0908_0100),           // st1h .d
        (2, 3, 8, 0x0B0A_0908_0302_0100), // st1w .d
    ];
    for (msz, esize, len, expected) in cases {
        let code = [0xE400_E000 | (msz << 23) | (esize << 21), 0xD400_0001];
        for &tier in tiers() {
            let (_, mem) = run_program(tier, &code, |cpu, mem| {
                cpu.regs.p[0] = 0xFFFF;
                cpu.regs.x[0] = 0x2000;
                cpu.regs.v[0] = 0x0F0E_0D0C_0B0A_0908_0706_0504_0302_0100;
                mem.write_u64(0x2000, u64::MAX).unwrap();
                mem.write_u64(0x2008, u64::MAX).unwrap();
            });
            let mut want = [0xFFu8; 16];
            want[..len].copy_from_slice(&expected.to_le_bytes()[..len]);
            let got: [u8; 16] = std::array::from_fn(|i| mem.read_u8(0x2000 + i as u64).unwrap());
            assert_eq!(got, want, "st1 msz {msz} esize {esize} tier {tier}");
        }
    }
}

#[test]
fn sve_narrowing_st1_offsets_and_predicates_all_tiers() {
    let code = [
        0xE441_E000, // st1b {z0.s}, p0, [x0, #1, mul vl]  (+4 bytes)
        0xE4C2_4020, // st1h {z0.s}, p0, [x1, x2, lsl #1]  (+6 bytes)
        0xE440_E4C0, // st1b {z0.s}, p1, [x6]              (.s lanes 0 and 1, at the end of memory)
        0xD400_0001,
    ];
    for &tier in tiers() {
        let (_, mem) = run_program(tier, &code, |cpu, _| {
            cpu.regs.p[0] = 0xFFFF;
            cpu.regs.p[1] = 0x0011;
            cpu.regs.x[0] = 0x2000;
            cpu.regs.x[1] = 0x2100;
            cpu.regs.x[2] = 3;
            cpu.regs.x[6] = 0x2FFE;
            cpu.regs.v[0] = 0x0F0E_0D0C_0B0A_0908_0706_0504_0302_0100;
        });
        assert_eq!(mem.read_u64(0x2000).unwrap(), 0x0C08_0400_0000_0000, "tier {tier}");
        assert_eq!(mem.read_u64(0x2106).unwrap(), 0x0D0C_0908_0504_0100, "tier {tier}");
        assert_eq!(mem.read_u16(0x2FFE).unwrap(), 0x0400, "tier {tier}");
    }
}

#[test]
fn sve_ld1_st1_widening_neighbours_stay_unimplemented() {
    // The non-fault form next door: ldnf1b {z0.s}, p0/z, [x0].
    assert_eq!(
        decoder::decode(0xA450_A000),
        Instruction::Sve(SveOp::Ldnf1Imm {
            zt: 0,
            pg: 0,
            rn: 0,
            simm4: 0,
            esize: 2,
            msz: 0,
            signed: false
        })
    );
    for raw in [
        0xA45F_4000u32, // LD1B .S with Rm=31
        0xE45F_4000,    // ST1B .S with Rm=31
        0xE481_4000,    // memory halfword from byte elements (unallocated)
        0xE521_4000,    // memory word from halfword elements
        0xE480_E000,    // same, immediate form
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
    }
}

/// SVE2 bitwise ternary instructions (`EOR3`, `BCAX`, `BSL`, `BSL1N`, `BSL2N`, `NBSL`).
/// Words come from `clang -march=armv9-a+sve2` for `Zdn=z3, Zm=z5, Zk=z7`. Expected values are computed
/// bit by bit from the Arm description ("for each bit, if Zk is 1 take ..., else take ...").
#[test]
fn sve2_bitwise_ternary_matches_bit_by_bit_expectation_on_all_tiers() {
    const WORDS: [(u32, &str); 6] = [
        (0x0425_38E3, "eor3"),
        (0x0465_38E3, "bcax"),
        (0x0425_3CE3, "bsl"),
        (0x0465_3CE3, "bsl1n"),
        (0x04A5_3CE3, "bsl2n"),
        (0x04E5_3CE3, "nbsl"),
    ];
    let n_val: u128 = 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210;
    let m_val: u128 = 0xF0F0_0F0F_FF00_00FF_A5A5_5A5A_C3C3_3C3C;
    let k_val: u128 = 0xFFFF_0000_FF00_FF00_AAAA_5555_6666_9999;
    for (word, name) in WORDS {
        let mut expect = 0u128;
        for bit in 0..128 {
            let (n, m, k) = ((n_val >> bit) & 1, (m_val >> bit) & 1, (k_val >> bit) & 1);
            let r = match name {
                "eor3" => n ^ m ^ k,
                "bcax" => n ^ (m & (1 - k)),
                "bsl" => {
                    if k == 1 {
                        n
                    } else {
                        m
                    }
                }
                "bsl1n" => {
                    if k == 1 {
                        1 - n
                    } else {
                        m
                    }
                }
                "bsl2n" => {
                    if k == 1 {
                        n
                    } else {
                        1 - m
                    }
                }
                _ => 1 - if k == 1 { n } else { m },
            };
            expect |= r << bit;
        }
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, n_val);
                cpu.regs.write_q(5, m_val);
                cpu.regs.write_q(7, k_val);
            });
            assert_eq!(cpu.regs.read_q(3), expect, "{name} tier {tier}");
            assert_eq!(cpu.regs.read_q(5), m_val, "{name} leaves Zm alone, tier {tier}");
            assert_eq!(cpu.regs.read_q(7), k_val, "{name} leaves Zk alone, tier {tier}");
        }
    }
    // opc:o2 = 10:0 and 11:0 are unallocated; they must not decode as SVE2 ternary ops.
    for raw in [0x04A5_38E3u32, 0x04E5_38E3] {
        assert!(
            !matches!(decoder::decode(raw), Instruction::Sve(SveOp::BitwiseTernary { .. })),
            "{raw:#010x}"
        );
    }
}

/// SVE2 `SABA` / `UABA` (absolute difference and accumulate), all four element sizes.
/// Words come from `clang -march=armv9-a+sve2` for `Zda=z3, Zn=z5, Zm=z7`. The expected value is built lane by
/// lane with 128-bit integer arithmetic, a different route from the executor, using edge lanes (the most
/// negative and most positive values, equal lanes, zero) so that the signed and unsigned answers differ.
#[test]
fn sve2_saba_uaba_match_lane_by_lane_expectation_on_all_tiers() {
    const WORDS: [(u32, u32, bool); 8] = [
        (0x4507_F8A3, 0, true),
        (0x4547_F8A3, 1, true),
        (0x4587_F8A3, 2, true),
        (0x45C7_F8A3, 3, true),
        (0x4507_FCA3, 0, false),
        (0x4547_FCA3, 1, false),
        (0x4587_FCA3, 2, false),
        (0x45C7_FCA3, 3, false),
    ];
    let acc_val: u128 = 0xFFFF_FFFF_0000_0001_8000_0000_7FFF_FFFE_u128 | (0x1234u128 << 64);
    let n_val: u128 = 0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF_u128 ^ 0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10;
    let m_val: u128 = 0x7FFF_FFFF_FFFF_FFFF_8000_0000_0000_0000_u128 ^ 0xF0E0_D0C0_B0A0_9080_7060_5040_3020_1000;
    for (word, esize, signed) in WORDS {
        let bits = 8u32 << esize;
        let mut expect = 0u128;
        for lane in 0..(128 / bits) {
            let sh = lane * bits;
            let m = (1u128 << bits) - 1;
            let (a, n, mm) = ((acc_val >> sh) & m, (n_val >> sh) & m, (m_val >> sh) & m);
            let as_signed = |v: u128| -> i128 {
                if signed && (v >> (bits - 1)) & 1 == 1 {
                    v as i128 - (1i128 << bits)
                } else {
                    v as i128
                }
            };
            let diff = (as_signed(n) - as_signed(mm)).unsigned_abs();
            expect |= ((a + diff) & m) << sh;
        }
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, acc_val);
                cpu.regs.write_q(5, n_val);
                cpu.regs.write_q(7, m_val);
            });
            let name = if signed { "saba" } else { "uaba" };
            assert_eq!(cpu.regs.read_q(3), expect, "{name} esize {esize} tier {tier}");
            assert_eq!(cpu.regs.read_q(5), n_val, "{name} leaves Zn alone, tier {tier}");
            assert_eq!(cpu.regs.read_q(7), m_val, "{name} leaves Zm alone, tier {tier}");
        }
    }
}

/// SVE2 predicated halving add/subtract (`SHADD`, `UHADD`, `SHSUB`, `UHSUB`, `SRHADD`, `URHADD`, `SHSUBR`,
/// `UHSUBR`), all four element sizes. Words come from `clang -march=armv9-a+sve2` for `Zdn=z3, Pg=p1, Zm=z7`.
/// The expectation is built lane by lane in exact integer arithmetic using floor division (`div_euclid`), a
/// different route from the executor's shift, with edge lanes (most negative, most positive, equal, zero) and
/// a predicate that switches lanes on and off (an inactive lane must keep `Zdn`).
#[test]
fn sve2_halving_add_sub_match_lane_by_lane_expectation_on_all_tiers() {
    // (name, bits 20:16 of the word, signed, kind: 0 add, 1 sub, 2 rounding add, 3 reversed sub)
    const OPS: [(&str, u32, bool, u8); 8] = [
        ("shadd", 0x10, true, 0),
        ("uhadd", 0x11, false, 0),
        ("shsub", 0x12, true, 1),
        ("uhsub", 0x13, false, 1),
        ("srhadd", 0x14, true, 2),
        ("urhadd", 0x15, false, 2),
        ("shsubr", 0x16, true, 3),
        ("uhsubr", 0x17, false, 3),
    ];
    let dn_val: u128 = 0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF_u128 ^ 0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10;
    let m_val: u128 = 0x7FFF_FFFF_FFFF_FFFF_8000_0000_0000_0000_u128 ^ 0xF0E0_D0C0_B0A0_9080_7060_5040_3020_1001;
    for (name, code, signed, kind) in OPS {
        for esize in 0u32..4 {
            let word = 0x4400_8000 | (esize << 22) | (code << 16) | (1 << 10) | (7 << 5) | 3;
            let bits = 8u32 << esize;
            // Predicate bit per byte; lane i is active when its low byte's bit is set. Alternate lanes.
            let mut pred = 0u16;
            for lane in 0..(128 / bits) {
                if lane % 2 == 0 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            let mut expect = 0u128;
            for lane in 0..(128 / bits) {
                let sh = lane * bits;
                let m = (1u128 << bits) - 1;
                let (a, b) = ((dn_val >> sh) & m, (m_val >> sh) & m);
                let r = if lane % 2 == 0 {
                    let conv = |v: u128| -> i128 {
                        if signed && (v >> (bits - 1)) & 1 == 1 {
                            v as i128 - (1i128 << bits)
                        } else {
                            v as i128
                        }
                    };
                    let (x, y) = (conv(a), conv(b));
                    let exact = match kind {
                        0 => x + y,
                        1 => x - y,
                        2 => x + y + 1,
                        _ => y - x,
                    };
                    (exact.div_euclid(2) as u128) & m
                } else {
                    a
                };
                expect |= r << sh;
            }
            for &tier in tiers() {
                let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                    cpu.regs.write_q(3, dn_val);
                    cpu.regs.write_q(7, m_val);
                    cpu.regs.p[1] = pred;
                });
                assert_eq!(cpu.regs.read_q(3), expect, "{name} esize {esize} tier {tier}");
                assert_eq!(cpu.regs.read_q(7), m_val, "{name} leaves Zm alone, tier {tier}");
            }
        }
    }
}

/// SVE2 predicated saturating add/subtract (`SQADD`, `UQADD`, `SQSUB`, `UQSUB`, `SUQADD`, `USQADD`, `SQSUBR`,
/// `UQSUBR`), all four element sizes. Words come from `clang -march=armv9-a+sve2` for `Zdn=z3, Pg=p1, Zm=z7`
/// (bits 18:16 give the operation). The expectation uses Rust's own typed saturating arithmetic per lane width,
/// a different route from the executor's wide clamp, with lanes at the extremes and a predicate that switches
/// lanes on and off (an inactive lane must keep `Zdn`).
#[test]
fn sve2_saturating_add_sub_match_typed_saturating_expectation_on_all_tiers() {
    const NAMES: [&str; 8] = [
        "sqadd", "uqadd", "sqsub", "uqsub", "suqadd", "usqadd", "sqsubr", "uqsubr",
    ];
    // Per width: reinterpret the lane's bits as signed (s) and unsigned (u) of that width and apply the op.
    macro_rules! lane {
        ($code:expr, $a:expr, $b:expr, $s:ty, $u:ty) => {{
            let (ua, ub) = ($a as $u, $b as $u);
            let (sa, sb) = (ua as $s, ub as $s);
            (match $code {
                0 => sa.saturating_add(sb) as $u,
                1 => ua.saturating_add(ub),
                2 => sa.saturating_sub(sb) as $u,
                3 => ua.saturating_sub(ub),
                4 => sa.saturating_add_unsigned(ub) as $u,
                5 => ua.saturating_add_signed(sb),
                6 => sb.saturating_sub(sa) as $u,
                _ => ub.saturating_sub(ua),
            }) as u64
        }};
    }
    let dn_val: u128 = 0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF_u128 ^ 0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10;
    let m_val: u128 = 0x7FFF_FFFF_FFFF_FFFF_8000_0000_0000_0000_u128 ^ 0xF0E0_D0C0_B0A0_9080_7060_5040_3020_1001;
    // A second pair that puts the extremes in the lanes: 0x00, 0x7F, 0x80, 0xFF, 0x01 in various positions.
    let dn2: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m2: u128 = 0x017F_8001_FF00_7F80_8001_FF7F_00FF_0180;
    for (code, name) in NAMES.iter().enumerate() {
        for esize in 0u32..4 {
            let word = 0x4418_8000 | (esize << 22) | ((code as u32) << 16) | (1 << 10) | (7 << 5) | 3;
            let bits = 8u32 << esize;
            let mut pred = 0u16;
            for lane in 0..(128 / bits) {
                if lane % 2 == 0 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            for (dn, m_v) in [(dn_val, m_val), (dn2, m2)] {
                let mut expect = 0u128;
                for lane in 0..(128 / bits) {
                    let sh = lane * bits;
                    let mask = (1u128 << bits) - 1;
                    let (a, b) = (((dn >> sh) & mask) as u64, ((m_v >> sh) & mask) as u64);
                    let r = if lane % 2 == 0 {
                        match esize {
                            0 => lane!(code, a, b, i8, u8),
                            1 => lane!(code, a, b, i16, u16),
                            2 => lane!(code, a, b, i32, u32),
                            _ => lane!(code, a, b, i64, u64),
                        }
                    } else {
                        a
                    };
                    expect |= u128::from(r) << sh;
                }
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                        cpu.regs.write_q(3, dn);
                        cpu.regs.write_q(7, m_v);
                        cpu.regs.p[1] = pred;
                    });
                    assert_eq!(cpu.regs.read_q(3), expect, "{name} esize {esize} tier {tier}");
                    assert_eq!(cpu.regs.read_q(7), m_v, "{name} leaves Zm alone, tier {tier}");
                }
            }
        }
    }
}

/// SVE2 predicated saturating absolute value and negate (`SQABS`, `SQNEG`), all four element sizes. Words come
/// from `clang -march=armv9-a+sve2` for `Zd=z3, Pg=p1, Zn=z7` (bit 16 picks negate). The expectation uses Rust's
/// own `saturating_abs` / `saturating_neg` per lane width, with lanes at the extremes (the most negative value
/// must stick at the maximum) and a predicate that switches lanes on and off (an inactive lane must keep `Zd`).
#[test]
fn sve2_sqabs_sqneg_match_typed_saturating_expectation_on_all_tiers() {
    macro_rules! lane {
        ($neg:expr, $v:expr, $s:ty, $u:ty) => {{
            let s = ($v as $u) as $s;
            (if $neg { s.saturating_neg() } else { s.saturating_abs() } as $u) as u64
        }};
    }
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let n2: u128 = 0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF_u128 ^ 0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10;
    let d_old: u128 = 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A;
    for neg in [false, true] {
        for esize in 0u32..4 {
            let word = 0x4408_A000 | (esize << 22) | (u32::from(neg) << 16) | (1 << 10) | (7 << 5) | 3;
            let bits = 8u32 << esize;
            let mut pred = 0u16;
            for lane in 0..(128 / bits) {
                if lane % 2 == 0 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            // The all-0x80 vector puts the most negative value in every lane of every size.
            for n in [
                n1,
                n2,
                0x8080_8080_8080_8080_8080_8080_8080_8080_u128,
                0x8000_8000_8000_8000_8000_8000_8000_8000_u128,
            ] {
                let mut expect = 0u128;
                for lane in 0..(128 / bits) {
                    let sh = lane * bits;
                    let v = ((n >> sh) & ((1u128 << bits) - 1)) as u64;
                    let r = if lane % 2 == 0 {
                        match esize {
                            0 => lane!(neg, v, i8, u8),
                            1 => lane!(neg, v, i16, u16),
                            2 => lane!(neg, v, i32, u32),
                            _ => lane!(neg, v, i64, u64),
                        }
                    } else {
                        ((d_old >> sh) & ((1u128 << bits) - 1)) as u64
                    };
                    expect |= u128::from(r) << sh;
                }
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                        cpu.regs.write_q(3, d_old);
                        cpu.regs.write_q(7, n);
                        cpu.regs.p[1] = pred;
                    });
                    assert_eq!(
                        cpu.regs.read_q(3),
                        expect,
                        "neg={neg} esize {esize} n {n:#x} tier {tier}"
                    );
                    assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                }
            }
        }
    }
}

/// SVE2 unpredicated saturating doubling multiply high (`SQDMULH`, `SQRDMULH`), all four element sizes. Words
/// come from `clang -march=armv9-a+sve2` for `Zd=z3, Zn=z7, Zm=z9` (bit 10 picks rounding). The expectation uses a
/// different algebra from the emulator: `(a*b) >> (bits-1)`, and `(a*b + 2^(bits-2)) >> (bits-1)` for rounding,
/// clamped to the signed maximum. A few lanes are also checked against hand-worked values.
#[test]
fn sve2_sqdmulh_sqrdmulh_match_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 7] = [
        (n1, m1),
        (m1, n1),
        // The most negative value in every lane, times itself, is the one overflowing case. It is a different bit
        // pattern at each lane size: 8, 16, 32 and 64 bits below.
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x8080_8080_8080_8080_8080_8080_8080_8080,
        ),
        (
            0x8000_8000_8000_8000_8000_8000_8000_8000,
            0x8000_8000_8000_8000_8000_8000_8000_8000,
        ),
        (
            0x8000_0000_8000_0000_8000_0000_8000_0000,
            0x8000_0000_8000_0000_8000_0000_8000_0000,
        ),
        (
            0x8000_0000_0000_0000_8000_0000_0000_0000,
            0x8000_0000_0000_0000_8000_0000_0000_0000,
        ),
        (
            0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10,
            0x7F7F_7F7F_8181_8181_0001_FFFF_4040_C0C0,
        ),
    ];
    for round in [false, true] {
        for esize in 0u32..4 {
            let word = 0x0420_7000 | (esize << 22) | (9 << 16) | (u32::from(round) << 10) | (7 << 5) | 3;
            let bits = 8u32 << esize;
            for &(n, m) in &vectors {
                let mut expect = 0u128;
                for lane in 0..(128 / bits) {
                    let sh = lane * bits;
                    let ext = |v: u128| {
                        let x = ((v >> sh) & ((1u128 << bits) - 1)) as i128;
                        if x >> (bits - 1) != 0 { x - (1i128 << bits) } else { x }
                    };
                    let prod = ext(n) * ext(m);
                    let add = if round { 1i128 << (bits - 2) } else { 0 };
                    let r = ((prod + add) >> (bits - 1)).min((1i128 << (bits - 1)) - 1);
                    expect |= ((r as u128) & ((1u128 << bits) - 1)) << sh;
                }
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                        cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                        cpu.regs.write_q(7, n);
                        cpu.regs.write_q(9, m);
                    });
                    assert_eq!(
                        cpu.regs.read_q(3),
                        expect,
                        "round={round} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                    );
                    assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                    assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                }
            }
        }
    }
    // Hand-worked 16-bit lane 0 values (esize 1): 0x4000 * 0x4000 -> 2^29 >> 16 = 0x2000; 0x8000 * 0x8000
    // overflows and sticks at 0x7FFF; 0x0003 * 0xFFFD (-3) = -18 -> floor(-18*2/65536) = -1 = 0xFFFF without
    // rounding and 0 with rounding (-36 + 32768 >> 16 = 0).
    for (round, a, b, want) in [
        (false, 0x4000u128, 0x4000u128, 0x2000u128),
        (false, 0x8000, 0x8000, 0x7FFF),
        (true, 0x8000, 0x8000, 0x7FFF),
        (false, 0x0003, 0xFFFD, 0xFFFF),
        (true, 0x0003, 0xFFFD, 0x0000),
    ] {
        let word = 0x0420_7000 | (1 << 22) | (9 << 16) | (u32::from(round) << 10) | (7 << 5) | 3;
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, a);
                cpu.regs.write_q(9, b);
            });
            assert_eq!(
                cpu.regs.read_q(3) & 0xFFFF,
                want,
                "round={round} {a:#x}*{b:#x} tier {tier}"
            );
        }
    }
}

/// SVE2 unpredicated widening adds and subtracts (`SADDLB`, `SADDLT`, `UADDLB`, `UADDLT` and `SSUBLB`, `SSUBLT`,
/// `USUBLB`, `USUBLT`), the three wide sizes. Words come from `clang -march=armv9-a+sve2` for `Zd=z3, Zn=z7, Zm=z9`. The expectation walks the narrow lanes as byte
/// arrays (bottom = even index, top = odd index) and adds with i128, a different shape from the emulator's shifts.
/// A few lanes are also checked against hand-worked values.
#[test]
fn sve2_widening_add_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 4] = [
        (n1, m1),
        (m1, n1),
        (u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F,
        ),
    ];
    for sub in [false, true] {
        for signed in [true, false] {
            for top in [false, true] {
                for esize in 1u32..4 {
                    let word = 0x4500_0000
                        | (u32::from(sub) << 12)
                        | (esize << 22)
                        | (9 << 16)
                        | (u32::from(!signed) << 11)
                        | (u32::from(top) << 10)
                        | (7 << 5)
                        | 3;
                    let nbytes = 1usize << (esize - 1); // narrow lane width in bytes
                    let wbytes = nbytes * 2;
                    for &(n, m) in &vectors {
                        let (nb, mb) = (n.to_le_bytes(), m.to_le_bytes());
                        let mut eb = [0u8; 16];
                        for lane in 0..(16 / wbytes) {
                            let at = (2 * lane + usize::from(top)) * nbytes;
                            let read = |b: &[u8; 16]| -> i128 {
                                let mut v = 0i128;
                                for k in 0..nbytes {
                                    v |= i128::from(b[at + k]) << (8 * k);
                                }
                                if signed && v >> (8 * nbytes - 1) != 0 {
                                    v - (1i128 << (8 * nbytes))
                                } else {
                                    v
                                }
                            };
                            let sum = if sub {
                                read(&nb) - read(&mb)
                            } else {
                                read(&nb) + read(&mb)
                            };
                            for k in 0..wbytes {
                                eb[lane * wbytes + k] = ((sum >> (8 * k)) & 0xFF) as u8;
                            }
                        }
                        let expect = u128::from_le_bytes(eb);
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                                cpu.regs.write_q(7, n);
                                cpu.regs.write_q(9, m);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "sub={sub} signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                            assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results from bytes (esize 1), lane 0: bottom bytes 0xFF + 0x01 = 0x0000 signed (-1 + 1)
    // but 0x0100 unsigned (255 + 1); top bytes (byte 1) 0x80 + 0x80 = 0xFF00 signed (-128 + -128 = -256) and
    // 0x0100 unsigned (128 + 128).
    for (word, want) in [
        (0x4549_00E3u32, 0x0000u128), // SADDLB.h bottom
        (0x4549_08E3, 0x0100),        // UADDLB.h bottom
        (0x4549_04E3, 0xFF00),        // SADDLT.h top
        (0x4549_0CE3, 0x0100),        // UADDLT.h top
    ] {
        let (n, m) = if want == 0xFF00 || (word & 0x400) != 0 {
            (0x8000u128, 0x8000u128)
        } else {
            (0x00FFu128, 0x0001u128)
        };
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
    // Hand-worked subtracts (16-bit results from bytes, lane 0): Zn - Zm. Bottom bytes 0x01 - 0xFF = 1 - (-1) = 2
    // signed but 1 - 255 = -254 = 0xFF02 unsigned; top bytes (byte 1) 0x80 - 0x7F = -128 - 127 = -255 = 0xFF01
    // signed but 128 - 127 = 1 unsigned.
    for (word, n, m, want) in [
        (0x4549_10E3u32, 0x0001u128, 0x00FFu128, 0x0002u128), // SSUBLB.h bottom
        (0x4549_18E3, 0x0001, 0x00FF, 0xFF02),                // USUBLB.h bottom
        (0x4549_14E3, 0x8000, 0x7F00, 0xFF01),                // SSUBLT.h top
        (0x4549_1CE3, 0x8000, 0x7F00, 0x0001),                // USUBLT.h top
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated widening multiplies (`SMULLB`, `SMULLT`, `UMULLB`, `UMULLT`), the three wide sizes. Words come
/// from `clang -march=armv9-a+sve2` for `Zd=z3, Zn=z7, Zm=z9`. The expectation walks the narrow lanes as byte arrays
/// (bottom = even index, top = odd index) and multiplies with i128, a different shape from the emulator's shifts.
/// A few lanes are also checked against hand-worked values.
#[test]
fn sve2_widening_mul_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 4] = [
        (n1, m1),
        (m1, n1),
        (u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F,
        ),
    ];
    for signed in [true, false] {
        for top in [false, true] {
            for esize in 1u32..4 {
                let word = 0x4500_7000
                    | (esize << 22)
                    | (9 << 16)
                    | (u32::from(!signed) << 11)
                    | (u32::from(top) << 10)
                    | (7 << 5)
                    | 3;
                let nbytes = 1usize << (esize - 1);
                let wbytes = nbytes * 2;
                for &(n, m) in &vectors {
                    let (nb, mb) = (n.to_le_bytes(), m.to_le_bytes());
                    let mut eb = [0u8; 16];
                    for lane in 0..(16 / wbytes) {
                        let at = (2 * lane + usize::from(top)) * nbytes;
                        let read = |b: &[u8; 16]| -> i128 {
                            let mut v = 0i128;
                            for k in 0..nbytes {
                                v |= i128::from(b[at + k]) << (8 * k);
                            }
                            if signed && v >> (8 * nbytes - 1) != 0 {
                                v - (1i128 << (8 * nbytes))
                            } else {
                                v
                            }
                        };
                        let prod = read(&nb) * read(&mb);
                        for k in 0..wbytes {
                            eb[lane * wbytes + k] = ((prod >> (8 * k)) & 0xFF) as u8;
                        }
                    }
                    let expect = u128::from_le_bytes(eb);
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                            cpu.regs.write_q(7, n);
                            cpu.regs.write_q(9, m);
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            expect,
                            "signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results from bytes, lane 0. Bottom bytes 0xFF * 0x02: -1 * 2 = -2 = 0xFFFE signed, but
    // 255 * 2 = 510 = 0x01FE unsigned. Top bytes (byte 1) 0x80 * 0x80: -128 * -128 = 16384 = 0x4000 signed, and
    // 128 * 128 = 16384 = 0x4000 unsigned; 0x80 * 0x02 gives -256 = 0xFF00 signed and 256 = 0x0100 unsigned.
    for (word, n, m, want) in [
        (0x4549_70E3u32, 0x00FFu128, 0x0002u128, 0xFFFEu128), // SMULLB.h bottom
        (0x4549_78E3, 0x00FF, 0x0002, 0x01FE),                // UMULLB.h bottom
        (0x4549_74E3, 0x8000, 0x8000, 0x4000),                // SMULLT.h top
        (0x4549_7CE3, 0x8000, 0x8000, 0x4000),                // UMULLT.h top
        (0x4549_74E3, 0x8000, 0x0200, 0xFF00),                // SMULLT.h top, -128 * 2
        (0x4549_7CE3, 0x8000, 0x0200, 0x0100),                // UMULLT.h top, 128 * 2
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated widening absolute differences (`SABDLB`, `SABDLT`, `UABDLB`, `UABDLT`), the three wide sizes.
/// Words come from `clang -march=armv9-a+sve2` for `Zd=z3, Zn=z7, Zm=z9` (`0x454930e3` is `sabdlb z3.h, z7.b, z9.b`).
/// The expectation walks the narrow lanes as byte arrays (bottom = even index, top = odd index) and takes the
/// absolute difference with i128, a different shape from the emulator's shifts. A few lanes are hand-worked.
#[test]
fn sve2_widening_absdiff_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 4] = [
        (n1, m1),
        (m1, n1),
        (u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F,
        ),
    ];
    for signed in [true, false] {
        for top in [false, true] {
            for esize in 1u32..4 {
                let word = 0x4500_3000
                    | (esize << 22)
                    | (9 << 16)
                    | (u32::from(!signed) << 11)
                    | (u32::from(top) << 10)
                    | (7 << 5)
                    | 3;
                let nbytes = 1usize << (esize - 1);
                let wbytes = nbytes * 2;
                for &(n, m) in &vectors {
                    let (nb, mb) = (n.to_le_bytes(), m.to_le_bytes());
                    let mut eb = [0u8; 16];
                    for lane in 0..(16 / wbytes) {
                        let at = (2 * lane + usize::from(top)) * nbytes;
                        let read = |b: &[u8; 16]| -> i128 {
                            let mut v = 0i128;
                            for k in 0..nbytes {
                                v |= i128::from(b[at + k]) << (8 * k);
                            }
                            if signed && v >> (8 * nbytes - 1) != 0 {
                                v - (1i128 << (8 * nbytes))
                            } else {
                                v
                            }
                        };
                        let diff = (read(&nb) - read(&mb)).abs();
                        for k in 0..wbytes {
                            eb[lane * wbytes + k] = ((diff >> (8 * k)) & 0xFF) as u8;
                        }
                    }
                    let expect = u128::from_le_bytes(eb);
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                            cpu.regs.write_q(7, n);
                            cpu.regs.write_q(9, m);
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            expect,
                            "signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results from bytes, lane 0. Bottom bytes 0x01 and 0xFF: signed |1 - (-1)| = 2, unsigned
    // |1 - 255| = 254 = 0xFE. Top bytes (byte 1) 0x80 and 0x7F: signed |-128 - 127| = 255 = 0xFF, unsigned
    // |128 - 127| = 1.
    for (word, n, m, want) in [
        (0x4549_30E3u32, 0x0001u128, 0x00FFu128, 0x0002u128), // SABDLB.h bottom
        (0x4549_38E3, 0x0001, 0x00FF, 0x00FE),                // UABDLB.h bottom
        (0x4549_34E3, 0x8000, 0x7F00, 0x00FF),                // SABDLT.h top
        (0x4549_3CE3, 0x8000, 0x7F00, 0x0001),                // UABDLT.h top
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated widening absolute difference and accumulate (`SABALB`, `SABALT`, `UABALB`, `UABALT`), the three
/// wide sizes. Words come from `clang -march=armv9-a+sve2` for `Zda=z3, Zn=z7, Zm=z9` (`0x4549c0e3` is
/// `sabalb z3.h, z7.b, z9.b`). The expectation walks the narrow lanes as byte arrays (bottom = even index, top = odd
/// index), takes the absolute difference with i128 and adds it to the old wide lane modulo the lane size.
#[test]
fn sve2_widening_absdiff_accum_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let acc: u128 = 0xFFFF_FFFF_0000_0001_8000_7FFF_1234_FEDC;
    let vectors: [(u128, u128, u128); 4] = [
        (n1, m1, acc),
        (m1, n1, acc),
        (u128::MAX, u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F,
            0xFFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF_FFFF,
        ),
    ];
    for signed in [true, false] {
        for top in [false, true] {
            for esize in 1u32..4 {
                let word = 0x4500_C000
                    | (esize << 22)
                    | (9 << 16)
                    | (u32::from(!signed) << 11)
                    | (u32::from(top) << 10)
                    | (7 << 5)
                    | 3;
                let nbytes = 1usize << (esize - 1);
                let wbytes = nbytes * 2;
                for &(n, m, a) in &vectors {
                    let (nb, mb, ab) = (n.to_le_bytes(), m.to_le_bytes(), a.to_le_bytes());
                    let mut eb = [0u8; 16];
                    for lane in 0..(16 / wbytes) {
                        let at = (2 * lane + usize::from(top)) * nbytes;
                        let read = |b: &[u8; 16]| -> i128 {
                            let mut v = 0i128;
                            for k in 0..nbytes {
                                v |= i128::from(b[at + k]) << (8 * k);
                            }
                            if signed && v >> (8 * nbytes - 1) != 0 {
                                v - (1i128 << (8 * nbytes))
                            } else {
                                v
                            }
                        };
                        let diff = (read(&nb) - read(&mb)).abs();
                        let mut old = 0i128;
                        for k in 0..wbytes {
                            old |= i128::from(ab[lane * wbytes + k]) << (8 * k);
                        }
                        let sum = (old + diff) & ((1i128 << (8 * wbytes)) - 1);
                        for k in 0..wbytes {
                            eb[lane * wbytes + k] = ((sum >> (8 * k)) & 0xFF) as u8;
                        }
                    }
                    let expect = u128::from_le_bytes(eb);
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, a);
                            cpu.regs.write_q(7, n);
                            cpu.regs.write_q(9, m);
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            expect,
                            "signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} acc {a:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results from bytes, lane 0, accumulator 0x1000. Bottom bytes 0x01 and 0xFF: signed
    // |1 - (-1)| = 2 -> 0x1002, unsigned |1 - 255| = 254 -> 0x10FE. Top bytes (byte 1) 0x80 and 0x7F: signed
    // |-128 - 127| = 255 -> 0x10FF, unsigned |128 - 127| = 1 -> 0x1001. An accumulator of 0xFFFF plus 2 wraps to 1.
    for (word, n, m, a, want) in [
        (0x4549_C0E3u32, 0x0001u128, 0x00FFu128, 0x1000u128, 0x1002u128), // SABALB.h bottom
        (0x4549_C8E3, 0x0001, 0x00FF, 0x1000, 0x10FE),                    // UABALB.h bottom
        (0x4549_C4E3, 0x8000, 0x7F00, 0x1000, 0x10FF),                    // SABALT.h top
        (0x4549_CCE3, 0x8000, 0x7F00, 0x1000, 0x1001),                    // UABALT.h top
        (0x4549_C0E3, 0x0001, 0x00FF, 0xFFFF, 0x0001),                    // SABALB.h wraps
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, a);
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated widening multiply-accumulate (`SMLALB`, `SMLALT`, `UMLALB`, `UMLALT` and the subtracting
/// `SMLSLB`, `SMLSLT`, `UMLSLB`, `UMLSLT`), the three wide sizes. Words come from `zig cc -mcpu=generic+sve2` (an LLVM
/// assembler) for `Zda=z3, Zn=z7, Zm=z9` (`0x444940e3` is `smlalb z3.h, z7.b, z9.b`, `0x444950e3` is
/// `smlslb z3.h, z7.b, z9.b`). The expectation walks the narrow lanes as byte arrays (bottom = even index, top = odd
/// index), multiplies with i128 and adds or subtracts the product from the old wide lane modulo the lane size.
#[test]
fn sve2_widening_mul_accum_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let acc: u128 = 0xFFFF_FFFF_0000_0001_8000_7FFF_1234_FEDC;
    let vectors: [(u128, u128, u128); 4] = [
        (n1, m1, acc),
        (m1, n1, acc),
        (u128::MAX, u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F_7F7F,
            0x0000_0000_0000_0000_0000_0000_0000_0000,
        ),
    ];
    for sub in [false, true] {
        for signed in [true, false] {
            for top in [false, true] {
                for esize in 1u32..4 {
                    let word = 0x4400_4000
                        | (esize << 22)
                        | (9 << 16)
                        | (u32::from(sub) << 12)
                        | (u32::from(!signed) << 11)
                        | (u32::from(top) << 10)
                        | (7 << 5)
                        | 3;
                    let nbytes = 1usize << (esize - 1);
                    let wbytes = nbytes * 2;
                    for &(n, m, a) in &vectors {
                        let (nb, mb, ab) = (n.to_le_bytes(), m.to_le_bytes(), a.to_le_bytes());
                        let mut eb = [0u8; 16];
                        for lane in 0..(16 / wbytes) {
                            let at = (2 * lane + usize::from(top)) * nbytes;
                            let read = |b: &[u8; 16]| -> i128 {
                                let mut v = 0i128;
                                for k in 0..nbytes {
                                    v |= i128::from(b[at + k]) << (8 * k);
                                }
                                if signed && v >> (8 * nbytes - 1) != 0 {
                                    v - (1i128 << (8 * nbytes))
                                } else {
                                    v
                                }
                            };
                            let prod = read(&nb) * read(&mb);
                            let mut old = 0i128;
                            for k in 0..wbytes {
                                old |= i128::from(ab[lane * wbytes + k]) << (8 * k);
                            }
                            let r = if sub { old - prod } else { old + prod };
                            let r = r & ((1i128 << (8 * wbytes)) - 1);
                            for k in 0..wbytes {
                                eb[lane * wbytes + k] = ((r >> (8 * k)) & 0xFF) as u8;
                            }
                        }
                        let expect = u128::from_le_bytes(eb);
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, a);
                                cpu.regs.write_q(7, n);
                                cpu.regs.write_q(9, m);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "sub={sub} signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} acc {a:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                            assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results, lane 0, accumulator 0x1000 unless noted. Bottom bytes 0xFE and 0x03: signed
    // (-2) * 3 = -6 gives 0x0FFA, unsigned 254 * 3 = 762 = 0x2FA gives 0x12FA. Top bytes (byte 1) 0x80 and 0x7F:
    // signed (-128) * 127 = -16256 = -0x3F80 gives 0xD080; top bytes 0x80 and 0x80 unsigned 128 * 128 = 0x4000
    // gives 0x5000. SMLSLB of 1 * 2 from 0 wraps to 0xFFFE. UMLALB of 255 * 255 = 0xFE01 onto 0x1000 wraps to 0x0E01.
    for (word, n, m, a, want) in [
        (0x4449_40E3u32, 0x00FEu128, 0x0003u128, 0x1000u128, 0x0FFAu128), // SMLALB.h bottom, negative product
        (0x4449_48E3, 0x00FE, 0x0003, 0x1000, 0x12FA),                    // UMLALB.h bottom
        (0x4449_44E3, 0x8000, 0x7F00, 0x1000, 0xD080),                    // SMLALT.h top
        (0x4449_4CE3, 0x8000, 0x8000, 0x1000, 0x5000),                    // UMLALT.h top
        (0x4449_50E3, 0x0001, 0x0002, 0x0000, 0xFFFE),                    // SMLSLB.h wraps below zero
        (0x4449_48E3, 0x00FF, 0x00FF, 0x1000, 0x0E01),                    // UMLALB.h wraps above 0xFFFF
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, a);
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated saturating doubling widening multiplies (`SQDMULLB`, `SQDMULLT`), the three wide sizes. Words
/// were checked with LLVM (`zig cc -march=armv9-a+sve2`) for `Zd=z3, Zn=z7, Zm=z9`. The expectation walks the narrow
/// lanes as byte arrays and clamps `2*a*b` to the wide signed range with i128, a different shape from the emulator.
/// Lanes holding `MIN * MIN` (the only overflow) are in every vector, plus hand-worked 16-bit lanes.
#[test]
fn sve2_sqdmull_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 5] = [
        (n1, m1),
        (m1, n1),
        (u128::MAX, u128::MAX),
        (
            0x8080_8080_8080_8080_8080_8080_8080_8080,
            0x8080_8080_8080_8080_8080_8080_8080_8080,
        ),
        (
            0x8000_0000_8000_0000_8000_0000_8000_0000,
            0x8000_0000_8000_0000_8000_0000_8000_0000,
        ),
    ];
    for top in [false, true] {
        for esize in 1u32..4 {
            let word = 0x4500_6000 | (esize << 22) | (9 << 16) | (u32::from(top) << 10) | (7 << 5) | 3;
            let nbytes = 1usize << (esize - 1);
            let wbytes = nbytes * 2;
            let wbits = 8 * wbytes as u32;
            for &(n, m) in &vectors {
                let (nb, mb) = (n.to_le_bytes(), m.to_le_bytes());
                let mut eb = [0u8; 16];
                for lane in 0..(16 / wbytes) {
                    let at = (2 * lane + usize::from(top)) * nbytes;
                    let read = |b: &[u8; 16]| -> i128 {
                        let mut v = 0i128;
                        for k in 0..nbytes {
                            v |= i128::from(b[at + k]) << (8 * k);
                        }
                        if v >> (8 * nbytes - 1) != 0 {
                            v - (1i128 << (8 * nbytes))
                        } else {
                            v
                        }
                    };
                    let prod = (2 * read(&nb) * read(&mb)).clamp(-(1i128 << (wbits - 1)), (1i128 << (wbits - 1)) - 1);
                    for k in 0..wbytes {
                        eb[lane * wbytes + k] = ((prod >> (8 * k)) & 0xFF) as u8;
                    }
                }
                let expect = u128::from_le_bytes(eb);
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                        cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                        cpu.regs.write_q(7, n);
                        cpu.regs.write_q(9, m);
                    });
                    assert_eq!(
                        cpu.regs.read_q(3),
                        expect,
                        "top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                    );
                    assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                    assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                }
            }
        }
    }
    // Hand-worked 16-bit results, lane 0. Bottom bytes: -128 * -128 doubled is 32768, one too big for a signed 16-bit
    // lane, so it sticks at 0x7FFF; 127 * 127 doubled is 32258 = 0x7E02; -1 * 2 doubled is -4 = 0xFFFC. Top bytes
    // (byte 1): -128 * -128 sticks at 0x7FFF; -128 * 127 doubled is -32512 = 0x8100.
    for (word, n, m, want) in [
        (0x4549_60E3u32, 0x0080u128, 0x0080u128, 0x7FFFu128), // SQDMULLB.h bottom, saturates
        (0x4549_60E3, 0x007F, 0x007F, 0x7E02),                // SQDMULLB.h bottom, no saturation
        (0x4549_60E3, 0x00FF, 0x0002, 0xFFFC),                // SQDMULLB.h bottom, negative
        (0x4549_64E3, 0x8000, 0x8000, 0x7FFF),                // SQDMULLT.h top, saturates
        (0x4549_64E3, 0x8000, 0x7F00, 0x8100),                // SQDMULLT.h top, -128 * 127 doubled
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 unpredicated saturating doubling widening multiply-accumulates (`SQDMLALB`/`SQDMLALT`/`SQDMLSLB`/`SQDMLSLT`),
/// the three wide sizes. Words are LLVM's (`zig cc -mcpu=generic+sve2`) for `Zda=z3, Zn=z7, Zm=z9`. There are two
/// separate saturations: the doubled product first, then the add or subtract. The expectation uses byte arrays and
/// i128, and the hand-worked lanes include one where a single saturation would give a different answer.
#[test]
fn sve2_sqdmlal_matches_expectation_and_hand_worked_values_on_all_tiers() {
    let vals: [u128; 5] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB,
        u128::MAX,
        0x8080_8080_8080_8080_8080_8080_8080_8080,
        0x8000_0000_8000_0000_8000_0000_8000_0000,
    ];
    let accs: [u128; 3] = [
        0x7FFF_FFFF_FFFF_FFFF_8000_0000_0000_0000,
        u128::MAX,
        0x0001_7FFF_8000_0001_7FFF_FFFF_8000_0000,
    ];
    for sub in [false, true] {
        for top in [false, true] {
            for esize in 1u32..4 {
                let word = 0x4400_6000
                    | (esize << 22)
                    | (9 << 16)
                    | (u32::from(sub) << 11)
                    | (u32::from(top) << 10)
                    | (7 << 5)
                    | 3;
                let nbytes = 1usize << (esize - 1);
                let wbytes = nbytes * 2;
                let wbits = 8 * wbytes as u32;
                let sat = |v: i128| v.clamp(-(1i128 << (wbits - 1)), (1i128 << (wbits - 1)) - 1);
                let signed = |b: &[u8; 16], at: usize, len: usize| -> i128 {
                    let mut v = 0i128;
                    for k in 0..len {
                        v |= i128::from(b[at + k]) << (8 * k);
                    }
                    if v >> (8 * len - 1) != 0 {
                        v - (1i128 << (8 * len))
                    } else {
                        v
                    }
                };
                for &n in &vals {
                    for &m in &vals {
                        for &acc in &accs {
                            let (nb, mb, ab) = (n.to_le_bytes(), m.to_le_bytes(), acc.to_le_bytes());
                            let mut eb = [0u8; 16];
                            for lane in 0..(16 / wbytes) {
                                let at = (2 * lane + usize::from(top)) * nbytes;
                                let prod = sat(2 * signed(&nb, at, nbytes) * signed(&mb, at, nbytes));
                                let old = signed(&ab, lane * wbytes, wbytes);
                                let new = sat(if sub { old - prod } else { old + prod });
                                for k in 0..wbytes {
                                    eb[lane * wbytes + k] = ((new >> (8 * k)) & 0xFF) as u8;
                                }
                            }
                            let expect = u128::from_le_bytes(eb);
                            for &tier in tiers() {
                                let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                    cpu.regs.write_q(3, acc);
                                    cpu.regs.write_q(7, n);
                                    cpu.regs.write_q(9, m);
                                });
                                assert_eq!(
                                    cpu.regs.read_q(3),
                                    expect,
                                    "sub={sub} top={top} esize {esize} acc {acc:#x} n {n:#x} m {m:#x} tier {tier}"
                                );
                                assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                                assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                            }
                        }
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit results, lane 0. -128 * -128 doubled is 32768, so the product sticks at 32767 first.
    // Adding that to -1 gives 32766 = 0x7FFE (saturating only once would give 32767). Top forms use byte 1.
    for (word, acc, n, m, want) in [
        (0x4449_60E3u32, 0xFFFFu128, 0x0080u128, 0x0080u128, 0x7FFEu128), // SQDMLALB: -1 + 32767
        (0x4449_60E3, 0x0001, 0x0080, 0x0080, 0x7FFF),                    // SQDMLALB: 1 + 32767 sticks high
        (0x4449_68E3, 0x0001, 0x0080, 0x0080, 0x8002),                    // SQDMLSLB: 1 - 32767
        (0x4449_68E3, 0x8000, 0x0080, 0x0080, 0x8000),                    // SQDMLSLB: -32768 - 32767 sticks low
        (0x4449_64E3, 0x0000, 0x8000, 0x7F00, 0x8100),                    // SQDMLALT: 0 + (-32512)
        (0x4449_6CE3, 0x0000, 0x8000, 0x7F00, 0x7F00),                    // SQDMLSLT: 0 - (-32512)
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, acc);
                cpu.regs.write_q(7, n);
                cpu.regs.write_q(9, m);
            });
            assert_eq!(
                cpu.regs.read_q(3) & 0xFFFF,
                want,
                "word {word:#x} acc {acc:#x} tier {tier}"
            );
        }
    }
}

/// SVE2 predicated saturating and rounding shifts by a register (`SRSHL`, `URSHL`, `SQSHL`, `UQSHL`, `SQRSHL`,
/// `UQRSHL` and the reversed `..R` forms), all four element sizes. Words are `0x44 | size | 00 | Q N R U | 100 |
/// Pg=p1 | Zm=z7 | Zdn=z3` with `Q N R U` = saturate, reversed, round, unsigned (checked against `clang`). The shift is the whole signed lane, not
/// just its low byte as in Advanced SIMD, so the shift list includes values such as 256 and the lane minimum. The
/// expectation shifts one bit at a time, a different route from the executor's single wide shift.
#[test]
fn sve2_saturating_rounding_register_shifts_match_bit_by_bit_expectation_on_all_tiers() {
    fn expect_lane(a: u64, s: u64, bits: u32, sat: bool, round: bool, unsigned: bool) -> u64 {
        let mask = u64::MAX >> (64 - bits);
        let signed = |v: u64| i128::from((v << (64 - bits)) as i64 >> (64 - bits));
        let mut v = if unsigned { i128::from(a) } else { signed(a) };
        let shift = signed(s);
        let (lo, hi) = if unsigned {
            (0, (1i128 << bits) - 1)
        } else {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        };
        if shift >= 0 {
            // Past bits + 1 doublings every non-zero value has already left the lane.
            for _ in 0..shift.min(i128::from(bits) + 1) {
                v *= 2;
                v = if sat { v.clamp(lo, hi) } else { v & i128::from(mask) };
            }
        } else {
            // Halve one bit at a time, remembering the last bit shifted out for rounding.
            let mut last = 0;
            for _ in 0..(-shift).min(i128::from(bits) + 1) {
                last = v & 1;
                v >>= 1;
            }
            if round {
                v += last;
            }
        }
        (v as u64) & mask
    }
    // Ordinary values and the extremes, as lane patterns.
    let values: [u128; 4] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
        0x0000_0000_0000_0001_FFFF_FFFF_FFFF_FFFF,
        0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210,
    ];
    // Q N R U values that exist: SRSHL, URSHL, SRSHLR, URSHLR, then the eight saturating forms.
    let forms = [2u32, 3, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    for form in forms {
        let (sat, reversed, round, unsigned) = (form & 8 != 0, form & 4 != 0, form & 2 != 0, form & 1 != 0);
        for esize in 0u32..4 {
            let word = 0x4400_8000 | (esize << 22) | (form << 16) | (1 << 10) | (7 << 5) | 3;
            let bits = 8u32 << esize;
            let mask = u128::from(u64::MAX >> (64 - bits));
            let lanes = 128 / bits;
            let mut pred = 0u16;
            for lane in 0..lanes {
                if lane % 3 != 2 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            let b = i64::from(bits);
            let min = i64::MIN >> (64 - bits);
            let shifts = [
                0,
                1,
                -1,
                3,
                -3,
                b - 1,
                -(b - 1),
                b,
                -b,
                b + 1,
                -(b + 1),
                64,
                -64,
                256,
                -255,
                min,
                !min,
            ];
            for (i, &first) in shifts.iter().enumerate() {
                let mut amounts = 0u128;
                for lane in 0..lanes {
                    let s = shifts[(i + lane as usize * 5) % shifts.len()];
                    let s = if lane == 0 { first } else { s };
                    amounts |= (u128::from(s as u64) & mask) << (lane * bits);
                }
                for &value in &values {
                    // The reversed forms shift Zm by the amounts held in Zdn.
                    let (dn, m) = if reversed { (amounts, value) } else { (value, amounts) };
                    let mut expect = 0u128;
                    for lane in 0..lanes {
                        let sh = lane * bits;
                        let r = if lane % 3 != 2 {
                            expect_lane(
                                ((value >> sh) & mask) as u64,
                                ((amounts >> sh) & mask) as u64,
                                bits,
                                sat,
                                round,
                                unsigned,
                            )
                        } else {
                            ((dn >> sh) & mask) as u64
                        };
                        expect |= u128::from(r) << sh;
                    }
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, dn);
                            cpu.regs.write_q(7, m);
                            cpu.regs.p[1] = pred;
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            expect,
                            "form {form} esize {esize} shift {first} value {value:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(7), m, "Zm is left alone, form {form} tier {tier}");
                    }
                }
            }
        }
    }
}

/// In the same shift group, `Q = R = 0` (bits 19:16 = 0, 1, 4, 5) is not an instruction and must stay rejected.
#[test]
fn sve2_register_shift_unallocated_codes_are_not_decoded() {
    for code in [0u32, 1, 4, 5] {
        for esize in 0u32..4 {
            let word = 0x4400_8000 | (esize << 22) | (code << 16) | (1 << 10) | (7 << 5) | 3;
            assert!(super::sve::decode(word).is_none(), "word {word:#x}");
        }
    }
}

#[test]
fn sve_cmp_less_than_immediate_all_tiers() {
    // z0.s = [-1, 0, 5, 7], p0 = ptrue .s. Signed forms see -1 below 5; unsigned forms see it as 0xFFFF_FFFF.
    let code = [
        0x2598_E000, // ptrue p0.s
        0x2585_2002, // cmplt p2.s, p0/z, z0.s, #5
        0x2585_2013, // cmple p3.s, p0/z, z0.s, #5
        0x24A1_6004, // cmplo p4.s, p0/z, z0.s, #5
        0x24A1_6015, // cmpls p5.s, p0/z, z0.s, #5
        0xD400_0001, // svc #0
    ];
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &code, |cpu, _| {
            let z0 = u128::from(u32::MAX) | (u128::from(5u32) << 64) | (u128::from(7u32) << 96);
            cpu.regs.write_q(0, z0);
        });
        assert_eq!(cpu.regs.p[2], 0x0011, "cmplt tier {tier}");
        assert_eq!(cpu.regs.p[3], 0x0111, "cmple tier {tier}");
        assert_eq!(cpu.regs.p[4], 0x0010, "cmplo tier {tier}");
        assert_eq!(cpu.regs.p[5], 0x0110, "cmpls tier {tier}");
        // Flags from cmpls: first active element false (N=0), some true (Z=0), last active false (C=1).
        assert!(
            !cpu.regs.pstate.n && !cpu.regs.pstate.z && cpu.regs.pstate.c && !cpu.regs.pstate.v,
            "tier {tier}"
        );
    }
}

/// SVE2 predicated saturating and rounding shifts by a fixed amount (`SQSHL`, `UQSHL`, `SQSHLU`, `SRSHR`,
/// `URSHR`), all four element sizes and every legal shift. Words are `0x04 | tszh | 00 | opc[19:16] | 100 |
/// Pg=p1 | tszl | imm3 | Zdn=z3` (opcodes checked against `clang`). The expectation uses plain multiply and
/// divide, a different route from the executor's shifts.
#[test]
fn sve2_saturating_rounding_immediate_shifts_match_arithmetic_expectation_on_all_tiers() {
    // (opc, left shift, signed input, unsigned result)
    let forms = [
        (0x6u32, true, true, false), // SQSHL
        (0x7, true, false, true),    // UQSHL
        (0xF, true, true, true),     // SQSHLU
        (0xC, false, true, false),   // SRSHR
        (0xD, false, false, true),   // URSHR
    ];
    let values: [u128; 4] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
        0x0000_0000_0000_0001_FFFF_FFFF_FFFF_FFFF,
        0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210,
    ];
    for (opc, left, signed_in, unsigned_out) in forms {
        for esize in 0u32..4 {
            let bits = 8u32 << esize;
            let mask = u128::from(u64::MAX >> (64 - bits));
            let lanes = 128 / bits;
            let mut pred = 0u16;
            for lane in 0..lanes {
                if lane % 3 != 2 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            let (lo, hi) = if unsigned_out {
                (0, (1i128 << bits) - 1)
            } else {
                (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
            };
            let shifts = if left { 0..bits } else { 1..bits + 1 };
            for shift in shifts {
                let imm = if left { bits + shift } else { 2 * bits - shift };
                let word = 0x0400_8000
                    | ((imm >> 5) << 22)
                    | (opc << 16)
                    | (1 << 10)
                    | (((imm >> 3) & 3) << 8)
                    | ((imm & 7) << 5)
                    | 3;
                for &value in &values {
                    let mut expect = 0u128;
                    for lane in 0..lanes {
                        let at = lane * bits;
                        let raw = ((value >> at) & mask) as u64;
                        let r = if lane % 3 != 2 {
                            let v = if signed_in {
                                i128::from((raw << (64 - bits)) as i64 >> (64 - bits))
                            } else {
                                i128::from(raw)
                            };
                            let r = if left {
                                (v * (1i128 << shift)).clamp(lo, hi)
                            } else {
                                // Rounding right shift: add half the divisor, then floor-divide.
                                (v + (1i128 << (shift - 1))).div_euclid(1i128 << shift)
                            };
                            (r as u128) & mask
                        } else {
                            u128::from(raw)
                        };
                        expect |= r << at;
                    }
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, value);
                            cpu.regs.p[1] = pred;
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            expect,
                            "opc {opc:#x} esize {esize} shift {shift} value {value:#x} tier {tier}"
                        );
                    }
                }
            }
        }
    }
}

/// A few answers worked out by hand, so the test does not rest on its own arithmetic alone.
#[test]
fn sve2_immediate_shift_hand_worked_values() {
    // (word, input byte, output byte), all `z3.b, p1/m` with every lane active.
    let cases = [
        (0x0406_8523u32, 0x40u8, 0x7Fu8), // sqshl #1: 64*2 sticks at 127
        (0x0406_8523, 0xC0, 0x80),        // sqshl #1: -64*2 = -128
        (0x0407_8523, 0x80, 0xFF),        // uqshl #1: 128*2 sticks at 255
        (0x040F_8523, 0xFF, 0x00),        // sqshlu #1: -1 sticks at 0
        (0x040F_8523, 0x40, 0x80),        // sqshlu #1: 64*2 = 128
        (0x040C_85E3, 0xFF, 0x00),        // srshr #1: -1/2 rounds to 0
        (0x040D_85E3, 0xFF, 0x80),        // urshr #1: 255/2 rounds to 128
    ];
    for (word, input, output) in cases {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, u128::from_le_bytes([input; 16]));
                cpu.regs.p[1] = 0xFFFF;
            });
            assert_eq!(
                cpu.regs.read_q(3),
                u128::from_le_bytes([output; 16]),
                "word {word:#x} input {input:#x} tier {tier}"
            );
        }
    }
}

/// SVE2 saturating extract narrow (`SQXTNB`/`T`, `UQXTNB`/`T`, `SQXTUNB`/`T`), the three source sizes. Words are
/// LLVM's (`clang -march=armv9-a`) layout with `Zd=z3, Zn=z7`. The expectation uses byte arrays and i128; top forms
/// keep the even narrow lanes of `Zd`, bottom forms zero the odd ones.
#[test]
fn sve2_saturating_extract_narrow_matches_expectation_on_all_tiers() {
    let vals: [u128; 6] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x0000_007F_0000_0080_FFFF_FF80_FFFF_FF7F,
        0x0000_0000_7FFF_FFFF_FFFF_FFFF_8000_0000,
        0x0000_00FF_0000_0100_0000_7FFF_0000_8000,
        u128::MAX,
        0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
    ];
    let old: u128 = 0x1122_3344_5566_7788_99AA_BBCC_DDEE_F00D;
    for kind in 0u32..3 {
        for top in [false, true] {
            for (esize, tsz) in [(1usize, 1u32), (2, 2), (3, 4)] {
                let word = 0x4520_4000
                    | ((tsz >> 2) << 22)
                    | ((tsz & 3) << 19)
                    | (kind << 11)
                    | (u32::from(top) << 10)
                    | (7 << 5)
                    | 3;
                let nbytes = 1usize << (esize - 1);
                let wbytes = nbytes * 2;
                let nbits = 8 * nbytes as u32;
                let (lo, hi) = if kind == 0 {
                    (-(1i128 << (nbits - 1)), (1i128 << (nbits - 1)) - 1)
                } else {
                    (0, (1i128 << nbits) - 1)
                };
                for &n in &vals {
                    let nb = n.to_le_bytes();
                    let mut eb = if top { old.to_le_bytes() } else { [0u8; 16] };
                    for lane in 0..(16 / wbytes) {
                        let mut v = 0i128;
                        for k in 0..wbytes {
                            v |= i128::from(nb[lane * wbytes + k]) << (8 * k);
                        }
                        if kind != 1 && v >> (8 * wbytes - 1) != 0 {
                            v -= 1i128 << (8 * wbytes);
                        }
                        let result = v.clamp(lo, hi);
                        let at = (2 * lane + usize::from(top)) * nbytes;
                        for k in 0..nbytes {
                            eb[at + k] = ((result >> (8 * k)) & 0xFF) as u8;
                        }
                    }
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(3, old);
                            cpu.regs.write_q(7, n);
                        });
                        assert_eq!(
                            cpu.regs.read_q(3),
                            u128::from_le_bytes(eb),
                            "kind={kind} top={top} esize {esize} n {n:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                    }
                }
            }
        }
    }
    // The other tsz values and opc 3 are not these instructions.
    for tsz in [0u32, 3, 5, 6, 7] {
        let word = 0x4520_4000 | ((tsz >> 2) << 22) | ((tsz & 3) << 19) | (7 << 5) | 3;
        assert!(crate::cpu::sve::decode(word).is_none(), "tsz {tsz}");
    }
    assert!(crate::cpu::sve::decode(0x4528_5820).is_none(), "opc 3");
    // The assembler's own words for six forms, so a wrong field layout in the loop above cannot hide.
    for (word, n, want) in [
        (0x4528_4020u32, 0x0100u128, 0x007Fu128), // sqxtnb z0.b, z1.h: 256 sticks at 127
        (0x4528_4820, 0x0100, 0x00FF),            // uqxtnb z0.b, z1.h: 256 sticks at 255
        (0x4528_5020, 0xFFFF, 0x0000),            // sqxtunb z0.b, z1.h: -1 sticks at 0
        (0x4530_4420, 0xFFFF_0000, 0x8000_0000),  // sqxtnt z0.h, z1.s: -65536 sticks at -32768
        (0x4560_4820, 0x1_0000_0000, 0xFFFF_FFFF), // uqxtnb z0.s, z1.d
        (0x4560_5420, 0x7F, 0x0000_007F_0000_0000), // sqxtunt z0.s, z1.d
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(0, 0);
                cpu.regs.write_q(1, n);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 predicated pairwise `ADDP`, `SMAXP`, `UMAXP`, `SMINP`, `UMINP`: an even lane takes the pair at the same
/// place in `Zdn`, the odd lane above it takes that pair in `Zm`. Words are `0x44 | size | 010 | opc[18:16] |
/// 101 | Pg=p1 | Zm=z4 | Zdn=z3` (opcodes checked against the LLVM assembler in `zig cc`).
#[test]
fn sve2_pairwise_match_arithmetic_expectation_on_all_tiers() {
    // (opc, signed)
    let forms = [(1u32, false), (4, true), (5, false), (6, true), (7, false)];
    let values: [(u128, u128); 3] = [
        (
            0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
            0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210,
        ),
        (
            0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
            0xFFFF_FFFF_FFFF_FFFF_0000_0000_0000_0001,
        ),
        (u128::MAX, 0x8080_8080_7F7F_7F7F_0000_0001_FFFF_FFFE),
    ];
    for (opc, signed) in forms {
        for esize in 0u32..4 {
            let bits = 8u32 << esize;
            let mask = u128::from(u64::MAX >> (64 - bits));
            let lanes = 128 / bits;
            let mut pred = 0u16;
            for lane in 0..lanes {
                if lane % 3 != 2 {
                    pred |= 1 << (lane * (bits / 8));
                }
            }
            let word = 0x4410_A000 | (esize << 22) | (opc << 16) | (1 << 10) | (4 << 5) | 3;
            let num = |v: u128, lane: u32| {
                let raw = ((v >> (lane * bits)) & mask) as u64;
                if signed {
                    i128::from((raw << (64 - bits)) as i64 >> (64 - bits))
                } else {
                    i128::from(raw)
                }
            };
            for (dn, m) in values {
                let mut expect = 0u128;
                for lane in 0..lanes {
                    let r = if lane % 3 == 2 {
                        num(dn, lane)
                    } else {
                        let src = if lane % 2 == 0 { dn } else { m };
                        let (x, y) = (num(src, lane & !1), num(src, lane | 1));
                        match opc {
                            1 => x + y,
                            4 | 5 => x.max(y),
                            _ => x.min(y),
                        }
                    };
                    expect |= ((r as u128) & mask) << (lane * bits);
                }
                for &tier in tiers() {
                    let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                        cpu.regs.write_q(3, dn);
                        cpu.regs.write_q(4, m);
                        cpu.regs.p[1] = pred;
                    });
                    assert_eq!(cpu.regs.read_q(3), expect, "opc {opc} esize {esize} tier {tier}");
                }
            }
        }
    }
}

/// Byte lanes worked out by hand, so the test does not rest on its own arithmetic alone. `z3` is all `1, 0xFF`
/// pairs and `z4` all `0x80, 0x7F` pairs, every lane active.
#[test]
fn sve2_pairwise_hand_worked_values() {
    // (word, even output byte (pair from z3), odd output byte (pair from z4))
    let cases = [
        (0x4411_A483u32, 0x00u8, 0xFFu8), // addp: 1+255 wraps to 0, 128+127 = 255
        (0x4414_A483, 0x01, 0x7F),        // smaxp: max(1,-1) = 1, max(-128,127) = 127
        (0x4415_A483, 0xFF, 0x80),        // umaxp: max(1,255), max(128,127)
        (0x4416_A483, 0xFF, 0x80),        // sminp: min(1,-1) = -1, min(-128,127) = -128
        (0x4417_A483, 0x01, 0x7F),        // uminp: min(1,255), min(128,127)
    ];
    let dn = u128::from_le_bytes([1, 0xFF, 1, 0xFF, 1, 0xFF, 1, 0xFF, 1, 0xFF, 1, 0xFF, 1, 0xFF, 1, 0xFF]);
    let m = u128::from_le_bytes(std::array::from_fn(|i| if i % 2 == 0 { 0x80 } else { 0x7F }));
    for (word, even, odd) in cases {
        let expect = u128::from_le_bytes(std::array::from_fn(|i| if i % 2 == 0 { even } else { odd }));
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(3, dn);
                cpu.regs.write_q(4, m);
                cpu.regs.p[1] = 0xFFFF;
            });
            assert_eq!(cpu.regs.read_q(3), expect, "word {word:#x} tier {tier}");
        }
    }
}

#[test]
fn sve2_pairwise_unallocated_codes_are_not_decoded() {
    for opc in [0u32, 2, 3] {
        for esize in 0u32..4 {
            let word = 0x4410_A000 | (esize << 22) | (opc << 16) | (1 << 10) | (4 << 5) | 3;
            assert!(crate::cpu::sve::decode(word).is_none(), "{word:#x}");
        }
    }
}

/// SVE2 shift right narrow (`SHRNB`/`T` to `UQRSHRNB`/`T`, `SQSHRUNB`/`T`), every shift amount of the three source
/// sizes. The expectation divides with i128 floor and clamps; top forms keep the even narrow lanes of `Zd`.
#[test]
fn sve2_shift_right_narrow_matches_expectation_on_all_tiers() {
    let vals: [u128; 6] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x0000_007F_0000_0080_FFFF_FF80_FFFF_FF7F,
        0x0000_0000_7FFF_FFFF_FFFF_FFFF_8000_0000,
        0x0003_FFFD_0004_FFFC_00FF_0100_7FFF_8000,
        u128::MAX,
        0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
    ];
    let old: u128 = 0x1122_3344_5566_7788_99AA_BBCC_DDEE_F00D;
    for opc in 0u32..8 {
        for top in [false, true] {
            for esize in 1u32..=3 {
                let nbits = 4u32 << esize;
                let wbits = 2 * nbits;
                for shift in 1..=nbits {
                    let tsz_imm = 2 * nbits - shift;
                    let word = 0x4520_0000
                        | ((tsz_imm >> 5) << 22)
                        | (((tsz_imm >> 3) & 3) << 19)
                        | ((tsz_imm & 7) << 16)
                        | (opc << 11)
                        | (u32::from(top) << 10)
                        | (7 << 5)
                        | 3;
                    for &n in &vals {
                        let mut expect = 0u128;
                        for lane in 0..(128 / wbits) {
                            let raw = (n >> (lane * wbits)) & ((1u128 << wbits) - 1);
                            let mut v = raw as i128;
                            if opc / 2 != 3 && raw >> (wbits - 1) != 0 {
                                v -= 1i128 << wbits;
                            }
                            if opc % 2 == 1 {
                                v += 1i128 << (shift - 1);
                            }
                            let q = v.div_euclid(1i128 << shift);
                            let umax = (1i128 << nbits) - 1;
                            let smax = (1i128 << (nbits - 1)) - 1;
                            let r = match opc / 2 {
                                0 => q.max(0).min(umax),
                                1 => q,
                                2 => q.max(-smax - 1).min(smax),
                                _ => q.min(umax),
                            };
                            let at = lane * wbits + if top { nbits } else { 0 };
                            expect |= (r as u128 & ((1u128 << nbits) - 1)) << at;
                            if top {
                                expect |= old & (((1u128 << nbits) - 1) << (lane * wbits));
                            }
                        }
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, old);
                                cpu.regs.write_q(7, n);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "opc={opc} top={top} esize {esize} shift {shift} n {n:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // tsz 0 is not one of these.
    assert!(crate::cpu::sve::decode(0x4520_10E3).is_none(), "tsz 0");
    // The assembler's own words (`clang -march=armv9-a+sve2`), so a wrong field layout above cannot hide.
    for (word, n, want) in [
        (0x452F_1020u32, 0x0103u128, 0x0081u128),          // shrnb z0.b, z1.h, #1
        (0x452F_1820, 0x0103, 0x0082),                     // rshrnb z0.b, z1.h, #1
        (0x4528_2020, 0x8000, 0x0080),                     // sqshrnb z0.b, z1.h, #8: -32768 >> 8 = -128
        (0x4528_3820, 0xFFFF, 0x00FF),                     // uqrshrnb z0.b, z1.h, #8: rounds to 256, sticks at 255
        (0x4530_0420, 0x8000_0000, 0x0000_0000),           // sqshrunt z0.h, z1.s, #16: negative sticks at 0
        (0x4560_2820, 0x7FFF_FFFF_0000_0000, 0x7FFF_FFFF), // sqrshrnb z0.s, z1.d, #32: sticks at the top
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(0, 0);
                cpu.regs.write_q(1, n);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 add and subtract wide (`SADDWB`, `SADDWT`, `UADDWB`, `UADDWT`, `SSUBWB`, `SSUBWT`, `USUBWB`, `USUBWT`), the
/// three wide sizes: a full-width lane of `Zn` plus or minus a sign- or zero-extended half-width lane of `Zm`
/// (bottom = even, top = odd), wrapping. The words follow `0x45004000 | size | Zm | S | U | T | Zn | Zd` for
/// `Zd=z3, Zn=z7, Zm=z9`. The expectation builds each lane from byte arrays with i128.
#[test]
fn sve2_add_sub_wide_matches_expectation_on_all_tiers() {
    let n1: u128 = 0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80;
    let m1: u128 = 0x8000_7FFF_C000_4000_0003_FFFD_1234_EDCB;
    let vectors: [(u128, u128); 4] = [
        (n1, m1),
        (m1, n1),
        (u128::MAX, u128::MAX),
        (
            0x7FFF_FFFF_FFFF_FFFF_8000_0000_0000_0000,
            0x8080_8080_8080_8080_7F7F_7F7F_7F7F_7F7F,
        ),
    ];
    for sub in [false, true] {
        for signed in [true, false] {
            for top in [false, true] {
                for esize in 1u32..4 {
                    let word = 0x4500_4000
                        | (u32::from(sub) << 12)
                        | (esize << 22)
                        | (9 << 16)
                        | (u32::from(!signed) << 11)
                        | (u32::from(top) << 10)
                        | (7 << 5)
                        | 3;
                    let nbytes = 1usize << (esize - 1); // narrow lane width in bytes
                    let wbytes = nbytes * 2;
                    for &(n, m) in &vectors {
                        let (nb, mb) = (n.to_le_bytes(), m.to_le_bytes());
                        let mut eb = [0u8; 16];
                        for lane in 0..(16 / wbytes) {
                            let mut a = 0i128;
                            for k in 0..wbytes {
                                a |= i128::from(nb[lane * wbytes + k]) << (8 * k);
                            }
                            let at = (2 * lane + usize::from(top)) * nbytes;
                            let mut b = 0i128;
                            for k in 0..nbytes {
                                b |= i128::from(mb[at + k]) << (8 * k);
                            }
                            if signed && b >> (8 * nbytes - 1) != 0 {
                                b -= 1i128 << (8 * nbytes);
                            }
                            let r = if sub { a - b } else { a + b };
                            for k in 0..wbytes {
                                eb[lane * wbytes + k] = ((r >> (8 * k)) & 0xFF) as u8;
                            }
                        }
                        let expect = u128::from_le_bytes(eb);
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, 0xA5A5_A5A5_A5A5_A5A5_5A5A_5A5A_5A5A_5A5A);
                                cpu.regs.write_q(7, n);
                                cpu.regs.write_q(9, m);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "sub={sub} signed={signed} top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                            assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // Hand-worked 16-bit lane 0 (Zn = 0x0100): the byte 0xFF is -1 signed and 255 unsigned.
    for (word, want) in [
        (0x4549_40E3u32, 0x00FFu128), // SADDWB.h: 256 + -1
        (0x4549_48E3, 0x01FF),        // UADDWB.h: 256 + 255
        (0x4549_50E3, 0x0101),        // SSUBWB.h: 256 - -1
        (0x4549_58E3, 0x0001),        // USUBWB.h: 256 - 255
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(7, 0x0100);
                cpu.regs.write_q(9, 0x00FF);
            });
            assert_eq!(cpu.regs.read_q(3) & 0xFFFF, want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 add/subtract narrow high part (`ADDHNB`/`T`, `RADDHNB`/`T`, `SUBHNB`/`T`, `RSUBHNB`/`T`). The expectation
/// divides an i128 sum modulo the wide width; top forms keep the even narrow lanes of `Zd`.
#[test]
fn sve2_add_sub_narrow_high_matches_expectation_on_all_tiers() {
    let vals: [u128; 6] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x0000_007F_0000_0080_FFFF_FF80_FFFF_FF7F,
        0x0000_0000_7FFF_FFFF_FFFF_FFFF_8000_0000,
        0x0003_FFFD_0004_FFFC_00FF_0100_7FFF_8000,
        u128::MAX,
        0,
    ];
    let old: u128 = 0x1122_3344_5566_7788_99AA_BBCC_DDEE_F00D;
    for opc in 0u32..4 {
        let (sub, round) = (opc & 2 != 0, opc & 1 != 0);
        for top in [false, true] {
            for esize in 1u32..=3 {
                let nbits = 4u32 << esize;
                let wbits = 2 * nbits;
                let word =
                    0x4520_6000 | (esize << 22) | (9 << 16) | (opc << 11) | (u32::from(top) << 10) | (7 << 5) | 3;
                for &n in &vals {
                    for &m in &vals {
                        let mut expect = 0u128;
                        for lane in 0..(128 / wbits) {
                            let get = |v: u128| ((v >> (lane * wbits)) & ((1u128 << wbits) - 1)) as i128;
                            let mut v = if sub { get(n) - get(m) } else { get(n) + get(m) };
                            if round {
                                v += 1i128 << (nbits - 1);
                            }
                            let r = v.rem_euclid(1i128 << wbits).div_euclid(1i128 << nbits) as u128;
                            expect |= r << (lane * wbits + if top { nbits } else { 0 });
                            if top {
                                expect |= old & (((1u128 << nbits) - 1) << (lane * wbits));
                            }
                        }
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, old);
                                cpu.regs.write_q(7, n);
                                cpu.regs.write_q(9, m);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "opc={opc} top={top} esize {esize} n {n:#x} m {m:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                            assert_eq!(cpu.regs.read_q(9), m, "Zm untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // size 0 is not one of these.
    assert!(crate::cpu::sve::decode(0x4522_6020).is_none(), "size 0");
    // The assembler's own words (`clang -march=armv9-a+sve2`), so a wrong field layout above cannot hide.
    for (word, n, m, want) in [
        (0x4562_6020u32, 0x12FFu128, 0x0001u128, 0x0013u128), // addhnb z0.b, z1.h, z2.h
        (0x4562_6820, 0x1280, 0x0000, 0x0013),                // raddhnb: rounds up
        (0x4562_7020, 0x1200, 0x0001, 0x0011),                // subhnb: borrows
        (0x4562_7820, 0x0000, 0x0081, 0x00FF),                // rsubhnb: wraps below zero
        (0x45A2_6420, 0x0001_0000, 0x0001_0000, 0x0002_0000), // addhnt z0.h, z1.s, z2.s
        (0x45E2_7C20, 0x1_0000_0000, 0, 0x0000_0001_0000_0000), // rsubhnt z0.s, z1.d, z2.d
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(0, 0);
                cpu.regs.write_q(1, n);
                cpu.regs.write_q(2, m);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 shift left long (`SSHLLB`/`T`, `USHLLB`/`T`): each even (B) or odd (T) narrow lane of `Zn` is widened,
/// signed or unsigned, then shifted left. The expectation multiplies an i128 by `2^shift`.
#[test]
fn sve2_shift_left_long_matches_expectation_on_all_tiers() {
    let vals: [u128; 6] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x0000_007F_0000_0080_FFFF_FF80_FFFF_FF7F,
        0x8000_0000_7FFF_FFFF_FFFF_FFFF_8000_0000,
        0x0003_FFFD_0004_FFFC_00FF_0100_7FFF_8000,
        u128::MAX,
        0,
    ];
    for signed in [true, false] {
        for top in [false, true] {
            for wide_log in 1u32..=3 {
                let nbits = 4u32 << wide_log;
                let wbits = 2 * nbits;
                for shift in 0..nbits {
                    let tsz_imm = nbits + shift;
                    let word = 0x4500_A000
                        | ((tsz_imm >> 5) << 22)
                        | (((tsz_imm >> 3) & 3) << 19)
                        | ((tsz_imm & 7) << 16)
                        | (u32::from(!signed) << 11)
                        | (u32::from(top) << 10)
                        | (7 << 5)
                        | 3;
                    for &n in &vals {
                        let mut expect = 0u128;
                        for lane in 0..(128 / wbits) {
                            let src = lane * wbits + if top { nbits } else { 0 };
                            let raw = (n >> src) & ((1u128 << nbits) - 1);
                            let mut v = raw as i128;
                            if signed && raw >> (nbits - 1) != 0 {
                                v -= 1i128 << nbits;
                            }
                            let r = (v * (1i128 << shift)).rem_euclid(1i128 << wbits) as u128;
                            expect |= r << (lane * wbits);
                        }
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, 0x1122_3344_5566_7788_99AA_BBCC_DDEE_F00D);
                                cpu.regs.write_q(7, n);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "signed={signed} top={top} width {nbits} shift {shift} n {n:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // tsz 0 names no size.
    assert!(crate::cpu::sve::decode(0x4500_A020).is_none(), "tsz 0");
    // The assembler's own words (`clang -march=armv9-a+sve2`), so a wrong field layout above cannot hide.
    for (word, n, want) in [
        (0x4508_A020u32, 0x00FFu128, 0xFFFFu128),          // sshllb z0.h, z1.b, #0
        (0x450F_A420, 0x0300, 0x0180),                     // sshllt z0.h, z1.b, #7
        (0x4513_A820, 0x8000, 0x0004_0000),                // ushllb z0.s, z1.h, #3
        (0x451F_AC20, 0xFFFF_0000, 0x7FFF_8000),           // ushllt z0.s, z1.h, #15
        (0x455F_A020, 0xFFFF_FFFF, 0xFFFF_FFFF_8000_0000), // sshllb z0.d, z1.s, #31
        (0x4540_AC20, 0x8000_0001_0000_0000, 0x0000_0000_8000_0001), // ushllt z0.d, z1.s, #0
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(1, n);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 shift right and accumulate (`SSRA`, `USRA`, `SRSRA`, `URSRA`) and shift and insert (`SRI`, `SLI`). The
/// accumulate forms add the shifted (optionally rounded) `Zn` lane to `Zda`, wrapping. The insert forms keep the
/// `Zda` bits the shifted `Zn` lane does not cover. Expectations are computed in `i128`, apart from the engine.
#[test]
fn sve2_shift_accumulate_and_insert_match_expectation_on_all_tiers() {
    let vals: [u128; 5] = [
        0x7F80_FF00_017F_8001_FF7F_0080_01FF_7F80,
        0x0000_007F_0000_0080_FFFF_FF80_FFFF_FF7F,
        0x8000_0000_7FFF_FFFF_FFFF_FFFF_8000_0000,
        u128::MAX,
        0,
    ];
    let acc = 0x1122_3344_5566_7788_99AA_BBCC_DDEE_F00Du128;
    // (bits 15:10, name)
    let kinds = [
        (0b11_1000u32, "ssra"),
        (0b11_1001, "usra"),
        (0b11_1010, "srsra"),
        (0b11_1011, "ursra"),
        (0b11_1100, "sri"),
        (0b11_1101, "sli"),
    ];
    for (op, name) in kinds {
        for log in 0u32..=3 {
            let bits = 8u32 << log;
            let shifts = if name == "sli" { 0..bits } else { 1..bits + 1 };
            for shift in shifts {
                let tsz_imm = if name == "sli" { bits + shift } else { 2 * bits - shift };
                let word = 0x4500_0000
                    | ((tsz_imm >> 5) << 22)
                    | (((tsz_imm >> 3) & 3) << 19)
                    | ((tsz_imm & 7) << 16)
                    | (op << 10)
                    | (7 << 5)
                    | 3;
                let mask = (1u128 << bits) - 1;
                for &n in &vals {
                    for d in [acc, u128::MAX] {
                        let mut expect = 0u128;
                        for lane in 0..(128 / bits) {
                            let a = (n >> (lane * bits)) & mask;
                            let old = (d >> (lane * bits)) & mask;
                            let r = match name {
                                "sri" => {
                                    let covered = mask >> shift;
                                    (old & !covered) | (a >> shift)
                                }
                                "sli" => {
                                    let covered = (mask << shift) & mask;
                                    (old & !covered) | ((a << shift) & mask)
                                }
                                _ => {
                                    let signed = name == "ssra" || name == "srsra";
                                    let mut v = a as i128;
                                    if signed && a >> (bits - 1) != 0 {
                                        v -= 1i128 << bits;
                                    }
                                    if name == "srsra" || name == "ursra" {
                                        v += 1i128 << (shift - 1);
                                    }
                                    (old as i128 + (v >> shift)).rem_euclid(1i128 << bits) as u128
                                }
                            };
                            expect |= r << (lane * bits);
                        }
                        for &tier in tiers() {
                            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                                cpu.regs.write_q(3, d);
                                cpu.regs.write_q(7, n);
                            });
                            assert_eq!(
                                cpu.regs.read_q(3),
                                expect,
                                "{name} width {bits} shift {shift} n {n:#x} d {d:#x} tier {tier}"
                            );
                            assert_eq!(cpu.regs.read_q(7), n, "Zn untouched, tier {tier}");
                        }
                    }
                }
            }
        }
    }
    // tsz 0 names no size.
    assert!(crate::cpu::sve::decode(0x4500_E020).is_none(), "accumulate tsz 0");
    assert!(crate::cpu::sve::decode(0x4500_F020).is_none(), "insert tsz 0");
    // The assembler's own words (`clang -march=armv9-a+sve2`), so a wrong field layout above cannot hide.
    // Each row: word, Zn, starting Zda, expected Zda.
    for (word, n, d, want) in [
        (0x450F_E020u32, 0x80u128, 0x05u128, 0xC5u128), // ssra z0.b, z1.b, #1
        (0x4510_E420, 0xFFFF, 0x0001, 0x0001),          // usra z0.h, z1.h, #16
        (0x455D_E820, 0x0000_0014, 0x0000_0001, 0x0000_0004), // srsra z0.s, z1.s, #3 (20/8 rounds to 3)
        (0x4580_EC20, 0x8000_0000_0000_0000, 0, 1),     // ursra z0.d, z1.d, #64
        (0x4508_F020, 0xFF, 0x5A, 0x5A),                // sri z0.b, z1.b, #8
        (
            0x45DF_F020,
            0x0000_0000_0000_0003,
            u128::MAX >> 64,
            0x8000_0000_0000_0001,
        ), // sri z0.d, z1.d, #1
        (0x4508_F420, 0xA5, 0xFF, 0xA5),                // sli z0.b, z1.b, #0
        (0x451F_F420, 0x0003, 0x1234, 0x9234),          // sli z0.h, z1.h, #15
        (0x45DF_F420, 0x0000_0001, 0x0000_0007, 0x8000_0000_0000_0007), // sli z0.d, z1.d, #63
    ] {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(0, d);
                cpu.regs.write_q(1, n);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
}

/// SVE2 polynomial multiply long (`PMULLB`, `PMULLT`) at the two element sizes that exist (H from B, D from S). The
/// product is carryless (polynomial over GF(2)): each output bit is the parity of the bit pairs whose indices sum to
/// it. Expectations are computed by that bit-pair convolution, apart from the engine.
#[test]
fn sve2_polynomial_multiply_long_matches_expectation_on_all_tiers() {
    fn clmul(a: u64, b: u64, narrow: u32) -> u128 {
        let mut r = 0u128;
        for i in 0..narrow {
            if (a >> i) & 1 != 0 {
                for j in 0..narrow {
                    if (b >> j) & 1 != 0 {
                        r ^= 1u128 << (i + j);
                    }
                }
            }
        }
        r
    }
    let vals: [u128; 6] = [
        0,
        u128::MAX,
        0x0000_0000_0000_0001_8000_0000_0000_0001,
        0xFFFF_0000_0000_FFFF_0123_4567_89AB_CDEF,
        0x8000_0001_0000_0002_0000_0004_0000_0008,
        0x5555_5555_AAAA_AAAA_0F0F_F0F0_3333_CCCC,
    ];
    for &esize in &[1u8, 3u8] {
        let wide = 8u32 << esize;
        let narrow = wide / 2;
        let mask = (1u64 << narrow) - 1;
        for &top in &[false, true] {
            let word = 0x4500_6800 | ((esize as u32) << 22) | (2 << 16) | (u32::from(top) << 10) | (1 << 5);
            for &n in &vals {
                for &m in &vals {
                    let mut expect = 0u128;
                    for i in 0..(128 / wide) {
                        let src = (2 * i + u32::from(top)) * narrow;
                        let a = ((n >> src) as u64) & mask;
                        let b = ((m >> src) as u64) & mask;
                        expect |= clmul(a, b, narrow) << (i * wide);
                    }
                    for &tier in tiers() {
                        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                            cpu.regs.write_q(1, n);
                            cpu.regs.write_q(2, m);
                        });
                        assert_eq!(
                            cpu.regs.read_q(0),
                            expect,
                            "pmull esize {esize} top {top} n {n:#x} m {m:#x} tier {tier}"
                        );
                        assert_eq!(cpu.regs.read_q(1), n, "Zn untouched, tier {tier}");
                        assert_eq!(cpu.regs.read_q(2), m, "Zm untouched, tier {tier}");
                    }
                }
            }
        }
    }
    // The assembler's own words (`clang -march=armv9-a+sve2`), so a wrong field layout above cannot hide.
    // Each row: word, Zn, Zm, expected Zd, and the nearby reserved size-0/size-2 words must not decode.
    let n = 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210u128;
    let m = 0x1111_2222_3333_4444_5555_6666_7777_8888u128;
    for (word, esize, top) in [
        (0x4542_6820u32, 1u8, false), // pmullb z0.h, z1.b, z2.b
        (0x4542_6C20, 1, true),       // pmullt z0.h, z1.b, z2.b
        (0x45C2_6820, 3, false),      // pmullb z0.d, z1.s, z2.s
        (0x45C2_6C20, 3, true),       // pmullt z0.d, z1.s, z2.s
    ] {
        let wide = 8u32 << esize;
        let narrow = wide / 2;
        let mask = (1u64 << narrow) - 1;
        let mut want = 0u128;
        for i in 0..(128 / wide) {
            let src = (2 * i + u32::from(top)) * narrow;
            let a = ((n >> src) as u64) & mask;
            let b = ((m >> src) as u64) & mask;
            want |= clmul(a, b, narrow) << (i * wide);
        }
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(1, n);
                cpu.regs.write_q(2, m);
            });
            assert_eq!(cpu.regs.read_q(0), want, "word {word:#x} tier {tier}");
        }
    }
    // Size 2 (S from H) does not exist, and neither does `SQDMULLB` with size 0. Size 0 of this group is `PMULLB`
    // with a 128-bit result (covered by the `sve2_data_processing_forms` test in `fuzz_replay`).
    assert!(crate::cpu::sve::decode(0x4502_6020).is_none(), "SQDMULLB size 0");
    assert!(crate::cpu::sve::decode(0x4582_6820).is_none(), "size 2");
}

/// `(word, Z0 before, Z1, P0 and P15, FPCR, Z0 after, P1 after, FPSR after)`. P1 starts all true.
type ImmRow = (u32, u128, u128, u16, u32, u128, u16, u32);

/// Every immediate form, recorded from `qemu-aarch64` 8.2.2 (`-cpu max,sve128=on`), not from hardware: a static ELF
/// loaded `Z0`, `Z1`, `P0`, `P15`, set `P1` all true, wrote `FPCR`, cleared `FPSR`, ran the word and printed `Z0`,
/// `P1` and `FPSR`.
#[rustfmt::skip]
const SVE_IMM_QEMU_ROWS: &[ImmRow] = &[
    // add z0.b, z0.b, #1
    (0x2520c020, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x8101800000000102010080810203fffe, 0xffff, 0x00),
    (0x2520c020, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000008101010101010101, 0xffff, 0x00),
    (0x2520c020, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80000000000000000101010101010102, 0xffff, 0x00),
    // add z0.s, z0.s, #25600
    (0x25a0ec80, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x8000e3ffffff640100ffe380010362fd, 0xffff, 0x00),
    (0x25a0ec80, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x000063ff000063ff8000640000006400, 0xffff, 0x00),
    (0x25a0ec80, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x800063ff000063ff0000640000006401, 0xffff, 0x00),
    // sub z0.h, z0.h, #255
    (0x2561dfe0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7f017f00ff00ff0200007e810003fdfe, 0xffff, 0x00),
    (0x2561dfe0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xff00ff00ff00ff007f01ff01ff01ff01, 0xffff, 0x00),
    (0x2561dfe0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7f00ff00ff00ff00ff01ff01ff01ff02, 0xffff, 0x00),
    // subr z0.d, z0.d, #42
    (0x25e3c540, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fff800000010029ff00807ffefd012d, 0xffff, 0x00),
    (0x25e3c540, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x000000000000002b800000000000002a, 0xffff, 0x00),
    (0x25e3c540, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x800000000000002b0000000000000029, 0xffff, 0x00),
    // sqadd z0.b, z0.b, #200
    (0x2524d900, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x487f7f7f7f7f7f7f7f7f7f487f7f7f7f, 0xffff, 0x00),
    (0x2524d900, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7f7f7f7f7f7f7f7f487f7f7f7f7f7f7f, 0xffff, 0x00),
    (0x2524d900, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f, 0xffff, 0x00),
    // uqadd z0.h, z0.h, #65280
    (0x2565ffe0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffff01ffffffffffffffff, 0xffff, 0x00),
    (0x2565ffe0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffffffffff00ff00ff00, 0xffff, 0x00),
    (0x2565ffe0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffffff00ff00ff00ff01, 0xffff, 0x00),
    // sqsub z0.s, z0.s, #7
    (0x25a6c0e0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80007ff8fffefffa00ff7f790102fef6, 0xffff, 0x00),
    (0x25a6c0e0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xfffffff8fffffff880000000fffffff9, 0xffff, 0x00),
    (0x25a6c0e0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7ffffff8fffffff8fffffff9fffffffa, 0xffff, 0x00),
    // uqsub z0.d, z0.d, #4352
    (0x25e7e220, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80007ffffffeef0100ff7f800102edfd, 0xffff, 0x00),
    (0x25e7e220, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffeeff7fffffffffffef00, 0xffff, 0x00),
    (0x25e7e220, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffffffffeeff0000000000000000, 0xffff, 0x00),
    // smax z0.b, z0.b, #-128
    (0x2528d000, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00),
    (0x2528d000, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffff8000000000000000, 0xffff, 0x00),
    (0x2528d000, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00),
    // smin z0.h, z0.h, #127
    (0x256acfe0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x8000007fffff0001007f007f007ffefd, 0xffff, 0x00),
    (0x256acfe0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffff8000000000000000, 0xffff, 0x00),
    (0x256acfe0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x007fffffffffffff0000000000000001, 0xffff, 0x00),
    // umax z0.s, z0.s, #255
    (0x25a9dfe0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00),
    (0x25a9dfe0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffff80000000000000ff, 0xffff, 0x00),
    (0x25a9dfe0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffffffffffff000000ff000000ff, 0xffff, 0x00),
    // umin z0.d, z0.d, #9
    (0x25ebc120, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000090000000000000009, 0xffff, 0x00),
    (0x25ebc120, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000090000000000000009, 0xffff, 0x00),
    (0x25ebc120, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000090000000000000001, 0xffff, 0x00),
    // mul z0.b, z0.b, #-3
    (0x2530dfa0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80008303030300fd00038380fdfa0609, 0xffff, 0x00),
    (0x2530dfa0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x03030303030303038000000000000000, 0xffff, 0x00),
    (0x2530dfa0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x830303030303030300000000000000fd, 0xffff, 0x00),
    // mul z0.d, z0.d, #127
    (0x25f0cfe0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x803f7fffff81007f7ec04080807c7f83, 0xffff, 0x00),
    (0x25f0cfe0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffff818000000000000000, 0xffff, 0x00),
    (0x25f0cfe0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffffffffff81000000000000007f, 0xffff, 0x00),
    // and z0.d, z0.d, #0xffff
    (0x058201e0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0000000000000001000000000000fefd, 0xffff, 0x00),
    (0x058201e0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x000000000000ffff0000000000000000, 0xffff, 0x00),
    (0x058201e0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x000000000000ffff0000000000000001, 0xffff, 0x00),
    // and z0.b, z0.b, #0xf
    (0x05800660, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000f0f0f0f0001000f0f0001020e0d, 0xffff, 0x00),
    (0x05800660, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0f0f0f0f0f0f0f0f0000000000000000, 0xffff, 0x00),
    (0x05800660, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0f0f0f0f0f0f0f0f0000000000000001, 0xffff, 0x00),
    // orr z0.s, z0.s, #0x80000000
    (0x05000800, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80007fffffff000180ff7f808102fefd, 0xffff, 0x00),
    (0x05000800, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffff8000000080000000, 0xffff, 0x00),
    (0x05000800, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xffffffffffffffff8000000080000001, 0xffff, 0x00),
    // eor z0.b, z0.b, #0xf
    (0x05400660, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x8f0f70f0f0f00f0e0ff0708f0e0df1f2, 0xffff, 0x00),
    (0x05400660, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xf0f0f0f0f0f0f0f08f0f0f0f0f0f0f0f, 0xffff, 0x00),
    (0x05400660, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x70f0f0f0f0f0f0f00f0f0f0f0f0f0f0e, 0xffff, 0x00),
    // eor z0.h, z0.h, #0x8001
    (0x05400c20, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0001fffe7ffe800080feff8181037efc, 0xffff, 0x00),
    (0x05400c20, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7ffe7ffe7ffe7ffe0001800180018001, 0xffff, 0x00),
    (0x05400c20, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xfffe7ffe7ffe7ffe8001800180018000, 0xffff, 0x00),
    // mov z0.s, #0x7fffffff
    (0x05c003c0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffff7fffffff7fffffff7fffffff, 0xffff, 0x00),
    (0x05c003c0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fffffff7fffffff7fffffff7fffffff, 0xffff, 0x00),
    // mov z0.h, #4080
    (0x05c064e0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0ff00ff00ff00ff00ff00ff00ff00ff0, 0xffff, 0x00),
    (0x05c064e0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x0ff00ff00ff00ff00ff00ff00ff00ff0, 0xffff, 0x00),
    // lsl z0.b, z1.b, #0
    (0x04289c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00),
    (0x04289c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0xffffffffffffffff8000000000000000, 0xffff, 0x00),
    (0x04289c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00),
    // lsl z0.s, z1.s, #3
    (0x04639c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x0003fff8fff8000807fbfc000817f7e8, 0xffff, 0x00),
    (0x04639c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0xfffffff8fffffff80000000000000000, 0xffff, 0x00),
    (0x04639c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0xfffffff8fffffff80000000000000008, 0xffff, 0x00),
    // lsl z0.d, z1.d, #63
    (0x04ff9c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x80000000000000008000000000000000, 0xffff, 0x00),
    (0x04ff9c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0x80000000000000000000000000000000, 0xffff, 0x00),
    (0x04ff9c20, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x80000000000000008000000000000000, 0xffff, 0x00),
    // lsr z0.b, z1.b, #8
    (0x04289420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04289420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04289420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    // lsr z0.s, z1.s, #5
    (0x047b9420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x040003ff07fff8000007fbfc000817f7, 0xffff, 0x00),
    (0x047b9420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0x07ffffff07ffffff0400000000000000, 0xffff, 0x00),
    (0x047b9420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x03ffffff07ffffff0000000000000000, 0xffff, 0x00),
    // lsr z0.d, z1.d, #64
    (0x04a09420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04a09420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04a09420, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    // asr z0.h, z1.h, #1
    (0x043f9020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0xc0003fffffff0000007f3fc00081ff7e, 0xffff, 0x00),
    (0x043f9020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0xffffffffffffffffc000000000000000, 0xffff, 0x00),
    (0x043f9020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x3fffffffffffffff0000000000000000, 0xffff, 0x00),
    // asr z0.h, z1.h, #16
    (0x04309020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0xffff0000ffff0000000000000000ffff, 0xffff, 0x00),
    (0x04309020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0xffffffffffffffffffff000000000000, 0xffff, 0x00),
    (0x04309020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x0000ffffffffffff0000000000000000, 0xffff, 0x00),
    // asr z0.s, z1.s, #7
    (0x04799020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80007fffffff000100ff7f800102fefd, 0xffff, 0x00000000, 0xff0000fffffffe000001feff000205fd, 0xffff, 0x00),
    (0x04799020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffffffffffffffff8000000000000000, 0xffff, 0x00000000, 0xffffffffffffffffff00000000000000, 0xffff, 0x00),
    (0x04799020, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fffffffffffffff0000000000000001, 0xffff, 0x00000000, 0x00ffffffffffffff0000000000000000, 0xffff, 0x00),
    // asrd z0.b, p0/m, z0.b, #1
    (0x040481e0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xc0003f000000000000003fc00001ffff, 0xffff, 0x00),
    (0x040481e0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0xff00ff00ff00ff008000000000000000, 0xffff, 0x00),
    (0x040481e0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x7fffffff000000000000000000000000, 0xffff, 0x00),
    // asrd z0.h, p0/m, z0.h, #16
    (0x04048200, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04048200, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04048200, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x7fffffff000000000000000000000000, 0xffff, 0x00),
    // asrd z0.s, p0/m, z0.s, #3
    (0x044483a0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xf0001000ffffe001001feff000205fdf, 0xffff, 0x00),
    (0x044483a0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x0000000000000000f000000000000000, 0xffff, 0x00),
    (0x044483a0, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x7fffffff000000000000000000000000, 0xffff, 0x00),
    // asrd z0.d, p0/m, z0.d, #64
    (0x04848000, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04848000, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    (0x04848000, 0x7fffffffffffffff0000000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x00000000000000000000000000000000, 0xffff, 0x00),
    // fmov z0.h, #1.00000000
    (0x2579ce00, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x3c003c003c003c003c003c003c003c00, 0xffff, 0x00),
    (0x2579ce00, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x3c003c003c003c003c003c003c003c00, 0xffff, 0x00),
    // fmov z0.s, #-0.50000000
    (0x25b9dc00, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xbf000000bf000000bf000000bf000000, 0xffff, 0x00),
    (0x25b9dc00, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xbf000000bf000000bf000000bf000000, 0xffff, 0x00),
    // fmov z0.d, #10.00000000
    (0x25f9c480, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x40240000000000004024000000000000, 0xffff, 0x00),
    (0x25f9c480, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x40240000000000004024000000000000, 0xffff, 0x00),
    // fmov z0.h, p0/m, #1.50000000
    (0x0550cf00, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x3e003e003e003e003e003e003e003e00, 0xffff, 0x00),
    (0x0550cf00, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3e003e003e003e003e003e003e003e00, 0xffff, 0x00),
    // fmov z0.s, p0/m, #31.00000000
    (0x0590c7e0, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x41f8000041f8000041f8000041f80000, 0xffff, 0x00),
    (0x0590c7e0, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x41f8000041f8000041f8000041f80000, 0xffff, 0x00),
    // fmov z0.d, p15/m, #-0.12500000
    (0x05dfd800, 0x80007fffffff000100ff7f800102fefd, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xbfc0000000000000bfc0000000000000, 0xffff, 0x00),
    (0x05dfd800, 0xffffffffffffffff8000000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0xbfc0000000000000bfc0000000000000, 0xffff, 0x00),
    // fadd z0.h, p0/m, z0.h, #0.5
    (0x65588000, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7bff380038007f017e017c0038003e00, 0xffff, 0x11),
    (0x65588000, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x38013800c0003aaa3c00fc003800b800, 0xffff, 0x10),
    (0x65588000, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x7bff800138007e007e017c0038003e00, 0xffff, 0x01),
    (0x65588000, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x10013800c10035553801fc000000b800, 0xffff, 0x10),
    (0x65588000, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x7c00380038017f017e017c0038003e00, 0xffff, 0x15),
    (0x65588000, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x10010400c0003aab3801fc003800b800, 0xffff, 0x10),
    (0x65588000, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7bff380000017d017e017c0080003e00, 0xffff, 0x10),
    (0x65588000, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x38013800c0003aaa3c00fc003800b800, 0xffff, 0x10),
    // fadd z0.s, p0/m, z0.s, #1.0
    (0x65988020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fc000017f8000003f80000040000000, 0xffff, 0x00),
    (0x65988020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3faaaaab7f7fffff3f8000007fc00001, 0xffff, 0x11),
    (0x65988020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x33800001ff8000003f80000000000000, 0xffff, 0x00),
    (0x65988020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x3f8000004b7fffff80000001bfc00000, 0xffff, 0x10),
    (0x65988020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x7fc000007f8000003f80000040000000, 0xffff, 0x00),
    (0x65988020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3eaaaaab7f7fffff3f8000007fc00000, 0xffff, 0x91),
    (0x65988020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x3f800000ff8000000000000000000000, 0xffff, 0x10),
    (0x65988020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x3f8000004b8000003f800000bfc00000, 0xffff, 0x90),
    (0x65988020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x7fc000017f8000003f80000040000000, 0xffff, 0x00),
    (0x65988020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x3faaaaab7f7fffff000000017fc00001, 0xffff, 0x11),
    (0x65988020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x3f800001ff8000003f80000000000000, 0xffff, 0x10),
    (0x65988020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x3f8000014b8000003f800000bfc00000, 0xffff, 0x10),
    (0x65988020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7fc000017f8000008000000040000000, 0xffff, 0x00),
    (0x65988020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x3faaaaab7f7fffff3f8000007fc00001, 0xffff, 0x91),
    (0x65988020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x3f800001ff8000003f80000000000000, 0xffff, 0x10),
    (0x65988020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x008000014b8000003f800000bfc00000, 0xffff, 0x80),
    // fsub z0.d, p0/m, z0.d, #0.5
    (0x65d98000, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0xbfe00000000000003fe0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0xbfe00000000000007ff8000000000001, 0xffff, 0x11),
    (0x65d98000, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x3fd55555555555557fefffffffffffff, 0xffff, 0x10),
    (0x65d98000, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0xbfe0000000000000bff8000000000000, 0xffff, 0x00),
    (0x65d98000, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0xfff0000000000000bfdfffffffffffff, 0xffff, 0x10),
    (0x65d98000, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x80000000000000003fe0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x7ff80000000000007ff0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0xbfe00000000000007ff8000000000000, 0xffff, 0x81),
    (0x65d98000, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x3fd55555555555557feffffffffffffe, 0xffff, 0x10),
    (0x65d98000, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0xbfe0000000000000bff8000000000000, 0xffff, 0x00),
    (0x65d98000, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0xfff0000000000000bfdffffffffffffe, 0xffff, 0x10),
    (0x65d98000, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x80000000000000003fe0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0xbfdfffffffffffff7ff8000000000001, 0xffff, 0x11),
    (0x65d98000, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0xbfc55555555555567fefffffffffffff, 0xffff, 0x10),
    (0x65d98000, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0xbfe0000000000000bff8000000000000, 0xffff, 0x00),
    (0x65d98000, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0xfff0000000000000bfdffffffffffffe, 0xffff, 0x10),
    (0x65d98000, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0xbfe00000000000003fe0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65d98000, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0xbfe00000000000007ff8000000000001, 0xffff, 0x81),
    (0x65d98000, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0xbfc55555555555567fefffffffffffff, 0xffff, 0x10),
    (0x65d98000, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x0000000000000000bff8000000000000, 0xffff, 0x00),
    (0x65d98000, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0xfff0000000000000bfdfffffffffffff, 0xffff, 0x10),
    // fsubr z0.s, p0/m, z0.s, #1.0
    (0x659b8020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fc00001ff8000003f80000000000000, 0xffff, 0x00),
    (0x659b8020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3f2aaaaaff7fffff3f8000007fc00001, 0xffff, 0x11),
    (0x659b8020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x338000017f8000003f80000040000000, 0xffff, 0x00),
    (0x659b8020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x3f8000004b7fffff8000000140600000, 0xffff, 0x10),
    (0x659b8020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x7fc00000ff8000003f80000000000000, 0xffff, 0x00),
    (0x659b8020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3eaaaaabff7ffffe3f8000007fc00000, 0xffff, 0x91),
    (0x659b8020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x3f7ffffeff8000000000000040000000, 0xffff, 0x10),
    (0x659b8020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x3f7fffffcb7ffffe3f80000040600000, 0xffff, 0x90),
    (0x659b8020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x7fc00001ff8000003f80000000000000, 0xffff, 0x00),
    (0x659b8020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x3f2aaaab7f7fffff000000017fc00001, 0xffff, 0x11),
    (0x659b8020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x3f7fffff7f8000003f80000040000000, 0xffff, 0x10),
    (0x659b8020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x3f800000cb7ffffe3f80000140600000, 0xffff, 0x10),
    (0x659b8020, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7fc000017f8000008000000000000000, 0xffff, 0x00),
    (0x659b8020, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x3f2aaaaaff7fffff3f8000007fc00001, 0xffff, 0x91),
    (0x659b8020, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x3f7fffff7f8000003f80000040000000, 0xffff, 0x10),
    (0x659b8020, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x00800001cb7ffffe3f80000040600000, 0xffff, 0x80),
    // fmul z0.s, p0/m, z0.s, #0.5
    (0x659a8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fc000017f800000800000003f000000, 0xffff, 0x00),
    (0x659a8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3e2aaaab7effffff000000007fc00001, 0xffff, 0x19),
    (0x659a8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x33800001ff80000000000000bf000000, 0xffff, 0x00),
    (0x659a8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x004000004b7fffff80000001bfa00000, 0xffff, 0x18),
    (0x659a8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x7fc000007f800000800000003f000000, 0xffff, 0x00),
    (0x659a8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3eaaaaab7effffff000000007fc00000, 0xffff, 0x81),
    (0x659a8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x33000001ff80000000000000bf000000, 0xffff, 0x00),
    (0x659a8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x000000004affffff80000000bfa00000, 0xffff, 0x88),
    (0x659a8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x7fc000017f800000800000003f000000, 0xffff, 0x00),
    (0x659a8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x3e2aaaab7f7fffff000000017fc00001, 0xffff, 0x01),
    (0x659a8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x33000001ff80000000000000bf000000, 0xffff, 0x00),
    (0x659a8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x004000014affffff80000000bfa00000, 0xffff, 0x18),
    (0x659a8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7fc000017f800000800000003f000000, 0xffff, 0x00),
    (0x659a8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x3e2aaaab7effffff000000007fc00001, 0xffff, 0x81),
    (0x659a8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x33000001ff80000000000000bf000000, 0xffff, 0x00),
    (0x659a8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x008000014affffff80000000bfa00000, 0xffff, 0x80),
    // fmul z0.d, p0/m, z0.d, #2.0
    (0x65da8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x80000000000000004000000000000000, 0xffff, 0x00),
    (0x65da8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65da8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x00000000000000027ff8000000000001, 0xffff, 0x01),
    (0x65da8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x3fd55555555555557ff0000000000000, 0xffff, 0x14),
    (0x65da8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x0000000000000000c000000000000000, 0xffff, 0x00),
    (0x65da8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0xfff00000000000003ca0000000000001, 0xffff, 0x00),
    (0x65da8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x80000000000000004000000000000000, 0xffff, 0x00),
    (0x65da8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x7ff80000000000007ff0000000000000, 0xffff, 0x00),
    (0x65da8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x00000000000000007ff8000000000000, 0xffff, 0x81),
    (0x65da8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x3fd55555555555557fefffffffffffff, 0xffff, 0x14),
    (0x65da8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x0000000000000000c000000000000000, 0xffff, 0x00),
    (0x65da8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0xfff00000000000003ca0000000000001, 0xffff, 0x00),
    (0x65da8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x80000000000000004000000000000000, 0xffff, 0x00),
    (0x65da8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65da8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x00000000000000027ff8000000000001, 0xffff, 0x01),
    (0x65da8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x3fe55555555555557ff0000000000000, 0xffff, 0x14),
    (0x65da8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x0000000000000000c000000000000000, 0xffff, 0x00),
    (0x65da8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0xfff00000000000003ca0000000000001, 0xffff, 0x00),
    (0x65da8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x80000000000000004000000000000000, 0xffff, 0x00),
    (0x65da8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65da8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x00000000000000007ff8000000000001, 0xffff, 0x81),
    (0x65da8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x3fe55555555555557ff0000000000000, 0xffff, 0x14),
    (0x65da8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x0000000000000000c000000000000000, 0xffff, 0x00),
    (0x65da8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0xfff00000000000003ca0000000000001, 0xffff, 0x00),
    // fmaxnm z0.s, p0/m, z0.s, #0.0
    (0x659c8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x000000007f800000000000003f800000, 0xffff, 0x00),
    (0x659c8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3eaaaaab7f7fffff000000017fc00001, 0xffff, 0x01),
    (0x659c8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x33800001000000000000000000000000, 0xffff, 0x00),
    (0x659c8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x008000014b7fffff8000000100000000, 0xffff, 0x00),
    (0x659c8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x000000007f800000000000003f800000, 0xffff, 0x00),
    (0x659c8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3eaaaaab7f7fffff000000007fc00000, 0xffff, 0x81),
    (0x659c8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x33800001ff8000000000000000000000, 0xffff, 0x00),
    (0x659c8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x008000014b7fffff0000000000000000, 0xffff, 0x80),
    (0x659c8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x7fc000017f800000000000003f800000, 0xffff, 0x00),
    (0x659c8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x3eaaaaab7f7fffff000000017fc00001, 0xffff, 0x01),
    (0x659c8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x33800001000000000000000000000000, 0xffff, 0x00),
    (0x659c8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x008000014b7fffff0000000000000000, 0xffff, 0x00),
    (0x659c8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x000000007f800000800000003f800000, 0xffff, 0x00),
    (0x659c8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x3eaaaaab7f7fffff000000007fc00001, 0xffff, 0x81),
    (0x659c8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x33800001000000000000000000000000, 0xffff, 0x00),
    (0x659c8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x008000014b7fffff0000000000000000, 0xffff, 0x80),
    // fminnm z0.h, p0/m, z0.h, #1.0
    (0x655d8020, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x3c00800100017f013c003c0080003c00, 0xffff, 0x01),
    (0x655d8020, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x10010400c10035553801fc000000bc00, 0xffff, 0x00),
    (0x655d8020, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x7bff800100007e007e013c0080003c00, 0xffff, 0x01),
    (0x655d8020, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x10010400c10035553801fc000000bc00, 0xffff, 0x00),
    (0x655d8020, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x3c00800100017f013c003c0080003c00, 0xffff, 0x01),
    (0x655d8020, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x10010400c10035553801fc000000bc00, 0xffff, 0x00),
    (0x655d8020, 0x7bff800100017d017e017c0080003c00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7bff800100017d017e017c0080003c00, 0xffff, 0x00),
    (0x655d8020, 0x10010400c10035553801fc000000bc00, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x10010400c10035553801fc000000bc00, 0xffff, 0x00),
    // fmax z0.d, p0/m, z0.d, #1.0
    (0x65de8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x3ff00000000000007ff8000000000001, 0xffff, 0x01),
    (0x65de8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x3fd55555555555557fefffffffffffff, 0xffff, 0x00),
    (0x65de8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x80000000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x7ff80000000000007ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3ff00000000000007ff8000000000000, 0xffff, 0x81),
    (0x65de8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x3fd55555555555557fefffffffffffff, 0xffff, 0x00),
    (0x65de8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x80000000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x3ff00000000000007ff8000000000001, 0xffff, 0x01),
    (0x65de8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x3ff00000000000007fefffffffffffff, 0xffff, 0x00),
    (0x65de8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x80000000000000003ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x7ff80000000000017ff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0x00000000000000017ff0000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x3ff00000000000007ff8000000000001, 0xffff, 0x81),
    (0x65de8020, 0x3fd55555555555557fefffffffffffff, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x3ff00000000000007fefffffffffffff, 0xffff, 0x00),
    (0x65de8020, 0x0000000000000000bff0000000000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x00000000000000003ff0000000000000, 0xffff, 0x00),
    (0x65de8020, 0xfff00000000000003c90000000000001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x3ff00000000000003ff0000000000000, 0xffff, 0x00),
    // fmin z0.s, p0/m, z0.s, #0.0
    (0x659f8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00000000, 0x7fc00001000000008000000000000000, 0xffff, 0x00),
    (0x659f8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00000000, 0x0000000000000000000000007fc00001, 0xffff, 0x01),
    (0x659f8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00000000, 0x33800001ff80000000000000bf800000, 0xffff, 0x00),
    (0x659f8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00000000, 0x000000004b7fffff80000001c0200000, 0xffff, 0x00),
    (0x659f8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x03c80000, 0x7fc00000000000008000000000000000, 0xffff, 0x00),
    (0x659f8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x03c80000, 0x3eaaaaab00000000000000007fc00000, 0xffff, 0x81),
    (0x659f8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x03c80000, 0x00000000ff80000000000000bf800000, 0xffff, 0x00),
    (0x659f8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x03c80000, 0x000000000000000080000000c0200000, 0xffff, 0x80),
    (0x659f8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x00400000, 0x7fc00001000000008000000000000000, 0xffff, 0x00),
    (0x659f8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00400000, 0x000000007f7fffff000000017fc00001, 0xffff, 0x01),
    (0x659f8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x00400000, 0x00000000ff80000000000000bf800000, 0xffff, 0x00),
    (0x659f8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x00400000, 0x000000000000000080000001c0200000, 0xffff, 0x00),
    (0x659f8000, 0x7fc000017f800000800000003f800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x01000000, 0x7fc000017f8000008000000000000000, 0xffff, 0x00),
    (0x659f8000, 0x3eaaaaab7f7fffff000000017f800001, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xffff, 0x01000000, 0x0000000000000000000000007fc00001, 0xffff, 0x81),
    (0x659f8000, 0x33800001ff80000000000000bf800000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5555, 0x01000000, 0x00000000ff80000000000000bf800000, 0xffff, 0x00),
    (0x659f8000, 0x008000014b7fffff80000001c0200000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0f35, 0x01000000, 0x008000010000000080000000c0200000, 0xffff, 0x80),
    // fcmge p1.h, p0/z, z1.h, #0.0
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x4415, 0x01),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5144, 0x00),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0415, 0x01),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x00),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x4415, 0x01),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0104, 0x00),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65502021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5144, 0x00),
    // fcmgt p1.s, p0/z, z1.s, #0.0
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0101, 0x01),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1110, 0x01),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x1001, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x5555, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0101, 0x01),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x81),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1100, 0x80),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0101, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x1001, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x01),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1100, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x01),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1100, 0x81),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x5555, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1000, 0x00),
    (0x65902031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x80),
    // fcmlt p1.d, p0/z, z1.d, #0.0
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x1001, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x81),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x5555, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x1001, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x5555, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x81),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65d12021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    // fcmle p1.s, p0/z, z1.s, #0.0
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0010, 0x01),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0111, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x1001, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x5555, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0010, 0x01),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0010, 0x81),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0001, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0011, 0x80),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0010, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0x1001, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0111, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0011, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7fc000017f800000800000003f800000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3eaaaaab7f7fffff000000017f800001, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0010, 0x81),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x33800001ff80000000000000bf800000, 0x5555, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0111, 0x00),
    (0x65912031, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x008000014b7fffff80000001c0200000, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0011, 0x80),
    // fcmeq p1.d, p0/z, z1.d, #0.0
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x1001, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x0f35, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x81),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0xffff, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x5555, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x1001, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x01),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0xffff, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x80000000000000003ff0000000000000, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7ff80000000000017ff0000000000000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x00000000000000017ff0000000000001, 0x5555, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0100, 0x81),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x3fd55555555555557fefffffffffffff, 0x0f35, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000000000000000bff0000000000000, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    (0x65d22021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0xfff00000000000003c90000000000001, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0000, 0x00),
    // fcmne p1.h, p0/z, z1.h, #0.0
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0xffff, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5551, 0x01),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x5555, 0x00000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5551, 0x00),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x0f35, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0111, 0x01),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x1001, 0x03c80000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x5555, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5551, 0x01),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0x0f35, 0x00400000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x0511, 0x00),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x7bff800100017d017e017c0080003c00, 0x1001, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x1001, 0x00),
    (0x65532021, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x10010400c10035553801fc000000bc00, 0xffff, 0x01000000, 0xa5a5a5a5a5a5a5a55a5a5a5a5a5a5a5a, 0x5551, 0x00),
];

#[test]
fn sve_immediate_forms_match_qemu_on_all_tiers() {
    for &(word, z0, z1, pg, fpcr, want_z0, want_p1, want_fpsr) in SVE_IMM_QEMU_ROWS {
        for &tier in tiers() {
            let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
                cpu.regs.write_q(0, z0);
                cpu.regs.write_q(1, z1);
                cpu.regs.p[0] = pg;
                cpu.regs.p[15] = pg;
                cpu.regs.p[1] = 0xFFFF;
                cpu.regs.fpcr = fpcr;
                cpu.regs.fpsr = 0;
            });
            let what = format!("word {word:#010x} z0 {z0:#x} z1 {z1:#x} pg {pg:#x} fpcr {fpcr:#x} tier {tier}");
            assert_eq!(cpu.regs.read_q(0), want_z0, "Z0, {what}");
            assert_eq!(cpu.regs.p[1], want_p1, "P1, {what}");
            assert_eq!(cpu.regs.fpsr, want_fpsr, "FPSR, {what}");
            assert_eq!(cpu.regs.read_q(1), z1, "Z1 untouched, {what}");
        }
    }
}

/// Reserved encodings in the immediate-form groups (each raises `SIGILL` under `qemu-aarch64` 8.2.2) and valid
/// neighbours that are still not implemented.
#[test]
fn sve_immediate_form_reserved_and_neighbouring_encodings_do_not_execute() {
    for raw in [
        0x2520_E000u32, // ADD (immediate) .B with LSL #8
        0x25A2_C000,    // integer add/subtract immediate, opc 010
        0x2528_E000,    // SMAX (immediate) with bit 13 set
        0x2530_E000,    // MUL (immediate) with bit 13 set
        0x2531_C000,    // integer multiply immediate, opc 001
        0x2539_C000,    // FDUP .B
        0x2539_E000,    // FDUP with bit 13 set
        0x25BB_C000,    // unallocated, bits 18:16 = 011 next to DUP and FDUP
        0x0510_C000,    // FCPY .B
        0x0510_E000,    // FCPY with bit 13 set
        0x0500_07E0,    // ORR (immediate): imms all ones, N = 0
        0x0502_07E0,    // ORR (immediate): N = 1, imms all ones
        0x05C2_07E0,    // DUPM: N = 1, imms all ones
        0x0429_9800,    // unpredicated shift by immediate, opc 10
        0x0420_9400,    // unpredicated shift by immediate, tsz 0
        0x0404_8000,    // ASRD, tsz 0
        0x6518_8000,    // FADD (immediate) .B
        0x6598_8040,    // FADD (immediate) with bit 6 set
        0x6598_8200,    // FADD (immediate) with bit 9 set
        0x6510_2000,    // FCMGE (zero) .B
        0x6592_2010,    // FP compare with zero, eq:lt:ne = 101
        0x6593_2010,    // FP compare with zero, eq:lt:ne = 111
        0x0422_8820,    // wide shift with opc 10 (unallocated)
        0x04E2_8C20,    // wide shift with .D lanes (unallocated)
        0x6518_2020,    // FADDA .B (unallocated)
        0x6585_A020,    // FRINT* with opc 101
        0x658B_8020,    // FP predicated arithmetic with opc 1011
        0x658E_8020,    // FP predicated arithmetic with opc 1110
        0x658F_8020,    // FP predicated arithmetic with opc 1111
        0x6581_E001,    // FP compare vectors with o2 and o3 set to 1 and 0
        0x6510_A020,    // FRINT* .B
        0x64A0_0820,    // FMUL (indexed) .S with bits [15:10] = 000010
        0x0420_B800,    // FEXPA .B
    ] {
        assert!(
            matches!(
                decoder::decode(raw),
                Instruction::Unimplemented { .. } | Instruction::Undefined { .. }
            ),
            "{raw:08x} must not execute"
        );
    }
}

#[test]
fn sve_immediate_forms_decode_assembler_words() {
    use super::sve::{BitwiseOp, FpImmOp, FpZeroCmpOp, IntImmOp, ShiftKind};
    let int = |esize, op, imm| SveOp::IntImm { zdn: 0, esize, op, imm };
    let logic = |op, imm| SveOp::LogicalImm { zdn: 0, op, imm };
    let dup = |imm| SveOp::DupPattern { zd: 0, imm };
    let shift = |esize, kind, shift| SveOp::ShiftImm {
        zd: 0,
        zn: 1,
        esize,
        shift,
        kind,
    };
    let asrd = |esize, shift| SveOp::Asrd {
        zdn: 0,
        pg: 0,
        esize,
        shift,
    };
    let fcpy = |pg, esize, imm| SveOp::FcpyImm { zd: 0, pg, esize, imm };
    let fp = |esize, op, imm| SveOp::PredFpImm {
        zdn: 0,
        pg: 0,
        esize,
        op,
        imm,
    };
    let fcm = |esize, op| SveOp::FpCmpZero {
        pd: 1,
        pg: 0,
        zn: 1,
        esize,
        op,
    };
    // Words from `llvm-mc-18 --mattr=+sve --show-encoding`; the comment is the assembler line.
    for (word, want) in [
        (0x2520_C020u32, int(0, IntImmOp::Add, 1)),     // add z0.b, z0.b, #1
        (0x25A0_EC80, int(2, IntImmOp::Add, 0x6400)),   // add z0.s, z0.s, #25600
        (0x2561_DFE0, int(1, IntImmOp::Sub, 255)),      // sub z0.h, z0.h, #255
        (0x25E3_C540, int(3, IntImmOp::Subr, 42)),      // subr z0.d, z0.d, #42
        (0x2524_D900, int(0, IntImmOp::Sqadd, 200)),    // sqadd z0.b, z0.b, #200
        (0x2565_FFE0, int(1, IntImmOp::Uqadd, 65280)),  // uqadd z0.h, z0.h, #65280
        (0x25A6_C0E0, int(2, IntImmOp::Sqsub, 7)),      // sqsub z0.s, z0.s, #7
        (0x25E7_E220, int(3, IntImmOp::Uqsub, 0x1100)), // uqsub z0.d, z0.d, #4352
        (0x2528_D000, int(0, IntImmOp::Smax, -128)),    // smax z0.b, z0.b, #-128
        (0x256A_CFE0, int(1, IntImmOp::Smin, 127)),     // smin z0.h, z0.h, #127
        (0x25A9_DFE0, int(2, IntImmOp::Umax, 255)),     // umax z0.s, z0.s, #255
        (0x25EB_C120, int(3, IntImmOp::Umin, 9)),       // umin z0.d, z0.d, #9
        (0x2530_DFA0, int(0, IntImmOp::Mul, -3)),       // mul z0.b, z0.b, #-3
        (0x25F0_CFE0, int(3, IntImmOp::Mul, 127)),      // mul z0.d, z0.d, #127
        (0x0582_01E0, logic(BitwiseOp::And, 0xFFFF)),   // and z0.d, z0.d, #0xffff
        (0x0580_0660, logic(BitwiseOp::And, 0x0F0F_0F0F_0F0F_0F0F)), // and z0.b, z0.b, #0xf
        (0x0500_0800, logic(BitwiseOp::Orr, 0x8000_0000_8000_0000)), // orr z0.s, z0.s, #0x80000000
        (0x0540_0C20, logic(BitwiseOp::Eor, 0x8001_8001_8001_8001)), // eor z0.h, z0.h, #0x8001
        (0x05C0_03C0, dup(0x7FFF_FFFF_7FFF_FFFF)),      // dupm z0.s, #0x7fffffff
        (0x05C0_64E0, dup(0x0FF0_0FF0_0FF0_0FF0)),      // dupm z0.h, #0xff0
        (0x2579_CE00, dup(0x3C00_3C00_3C00_3C00)),      // fmov z0.h, #1.0
        (0x25B9_DC00, dup(0xBF00_0000_BF00_0000)),      // fmov z0.s, #-0.5
        (0x25F9_C480, dup(0x4024_0000_0000_0000)),      // fmov z0.d, #10.0
        (0x0550_CF00, fcpy(0, 1, 0x3E00)),              // fmov z0.h, p0/m, #1.5
        (0x0590_C7E0, fcpy(0, 2, 0x41F8_0000)),         // fmov z0.s, p0/m, #31.0
        (0x05DF_D800, fcpy(15, 3, 0xBFC0_0000_0000_0000)), // fmov z0.d, p15/m, #-0.125
        (0x0428_9C20, shift(0, ShiftKind::Lsl, 0)),     // lsl z0.b, z1.b, #0
        (0x04FF_9C20, shift(3, ShiftKind::Lsl, 63)),    // lsl z0.d, z1.d, #63
        (0x0428_9420, shift(0, ShiftKind::Lsr, 8)),     // lsr z0.b, z1.b, #8
        (0x04A0_9420, shift(3, ShiftKind::Lsr, 64)),    // lsr z0.d, z1.d, #64
        (0x043F_9020, shift(1, ShiftKind::Asr, 1)),     // asr z0.h, z1.h, #1
        (0x0479_9020, shift(2, ShiftKind::Asr, 7)),     // asr z0.s, z1.s, #7
        (0x0404_81E0, asrd(0, 1)),                      // asrd z0.b, p0/m, z0.b, #1
        (0x0404_8200, asrd(1, 16)),                     // asrd z0.h, p0/m, z0.h, #16
        (0x0444_83A0, asrd(2, 3)),                      // asrd z0.s, p0/m, z0.s, #3
        (0x0484_8000, asrd(3, 64)),                     // asrd z0.d, p0/m, z0.d, #64
        (0x6558_8000, fp(1, FpImmOp::Add, 0x3800)),     // fadd z0.h, p0/m, z0.h, #0.5
        (0x65D9_8000, fp(3, FpImmOp::Sub, 0x3FE0_0000_0000_0000)), // fsub z0.d, p0/m, z0.d, #0.5
        (0x659B_8020, fp(2, FpImmOp::Subr, 0x3F80_0000)), // fsubr z0.s, p0/m, z0.s, #1.0
        (0x65DA_8020, fp(3, FpImmOp::Mul, 0x4000_0000_0000_0000)), // fmul z0.d, p0/m, z0.d, #2.0
        (0x659C_8000, fp(2, FpImmOp::Maxnm, 0)),        // fmaxnm z0.s, p0/m, z0.s, #0.0
        (0x655D_8020, fp(1, FpImmOp::Minnm, 0x3C00)),   // fminnm z0.h, p0/m, z0.h, #1.0
        (0x65DE_8020, fp(3, FpImmOp::Max, 0x3FF0_0000_0000_0000)), // fmax z0.d, p0/m, z0.d, #1.0
        (0x659F_8000, fp(2, FpImmOp::Min, 0)),          // fmin z0.s, p0/m, z0.s, #0.0
        (0x6550_2021, fcm(1, FpZeroCmpOp::Ge)),         // fcmge p1.h, p0/z, z1.h, #0.0
        (0x6590_2031, fcm(2, FpZeroCmpOp::Gt)),         // fcmgt p1.s, p0/z, z1.s, #0.0
        (0x65D1_2021, fcm(3, FpZeroCmpOp::Lt)),         // fcmlt p1.d, p0/z, z1.d, #0.0
        (0x6591_2031, fcm(2, FpZeroCmpOp::Le)),         // fcmle p1.s, p0/z, z1.s, #0.0
        (0x65D2_2021, fcm(3, FpZeroCmpOp::Eq)),         // fcmeq p1.d, p0/z, z1.d, #0.0
        (0x6553_2021, fcm(1, FpZeroCmpOp::Ne)),         // fcmne p1.h, p0/z, z1.h, #0.0
    ] {
        assert_eq!(decoder::decode(word), Instruction::Sve(want), "{word:08x}");
    }
}

/// Lane-by-lane model: `f` on every `bits`-wide lane of `a` whose lowest predicate bit is set.
fn imm_model(a: u128, bits: u32, pg: u16, f: impl Fn(u64) -> u64) -> u128 {
    let mask = u64::MAX >> (64 - bits);
    let mut out = 0u128;
    for i in 0..128 / bits {
        let x = ((a >> (i * bits)) as u64) & mask;
        let r = if (pg >> (i * bits / 8)) & 1 != 0 {
            f(x) & mask
        } else {
            x
        };
        out |= u128::from(r) << (i * bits);
    }
    out
}

/// Runs `word` with `Z0 = z0`, `Z1 = z1`, `P0 = pg` on every tier and checks `Z0`; no FP flag may be raised.
fn check_imm(word: u32, z0: u128, z1: u128, pg: u16, want: u128) {
    for &tier in tiers() {
        let (cpu, _) = run_program(tier, &[word, 0xD400_0001], |cpu, _| {
            cpu.regs.write_q(0, z0);
            cpu.regs.write_q(1, z1);
            cpu.regs.p[0] = pg;
        });
        assert_eq!(
            cpu.regs.read_q(0),
            want,
            "word {word:#010x} z0 {z0:#x} z1 {z1:#x} pg {pg:#x} tier {tier}"
        );
        assert_eq!(cpu.regs.fpsr, 0, "word {word:#010x} tier {tier}");
    }
}

/// Lanes at and next to the signed and unsigned extremes of every element size.
const IMM_EDGES: [u128; 2] = [
    0x8000_0000_0000_0000_7FFF_FFFF_FFFF_FFFF,
    0x0000_0001_FFFF_FF80_0080_00FF_7F81_FE09,
];

#[test]
fn sve_integer_immediate_every_value_matches_typed_arithmetic() {
    for esize in 0..4u32 {
        let bits = 8u32 << esize;
        let umax = i128::from(u64::MAX >> (64 - bits));
        let (smin, smax) = (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1);
        let signed = |x: u64| {
            let v = i128::from(x);
            if v > smax { v - umax - 1 } else { v }
        };
        for imm8 in 0..256u32 {
            let regs = esize << 22 | imm8 << 5;
            for z0 in IMM_EDGES {
                // ADD, SUB, SUBR, SQADD, UQADD, SQSUB, UQSUB: unsigned imm8, optionally shifted by 8.
                for sh in 0..2u32 {
                    if esize == 0 && sh == 1 {
                        continue;
                    }
                    let k = i128::from(imm8) << (8 * sh);
                    for opc in [0u32, 1, 3, 4, 5, 6, 7] {
                        let want = imm_model(z0, bits, 0xFFFF, |x| {
                            let (u, s) = (i128::from(x), signed(x));
                            (match opc {
                                0 => u + k,
                                1 => u - k,
                                3 => k - u,
                                4 => (s + k).clamp(smin, smax),
                                5 => (u + k).clamp(0, umax),
                                6 => (s - k).clamp(smin, smax),
                                _ => (u - k).clamp(0, umax),
                            }) as u64
                        });
                        check_imm(0x2520_C000 | regs | opc << 16 | sh << 13, z0, 0, 0, want);
                    }
                }
                // SMAX, UMAX, SMIN, UMIN and MUL: the signed forms sign-extend imm8.
                let simm = i128::from(imm8 as u8 as i8);
                let uimm = i128::from(imm8);
                for (base, opc) in [
                    (0x2528_C000u32, 0),
                    (0x2529_C000, 1),
                    (0x252A_C000, 2),
                    (0x252B_C000, 3),
                    (0x2530_C000, 4),
                ] {
                    let want = imm_model(z0, bits, 0xFFFF, |x| {
                        let (u, s) = (i128::from(x), signed(x));
                        (match opc {
                            0 => s.max(simm),
                            1 => u.max(uimm),
                            2 => s.min(simm),
                            3 => u.min(uimm),
                            _ => s * simm,
                        }) as u64
                    });
                    check_imm(base | regs, z0, 0, 0, want);
                }
            }
        }
    }
}

#[test]
fn sve_immediate_shifts_and_asrd_every_amount_match_model() {
    for esize in 0..4u32 {
        let bits = 8u32 << esize;
        for n in 0..=bits {
            // Right shifts 1..=bits encode `2 * bits - n` in tsz:imm3, left shifts 0..bits encode `bits + n`.
            let right = 2 * bits - n;
            let left = bits + n;
            let sext = |x: u64| i128::from((x << (64 - bits)) as i64 >> (64 - bits));
            for a in IMM_EDGES {
                let unpred = |v: u32| 0x0420_9000 | (v >> 5) << 22 | ((v >> 3) & 3) << 19 | (v & 7) << 16 | 1 << 5;
                let sentinel = 0x5A5A_5A5A_5A5A_5A5A_5A5A_5A5A_5A5A_5A5Au128;
                if n >= 1 {
                    let asr = imm_model(a, bits, 0xFFFF, |x| (sext(x) >> n) as u64);
                    check_imm(unpred(right), sentinel, a, 0, asr);
                    let lsr = imm_model(a, bits, 0xFFFF, |x| (u128::from(x) >> n) as u64);
                    check_imm(unpred(right) | 1 << 10, sentinel, a, 0, lsr);
                    for pg in [0xFFFFu16, 0x1235] {
                        // ASRD: signed division by 2^n, rounding toward zero.
                        let want = imm_model(a, bits, pg, |x| (sext(x) / (1i128 << n)) as u64);
                        let asrd = 0x0404_8000 | (right >> 5) << 22 | ((right >> 3) & 3) << 8 | (right & 7) << 5;
                        check_imm(asrd, a, 0, pg, want);
                    }
                }
                if n < bits {
                    let lsl = imm_model(a, bits, 0xFFFF, |x| (u128::from(x) << n) as u64);
                    check_imm(unpred(left) | 3 << 10, sentinel, a, 0, lsl);
                }
            }
        }
    }
}

#[test]
fn sve_logical_immediate_every_encoding_matches_model() {
    let a = 0x0123_4567_89AB_CDEF_FEDC_BA98_7654_3210u128;
    let mut encodings = 0;
    for len in 1..=6u32 {
        let e = 1u32 << len;
        for ones in 1..e {
            for immr in 0..64u32 {
                // The element is `ones` set bits rotated right by `immr` mod the element size, then repeated.
                let mut pattern = 0u64;
                for i in 0..64 {
                    let bit_in_element = (i % e + immr % e) % e;
                    pattern |= u64::from(bit_in_element < ones) << i;
                }
                let n = u32::from(len == 6);
                let imms = if len == 6 {
                    ones - 1
                } else {
                    (!(2 * e - 1) & 0x3F) | (ones - 1)
                };
                let imm13 = n << 12 | immr << 6 | imms;
                let both = u128::from(pattern) | u128::from(pattern) << 64;
                for (opc, want) in [(0u32, a | both), (1, a ^ both), (2, a & both), (3, both)] {
                    check_imm(0x0500_0000 | opc << 22 | imm13 << 5, a, 0, 0, want);
                }
                encodings += 1;
            }
        }
    }
    assert_eq!(encodings, 7680);
}

#[test]
fn sve_fdup_and_fcpy_every_imm8_matches_the_value() {
    for imm8 in 0..256u32 {
        // VFPExpandImm as a number: (-1)^a * (16 + efgh) / 16 * 2^(((b:c:d) ^ 4) - 3).
        let sign = if imm8 & 0x80 != 0 { -1.0f64 } else { 1.0 };
        let exp = (((imm8 >> 4) & 7) ^ 4) as i32 - 3;
        let value = sign * f64::from(16 + (imm8 & 15)) / 16.0 * 2f64.powi(exp);
        let d = value.to_bits();
        // These values are exact in half precision too.
        let h = (d >> 63) << 15 | ((d >> 52 & 0x7FF) + 15 - 1023) << 10 | (d >> 42 & 0x3FF);
        for (esize, bits, lane) in [
            (1u32, 16u32, h),
            (2, 32, u64::from((value as f32).to_bits())),
            (3, 64, d),
        ] {
            let all = imm_model(0, bits, 0xFFFF, |_| lane);
            check_imm(0x2539_C000 | esize << 22 | imm8 << 5, 0, 0, 0, all);
            for pg in [0xFFFFu16, 0x0F05] {
                let want = imm_model(IMM_EDGES[1], bits, pg, |_| lane);
                check_imm(0x0510_C000 | esize << 22 | imm8 << 5, IMM_EDGES[1], 0, pg, want);
            }
        }
    }
}

/// Flush-to-zero in the vector-operand FP forms: halves follow `FPCR.FZ16` and raise no `IDC`, singles and doubles
/// follow `FPCR.FZ` and raise `IDC` (Arm `FPUnpackBase`). Expected values match qemu-aarch64 8.2.2
/// (`-cpu max,sve128=on`).
#[test]
fn sve_vector_fp_forms_flush_by_element_size_all_tiers() {
    const FZ16: u32 = 1 << 19;
    const FZ: u32 = 1 << 24;
    const IOC: u32 = 1;
    const IDC: u32 = 1 << 7;
    for esize in 1..=3u32 {
        let bits = 8u32 << esize;
        let lanes = 128 / bits;
        let splat = |v: u64| (0..lanes).fold(0u128, |acc, i| acc | (u128::from(v) << (i * bits)));
        let sign = 1u64 << (bits - 1);
        let default_nan = [0x7E00, 0x7FC0_0000, 0x7FF8_0000_0000_0000][esize as usize - 1];
        let every = [0x5555u16, 0x1111, 0x0101][esize as usize - 1];
        // z0 holds the smallest denormal, z1 twice that, z2 the negated smallest.
        let (one, two, minus) = (1u64, 2u64, sign | 1);
        for fpcr in [0, FZ, FZ16, FZ | FZ16] {
            let flush = fpcr & if esize == 1 { FZ16 } else { FZ } != 0;
            let idc = if flush && esize != 1 { IDC } else { 0 };
            for &tier in tiers() {
                // Runs one `.h` encoding resized to `esize`; returns the registers afterwards.
                let run = |insn: u32, pg: u16| {
                    let code = [insn + ((esize - 1) << 22), 0xD400_0001];
                    run_program(tier, &code, |cpu, _| {
                        cpu.regs.fpcr = fpcr;
                        cpu.regs.p[0] = pg;
                        cpu.regs.v[0] = splat(one);
                        cpu.regs.v[1] = splat(two);
                        cpu.regs.v[2] = splat(minus);
                    })
                    .0
                };
                let at = |name: &str| format!("{name} esize {esize} fpcr {fpcr:#x} tier {tier}");

                // (name, encoding, result without flushing, result with both operands flushed to zero)
                for (name, insn, kept, flushed) in [
                    ("fcmeq", 0x6541_6001u32, false, true),
                    ("fcmne", 0x6541_6011, true, false),
                    ("fcmge", 0x6541_4001, false, true),
                    ("fcmgt z1, z0", 0x6540_4031, true, false),
                ] {
                    let cpu = run(insn, 0xFFFF);
                    let want = if if flush { flushed } else { kept } { every } else { 0 };
                    assert_eq!(cpu.regs.p[1], want, "{}", at(name));
                    assert_eq!(cpu.regs.fpsr, idc, "{} fpsr", at(name));
                }
                for (name, insn, kept) in [
                    ("fmax", 0x6546_8020u32, two),
                    ("fmin", 0x6547_8020, one),
                    ("fmaxnm", 0x6544_8020, two),
                    ("fminnm", 0x6545_8020, one),
                ] {
                    let cpu = run(insn, 0xFFFF);
                    assert_eq!(cpu.regs.v[0], splat(if flush { 0 } else { kept }), "{}", at(name));
                    assert_eq!(cpu.regs.fpsr, idc, "{} fpsr", at(name));
                }
                for (name, insn, kept) in [
                    ("faddv", 0x6540_2024u32, two * u64::from(lanes)),
                    ("fmaxv", 0x6546_2024, two),
                    ("fminv", 0x6547_2024, two),
                    ("fmaxnmv", 0x6544_2024, two),
                    ("fminnmv", 0x6545_2024, two),
                ] {
                    let cpu = run(insn, 0xFFFF);
                    assert_eq!(cpu.regs.v[4], u128::from(if flush { 0 } else { kept }), "{}", at(name));
                    assert_eq!(cpu.regs.fpsr, idc, "{} fpsr", at(name));
                }
                // fsqrt z3, p0/m, z2: a flushed negative denormal is -0, otherwise it is invalid.
                let cpu = run(0x654D_A043, 0xFFFF);
                let (want, flags) = if flush { (sign, idc) } else { (default_nan, IOC) };
                assert_eq!(cpu.regs.v[3], splat(want), "{}", at("fsqrt"));
                assert_eq!(cpu.regs.fpsr, flags, "{} fpsr", at("fsqrt"));
                // Inactive elements are not unpacked, so they raise nothing.
                for insn in [0x6541_6001, 0x6546_8020, 0x6540_2024, 0x6546_2024, 0x654D_A043] {
                    assert_eq!(run(insn, 0).regs.fpsr, 0, "{}", at("inactive"));
                }
            }
        }
    }
}

#[test]
fn sve_prefetches_decode_to_nop() {
    // PRFB/H/W/D in each addressing form: [Xn, #imm, MUL VL], [Xn, Xm], [Zn, #imm] on S and D lanes, and
    // [Xn, Zm] with 32-bit, unpacked and 64-bit offsets.
    for raw in [
        0x85FF_0860u32,
        0x8584_C86D,
        0x8503_E862,
        0xC480_E860,
        0x8424_0860,
        0x8464_4860,
        0xC424_6860,
        0xC464_A860,
        0xC464_8860,
    ] {
        assert_eq!(decoder::decode(raw), Instruction::Nop, "{raw:08x}");
        // Bit 4, above the prefetch operation, is reserved: qemu-aarch64 8.2.2 raises SIGILL.
        let reserved = raw | 0x10;
        assert!(
            matches!(decoder::decode(reserved), Instruction::Unimplemented { .. }),
            "{reserved:08x}"
        );
    }
}

/// `(LDNT1 word, LD1 word with the same operands)`: the hint changes nothing, so both must leave the same `Z0`.
const NON_TEMPORAL_LOADS: [(u32, u32); 5] = [
    (0xA501_E000, 0xA541_A000), // ldnt1w {z0.s}, p0/z, [x0, #1, mul vl]
    (0xA481_C000, 0xA4A1_4000), // ldnt1h {z0.h}, p0/z, [x0, x1, lsl #1]
    (0x8402_8020, 0x8401_0040), // ldnt1sb {z0.s}, p0/z, [z1.s, x2]
    (0xC502_C020, 0xC541_C040), // ldnt1w {z0.d}, p0/z, [z1.d, x2]
    (0xC582_C020, 0xC5C1_C040), // ldnt1d {z0.d}, p0/z, [z1.d, x2]
];

/// `(STNT1 word, ST1 word with the same operands)`: both must leave the same memory.
const NON_TEMPORAL_STORES: [(u32, u32); 4] = [
    (0xE59F_E000, 0xE5EF_E000), // stnt1d {z0.d}, p0, [x0, #-1, mul vl]
    (0xE401_6000, 0xE401_4000), // stnt1b {z0.b}, p0, [x0, x1]
    (0xE4C2_2020, 0xE4C1_8040), // stnt1h {z0.s}, p0, [z1.s, x2]
    (0xE502_2020, 0xE501_A040), // stnt1w {z0.d}, p0, [z1.d, x2]
];

#[test]
fn sve_non_temporal_loads_and_stores_match_the_ordinary_ones_on_all_tiers() {
    // Offsets for the vector-base forms: S lanes 1, 40, 9, 200 and D lanes 5, -8.
    let words = u128::from(1u32) | 40 << 32 | 9 << 64 | 200 << 96;
    let doubles = 5u128 | u128::from(-8i64 as u64) << 64;
    let run = |tier: u8, word: u32, offsets: u128| {
        let (cpu, mem) = run_program(tier, &[word, SVC0], |cpu, mem| {
            for i in 0..0x800u64 {
                mem.write_u8(0x2000 + i, (i * 7 + 1) as u8).unwrap();
            }
            cpu.regs.write_x(0, 0x2400);
            cpu.regs.write_x(1, 3);
            cpu.regs.write_x(2, 0x2200);
            cpu.regs.p[0] = 0x1151;
            cpu.regs.write_q(0, 0x0F0E_0D0C_0B0A_0908_0706_0504_0302_0100);
            cpu.regs.write_q(1, offsets);
        });
        let memory: Vec<u64> = (0..0x100).map(|i| mem.read_u64(0x2000 + 8 * i).unwrap()).collect();
        (cpu.regs.read_q(0), memory)
    };
    for &tier in tiers() {
        for (pairs, stores) in [(&NON_TEMPORAL_LOADS[..], false), (&NON_TEMPORAL_STORES[..], true)] {
            for &(non_temporal, ordinary) in pairs {
                // The words that take a vector of S lanes have bits 31:29 = 100 (loads) or bit 22 set (stores).
                let s_lanes = if stores {
                    non_temporal & 0x0040_0000 != 0
                } else {
                    non_temporal >> 29 == 0b100
                };
                let offsets = if s_lanes { words } else { doubles };
                let got = run(tier, non_temporal, offsets);
                assert_eq!(got, run(tier, ordinary, offsets), "tier {tier} word {non_temporal:08x}");
                // Not a vacuous comparison: something changed.
                let untouched = run(tier, 0xD503_201F, offsets);
                assert_ne!(got, untouched, "tier {tier} word {non_temporal:08x} did nothing");
            }
        }
    }
}
