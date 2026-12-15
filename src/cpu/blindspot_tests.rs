//! Regression tests for the blind spots of the 13 Dec audit: 10 integer operations where a planted one-line bug
//! passed the suite, and 5 SVE2 instructions that shipped with no test. Every expected value was read from a real
//! chip, never from the emulator: the integer rows ran natively on Apple M3, the SVE2 rows on an SVE2 Arm runner
//! (`ubuntu-24.04-arm`, GitHub Actions run 49221398409). The word in each row is the one the chip executed.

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

/// `(word, x0 in, x1, x2, NZCV in, x0 out, NZCV out)`.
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

/// `(word, Zda in, Zn, Zm, Zda out)`, each register as `[low 64 bits, high 64 bits]` (VL = 128).
type SveRow = (u32, [u64; 2], [u64; 2], [u64; 2], [u64; 2]);

fn check_sve_rows(rows: &[SveRow]) {
    let q = |v: [u64; 2]| u128::from(v[0]) | (u128::from(v[1]) << 64);
    for &(word, zda, zn, zm, want) in rows {
        on_every_engine(
            word,
            |cpu| {
                cpu.regs.write_q(0, q(zda));
                cpu.regs.write_q(1, q(zn));
                cpu.regs.write_q(2, q(zm));
            },
            |cpu, engine| {
                assert_eq!(
                    cpu.regs.read_q(0),
                    q(want),
                    "{engine} {word:#010x} zn={zn:x?} zm={zm:x?}"
                )
            },
        );
    }
}

#[test]
fn adds64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xab02_0020, 0x0, 0x7fff_ffff_ffff_ffff, 0x1, 0, 0x8000_0000_0000_0000, 9), // adds x0, x1, x2
        (0xab02_0020, 0x0, 0x8000_0000_0000_0000, 0x8000_0000_0000_0000, 0, 0x0, 7), // adds x0, x1, x2
        (0xab02_0020, 0x0, 0x8000_0000_0000_0000, 0xffff_ffff_ffff_ffff, 0, 0x7fff_ffff_ffff_ffff, 3), // adds x0, x1, x2
        (0xab02_0020, 0x0, 0xffff_ffff_ffff_ffff, 0x1, 0, 0x0, 6), // adds x0, x1, x2
        (0xab02_0020, 0x0, 0x7fff_ffff_ffff_ffff, 0x7fff_ffff_ffff_ffff, 0, 0xffff_ffff_ffff_fffe, 9), // adds x0, x1, x2
        (0xab02_0020, 0x0, 0x5, 0x7, 0, 0xc, 0), // adds x0, x1, x2
    ]);
}

#[test]
fn sxth_zext() {
    #[rustfmt::skip]
    check_rows(&[
        (0x1300_3c20, 0x0, 0x8000, 0x0, 0, 0xffff_8000, 0), // sxth w0, w1
        (0x1300_3c20, 0x0, 0x7fff, 0x0, 0, 0x7fff, 0), // sxth w0, w1
        (0x1300_3c20, 0x0, 0x1234_5678_9abc_ffff, 0x0, 0, 0xffff_ffff, 0), // sxth w0, w1
        (0x1300_3c20, 0x0, 0x80, 0x0, 0, 0x80, 0), // sxth w0, w1
        (0x1300_3c20, 0x0, 0x1_0000_1234, 0x0, 0, 0x1234, 0), // sxth w0, w1
        (0x9340_3c20, 0x0, 0x8000, 0x0, 0, 0xffff_ffff_ffff_8000, 0), // sxth x0, w1
        (0x9340_3c20, 0x0, 0x7fff, 0x0, 0, 0x7fff, 0), // sxth x0, w1
        (0x9340_3c20, 0x0, 0x1234_5678_9abc_ffff, 0x0, 0, 0xffff_ffff_ffff_ffff, 0), // sxth x0, w1
        (0x9340_3c20, 0x0, 0x80, 0x0, 0, 0x80, 0), // sxth x0, w1
        (0x9340_3c20, 0x0, 0x1_0000_1234, 0x0, 0, 0x1234, 0), // sxth x0, w1
        // The SXTH operand of ADD/SUB is a separate code path from the SXTH instruction above.
        (0x8b22_a020, 0x0, 0x10_0000, 0x8000, 0, 0xf_8000, 0x0), // add x0, x1, w2, sxth
        (0x8b22_a020, 0x0, 0x1, 0x1234_5678_9abc_ffff, 0, 0x0, 0x0), // add x0, x1, w2, sxth
        (0x0b22_a020, 0x0, 0x10_0000, 0x8000, 0, 0xf_8000, 0x0), // add w0, w1, w2, sxth
        (0x0b22_a020, 0x0, 0x1, 0x1234_5678_9abc_ffff, 0, 0x0, 0x0), // add w0, w1, w2, sxth
        (0xcb22_ac20, 0x0, 0x10_0000, 0x8000, 0, 0x14_0000, 0x0), // sub x0, x1, w2, sxth #3
        (0xcb22_ac20, 0x0, 0x1, 0x1234_5678_9abc_ffff, 0, 0x9, 0x0), // sub x0, x1, w2, sxth #3
        (0x2b22_a020, 0x0, 0x10_0000, 0x8000, 0, 0xf_8000, 0x2), // adds w0, w1, w2, sxth
        (0x2b22_a020, 0x0, 0x1, 0x1234_5678_9abc_ffff, 0, 0x0, 0x6), // adds w0, w1, w2, sxth
    ]);
}

