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
    ] {
        assert!(
            matches!(decoder::decode(raw), Instruction::Unimplemented { .. }),
            "{raw:08x} must stay Unimplemented"
        );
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
        assert_eq!(cpu.regs.x[0], 2, "cntp tier {tier}");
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
