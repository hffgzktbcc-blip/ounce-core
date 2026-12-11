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

#[test]
fn adds_immediate_sets_v_flag_on_signed_overflow() {
    // ADDS W0, W0, #1 with W0 = 0x7fff_ffff overflows to 0x8000_0000: V must be set
    // (the audited mutation tested bit 62 instead of bit 63).
    check(
        0x3100_0400,
        |c| c.regs.write_x(0, 0x0000_0000_7fff_ffff),
        |c| {
            assert_eq!(c.regs.read_x(0), 0x0000_0000_8000_0000);
            assert!(c.regs.pstate.n);
            assert!(!c.regs.pstate.z);
            assert!(!c.regs.pstate.c);
            assert!(c.regs.pstate.v);
        },
    );
}

#[test]
fn asr_register_is_arithmetic() {
    // ASRV W0, W1, W2 with W1 = 0x8000_0000 and W2 = 1 must sign-extend:
    // 0xc000_0000, not the logical 0x4000_0000 (the audited mutation).
    check(
        0x1ac2_2820,
        |c| {
            c.regs.write_x(1, 0x0000_0000_8000_0000);
            c.regs.write_x(2, 1);
        },
        |c| assert_eq!(c.regs.read_x(0), 0x0000_0000_c000_0000),
    );
}

#[test]
fn ror_register_rotates_right() {
    // RORV X0, X1, X2 with X1 = 0x8000_0000_0000_0001 and X2 = 1 rotates right:
    // 0xc000_0000_0000_0000, not the left rotation 0x3 (the audited mutation).
    check(
        0x9ac2_2c20,
        |c| {
            c.regs.write_x(1, 0x8000_0000_0000_0001);
            c.regs.write_x(2, 1);
        },
        |c| assert_eq!(c.regs.read_x(0), 0xc000_0000_0000_0000),
    );
}