#[test]
fn sbfiz_nosign() {
    #[rustfmt::skip]
    check_rows(&[
        (0x9378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x8000, 0x0, 0, 0xffff_ffff_ff80_0000, 0), // sbfiz x0, x1, #8, #16
        (0x9378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x7fff, 0x0, 0, 0x7f_ff00, 0), // sbfiz x0, x1, #8, #16
        (0x9378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x1234_5678_9abc_ffff, 0x0, 0, 0xffff_ffff_ffff_ff00, 0), // sbfiz x0, x1, #8, #16
        (0x9378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x80, 0x0, 0, 0x8000, 0), // sbfiz x0, x1, #8, #16
        (0x9378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x1_0000_1234, 0x0, 0, 0x12_3400, 0), // sbfiz x0, x1, #8, #16
        (0x131c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x8000, 0x0, 0, 0x0, 0), // sbfiz w0, w1, #4, #8
        (0x131c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x7fff, 0x0, 0, 0xffff_fff0, 0), // sbfiz w0, w1, #4, #8
        (0x131c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x1234_5678_9abc_ffff, 0x0, 0, 0xffff_fff0, 0), // sbfiz w0, w1, #4, #8
        (0x131c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x80, 0x0, 0, 0xffff_f800, 0), // sbfiz w0, w1, #4, #8
        (0x131c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x1_0000_1234, 0x0, 0, 0x340, 0), // sbfiz w0, w1, #4, #8
    ]);
}

#[test]
fn bfi_mask() {
    #[rustfmt::skip]
    check_rows(&[
        (0xb378_3c20, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x0, 0, 0xaaaa_bbbb_ccff_ffdd, 0), // bfi x0, x1, #8, #16
        (0xb378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x0, 0x0, 0, 0xaaaa_bbbb_cc00_00dd, 0), // bfi x0, x1, #8, #16
        (0xb378_3c20, 0xaaaa_bbbb_cccc_dddd, 0x1234_5678_9abc_def0, 0x0, 0, 0xaaaa_bbbb_ccde_f0dd, 0), // bfi x0, x1, #8, #16
        (0x331c_1c20, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x0, 0, 0xcccc_dffd, 0), // bfi w0, w1, #4, #8
        (0x331c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x0, 0x0, 0, 0xcccc_d00d, 0), // bfi w0, w1, #4, #8
        (0x331c_1c20, 0xaaaa_bbbb_cccc_dddd, 0x9abc_def0, 0x0, 0, 0xcccc_df0d, 0), // bfi w0, w1, #4, #8
        (0xb344_0c20, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x0, 0, 0xfaaa_bbbb_cccc_dddd, 0), // bfi x0, x1, #60, #4
        (0xb344_0c20, 0xaaaa_bbbb_cccc_dddd, 0x5, 0x0, 0, 0x5aaa_bbbb_cccc_dddd, 0), // bfi x0, x1, #60, #4
    ]);
}

#[test]
fn csinv_neg() {
    #[rustfmt::skip]
    check_rows(&[
        (0xda82_0020, 0x0, 0x1122_3344_5566_7788, 0xf0f_0f0f_0f0f_0f0f, 0, 0xf0f0_f0f0_f0f0_f0f0, 0), // csinv x0, x1, x2, eq
        (0xda82_0020, 0x0, 0x1122_3344_5566_7788, 0xf0f_0f0f_0f0f_0f0f, 4, 0x1122_3344_5566_7788, 4), // csinv x0, x1, x2, eq
        (0xda82_0020, 0x0, 0x5, 0x0, 0, 0xffff_ffff_ffff_ffff, 0), // csinv x0, x1, x2, eq
        (0xda82_0020, 0x0, 0x5, 0x0, 4, 0x5, 4), // csinv x0, x1, x2, eq
        (0xda82_0020, 0x0, 0x5, 0xffff_ffff_ffff_ffff, 0, 0x0, 0), // csinv x0, x1, x2, eq
        (0xda82_0020, 0x0, 0x5, 0xffff_ffff_ffff_ffff, 4, 0x5, 4), // csinv x0, x1, x2, eq
        (0x5a82_0020, 0x0, 0x1122_3344_5566_7788, 0xf0f_0f0f_0f0f_0f0f, 0, 0xf0f0_f0f0, 0), // csinv w0, w1, w2, eq
        (0x5a82_0020, 0x0, 0x1122_3344_5566_7788, 0xf0f_0f0f_0f0f_0f0f, 4, 0x5566_7788, 4), // csinv w0, w1, w2, eq
        (0x5a82_0020, 0x0, 0x5, 0x0, 0, 0xffff_ffff, 0), // csinv w0, w1, w2, eq
        (0x5a82_0020, 0x0, 0x5, 0x0, 4, 0x5, 4), // csinv w0, w1, w2, eq
        (0x5a82_0020, 0x0, 0x5, 0xffff_ffff_ffff_ffff, 0, 0x0, 0), // csinv w0, w1, w2, eq
        (0x5a82_0020, 0x0, 0x5, 0xffff_ffff_ffff_ffff, 4, 0x5, 4), // csinv w0, w1, w2, eq
    ]);
}

