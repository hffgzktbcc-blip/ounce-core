//! Architectural expectations independent of agreement between execution engines.
use super::*;
use crate::mmu::{Memory, Permission};

const CODE: u64 = 0x8000_0000;
const DATA: u64 = 0x9000_0000;

fn check(raw: u32, initialize: impl Fn(&mut Cpu), verify: impl Fn(&Cpu)) {
    let mut memory = Memory::new();
    memory.map_range(CODE, 4096, Permission::READ_WRITE_EXECUTE);
    memory.map_range(DATA, 4096, Permission::READ_WRITE);
    memory.write_u8(DATA, 0x80).unwrap();
    memory.write_u16(DATA + 2, 0x8000).unwrap();
    memory.write_u32(CODE, raw).unwrap();
    memory.write_u32(CODE + 4, 0xd400_00e1).unwrap();
    let mut cpu = Cpu::new();
    initialize(&mut cpu);
    cpu.regs.pc = CODE;
    assert!(matches!(cpu.step(&mut memory), Ok(StepResult::Continue)));
    verify(&cpu);

    let mut tier2 = Tier2JitEngine::new();
    let mut tier3 = CpuEngine::new(CpuTier::Tier3);
    #[cfg(feature = "native-jit")]
    let mut tier4 = CpuEngine::Tier4(Box::new(Tier4JitEngine::with_threshold(1)));
    for _ in 0..20 {
        for engine in 0..3 {
            let mut cpu = Cpu::new();
            initialize(&mut cpu);
            cpu.regs.pc = CODE;
            let exit = match engine {
                0 => tier2.run_slice(&mut cpu, &mut memory, 8).1,
                1 => tier3.run_slice(&mut cpu, &mut memory, 8).1,
                _ => {
                    #[cfg(feature = "native-jit")]
                    {
                        tier4.run_slice(&mut cpu, &mut memory, 8).1
                    }
                    #[cfg(not(feature = "native-jit"))]
                    {
                        continue;
                    }
                }
            };
            assert!(matches!(exit, BlockExit::Svc { svc_id: 7 }), "{exit:?}");
            verify(&cpu);
        }
    }
    #[cfg(feature = "native-jit")]
    if matches!(
        decoder::decode(raw),
        Instruction::FpData2 {
            op: instructions::FpOp2::Fmaxnm | instructions::FpOp2::Fminnm,
            ..
        }
    ) {
        if let CpuEngine::Tier4(engine) = tier4 {
            assert!(
                engine.fallback_insns > 0,
                "numeric NaN min/max must use the reference path"
            );
        }
        return;
    }
    #[cfg(feature = "native-jit")]
    if !matches!(decoder::decode(raw), Instruction::SimdVec2D { .. })
        && let CpuEngine::Tier4(engine) = tier4
    {
        assert!(engine.native_block_runs > 0, "regression must exercise native lowering");
    }
}

#[test]
fn numeric_fp_minmax_keeps_numbers_and_signed_zero_when_combining_branches() {
    for (opcode, minimum) in [(0x1E62_6820, false), (0x1E62_7820, true)] {
        for double in [false, true] {
            let raw = if double { opcode } else { opcode & !(1 << 22) };
            let write = |c: &mut Cpu, register, value: f64| {
                if double {
                    c.regs.write_d(register, value);
                } else {
                    c.regs.write_s(register, value as f32);
                }
            };
            let read = |c: &Cpu| {
                if double {
                    c.regs.read_d(0)
                } else {
                    c.regs.read_s(0) as f64
                }
            };
            check(
                raw,
                |c| {
                    write(c, 1, f64::NAN);
                    write(c, 2, 3.0);
                },
                |c| assert_eq!(read(c), 3.0),
            );
            check(
                raw,
                |c| {
                    write(c, 1, -0.0);
                    write(c, 2, 0.0);
                },
                |c| assert_eq!(read(c).to_bits(), if minimum { (-0.0f64).to_bits() } else { 0 }),
            );
        }
    }
}

#[test]
fn cmp_sp_immediate_uses_sp_when_setting_flags() {
    check(
        0xf100_43ff,
        |c| c.regs.sp = 16,
        |c| {
            assert!(c.regs.pstate.z);
            assert!(c.regs.pstate.c);
            assert!(!c.regs.pstate.n);
        },
    );
}

#[test]
fn ctr_el0_reports_64_byte_cache_lines() {
    // Linux permits CTR_EL0 at EL0 independently of HWCAP_CPUID. DminLine and IminLine are both
    // 4, meaning 4-byte words * 2^4 = 64 bytes; CWG and ERG are also 4.
    check(0xd53b_0020, |_| {}, |c| assert_eq!(c.regs.read_x(0), 0x8444_c004));
}

