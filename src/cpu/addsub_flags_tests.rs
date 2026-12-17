//! Table tests pinning N/Z/C/V for every ADD/SUB form the decoder has: ADDS/SUBS
//! immediate, shifted-register and extended-register, ADCS/SBCS, and the CCMP/CCMN
//! conditional compares, in both 32- and 64-bit forms, with operands around the signed
//! edge values (0, 1, -1, INT_MIN, INT_MAX, INT_MIN - 1, 0x4000_0000, ...).
//!
//! Expected flags are derived here from the Arm Architecture Reference Manual rule, not
//! read from the emulator. `AddWithCarry(x, y, carry_in)` computes the exact sum
//! `x + y + carry_in`; the result is that sum truncated to the operand width, C is the
//! unsigned carry out (bit `width` of the exact sum), and V is signed overflow:
//!
//! - add: both operands have the same sign and the result's sign differs;
//! - sub: `AddWithCarry(x, NOT(y), carry_in)`, i.e. the operands have different signs and
//!   the result's sign differs from the first operand's.
//!
//! N is the result's sign bit and Z is `result == 0`. SUBS uses carry_in = 1, SBCS uses
//! the incoming C flag, ADCS adds the incoming C flag, and CCMP/CCMN are SUBS/ADDS when
//! their condition holds.

use super::interpreter::{Cpu, StepResult};
use super::tier2_jit::BlockExit;
use super::tier3_jit::Tier3JitEngine;
#[cfg(feature = "native-jit")]
use super::tier4::Tier4JitEngine;
use crate::mmu::{Memory, Permission};

const CODE: u64 = 0x1000;
const SVC: u32 = 0xD400_0001;
/// Upper half written into X1/X2 for 32-bit forms: the instruction must ignore it.
const JUNK: u64 = 0xdead_beef_0000_0000;

const EDGES32: [u64; 10] = [
    0x0000_0000,
    0x0000_0001,
    0x7fff_ffff,
    0x8000_0000,
    0x8000_0001,
    0xffff_ffff,
    0xffff_fffe,
    0x4000_0000,
    0xc000_0000,
    0xbfff_ffff,
];

const EDGES64: [u64; 10] = [
    0x0000_0000_0000_0000,
    0x0000_0000_0000_0001,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0x8000_0000_0000_0001,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_fffe,
    0x4000_0000_0000_0000,
    0xc000_0000_0000_0000,
    0xbfff_ffff_ffff_ffff,
];

/// Values that also run on the JIT engines; the full cross product runs on the interpreter.
const WITNESS32: [u64; 6] = [0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0x4000_0000];
const WITNESS64: [u64; 6] = [
    0,
    1,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff,
    0x4000_0000_0000_0000,
];

/// A smaller cross product for CCMP/CCMN, which reuses the same flag arithmetic.
const CC_EDGES32: [u64; 6] = [0, 1, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, 0x4000_0000];
const CC_EDGES64: [u64; 6] = [
    0,
    1,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff,
    0x4000_0000_0000_0000,
];

fn mask(bits: u32) -> u64 {
    if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 }
}

/// The X1/X2 value for a `bits`-wide operand: 32-bit forms get junk in the upper half.
fn operand(bits: u32, v: u64) -> u64 {
    if bits == 64 { v } else { JUNK | (v & mask(32)) }
}

fn witness(bits: u32, v: u64) -> bool {
    if bits == 64 {
        WITNESS64.contains(&v)
    } else {
        WITNESS32.contains(&v)
    }
}