#[test]
fn ccmn64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xba42_0022, 0x0, 0x7fff_ffff_ffff_ffff, 0x1, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x7fff_ffff_ffff_ffff, 0x1, 4, 0x0, 9), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x8000_0000_0000_0000, 0x8000_0000_0000_0000, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x8000_0000_0000_0000, 0x8000_0000_0000_0000, 4, 0x0, 7), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x8000_0000_0000_0000, 0xffff_ffff_ffff_ffff, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x8000_0000_0000_0000, 0xffff_ffff_ffff_ffff, 4, 0x0, 3), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0xffff_ffff_ffff_ffff, 0x1, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0xffff_ffff_ffff_ffff, 0x1, 4, 0x0, 6), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x7fff_ffff_ffff_ffff, 0x7fff_ffff_ffff_ffff, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x7fff_ffff_ffff_ffff, 0x7fff_ffff_ffff_ffff, 4, 0x0, 9), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x5, 0x7, 0, 0x0, 2), // ccmn x1, x2, #2, eq
        (0xba42_0022, 0x0, 0x5, 0x7, 4, 0x0, 0), // ccmn x1, x2, #2, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffff, 0x0, 0, 0x0, 0), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffff, 0x0, 4, 0x0, 9), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x8000_0000_0000_0000, 0x0, 0, 0x0, 0), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x8000_0000_0000_0000, 0x0, 4, 0x0, 8), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffe1, 0x0, 0, 0x0, 0), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffe1, 0x0, 4, 0x0, 9), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffe0, 0x0, 0, 0x0, 0), // ccmn x1, #31, #0, eq
        (0xba5f_0820, 0x0, 0x7fff_ffff_ffff_ffe0, 0x0, 4, 0x0, 0), // ccmn x1, #31, #0, eq
    ]);
}

#[test]
fn ccmp32_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0x7a42_0022, 0x0, 0x7fff_ffff, 0x1, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x7fff_ffff, 0x1, 4, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x8000_0000, 0x1, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x8000_0000, 0x1, 4, 0x0, 3), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x8000_0000, 0x8000_0000, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x8000_0000, 0x8000_0000, 4, 0x0, 6), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x7fff_ffff, 0xffff_ffff, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x7fff_ffff, 0xffff_ffff, 4, 0x0, 9), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x1_0000_0005, 0x5, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x1_0000_0005, 0x5, 4, 0x0, 6), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x3, 0x9, 0, 0x0, 2), // ccmp w1, w2, #2, eq
        (0x7a42_0022, 0x0, 0x3, 0x9, 4, 0x0, 8), // ccmp w1, w2, #2, eq
        (0x7a5f_0820, 0x0, 0x8000_0000, 0x0, 0, 0x0, 0), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x8000_0000, 0x0, 4, 0x0, 3), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x8000_001e, 0x0, 0, 0x0, 0), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x8000_001e, 0x0, 4, 0x0, 3), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x8000_001f, 0x0, 0, 0x0, 0), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x8000_001f, 0x0, 4, 0x0, 10), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x7fff_ffff, 0x0, 0, 0x0, 0), // ccmp w1, #31, #0, eq
        (0x7a5f_0820, 0x0, 0x7fff_ffff, 0x0, 4, 0x0, 2), // ccmp w1, #31, #0, eq
    ]);
}