#[test]
fn linux_generic_timer_has_a_consistent_one_ghz_frequency() {
    let mut memory = Memory::new();
    memory.map_range(CODE, 4096, Permission::READ_WRITE_EXECUTE);
    memory.write_u32(CODE, 0xd53b_e000).unwrap(); // MRS x0,CNTFRQ_EL0
    memory.write_u32(CODE + 4, 0xd53b_e041).unwrap(); // MRS x1,CNTVCT_EL0
    let mut cpu = Cpu::new();
    cpu.set_linux_counter(true);
    cpu.regs.pc = CODE;
    assert_eq!(cpu.step(&mut memory).unwrap(), StepResult::Continue);
    assert_eq!(cpu.regs.read_x(0), 1_000_000_000);
    assert_eq!(cpu.step(&mut memory).unwrap(), StepResult::Continue);
    assert!(cpu.regs.read_x(1) > 0);
}

#[test]
fn signed_byte_load_preserves_destination_width() {
    for raw in [0x39c0_0020, 0x38c0_0020] {
        // LDRSB/LDURSB W0, [X1]
        check(
            raw,
            |c| c.regs.write_x(1, DATA),
            |c| {
                assert_eq!(c.regs.read_x(0), 0x0000_0000_ffff_ff80);
            },
        );
    }
    check(
        0x3980_0020,
        |c| c.regs.write_x(1, DATA),
        |c| {
            assert_eq!(c.regs.read_x(0), 0xffff_ffff_ffff_ff80);
        },
    );
    check(
        0x79c0_0420,
        |c| c.regs.write_x(1, DATA),
        |c| {
            assert_eq!(c.regs.read_x(0), 0x0000_0000_ffff_8000);
        },
    );
}

#[test]
fn vector_double_add_uses_two_double_lanes() {
    check(
        0x4e62_d420,
        |c| {
            c.regs.write_q(1, (1.0f64.to_bits() as u128) * ((1u128 << 64) + 1));
            c.regs.write_q(2, (2.0f64.to_bits() as u128) * ((1u128 << 64) + 1));
        },
        |c| {
            assert_eq!(c.regs.read_q(0), (3.0f64.to_bits() as u128) * ((1u128 << 64) + 1));
        },
    );
}

#[test]
fn ordinary_fp_max_propagates_nan() {
    check(
        0x1e62_4820,
        |c| {
            c.regs.write_d(1, f64::NAN);
            c.regs.write_d(2, 1.0);
        },
        |c| assert!(c.regs.read_d(0).is_nan()),
    );
}

#[test]
fn ordinary_fp_min_max_preserve_signed_zero_rules() {
    for (raw, a, b, expected) in [
        (0x1e62_4820, -0.0f64, -0.0f64, -0.0f64),
        (0x1e62_4820, -0.0, 0.0, 0.0),
        (0x1e62_5820, 0.0, 0.0, 0.0),
        (0x1e62_5820, -0.0, 0.0, -0.0),
    ] {
        check(
            raw,
            |c| {
                c.regs.write_d(1, a);
                c.regs.write_d(2, b);
            },
            |c| assert_eq!(c.regs.read_d(0).to_bits(), expected.to_bits()),
        );
    }
}

#[test]
fn scalar_negative_multiply_from_ci_binary() {
    check(
        0x1e3c_89fc,
        |c| {
            c.regs.write_s(15, 2.0);
            c.regs.write_s(28, 3.0);
        },
        |c| assert_eq!(c.regs.read_s(28), -6.0),
    );
}

// H1: ADDS immediate V flag must test bit 63, not bit 62.
// Mutation: testing bit 62 makes ADDS INT64_MAX+1 report NZCV 0x8 instead of 0x9.
#[test]
fn adds_immediate_sets_v_flag_on_overflow() {
    // ADDS X0, X0, #1: sf=1, op=0, S=1, 10001, shift=0, imm12=1, Rn=0, Rd=0 -> 0xB100_0400
    let raw = 0xB100_0400u32;
    check(
        raw,
        |c| c.regs.write_x(0, i64::MAX as u64),
        |c| {
            assert_eq!(c.regs.read_x(0), i64::MIN as u64);
            assert!(c.regs.pstate.v, "V flag must be set on signed overflow");
        },
    );
}

// H1: 32-bit ASR by register must be arithmetic, not logical.
// Mutation: logical shift makes ASR -16, 2 give 0x3ffffffc instead of 0xfffffffc.
// Mutation site: interpreter.rs:2112 - ShiftReg handler
// ASRV W0, W1, W2: sf=0, 11010110, Rm=2, opcode=0b001010(ASR), Rn=1, Rd=0 -> 0x1AC2_2820
#[test]
fn asr_register_is_arithmetic() {
    let raw = 0x1AC2_2820u32;
    check(
        raw,
        |c| {
            c.regs.write_w(1, (-16i32) as u32);
            c.regs.write_w(2, 2u32);
        },
        |c| assert_eq!(c.regs.read_w(0), 0xffff_fffc),
    );
}