fn both_witness(bits: u32, a: u64, b: u64) -> bool {
    witness(bits, a) && witness(bits, b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Want {
    result: u64,
    nzcv: u8,
}

const fn nzcv(n: bool, z: bool, c: bool, v: bool) -> u8 {
    ((n as u8) << 3) | ((z as u8) << 2) | ((c as u8) << 1) | (v as u8)
}

/// Arm ARM `AddWithCarry`: exact sum, C = carry out, V = signed overflow (same-sign
/// operands into a differently-signed result), N/Z from the truncated result.
fn add_with_carry(bits: u32, x: u64, y: u64, carry_in: bool) -> Want {
    let wide = x as u128 + y as u128 + carry_in as u128;
    let result = (wide as u64) & mask(bits);
    let sign = 1u64 << (bits - 1);
    Want {
        result,
        nzcv: nzcv(
            result & sign != 0,
            result == 0,
            (wide >> bits) != 0,
            (x ^ result) & (y ^ result) & sign != 0,
        ),
    }
}

/// SUBS/SBCS per the Arm ARM: `AddWithCarry(x, NOT(y), carry_in)`.
fn sub_with_carry(bits: u32, x: u64, y: u64, carry_in: bool) -> Want {
    add_with_carry(bits, x, !y & mask(bits), carry_in)
}

// Encoding builders: Rn = 1, Rd = 0 (except the Rd-less conditional compares), Rm = 2.

fn addsub_imm(is_64: bool, is_sub: bool, imm12: u32, shift12: bool) -> u32 {
    let base = if is_64 { 0xB100_0000 } else { 0x3100_0000 }; // ADDS
    base | ((is_sub as u32) << 30) | ((shift12 as u32) << 22) | (imm12 << 10) | (1 << 5)
}

fn addsub_reg(is_64: bool, is_sub: bool, shift_type: u32, shift: u32) -> u32 {
    let base = match (is_64, is_sub) {
        (false, false) => 0x2B00_0000, // adds w
        (false, true) => 0x6B00_0000,  // subs w
        (true, false) => 0xAB00_0000,  // adds x
        (true, true) => 0xEB00_0000,   // subs x
    };
    base | (2 << 16) | (shift_type << 22) | (shift << 10) | (1 << 5)
}

fn addsub_ext(is_64: bool, is_sub: bool, option: u32, shift: u32) -> u32 {
    let base = match (is_64, is_sub) {
        (false, false) => 0x2B20_0000,
        (false, true) => 0x6B20_0000,
        (true, false) => 0xAB20_0000,
        (true, true) => 0xEB20_0000,
    };
    base | (2 << 16) | (option << 13) | (shift << 10) | (1 << 5)
}

fn addsub_carry(is_64: bool, is_sub: bool) -> u32 {
    let base = match (is_64, is_sub) {
        (false, false) => 0x3A00_0000, // adcs w
        (false, true) => 0x7A00_0000,  // sbcs w
        (true, false) => 0xBA00_0000,  // adcs x
        (true, true) => 0xFA00_0000,   // sbcs x
    };
    base | (2 << 16) | (1 << 5)
}

fn cond_compare(is_64: bool, is_sub: bool, is_imm: bool, b: u32) -> u32 {
    let base = match (is_64, is_sub) {
        (false, false) => 0x3A40_0000, // ccmn w
        (false, true) => 0x7A40_0000,  // ccmp w
        (true, false) => 0xBA40_0000,  // ccmn x
        (true, true) => 0xFA40_0000,   // ccmp x
    };
    // Rn = 1, cond = EQ (0), nzcv field = 0.
    let mut word = base | (1 << 5);
    if is_imm {
        word |= (1 << 11) | ((b & 0x1f) << 16);
    } else {
        word |= 2 << 16; // Rm = 2
    }
    word
}

/// The A64 extended-register operand: extend `raw` per `option`, shift, truncate.
fn extend_operand(bits: u32, raw: u64, option: u32, shift: u32) -> u64 {
    let extended: u64 = match option {
        0b000 => raw & 0xff,                      // UXTB
        0b001 => raw & 0xffff,                    // UXTH
        0b010 => raw & 0xffff_ffff,               // UXTW
        0b011 => raw,                             // UXTX
        0b100 => (raw as u8 as i8 as i64) as u64, // SXTB
        0b101 => (raw as i16 as i64) as u64,      // SXTH
        0b110 => (raw as i32 as i64) as u64,      // SXTW
        _ => raw,                                 // SXTX
    };
    extended.wrapping_shl(shift) & mask(bits)
}

fn run_row(word: u32, x1: u64, x2: u64, flags_in: u8, want_x0: u64, want_flags: u8, all_engines: bool) {
    let start = || {
        let mut mem = Memory::new();
        mem.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        mem.write_u32(CODE, word).unwrap();
        mem.write_u32(CODE + 4, SVC).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = CODE;
        cpu.regs.write_x(0, 0);
        cpu.regs.write_x(1, x1);
        cpu.regs.write_x(2, x2);
        cpu.regs.pstate.n = flags_in & 8 != 0;
        cpu.regs.pstate.z = flags_in & 4 != 0;
        cpu.regs.pstate.c = flags_in & 2 != 0;
        cpu.regs.pstate.v = flags_in & 1 != 0;
        (cpu, mem)
    };

    let check = |cpu: &Cpu, engine: &str| {
        let p = &cpu.regs.pstate;
        assert_eq!(
            (cpu.regs.x[0], nzcv(p.n, p.z, p.c, p.v)),
            (want_x0, want_flags),
            "{engine} {word:#010x} x1={x1:#x} x2={x2:#x} nzcv_in={flags_in:#x}"
        );
    };

    let (mut cpu, mut mem) = start();
    assert!(matches!(cpu.step(&mut mem), Ok(StepResult::Continue)), "{word:#010x}");
    check(&cpu, "interpreter");

    if all_engines {
        let (mut cpu, mut mem) = start();
        let exit = Tier3JitEngine::new().run_slice(&mut cpu, &mut mem, 16).1;
        assert!(matches!(exit, BlockExit::Svc { .. }), "Tier-3 {word:#010x}: {exit:?}");
        check(&cpu, "Tier-3");

        #[cfg(feature = "native-jit")]
        {
            let (mut cpu, mut mem) = start();
            let exit = Tier4JitEngine::with_threshold(1).run_slice(&mut cpu, &mut mem, 16).1;
            assert!(matches!(exit, BlockExit::Svc { .. }), "Tier-4 {word:#010x}: {exit:?}");
            check(&cpu, "Tier-4");
        }
    }
}

fn check_immediate(bits: u32, edges: &[u64]) {
    let imms: [(u32, bool); 6] = [
        (0, false),
        (1, false),
        (0x7ff, false),
        (0x800, false),
        (0xfff, false),
        (0xfff, true),
    ];
    for &(imm12, shift12) in &imms {
        let b = ((imm12 as u64) << if shift12 { 12 } else { 0 }) & mask(bits);
        for &a in edges {
            for is_sub in [false, true] {
                let word = addsub_imm(bits == 64, is_sub, imm12, shift12);
                let want = if is_sub {
                    sub_with_carry(bits, a, b, true)
                } else {
                    add_with_carry(bits, a, b, false)
                };
                run_row(word, operand(bits, a), 0, 0, want.result, want.nzcv, witness(bits, a));
            }
        }
    }
}

fn check_shifted(bits: u32, edges: &[u64]) {
    let shifts: [(u32, u32); 4] = [(0, 0), (0, 1), (1, 1), (2, bits - 1)];
    for &(shift_type, shift) in &shifts {
        for &a in edges {
            for &b in edges {
                let b_shifted = match shift_type {
                    0 => b.wrapping_shl(shift) & mask(bits),         // LSL
                    1 => b.wrapping_shr(shift) & mask(bits),         // LSR
                    _ if bits == 64 => ((b as i64) >> shift) as u64, // ASR
                    _ => (((b as u32) as i32) >> shift) as u32 as u64,
                };
                for is_sub in [false, true] {
                    let word = addsub_reg(bits == 64, is_sub, shift_type, shift);
                    let want = if is_sub {
                        sub_with_carry(bits, a, b_shifted, true)
                    } else {
                        add_with_carry(bits, a, b_shifted, false)
                    };
                    run_row(
                        word,
                        operand(bits, a),
                        operand(bits, b),
                        0,
                        want.result,
                        want.nzcv,
                        both_witness(bits, a, b),
                    );
                }
            }
        }
    }
}

fn check_extended(bits: u32, edges: &[u64]) {
    let variants: [(u32, u32); 4] = [(0b010, 0), (0b110, 0), (0b101, 0), (0b110, 2)];
    for &(option, shift) in &variants {
        for &a in edges {
            for &b in edges {
                let op2 = extend_operand(bits, b, option, shift);
                for is_sub in [false, true] {
                    let word = addsub_ext(bits == 64, is_sub, option, shift);
                    let want = if is_sub {
                        sub_with_carry(bits, a, op2, true)
                    } else {
                        add_with_carry(bits, a, op2, false)
                    };
                    run_row(
                        word,
                        operand(bits, a),
                        operand(bits, b),
                        0,
                        want.result,
                        want.nzcv,
                        both_witness(bits, a, b),
                    );
                }
            }
        }
    }
}

fn check_carry(bits: u32, edges: &[u64]) {
    for &a in edges {
        for &b in edges {
            for carry_in in [false, true] {
                for is_sub in [false, true] {
                    let word = addsub_carry(bits == 64, is_sub);
                    let want = if is_sub {
                        sub_with_carry(bits, a, b, carry_in)
                    } else {
                        add_with_carry(bits, a, b, carry_in)
                    };
                    // Junk N/Z/V prove the instruction overwrites all four flags.
                    let flags_in = 0b1101 | ((carry_in as u8) << 1);
                    run_row(
                        word,
                        operand(bits, a),
                        operand(bits, b),
                        flags_in,
                        want.result,
                        want.nzcv,
                        both_witness(bits, a, b),
                    );
                }
            }
        }
    }
}

fn check_cond_compare(bits: u32, edges: &[u64]) {
    for &a in edges {
        for &b in edges {
            for is_sub in [false, true] {
                for is_imm in [false, true] {
                    let op2 = if is_imm { b & 0x1f } else { b };
                    let word = cond_compare(bits == 64, is_sub, is_imm, op2 as u32);
                    let want = if is_sub {
                        sub_with_carry(bits, a, op2, true)
                    } else {
                        add_with_carry(bits, a, op2, false)
                    };
                    // Z = 1 makes cond EQ hold, so the compare executes; N/C/V are junk.
                    run_row(
                        word,
                        operand(bits, a),
                        operand(bits, b),
                        0b1100,
                        0,
                        want.nzcv,
                        both_witness(bits, a, b),
                    );
                }
            }
        }
    }
}

#[test]
fn adds_subs_immediate_32() {
    check_immediate(32, &EDGES32);
}

#[test]
fn adds_subs_immediate_64() {
    check_immediate(64, &EDGES64);
}

#[test]
fn adds_subs_shifted_register_32() {
    check_shifted(32, &EDGES32);
}

#[test]
fn adds_subs_shifted_register_64() {
    check_shifted(64, &EDGES64);
}

#[test]
fn adds_subs_extended_register_32() {
    check_extended(32, &EDGES32);
}

#[test]
fn adds_subs_extended_register_64() {
    check_extended(64, &EDGES64);
}

#[test]
fn adcs_sbcs_32() {
    check_carry(32, &EDGES32);
}

#[test]
fn adcs_sbcs_64() {
    check_carry(64, &EDGES64);
}

#[test]
fn ccmp_ccmn_32() {
    check_cond_compare(32, &CC_EDGES32);
}

#[test]
fn ccmp_ccmn_64() {
    check_cond_compare(64, &CC_EDGES64);
}