#[test]
fn sbc_carry() {
    #[rustfmt::skip]
    check_rows(&[
        (0xda02_0020, 0x0, 0xa, 0x3, 0, 0x6, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0xa, 0x3, 2, 0x7, 2), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x3, 0xa, 0, 0xffff_ffff_ffff_fff8, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x3, 0xa, 2, 0xffff_ffff_ffff_fff9, 2), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x0, 0x0, 0, 0xffff_ffff_ffff_ffff, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x0, 0x0, 2, 0x0, 2), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 0, 0x7fff_ffff_ffff_fffe, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 2, 0x7fff_ffff_ffff_ffff, 2), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x8000_0000, 0x1, 0, 0x7fff_fffe, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x8000_0000, 0x1, 2, 0x7fff_ffff, 2), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x5, 0x5, 0, 0xffff_ffff_ffff_ffff, 0), // sbc x0, x1, x2
        (0xda02_0020, 0x0, 0x5, 0x5, 2, 0x0, 2), // sbc x0, x1, x2
        (0x5a02_0020, 0x0, 0xa, 0x3, 0, 0x6, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0xa, 0x3, 2, 0x7, 2), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x3, 0xa, 0, 0xffff_fff8, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x3, 0xa, 2, 0xffff_fff9, 2), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x0, 0x0, 0, 0xffff_ffff, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x0, 0x0, 2, 0x0, 2), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 0, 0xffff_fffe, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 2, 0xffff_ffff, 2), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x8000_0000, 0x1, 0, 0x7fff_fffe, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x8000_0000, 0x1, 2, 0x7fff_ffff, 2), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x5, 0x5, 0, 0xffff_ffff, 0), // sbc w0, w1, w2
        (0x5a02_0020, 0x0, 0x5, 0x5, 2, 0x0, 2), // sbc w0, w1, w2
        (0xfa02_0020, 0x0, 0xa, 0x3, 0, 0x6, 2), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0xa, 0x3, 2, 0x7, 2), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x3, 0xa, 0, 0xffff_ffff_ffff_fff8, 8), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x3, 0xa, 2, 0xffff_ffff_ffff_fff9, 8), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x0, 0x0, 0, 0xffff_ffff_ffff_ffff, 8), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x0, 0x0, 2, 0x0, 6), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 0, 0x7fff_ffff_ffff_fffe, 3), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 2, 0x7fff_ffff_ffff_ffff, 3), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x8000_0000, 0x1, 0, 0x7fff_fffe, 2), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x8000_0000, 0x1, 2, 0x7fff_ffff, 2), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x5, 0x5, 0, 0xffff_ffff_ffff_ffff, 8), // sbcs x0, x1, x2
        (0xfa02_0020, 0x0, 0x5, 0x5, 2, 0x0, 6), // sbcs x0, x1, x2
        (0x7a02_0020, 0x0, 0xa, 0x3, 0, 0x6, 2), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0xa, 0x3, 2, 0x7, 2), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x3, 0xa, 0, 0xffff_fff8, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x3, 0xa, 2, 0xffff_fff9, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x0, 0x0, 0, 0xffff_ffff, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x0, 0x0, 2, 0x0, 6), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 0, 0xffff_fffe, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x8000_0000_0000_0000, 0x1, 2, 0xffff_ffff, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x8000_0000, 0x1, 0, 0x7fff_fffe, 3), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x8000_0000, 0x1, 2, 0x7fff_ffff, 3), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x5, 0x5, 0, 0xffff_ffff, 8), // sbcs w0, w1, w2
        (0x7a02_0020, 0x0, 0x5, 0x5, 2, 0x0, 6), // sbcs w0, w1, w2
    ]);
}

#[test]
fn udiv0() {
    #[rustfmt::skip]
    check_rows(&[
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x0, 0, 0x0, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x0, 0, 0x0, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x0, 0x0, 0, 0x0, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x8000_0000_0000_0000, 0x0, 0, 0x0, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x1_0000_0000, 0, 0x0, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x7, 0, 0xe, 0), // udiv x0, x1, x2
        (0x9ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x3, 0, 0x5555_5555_5555_5555, 0), // udiv x0, x1, x2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x0, 0, 0x0, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x0, 0, 0x0, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x0, 0x0, 0, 0x0, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x8000_0000_0000_0000, 0x0, 0, 0x0, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x1_0000_0000, 0, 0x0, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x7, 0, 0xe, 0), // udiv w0, w1, w2
        (0x1ac2_0820, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff_ffff_ffff, 0x3, 0, 0x5555_5555, 0), // udiv w0, w1, w2
    ]);
}

#[test]
fn sdiv32() {
    #[rustfmt::skip]
    check_rows(&[
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0x8000_0000, 0xffff_ffff, 0, 0x8000_0000, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0xffff_fff9, 0x2, 0, 0xffff_fffd, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0x7, 0xffff_fffe, 0, 0xffff_fffd, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0x8000_0000, 0x2, 0, 0xc000_0000, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0x64, 0x0, 0, 0x0, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0x1234_0000_0064, 0xffff_ffff_0000_0007, 0, 0xe, 0), // sdiv w0, w1, w2
        (0x1ac2_0c20, 0xaaaa_bbbb_cccc_dddd, 0xffff_ffff, 0xffff_ffff, 0, 0x1, 0), // sdiv w0, w1, w2
    ]);
}

// The 14 Dec audit planted one-line bugs in the paths below and found the suite still passed: the ADD/SUB
// immediate flag path (yesterday's ADDS test only used the shifted-register form), CLS 32-bit, and the ROR
// shifted-register path. Values read from the same Apple M3.

#[test]
fn adds_imm64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xb100_0420, 0, 0x7fff_ffff_ffff_ffff, 0, 0, 0x8000_0000_0000_0000, 9), // adds x0, x1, #1
        (0xb100_0420, 0, 0xffff_ffff_ffff_ffff, 0, 0, 0x0, 6), // adds x0, x1, #1
        (0xb100_0420, 0, 0x0, 0, 0, 0x1, 0), // adds x0, x1, #1
        (0xb100_0420, 0, 0x8000_0000_0000_0000, 0, 0, 0x8000_0000_0000_0001, 8), // adds x0, x1, #1
        (0xb13f_fc20, 0, 0x0, 0, 0, 0xfff, 0), // adds x0, x1, #4095
        (0xb13f_fc20, 0, 0x8000_0000_0000_0000, 0, 0, 0x8000_0000_0000_0fff, 8), // adds x0, x1, #4095
        (0xb13f_fc20, 0, 0xffff_ffff_ffff_ffff, 0, 0, 0xffe, 2), // adds x0, x1, #4095
    ]);
}

