//! Neighbouring-mutant regression tests (H1 follow-up): encoding forms next to the 13 Dec planted bugs that
//! still survived -- ADDS/SUBS immediate 64-bit V, CLS 32-bit, and ROR shifted-register 32-bit.
//! Expected values come from the Arm Architecture Reference Manual: overflow from the AddWithCarry
//! definition, CLS as the count of leading sign bits minus one, and ROR as a rotate-right of the shifted
//! operand. Encodings were checked with the Apple clang assembler, and every row was also run natively on
//! an arm64 host (Apple clang inline asm); the native results matched the values below.

use super::interpreter::{Cpu, StepResult};
use super::tier2_jit::BlockExit;
use super::tier3_jit::Tier3JitEngine;
#[cfg(feature = "native-jit")]
use super::tier4::Tier4JitEngine;
use crate::mmu::{Memory, Permission};

const CODE: u64 = 0x1000;
const SVC: u32 = 0xD400_0001;

/// Runs `word; svc #0` from the same start state on every engine and hands each final state to `check`.
fn on_every_engine(word: u32, init: impl Fn(&mut Cpu), check: impl Fn(&Cpu, &str)) {
    let start = || {
        let mut mem = Memory::new();
        mem.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        mem.write_u32(CODE, word).unwrap();
        mem.write_u32(CODE + 4, SVC).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = CODE;
        init(&mut cpu);
        (cpu, mem)
    };

    let (mut cpu, mut mem) = start();
    assert!(matches!(cpu.step(&mut mem), Ok(StepResult::Continue)), "{word:#010x}");
    check(&cpu, "interpreter");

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

/// `(word, x0 in, x1, x2, NZCV in, x0 out, NZCV out)`; NZCV is N<<3 | Z<<2 | C<<1 | V.
type Row = (u32, u64, u64, u64, u8, u64, u8);

fn check_rows(rows: &[Row]) {
    for &(word, x0, x1, x2, flags, want, want_flags) in rows {
        on_every_engine(
            word,
            |cpu| {
                cpu.regs.write_x(0, x0);
                cpu.regs.write_x(1, x1);
                cpu.regs.write_x(2, x2);
                cpu.regs.pstate.n = flags & 8 != 0;
                cpu.regs.pstate.z = flags & 4 != 0;
                cpu.regs.pstate.c = flags & 2 != 0;
                cpu.regs.pstate.v = flags & 1 != 0;
            },
            |cpu, engine| {
                let p = &cpu.regs.pstate;
                let nzcv = (u8::from(p.n) << 3) | (u8::from(p.z) << 2) | (u8::from(p.c) << 1) | u8::from(p.v);
                assert_eq!(
                    (cpu.regs.x[0], nzcv),
                    (want, want_flags),
                    "{engine} {word:#010x} x0={x0:#x} x1={x1:#x} x2={x2:#x} nzcv={flags:#x}"
                );
            },
        );
    }
}

#[test]
fn adds_imm64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xb100_0420, 0x0, 0x7fff_ffff_ffff_ffff, 0x0, 0, 0x8000_0000_0000_0000, 9), // adds x0, x1, #1
        (0xb100_0420, 0x0, 0x8000_0000_0000_0000, 0x0, 0, 0x8000_0000_0000_0001, 8), // adds x0, x1, #1
        (0xb100_0420, 0x0, 0xffff_ffff_ffff_ffff, 0x0, 0, 0x0, 6), // adds x0, x1, #1
        (0xb100_0420, 0x0, 0x5, 0x0, 0, 0x6, 0), // adds x0, x1, #1
        (0xb17f_fc20, 0x0, 0x7fff_ffff_ffff_ffff, 0x0, 0, 0x8000_0000_00ff_efff, 9), // adds x0, x1, #0xfff, lsl #12
        (0xb17f_fc20, 0x0, 0xffff_ffff_ffff_ffff, 0x0, 0, 0x00ff_efff, 2), // adds x0, x1, #0xfff, lsl #12
    ]);
}

#[test]
fn subs_imm64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xf100_0420, 0x0, 0x8000_0000_0000_0000, 0x0, 0, 0x7fff_ffff_ffff_ffff, 3), // subs x0, x1, #1
        (0xf100_0420, 0x0, 0x7fff_ffff_ffff_ffff, 0x0, 0, 0x7fff_ffff_ffff_fffe, 2), // subs x0, x1, #1
        (0xf100_0420, 0x0, 0x0, 0x0, 0, 0xffff_ffff_ffff_ffff, 8), // subs x0, x1, #1
        (0xf100_1420, 0x0, 0x5, 0x0, 0, 0x0, 6), // subs x0, x1, #5
        (0xf17f_fc20, 0x0, 0x8000_0000_0000_0000, 0x0, 0, 0x7fff_ffff_ff00_1000, 3), // subs x0, x1, #0xfff, lsl #12
        (0xf17f_fc20, 0x0, 0xffff_ffff_ffff_ffff, 0x0, 0, 0xffff_ffff_ff00_0fff, 10), // subs x0, x1, #0xfff, lsl #12
    ]);
}

#[test]
fn cls32_count() {
    #[rustfmt::skip]
    check_rows(&[
        (0x5ac0_1420, 0x0, 0x0, 0x0, 0, 31, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0xffff_ffff, 0x0, 0, 31, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0x1_0000_0000, 0x0, 0, 31, 0), // cls w0, w1 (only low 32 bits count)
        (0x5ac0_1420, 0x0, 0x4000_0000, 0x0, 0, 0, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0x8000_0000, 0x0, 0, 0, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0x7fff_ffff, 0x0, 0, 0, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0x2000_0000, 0x0, 0, 1, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0xc000_0000, 0x0, 0, 1, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0x1, 0x0, 0, 30, 0), // cls w0, w1
        (0x5ac0_1420, 0x0, 0xffff_fffe, 0x0, 0, 30, 0), // cls w0, w1
    ]);
}

#[test]
fn ror_shifted_reg32() {
    // ADD/SUB shifted-register with shift type 11 (ROR) is a reserved encoding, so the reachable
    // 32-bit ROR shifted-register forms are the logical ones below (ORR/AND ... ,ror #n), plus RORV.
    #[rustfmt::skip]
    check_rows(&[
        (0x2ac2_0420, 0x0, 0x10, 0x1, 0, 0x8000_0010, 0), // orr w0, w1, w2, ror #1
        (0x2ac2_2020, 0x0, 0x1, 0x8000_0000, 0, 0x0080_0001, 0), // orr w0, w1, w2, ror #8
        (0x2ac2_2020, 0x0, 0x0, 0x1234_5678, 0, 0x7812_3456, 0), // orr w0, w1, w2, ror #8
        (0x2ac2_7c20, 0x0, 0x0, 0x2, 0, 0x4, 0), // orr w0, w1, w2, ror #31
        (0x0ac2_3420, 0x0, 0xffff_ffff, 0x1234_5678, 0, 0xb3c0_91a2, 0), // and w0, w1, w2, ror #13
        (0x1ac2_2c20, 0x0, 0x1234_5678, 0x8, 0, 0x7812_3456, 0), // rorv w0, w1, w2
    ]);
}
