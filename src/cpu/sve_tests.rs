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
        1 => while !matches!(cpu.step(&mut mem), Ok(StepResult::Svc(0))) {},
        3 => {
            let mut t3 = Tier3JitEngine::new();
            while t3.run_slice(&mut cpu, &mut mem, 4096).1 != (BlockExit::Svc { svc_id: 0 }) {}
        }
        #[cfg(feature = "native-jit")]
        4 => {
            let mut t4 = Tier4JitEngine::with_threshold(1);
            while t4.run_slice(&mut cpu, &mut mem, 4096).1 != (BlockExit::Svc { svc_id: 0 }) {}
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
        0x2598_E3E0u32, // PTRUE P0.S, ALL
        0xA540_A000,    // LD1W {Z0.S}, P0/Z, [X0]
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