#[test]
fn subs_imm64_v() {
    #[rustfmt::skip]
    check_rows(&[
        (0xf100_0420, 0, 0x8000_0000_0000_0000, 0, 0, 0x7fff_ffff_ffff_ffff, 3), // subs x0, x1, #1
        (0xf100_0420, 0, 0x0, 0, 0, 0xffff_ffff_ffff_ffff, 8), // subs x0, x1, #1
        (0xf100_0420, 0, 0x1, 0, 0, 0x0, 6), // subs x0, x1, #1
        (0xf100_0420, 0, 0x10, 0, 0, 0xf, 2), // subs x0, x1, #1
        (0xf100_4020, 0, 0x8000_0000_0000_0000, 0, 0, 0x7fff_ffff_ffff_fff0, 3), // subs x0, x1, #16
        (0xf100_4020, 0, 0x0, 0, 0, 0xffff_ffff_ffff_fff0, 8), // subs x0, x1, #16
        (0xf100_4020, 0, 0x1, 0, 0, 0xffff_ffff_ffff_fff1, 8), // subs x0, x1, #16
        (0xf100_4020, 0, 0x10, 0, 0, 0x0, 6), // subs x0, x1, #16
    ]);
}

#[test]
fn cls_32() {
    #[rustfmt::skip]
    check_rows(&[
        (0x5ac0_1420, 0, 0x1, 0, 0, 30, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0x0, 0, 0, 31, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0x8000_0000, 0, 0, 0, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0xffff_ffff, 0, 0, 31, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0xc000_0000, 0, 0, 1, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0x7fff_ffff, 0, 0, 0, 0), // cls w0, w1
        (0x5ac0_1420, 0, 0x0000_ffff, 0, 0, 15, 0), // cls w0, w1
        // Only the low 32 bits are read; the high half must not affect the count.
        (0x5ac0_1420, 0, 0xffff_ffff_0000_0001, 0, 0, 30, 0), // cls w0, w1
    ]);
}

#[test]
fn orr_ror_reg_32() {
    // `orr w0, w1, w2, ror #k`. The add/sub shifted-register encoding reserves shift type 11 (ROR) and
    // rejects it, so this is the reachable ROR path; a ROR made ROL would show up here.
    #[rustfmt::skip]
    check_rows(&[
        (0x2ac2_1020, 0, 0x0, 0x1, 0, 0x1000_0000, 0), // orr w0, w1, w2, ror #4
        (0x2ac2_1020, 0, 0x1234_0000, 0xf, 0, 0xf234_0000, 0), // orr w0, w1, w2, ror #4
        (0x2ac2_1020, 0, 0x0, 0x1234_5678, 0, 0x8123_4567, 0), // orr w0, w1, w2, ror #4
        // ORR does not set flags; the incoming NZCV must survive unchanged.
        (0x2ac2_1020, 0, 0x0, 0x1, 0xf, 0x1000_0000, 0xf), // orr w0, w1, w2, ror #4
        (0x2ac2_2020, 0, 0x0, 0xff, 0, 0xff00_0000, 0), // orr w0, w1, w2, ror #8
        (0x2ac2_2020, 0, 0x1234_0000, 0xf, 0, 0x1f34_0000, 0), // orr w0, w1, w2, ror #8
    ]);
}

