//! Armv8-A atomic and exclusive litmus test suite (`#1096` M1).
//!
//! Named external references:
//! - Allowed/forbidden outcome sets: Arm Architecture Reference Manual (Armv8-A, DDI 0487, Section B2.3).
//! - Binary sanity check: `qemu-aarch64` 8.2.2 on `x86_64` Linux ran `tests/linux-elf/bin/litmus.elf`
//!   and exited 0 with stdout equal to `LITMUS_EXPECTED`.
//!
//! Because guest threads run sequentially on one host thread, the emulator satisfies sequential
//! consistency (a strict subset of Armv8-A). Weak non-SC behaviours permitted on real Arm hardware
//! are never generated; passing here records that forbidden outcomes never appear and that
//! `LDAXR`/`STLXR`, `LDADDAL`, and `CASAL` increment races stay exact across thread switches.

use super::runner::{Options, Report, Stop, run};
use super::syscalls::Output;
use crate::cpu::CpuTier;

const LITMUS: &[u8] = include_bytes!("../../tests/linux-elf/bin/litmus.elf");

const LITMUS_EXPECTED: &str = "\
mp_dmb_forbidden=0\n\
mp_rel_acq_forbidden=0\n\
sb_dmb_forbidden=0\n\
lb_dmb_forbidden=0\n\
iriw_dmb_forbidden=0\n\
ldaxr_stlxr=4000\n\
ldaddal=4000\n\
casal=4000\n";

const TIERS: [CpuTier; 3] = [CpuTier::Interpreter, CpuTier::Tier3, CpuTier::Tier4];
const SEEDS: [u64; 5] = [1, 7, 42, 1337, 9999];

#[derive(Default)]
struct Capture {
    out: Vec<u8>,
}

impl Output for Capture {
    fn write(&mut self, fd: u64, data: &[u8]) {
        if fd != 2 {
            self.out.extend_from_slice(data);
        }
    }
}

fn run_litmus(tier: CpuTier, seed: Option<u64>) -> (Report, String) {
    let argv = vec!["litmus".to_string()];
    let mut cap = Capture::default();
    let opts = Options {
        tier,
        seed,
        ..Options::default()
    };
    let report = run(LITMUS, &argv, &opts, &mut cap, &mut |_| {});
    (report, String::from_utf8_lossy(&cap.out).into_owned())
}

#[test]
fn armv8_litmus_suite_passes_on_all_tiers_and_seeds() {
    for tier in TIERS {
        let (report, out) = run_litmus(tier, None);
        assert_eq!(report.stop, Stop::Exited(0), "{tier:?} default: {report:?}\n{out}");
        assert_eq!(out, LITMUS_EXPECTED, "{tier:?} default");
        for seed in SEEDS {
            let (report, out) = run_litmus(tier, Some(seed));
            assert_eq!(report.stop, Stop::Exited(0), "{tier:?} seed={seed}: {report:?}\n{out}");
            assert_eq!(out, LITMUS_EXPECTED, "{tier:?} seed={seed}");
        }
    }
}

#[test]
fn armv8_litmus_suite_seeded_runs_replay_identically() {
    for tier in TIERS {
        let (a, out_a) = run_litmus(tier, Some(42));
        let (b, out_b) = run_litmus(tier, Some(42));
        assert_eq!(a.stop, Stop::Exited(0), "{tier:?}: {a:?}\n{out_a}");
        assert_eq!(out_a, LITMUS_EXPECTED, "{tier:?}");
        assert_eq!(out_a, out_b, "{tier:?}: same seed replays same output");
        // Tier-4 instruction counts are not deterministic (docs/LIMITS.md).
        if tier != CpuTier::Tier4 {
            assert_eq!(
                a.instructions, b.instructions,
                "{tier:?}: same seed replays same instruction count"
            );
        }
    }
    let (a, _) = run_litmus(CpuTier::Interpreter, Some(42));
    let (c, out_c) = run_litmus(CpuTier::Interpreter, Some(7));
    assert_eq!(out_c, LITMUS_EXPECTED);
    assert_ne!(
        a.instructions, c.instructions,
        "seeds 42 and 7 must interleave the litmus threads differently"
    );
}