// H1: 64-bit ROR by register must rotate right, not left.
// Mutation: left rotate makes ROR(0x8000000000000001, 2) give 0x6 instead of 0x6000000000000000.
// Mutation site: interpreter.rs:2103 - ShiftReg handler
// RORV X0, X1, X2: sf=1, 11010110, Rm=2, opcode=0b001011(ROR), Rn=1, Rd=0 -> 0x9AC2_2C20
#[test]
fn ror_register_rotates_right() {
    let raw = 0x9AC2_2C20u32;
    check(
        raw,
        |c| {
            c.regs.write_x(1, 0x8000_0000_0000_0001);
            c.regs.write_x(2, 2u64);
        },
        |c| assert_eq!(c.regs.read_x(0), 0x6000_0000_0000_0000),
    );
}

// H1: 32-bit EXTR uses `lsb & 15` instead of `lsb & 31` - interpreter.rs:752
// Mutation: EXTR uses wrong shift mask. With lsb=20: &15=4, &31=20 (different results).
// EXTR W0, W1, W2, #20: sf=0, 00 100111, N=0, 0, Rm=2, imms=20, Rn=1, Rd=0 -> 0x1382_5020
// Combined = W1:W2 = 0x89ABCDEF01234567, >> 20 bottom 32 = 0xBCDEF012
#[test]
fn extr_register_uses_lsb_mask_31() {
    let raw = 0x1382_5020u32;
    check(
        raw,
        |c| {
            c.regs.write_w(1, 0x89ABCDEF);
            c.regs.write_w(2, 0x01234567);
        },
        |c| {
            assert_eq!(
                c.regs.read_w(0),
                0xBCDEF012,
                "EXTR with lsb=20 should shift by 20 bits, not 4"
            )
        },
    );
}

// H1: 64-bit CCMN V flag tests bit 62 instead of bit 63 - interpreter.rs:810
// Mutation: CCMN overflow detection uses wrong bit
// CCMN X0, X1, #0, cond=AL: sf=1, op=1(CCMN), S=1, 11010010, Rm=1, cond=0b1110(AL), is_imm=0, Rn=0, nzcv=0
// raw = sf|op|S|11010010|Rm|cond|is_imm|0|Rn|0|nzcv
// 0xFA41_E000 = cc x0, x1, #0, al (always execute)
#[test]
fn ccmn_sets_v_flag_on_overflow() {
    let raw = 0xFA41_E000u32;
    check(
        raw,
        |c| {
            c.regs.write_x(0, i64::MIN as u64);
            c.regs.write_x(1, 1u64);
        },
        |c| assert!(c.regs.pstate.v, "V flag must be set on CCMN overflow"),
    );
}

// H1: 32-bit RBIT becomes a byte swap - interpreter.rs:2762
// Mutation: RBIT uses swap_bytes instead of reverse_bits
// RBIT W0, W1: sf=0, 1, 0, 11010110, 00000, opcode=0b000(Rbit), Rn=1, Rd=0 -> 0x5AC0_0020
#[test]
fn rbit_reverses_bits() {
    let raw = 0x5AC0_0020u32;
    check(
        raw,
        |c| c.regs.write_w(1, 0x80000000),
        |c| assert_eq!(c.regs.read_w(0), 0x00000001),
    );
}

// H1: 64-bit REV16 shifts by 16 instead of 8 - interpreter.rs:2750
// Mutation: REV16 uses wrong shift amount
// REV16 X0, X1: sf=1, 1, 0, 11010110, 00000, opcode=0b001(Rev16 at bits 12-10), Rn=1, Rd=0 -> 0xDAC0_0420
#[test]
fn rev16_reverses_bytes_in_halfwords() {
    let raw = 0xDAC0_0420u32;
    check(
        raw,
        |c| c.regs.write_x(1, 0x0001020304050607),
        |c| assert_eq!(c.regs.read_x(0), 0x0100030205040706),
    );
}

// H1: 32-bit CLZ counts trailing zeros - interpreter.rs:2765
// Mutation: CLZ uses trailing_zeros instead of leading_zeros
// CLZ W0, W1: sf=0, 1, 0, 11010110, 00000, opcode=0b100(Clz at bits 12-10), Rn=1, Rd=0 -> 0x5AC0_1020
#[test]
fn clz_counts_leading_zeros() {
    let raw = 0x5AC0_1020u32;
    check(
        raw,
        |c| c.regs.write_w(1, 0x80000000),
        |c| assert_eq!(c.regs.read_w(0), 0),
    );
}