#[test]
fn saddlbt() {
    #[rustfmt::skip]
    check_sve_rows(&[
        (0x4542_8020, [0xff9c_0064_8000_7fff, 0xff9c_0064_8000_7fff], [0x7fff_8005_fe7f_0180, 0x7fff_8005_fe7f_0180], [0xf97f_0280_7ffc_8003, 0xf97f_0280_7ffc_8003], [0xfff8_0007_00fe_ff00, 0xfff8_0007_00fe_ff00]), // saddlbt z0.h, z1.b, z2.b
        (0x4542_8020, [0xffff_0000_8000_7fff, 0xffff_0000_8000_7fff], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0xff00_ff00_ff00_ff00, 0xff00_ff00_ff00_ff00]), // saddlbt z0.h, z1.b, z2.b
        (0x4542_8020, [0x8da2_5635_c6b8_9f01, 0x20c1_902d_a0af_0d3a], [0xf0c7_357a_0f9e_e046, 0x3b47_1c0e_929c_7de8], [0xa45f_d703_e285_0f41, 0x0901_164e_ead7_4d7c], [0xff6b_0051_ff80_0055, 0x0050_0024_ff86_0035]), // saddlbt z0.h, z1.b, z2.b
        (0x4582_8020, [0x8000_0000_7fff_ffff, 0xffff_ff9c_0000_0064], [0xfffe_7fff_0001_8000, 0x7fff_ffff_8000_0005], [0x7fff_fffc_8000_0003, 0xfff9_7fff_0002_8000], [0x0000_fffe_ffff_0000, 0xffff_fff8_0000_0007]), // saddlbt z0.s, z1.h, z2.h
        (0x4582_8020, [0x8000_0000_7fff_ffff, 0xffff_ffff_0000_0000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0xffff_0000_ffff_0000, 0xffff_0000_ffff_0000]), // saddlbt z0.s, z1.h, z2.h
        (0x4582_8020, [0x3baa_d94f_4cf0_8810, 0x40cf_cfd7_f2a0_81cf], [0xd921_b56a_bd03_c33d, 0x322b_ecd8_afc7_9abf], [0x9f39_1424_5e1c_25c1, 0x2d7b_ca5c_acee_593e], [0xffff_54a3_0000_2159, 0x0000_1a53_ffff_47ad]), // saddlbt z0.s, z1.h, z2.h
        (0x45c2_8020, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x0000_0001_8000_0000, 0xffff_fffe_7fff_ffff], [0x8000_0000_0000_0003, 0x7fff_ffff_ffff_fffc], [0xffff_ffff_0000_0000, 0x0000_0000_ffff_fffe]), // saddlbt z0.d, z1.s, z2.s
        (0x45c2_8020, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0xffff_ffff_0000_0000, 0xffff_ffff_0000_0000]), // saddlbt z0.d, z1.s, z2.s
        (0x45c2_8020, [0x8740_88b0_0226_b791, 0xc19b_7f4c_6a6a_b667], [0xf36c_76ae_d11d_31f9, 0x4783_b461_e11e_f546], [0x9261_5077_cd65_1183, 0x7a2c_6131_e71f_2784], [0xffff_ffff_637e_8270, 0x0000_0000_5b4b_5677]), // saddlbt z0.d, z1.s, z2.s
    ]);
}

