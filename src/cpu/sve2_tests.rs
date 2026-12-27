//! Replays `sve2_qemu.trace` on each engine: one `qemu-aarch64` result for each SVE/SVE2 data-processing form
//! outside the auto-vectorisation subset (#648), and the floating-point ones again under a non-default FPCR.
//! Registers, predicates, NZCV and the whole of FPSR are compared.

use crate::fuzz_replay::{Engine, Line, Outcome, parse_line, replay_on};

#[test]
fn sve2_data_processing_forms_match_qemu_on_all_tiers() {
    #[allow(unused_mut)]
    let mut engines = vec![Engine::Interp, Engine::Tier3];
    #[cfg(feature = "native-jit")]
    if crate::cpu::tier4::Tier4JitEngine::new().unavailable.is_none() {
        engines.push(Engine::Tier4);
    }
    let mut cases = 0;
    let mut wrong = Vec::new();
    for line in include_str!("sve2_qemu.trace").lines().filter(|l| !l.starts_with('#')) {
        let Ok(Line::Test(case)) = parse_line(line) else {
            panic!("not a test case: {line}");
        };
        cases += 1;
        for &engine in &engines {
            match replay_on(&case, engine).0 {
                Outcome::Ran(diffs, fpsr) if diffs.is_empty() && fpsr == case.fpsr_out => {}
                other => wrong.push(format!(
                    "{:08x} {engine:?}, FPSR {:#x} expected: {other:?}",
                    case.word, case.fpsr_out
                )),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} differences, first: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
    assert_eq!(cases, 384);
}
