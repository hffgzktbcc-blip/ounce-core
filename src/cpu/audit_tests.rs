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
    if let CpuEngine::Tier4(engine) = tier4 {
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

/// One register is written whole or not at all: a 16-byte store that reaches a page it cannot write leaves
/// memory as it was, whichever its addressing form. (A pair may still write its first register whole.)
#[test]
fn a_faulting_16_byte_store_writes_nothing() {
    const PAGE: u64 = 4096;
    // (instruction, x1 relative to the address written, encoding's name); `x2` is 0
    let stores: [(u32, u64, &str); 5] = [
        (0x3D80_0020, 0, "str q0, [x1]"),
        (0x3C80_0020, 0, "stur q0, [x1]"),
        (0x3C81_0420, 0, "str q0, [x1], #16"),
        (0x3CA2_6820, 0, "str q0, [x1, x2]"),
        (0x4C00_7020, 0, "st1 {v0.16b}, [x1]"),
    ];
    for (word, pre, name) in stores {
        // `split` bytes are in the first page, the rest in the second; either page may be the bad one.
        for split in 1..16 {
            for bad_first in [false, true] {
                let base = DATA + PAGE - split - pre;
                let what = format!("{name}, {split} bytes before the page end, first page bad: {bad_first}");
                let mut memory = Memory::new();
                memory.map_range(CODE, 4096, Permission::READ_WRITE_EXECUTE);
                memory.map_range(DATA, 2 * PAGE as usize, Permission::READ_WRITE);
                memory.write_bytes(DATA, &[0xAA; 2 * PAGE as usize]).unwrap();
                let read_only = Permission {
                    read: true,
                    write: false,
                    execute: false,
                };
                memory.protect_range(if bad_first { DATA } else { DATA + PAGE }, PAGE as usize, read_only);
                memory.write_u32(CODE, word).unwrap();
                memory.write_u32(CODE + 4, 0xd400_00e1).unwrap();

                let mut tier2 = Tier2JitEngine::new();
                let mut tier3 = CpuEngine::new(CpuTier::Tier3);
                #[cfg(feature = "native-jit")]
                let mut tier4 = CpuEngine::Tier4(Box::new(Tier4JitEngine::with_threshold(1)));
                for engine in 0..4 {
                    let mut cpu = Cpu::new();
                    cpu.regs.x[1] = base;
                    cpu.regs.v[0] = u128::from_le_bytes([1; 16]);
                    cpu.regs.pc = CODE;
                    match engine {
                        0 => assert!(cpu.step(&mut memory).is_err(), "{what}"),
                        1 => {
                            let _ = tier2.run_slice(&mut cpu, &mut memory, 8);
                        }
                        2 => {
                            let _ = tier3.run_slice(&mut cpu, &mut memory, 8);
                        }
                        _ => {
                            #[cfg(feature = "native-jit")]
                            {
                                let _ = tier4.run_slice(&mut cpu, &mut memory, 8);
                            }
                            #[cfg(not(feature = "native-jit"))]
                            continue;
                        }
                    }
                    let mut now = [0u8; 2 * PAGE as usize];
                    memory.read_bytes(DATA, &mut now).unwrap();
                    assert!(
                        now.iter().all(|&b| b == 0xAA),
                        "engine {engine} wrote part of it: {what}"
                    );
                    assert_eq!(cpu.regs.x[1], base, "engine {engine} wrote back the base: {what}");
                    assert_eq!(cpu.regs.pc, CODE, "engine {engine} did not stop at the store: {what}");
                }
            }
        }
    }
}

/// A store made of several parts (a pair, several registers, several elements) writes nothing when any part
/// faults, as a single store that crosses into a bad page does (`Memory::write_bytes`). Base register `x1`.
#[test]
fn multi_part_stores_write_nothing_when_they_fault() {
    const PAGE: u64 = 4096;
    // (instruction, bytes stored, bytes added to x1 before the store, encoding's name)
    let stores: [(u32, u64, u64, &str); 14] = [
        (0xA900_0C22, 16, 0, "stp x2, x3, [x1]"),
        (0x2900_0C22, 8, 0, "stp w2, w3, [x1]"),
        (0x6D00_0420, 16, 0, "stp d0, d1, [x1]"),
        (0x2D00_0420, 8, 0, "stp s0, s1, [x1]"),
        (0xAD00_0420, 32, 0, "stp q0, q1, [x1]"),
        (0x3D80_0020, 16, 0, "str q0, [x1]"),
        (0xA981_0C22, 16, 16, "stp x2, x3, [x1, #16]!"),
        (0x6C82_0420, 16, 0, "stp d0, d1, [x1], #32"),
        (0x4C00_A020, 32, 0, "st1 {v0.16b, v1.16b}, [x1]"),
        (0x0C00_2020, 32, 0, "st1 {v0.8b-v3.8b}, [x1]"),
        (0x4C00_8820, 32, 0, "st2 {v0.4s, v1.4s}, [x1]"),
        (0x4C00_0020, 64, 0, "st4 {v0.16b-v3.16b}, [x1]"),
        (0x0D20_9020, 8, 0, "st2 {v0.s, v1.s}[1], [x1]"),
        (0x0DBF_A420, 32, 0, "st4 {v0.d-v3.d}[0], [x1], #32"),
    ];
    for (word, len, pre, name) in stores {
        // `split` bytes are in the first page, the rest in the second; either page may be the bad one.
        for split in 1..len {
            for bad_first in [false, true] {
                let target = DATA + PAGE - split;
                let base = target - pre;
                let what = format!("{name}, {split} bytes before the page end, first page bad: {bad_first}");
                let mut memory = Memory::new();
                memory.map_range(CODE, 4096, Permission::READ_WRITE_EXECUTE);
                memory.map_range(DATA, 2 * PAGE as usize, Permission::READ_WRITE);
                memory.write_bytes(DATA, &[0xAA; 2 * PAGE as usize]).unwrap();
                let bad = if bad_first { DATA } else { DATA + PAGE };
                let read_only = Permission {
                    read: true,
                    write: false,
                    execute: false,
                };
                memory.protect_range(bad, PAGE as usize, read_only);
                memory.write_u32(CODE, word).unwrap();
                memory.write_u32(CODE + 4, 0xd400_00e1).unwrap();

                let mut tier2 = Tier2JitEngine::new();
                let mut tier3 = CpuEngine::new(CpuTier::Tier3);
                #[cfg(feature = "native-jit")]
                let mut tier4 = CpuEngine::Tier4(Box::new(Tier4JitEngine::with_threshold(1)));
                for engine in 0..4 {
                    let mut cpu = Cpu::new();
                    (cpu.regs.x[1], cpu.regs.x[2], cpu.regs.x[3]) =
                        (base, 0x1111_1111_1111_1111, 0x2222_2222_2222_2222);
                    for (i, v) in cpu.regs.v.iter_mut().enumerate().take(4) {
                        *v = u128::from_le_bytes([i as u8 + 1; 16]);
                    }
                    cpu.regs.pc = CODE;
                    match engine {
                        0 => assert!(cpu.step(&mut memory).is_err(), "{what}"),
                        1 => {
                            let _ = tier2.run_slice(&mut cpu, &mut memory, 8);
                        }
                        2 => {
                            let _ = tier3.run_slice(&mut cpu, &mut memory, 8);
                        }
                        _ => {
                            #[cfg(feature = "native-jit")]
                            let _ = tier4.run_slice(&mut cpu, &mut memory, 8);
                            #[cfg(not(feature = "native-jit"))]
                            continue;
                        }
                    }
                    let mut now = [0u8; 2 * PAGE as usize];
                    memory.read_bytes(DATA, &mut now).unwrap();
                    assert!(
                        now.iter().all(|&b| b == 0xAA),
                        "engine {engine} wrote part of it: {what}"
                    );
                    assert_eq!(cpu.regs.x[1], base, "engine {engine} wrote back the base: {what}");
                    assert_eq!(cpu.regs.pc, CODE, "engine {engine} did not stop at the store: {what}");
                }
                // Tier-4 compiles the pairs and `str q`, so those must have run natively.
                #[cfg(feature = "native-jit")]
                if let CpuEngine::Tier4(engine) = &tier4 {
                    assert!(
                        name.starts_with("st1")
                            || name.starts_with("st2")
                            || name.starts_with("st4")
                            || engine.native_block_runs > 0,
                        "{what}"
                    );
                }
            }
        }
    }
}