#[test]
fn ssublbt() {
    #[rustfmt::skip]
    check_sve_rows(&[
        (0x4542_8820, [0xff9c_0064_8000_7fff, 0xff9c_0064_8000_7fff], [0x7fff_8005_fe7f_0180, 0x7fff_8005_fe7f_0180], [0xf97f_0280_7ffc_8003, 0xf97f_0280_7ffc_8003], [0x0006_0003_0000_0000, 0x0006_0003_0000_0000]), // ssublbt z0.h, z1.b, z2.b
        (0x4542_8820, [0xffff_0000_8000_7fff, 0xffff_0000_8000_7fff], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssublbt z0.h, z1.b, z2.b
        (0x4542_8820, [0x2bdc_04fe_6a96_07fe, 0xe6e3_4483_e314_ab78], [0x677a_0b37_76fe_8a64, 0x9081_423b_5e47_0009], [0x337b_a2e0_645d_b25c, 0x9830_a6cb_633b_0246], [0x0047_0095_ff9a_00b2, 0xffe9_0095_ffe4_0007]), // ssublbt z0.h, z1.b, z2.b
        (0x4582_8820, [0x8000_0000_7fff_ffff, 0xffff_ff9c_0000_0064], [0xfffe_7fff_0001_8000, 0x7fff_ffff_8000_0005], [0x7fff_fffc_8000_0003, 0xfff9_7fff_0002_8000], [0x0000_0000_0000_0000, 0x0000_0006_0000_0003]), // ssublbt z0.s, z1.h, z2.h
        (0x4582_8820, [0x8000_0000_7fff_ffff, 0xffff_ffff_0000_0000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssublbt z0.s, z1.h, z2.h
        (0x4582_8820, [0x9a7f_8f6b_8ebf_e716, 0xf50f_a733_b8c6_470d], [0xf047_f3d0_db33_ddc4, 0xd5e8_c3ae_0334_d835], [0x1702_16f7_5fbd_850f, 0x24c9_82eb_ecde_90c6], [0xffff_dcce_ffff_7e07, 0xffff_9ee5_ffff_eb57]), // ssublbt z0.s, z1.h, z2.h
        (0x45c2_8820, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x0000_0001_8000_0000, 0xffff_fffe_7fff_ffff], [0x8000_0000_0000_0003, 0x7fff_ffff_ffff_fffc], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssublbt z0.d, z1.s, z2.s
        (0x45c2_8820, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssublbt z0.d, z1.s, z2.s
        (0x45c2_8820, [0x44e8_d14c_5f0e_1de2, 0x2a9e_3e48_cdd4_a852], [0x5d31_b317_1834_475d, 0x86ce_4cd9_33c3_67d3], [0xc45c_7cff_4705_45b5, 0xdfea_d4d4_0045_3021], [0x0000_0000_53d7_ca5e, 0x0000_0000_53d8_92ff]), // ssublbt z0.d, z1.s, z2.s
    ]);
}

#[test]
fn ssubltb() {
    #[rustfmt::skip]
    check_sve_rows(&[
        (0x4542_8c20, [0xff9c_0064_8000_7fff, 0xff9c_0064_8000_7fff], [0x7fff_8005_fe7f_0180, 0x7fff_8005_fe7f_0180], [0xf97f_0280_7ffc_8003, 0xf97f_0280_7ffc_8003], [0x0000_0000_0002_fffe, 0x0000_0000_0002_fffe]), // ssubltb z0.h, z1.b, z2.b
        (0x4542_8c20, [0xffff_0000_8000_7fff, 0xffff_0000_8000_7fff], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssubltb z0.h, z1.b, z2.b
        (0x4542_8c20, [0x9dbc_30cb_d332_bf49, 0x0cfe_7f37_3492_d5f5], [0xe480_cb52_9be0_3510, 0xb500_64e0_7702_7ee6], [0x585c_e554_c4fc_2459, 0x01e6_9748_5717_b7c7], [0xff88_ff77_ff9f_ffdc, 0xffcf_001c_0060_00b7]), // ssubltb z0.h, z1.b, z2.b
        (0x4582_8c20, [0x8000_0000_7fff_ffff, 0xffff_ff9c_0000_0064], [0xfffe_7fff_0001_8000, 0x7fff_ffff_8000_0005], [0x7fff_fffc_8000_0003, 0xfff9_7fff_0002_8000], [0x0000_0002_ffff_fffe, 0x0000_0000_0000_0000]), // ssubltb z0.s, z1.h, z2.h
        (0x4582_8c20, [0x8000_0000_7fff_ffff, 0xffff_ffff_0000_0000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssubltb z0.s, z1.h, z2.h
        (0x4582_8c20, [0x3505_2503_441d_60e8, 0x69bb_eb2b_7f83_6cb4], [0x0d11_61a3_16ee_91e8, 0x2bfc_f2e1_3730_e857], [0x6fb0_8c31_a1c4_318d, 0x7522_1401_5e16_60ef], [0x0000_80e0_ffff_e561, 0x0000_17fb_ffff_d641]), // ssubltb z0.s, z1.h, z2.h
        (0x45c2_8c20, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x0000_0001_8000_0000, 0xffff_fffe_7fff_ffff], [0x8000_0000_0000_0003, 0x7fff_ffff_ffff_fffc], [0xffff_ffff_ffff_fffe, 0x0000_0000_0000_0002]), // ssubltb z0.d, z1.s, z2.s
        (0x45c2_8c20, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x0000_0000_0000_0000, 0x0000_0000_0000_0000]), // ssubltb z0.d, z1.s, z2.s
        (0x45c2_8c20, [0x98d9_aef8_007d_5714, 0x99c0_055a_6c9c_bde7], [0x8732_2678_8b8b_454e, 0xac2e_e56c_2cf7_3c45], [0xf455_9ae9_0317_13b0, 0xef5a_511a_858d_740b], [0xffff_ffff_841b_12c8, 0x0000_0000_26a1_7161]), // ssubltb z0.d, z1.s, z2.s
    ]);
}

#[test]
fn sqdmlalbt() {
    #[rustfmt::skip]
    check_sve_rows(&[
        (0x4442_0820, [0xff9c_0064_8000_7fff, 0xff9c_0064_8000_7fff], [0x7fff_8005_fe7f_0180, 0x7fff_8005_fe7f_0180], [0xf97f_0280_7ffc_8003, 0xf97f_0280_7ffc_8003], [0xffaa_0078_fe02_7fff, 0xffaa_0078_fe02_7fff]), // sqdmlalbt z0.h, z1.b, z2.b
        (0x4442_0820, [0xffff_0000_8000_7fff, 0xffff_0000_8000_7fff], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x7ffe_7fff_ffff_7fff, 0x7ffe_7fff_ffff_7fff]), // sqdmlalbt z0.h, z1.b, z2.b
        (0x4442_0820, [0xfe0f_b3bf_5ebc_de5a, 0x5286_3619_f456_4e2b], [0x7d30_d583_0a7f_de9b, 0x3865_38cb_982b_64bb], [0xbafc_f838_5bfb_6881, 0xebfe_ad14_505c_7173], [0xe3cf_bb8f_7fff_8c4a, 0x41f4_5877_0f36_1141]), // sqdmlalbt z0.h, z1.b, z2.b
        (0x4482_0820, [0x8000_0000_7fff_ffff, 0xffff_ff9c_0000_0064], [0xfffe_7fff_0001_8000, 0x7fff_ffff_8000_0005], [0x7fff_fffc_8000_0003, 0xfff9_7fff_0002_8000], [0xfffe_0002_7fff_ffff, 0xffff_ffaa_0000_0078]), // sqdmlalbt z0.s, z1.h, z2.h
        (0x4482_0820, [0x8000_0000_7fff_ffff, 0xffff_ffff_0000_0000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0xffff_ffff_7fff_ffff, 0x7fff_fffe_7fff_ffff]), // sqdmlalbt z0.s, z1.h, z2.h
        (0x4482_0820, [0x24af_0f0b_dcf8_72c0, 0xfeda_c4a6_6729_3c03], [0xbbde_4565_4ec8_a5ef, 0x0c58_1ac8_f54f_7aac], [0x8fce_e385_bf13_b160, 0x1dd5_3721_a0b7_6e98], [0xe7db_9397_0aa7_b63a, 0x0518_a576_0bd7_9deb]), // sqdmlalbt z0.s, z1.h, z2.h
        (0x44c2_0820, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x0000_0001_8000_0000, 0xffff_fffe_7fff_ffff], [0x8000_0000_0000_0003, 0x7fff_ffff_ffff_fffc], [0x7fff_ffff_ffff_ffff, 0xffff_fffe_0000_0002]), // sqdmlalbt z0.d, z1.s, z2.s
        (0x44c2_0820, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x7fff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff]), // sqdmlalbt z0.d, z1.s, z2.s
        (0x44c2_0820, [0x627f_e439_3642_d4f5, 0xa96b_54ac_f544_efdb], [0xfc8a_db0a_6124_a24e, 0x3564_b689_a98f_2501], [0x906e_9c8a_4ef1_f8bf, 0xd679_5496_e286_dff8], [0x0dd3_c87d_d298_e10d, 0xc576_6cba_403e_f507]), // sqdmlalbt z0.d, z1.s, z2.s
    ]);
}

#[test]
fn sqdmlslbt() {
    #[rustfmt::skip]
    check_sve_rows(&[
        (0x4442_0c20, [0xff9c_0064_8000_7fff, 0xff9c_0064_8000_7fff], [0x7fff_8005_fe7f_0180, 0x7fff_8005_fe7f_0180], [0xf97f_0280_7ffc_8003, 0xf97f_0280_7ffc_8003], [0xff8e_0050_8000_0000, 0xff8e_0050_8000_0000]), // sqdmlslbt z0.h, z1.b, z2.b
        (0x4442_0c20, [0xffff_0000_8000_7fff, 0xffff_0000_8000_7fff], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8080_8080_8080_8080, 0x8080_8080_8080_8080], [0x8000_8001_8000_0000, 0x8000_8001_8000_0000]), // sqdmlslbt z0.h, z1.b, z2.b
        (0x4442_0c20, [0x8b39_000d_670a_2f33, 0x774b_b3dd_6f60_1187], [0x0bef_7917_0386_79b1, 0x1a1e_80dd_1dd0_22eb], [0x6ed6_e38a_037a_d9af, 0x8421_d5c4_587b_f6e1], [0x99d5_0543_69e6_1721, 0x7fff_a81b_7fff_0fe3]), // sqdmlslbt z0.h, z1.b, z2.b
        (0x4482_0c20, [0x8000_0000_7fff_ffff, 0xffff_ff9c_0000_0064], [0xfffe_7fff_0001_8000, 0x7fff_ffff_8000_0005], [0x7fff_fffc_8000_0003, 0xfff9_7fff_0002_8000], [0x8000_0000_0000_0000, 0xffff_ff8e_0000_0050]), // sqdmlslbt z0.s, z1.h, z2.h
        (0x4482_0c20, [0x8000_0000_7fff_ffff, 0xffff_ffff_0000_0000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_8000_8000_8000, 0x8000_8000_8000_8000], [0x8000_0000_0000_0000, 0x8000_0000_8000_0001]), // sqdmlslbt z0.s, z1.h, z2.h
        (0x4482_0c20, [0x3280_2b62_48bd_9bdf, 0xcc25_18e8_f88f_be70], [0x62a7_da03_0c08_2529, 0x10cc_4687_da0b_6e66], [0x74be_bdac_3e2a_8148, 0x58fd_5b66_b2b3_de7c], [0x5525_d6ee_36b1_8e6b, 0x9b1c_e212_3b3b_83cc]), // sqdmlslbt z0.s, z1.h, z2.h
        (0x44c2_0c20, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x0000_0001_8000_0000, 0xffff_fffe_7fff_ffff], [0x8000_0000_0000_0003, 0x7fff_ffff_ffff_fffc], [0x0000_0000_0000_0000, 0x8000_0000_0000_0000]), // sqdmlslbt z0.d, z1.s, z2.s
        (0x44c2_0c20, [0x7fff_ffff_ffff_ffff, 0x8000_0000_0000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x8000_0000_8000_0000, 0x8000_0000_8000_0000], [0x0000_0000_0000_0000, 0x8000_0000_0000_0000]), // sqdmlslbt z0.d, z1.s, z2.s
        (0x44c2_0c20, [0x1241_4daa_ec66_2f10, 0xa213_93d3_3869_0beb], [0xd721_5eff_2613_687f, 0xe1af_6e06_64d6_c82b], [0x6bb4_b839_c4d0_3f9f, 0xa1e5_f28b_c9b4_c6c0], [0xf237_5238_f4f3_1682, 0xec35_d50d_71cc_6139]), // sqdmlslbt z0.d, z1.s, z2.s
    ]);
}
