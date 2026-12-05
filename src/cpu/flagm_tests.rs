//! FEAT_FlagM (`CFINV`, `SETF8`, `SETF16`, `RMIF`) unit tests against Apple M3 hardware vectors.

use super::decoder::decode;
use super::instructions::Instruction;
use super::interpreter::Cpu;
use crate::mmu::{Memory, Permission};

const CODE: u64 = 0x1000;

fn nzcv_bits(cpu: &Cpu) -> u8 {
    ((cpu.regs.pstate.n as u8) << 3)
        | ((cpu.regs.pstate.z as u8) << 2)
        | ((cpu.regs.pstate.c as u8) << 1)
        | (cpu.regs.pstate.v as u8)
}

fn set_nzcv_bits(cpu: &mut Cpu, bits: u8) {
    cpu.regs.pstate.n = (bits & 0b1000) != 0;
    cpu.regs.pstate.z = (bits & 0b0100) != 0;
    cpu.regs.pstate.c = (bits & 0b0010) != 0;
    cpu.regs.pstate.v = (bits & 0b0001) != 0;
}

fn run_one(word: u32, nzcv_in: u8, x0: u64) -> u8 {
    let mut mmu = Memory::new();
    mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
    mmu.write_u32(CODE, word).unwrap();
    let mut cpu = Cpu::new();
    cpu.regs.pc = CODE;
    cpu.regs.write_x(0, x0);
    set_nzcv_bits(&mut cpu, nzcv_in);
    cpu.step(&mut mmu).unwrap();
    nzcv_bits(&cpu)
}

#[test]
fn cfinv_inverts_carry_only() {
    const CFINV: u32 = 0xD500_401F;
    assert_eq!(decode(CFINV), Instruction::Cfinv);
    for (nzcv_in, expected) in [(0x0, 0x2), (0x2, 0x0), (0xD, 0xF)] {
        assert_eq!(run_one(CFINV, nzcv_in, 0), expected, "cfinv({nzcv_in:#x})");
    }
}

#[test]
fn unimplemented_pstate_immediates_are_not_nops() {
    // Unimplemented PSTATE immediates in 0xD500_40xx must fail closed as Unimplemented.
    assert_eq!(decode(0xD500_407F), Instruction::Unimplemented { raw: 0xD500_407F });
    // Standard HINT / barrier / cache ops remain NOPs.
    assert_eq!(decode(0xD503_201F), Instruction::Nop); // NOP
    assert_eq!(decode(0xD503_3F9F), Instruction::Nop); // DSB SY
    assert_eq!(decode(0xD50B_7520), Instruction::Nop); // DC CVAU, X0
}

#[test]
fn axflag_and_xaflag_match_apple_m3_vectors() {
    const XAFLAG: u32 = 0xD500_403F;
    const AXFLAG: u32 = 0xD500_405F;
    assert_eq!(decode(XAFLAG), Instruction::Xaflag);
    assert_eq!(decode(AXFLAG), Instruction::Axflag);

    // Recorded on Apple Silicon hardware for all 16 input NZCV states: (in, xaflag_out, axflag_out).
    let vectors: &[(u8, u8, u8)] = &[
        (0, 8, 0),
        (1, 8, 4),
        (2, 2, 2),
        (3, 2, 4),
        (4, 3, 4),
        (5, 3, 4),
        (6, 6, 6),
        (7, 6, 4),
        (8, 8, 0),
        (9, 8, 4),
        (10, 2, 2),
        (11, 2, 4),
        (12, 3, 4),
        (13, 3, 4),
        (14, 6, 6),
        (15, 6, 4),
    ];
    for &(nzcv_in, want_xa, want_ax) in vectors {
        assert_eq!(run_one(XAFLAG, nzcv_in, 0), want_xa, "xaflag({nzcv_in:#x})");
        assert_eq!(run_one(AXFLAG, nzcv_in, 0), want_ax, "axflag({nzcv_in:#x})");
    }
}

#[test]
fn setf8_and_setf16_match_apple_m3_vectors() {
    const SETF8_W0: u32 = 0x3A00_080D;
    const SETF16_W0: u32 = 0x3A00_480D;
    assert_eq!(decode(SETF8_W0), Instruction::Setf { rn: 0, is_16: false });
    assert_eq!(decode(SETF16_W0), Instruction::Setf { rn: 0, is_16: true });

    // Recorded on Apple M3 (`clang -march=armv8.4-a`): (input, setf8_in2, setf8_inD, setf16_in2, setf16_inD).
    let vectors: &[(u32, u8, u8, u8, u8)] = &[
        (0x0000_0000, 0x6, 0x4, 0x6, 0x4),
        (0x0000_0001, 0x2, 0x0, 0x2, 0x0),
        (0x0000_007F, 0x2, 0x0, 0x2, 0x0),
        (0x0000_0080, 0xB, 0x9, 0x2, 0x0),
        (0x0000_00FF, 0xB, 0x9, 0x2, 0x0),
        (0x0000_0100, 0x7, 0x5, 0x2, 0x0),
        (0x0000_0180, 0xA, 0x8, 0x2, 0x0),
        (0x0000_7FFF, 0xA, 0x8, 0x2, 0x0),
        (0x0000_8000, 0x6, 0x4, 0xB, 0x9),
        (0x0000_FFFF, 0xA, 0x8, 0xB, 0x9),
        (0x0001_0000, 0x6, 0x4, 0x7, 0x5),
        (0x0001_8000, 0x6, 0x4, 0xA, 0x8),
        (0xFFFF_8000, 0x6, 0x4, 0xA, 0x8),
    ];
    for &(w, s8_2, s8_d, s16_2, s16_d) in vectors {
        assert_eq!(run_one(SETF8_W0, 0x2, w as u64), s8_2, "setf8(0x2, {w:#x})");
        assert_eq!(run_one(SETF8_W0, 0xD, w as u64), s8_d, "setf8(0xD, {w:#x})");
        assert_eq!(run_one(SETF16_W0, 0x2, w as u64), s16_2, "setf16(0x2, {w:#x})");
        assert_eq!(run_one(SETF16_W0, 0xD, w as u64), s16_d, "setf16(0xD, {w:#x})");
    }
}

#[test]
fn rmif_matches_apple_m3_vectors() {
    // rmif x0, #4, #13  ->  0xBA02_040D
    let rmif_4_13 = 0xBA00_0400 | (4 << 15) | 13;
    // rmif x0, #0, #15  ->  0xBA00_040F
    let rmif_0_15 = 0xBA00_0400 | 15;
    assert_eq!(
        decode(rmif_4_13),
        Instruction::Rmif {
            rn: 0,
            shift: 4,
            mask: 13
        }
    );
    assert_eq!(
        decode(rmif_0_15),
        Instruction::Rmif {
            rn: 0,
            shift: 0,
            mask: 15
        }
    );
    assert_eq!(run_one(rmif_4_13, 0x5, 0xF0), 0xD);
    assert_eq!(run_one(rmif_4_13, 0xA, 0xA0), 0xA);
    assert_eq!(run_one(rmif_0_15, 0x0, 0x0F), 0xF);
    assert_eq!(run_one(rmif_0_15, 0x0, 0x0A), 0xA);
}
