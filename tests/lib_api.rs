use ounce_core::{EngineKind, RunOptions, RunOutput, StopClass, run_elf, run_elf_captured};
use std::path::PathBuf;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

#[test]
fn library_run_elf_returns_typed_stop_report() {
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/exitcode.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Tier3,
        deterministic: true,
        ..RunOptions::default()
    };
    let report = run_elf(&bytes, &opts);
    assert_eq!(report.stop_class(), StopClass::CleanExit);
    assert_eq!(report.guest_exit_status, Some(42));
    assert_eq!(report.to_json()["schema"], "ounce.run.v1");
}

#[test]
fn library_run_elf_runs_static_pie() {
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/pie.elf")).unwrap();
    for engine in [EngineKind::Interpreter, EngineKind::Tier3] {
        let opts = RunOptions {
            engine,
            deterministic: true,
            ..RunOptions::default()
        };
        let report = run_elf(&bytes, &opts);
        assert_eq!(report.stop_class(), StopClass::CleanExit, "{engine:?}: {report:?}");
        assert_eq!(report.guest_exit_status, Some(0), "{engine:?}: {report:?}");
    }
}

#[test]
fn library_run_options_defaults_and_engine_kinds_are_pinned() {
    let defaults = RunOptions::default();
    assert_eq!(defaults.engine, EngineKind::Tier3);
    assert_eq!(defaults.max_instructions, 100_000_000);
    assert!(!defaults.deterministic);
    assert!(defaults.guest_args.is_empty());

    // Ensure all public EngineKind variants remain constructible and distinct.
    let kinds = [
        EngineKind::Interpreter,
        EngineKind::Tier3,
        EngineKind::Tier4,
        EngineKind::Native,
    ];
    for i in 0..kinds.len() {
        for j in (i + 1)..kinds.len() {
            assert_ne!(kinds[i], kinds[j]);
        }
    }
}

#[test]
fn library_run_elf_stop_classes_and_json_keys_match_contract_v1() {
    let baseline: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture("tests/contract/run-v1-keys.json")).unwrap()).unwrap();
    let expected_keys: std::collections::BTreeSet<String> =
        baseline["keys"].as_object().unwrap().keys().cloned().collect();

    // 1. UnhandledSvc (badsyscall.elf -> syscall 280, exit_code 14)
    let bad_svc = std::fs::read(fixture("tests/linux-elf/bin/badsyscall.elf")).unwrap();
    let r_svc = run_elf(&bad_svc, &RunOptions::default());
    assert_eq!(r_svc.stop_class(), StopClass::UnhandledSvc);
    assert_eq!(r_svc.exit_code, 14);
    assert_eq!(r_svc.svc_id, Some(280));
    let j_svc = r_svc.to_json();
    let keys_svc: std::collections::BTreeSet<String> = j_svc.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys_svc, expected_keys);

    // 2. LoaderError (non-ELF bytes -> exit_code 17, message populated)
    let r_load = run_elf(b"not an elf", &RunOptions::default());
    assert_eq!(r_load.stop_class(), StopClass::LoaderError);
    assert_eq!(r_load.exit_code, 17);
    assert!(r_load.message.is_some());
    let j_load = r_load.to_json();
    let keys_load: std::collections::BTreeSet<String> = j_load.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys_load, expected_keys);

    // 3. BudgetExhausted (max_instructions: 1 on exitcode.elf -> exit_code 16)
    let exit_elf = std::fs::read(fixture("tests/linux-elf/bin/exitcode.elf")).unwrap();
    let r_budget = run_elf(
        &exit_elf,
        &RunOptions {
            max_instructions: 1,
            ..RunOptions::default()
        },
    );
    assert_eq!(r_budget.stop_class(), StopClass::BudgetExhausted);
    assert_eq!(r_budget.exit_code, 16);
}

#[test]
fn library_run_elf_captured_keeps_stdout_and_stderr() {
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/io_streams.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        ..RunOptions::default()
    };
    let out: RunOutput = run_elf_captured(&bytes, &opts);
    assert_eq!(out.report.stop_class(), StopClass::CleanExit);
    assert_eq!(out.report.guest_exit_status, Some(7));
    assert_eq!(out.stdout, b"stdout line\n");
    assert_eq!(out.stderr, b"stderr line\n");
    assert!(!out.stdout_truncated);
    assert!(!out.stderr_truncated);
}

#[test]
fn library_run_elf_captured_caps_each_stream_and_flags_truncation() {
    const CAP: usize = 16 * 1024 * 1024;
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/io_streams.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        guest_args: vec!["big".to_string()],
        ..RunOptions::default()
    };
    let out = run_elf_captured(&bytes, &opts);
    assert_eq!(out.report.stop_class(), StopClass::CleanExit);
    assert_eq!(out.report.guest_exit_status, Some(7));
    // 257 blocks of 64 KiB is 16 MiB + 64 KiB: the stream stops exactly at the cap.
    assert_eq!(out.stdout.len(), CAP);
    assert!(out.stdout_truncated);
    assert!(out.stdout.starts_with(b"stdout line\n"));
    assert_eq!(out.stderr, b"stderr line\n");
    assert!(!out.stderr_truncated);
}

#[test]
fn library_run_elf_captured_caps_stderr_too() {
    const CAP: usize = 16 * 1024 * 1024;
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/io_streams.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        guest_args: vec!["bigerr".to_string()],
        ..RunOptions::default()
    };
    let out = run_elf_captured(&bytes, &opts);
    assert_eq!(out.report.stop_class(), StopClass::CleanExit);
    assert_eq!(out.report.guest_exit_status, Some(7));
    assert_eq!(out.stdout, b"stdout line\n");
    assert!(!out.stdout_truncated);
    // 257 blocks of 64 KiB past the line: stderr stops exactly at the cap.
    assert_eq!(out.stderr.len(), CAP);
    assert!(out.stderr_truncated);
    assert!(out.stderr.starts_with(b"stderr line\n"));
}

#[test]
fn library_run_elf_captured_does_not_flag_a_stream_that_exactly_fills_the_cap() {
    const CAP: usize = 16 * 1024 * 1024;
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/io_streams.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        guest_args: vec!["exact".to_string()],
        ..RunOptions::default()
    };
    let out = run_elf_captured(&bytes, &opts);
    assert_eq!(out.report.stop_class(), StopClass::CleanExit);
    assert_eq!(out.stdout.len(), CAP);
    assert_eq!(out.stderr.len(), CAP);
    // 256 x 64 KiB is exactly the cap, so the last write drops nothing and must not set the
    // flag (a `>=` comparison would).
    assert!(!out.stdout_truncated);
    assert!(!out.stderr_truncated);
}

#[test]
fn library_run_elf_behaviour_is_unchanged_by_capture() {
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/io_streams.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        ..RunOptions::default()
    };
    let plain = run_elf(&bytes, &opts);
    let captured = run_elf_captured(&bytes, &opts);
    assert_eq!(plain.stop_class(), StopClass::CleanExit);
    assert_eq!(plain.guest_exit_status, Some(7));
    assert_eq!(plain.to_json(), captured.report.to_json());
    assert_eq!(captured.stdout, b"stdout line\n");
    assert_eq!(captured.stderr, b"stderr line\n");
}

#[test]
fn library_run_elf_passes_guest_args_after_argv0() {
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/args.elf")).unwrap();
    let opts = RunOptions {
        engine: EngineKind::Interpreter,
        deterministic: true,
        guest_args: vec!["a".into(), "b".into()],
        ..RunOptions::default()
    };
    let out = run_elf_captured(&bytes, &opts);
    assert_eq!(out.report.stop_class(), StopClass::CleanExit);
    // args.elf exits with argc: `ounce-core` in argv[0], then the two guest args.
    assert_eq!(out.report.guest_exit_status, Some(3));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("argc=3\nargv: ounce-core\nargv: a\nargv: b\n"),
        "{stdout}"
    );
}

#[test]
fn library_run_elf_reports_a_memory_fault() {
    // Stores into its own read-execute text segment, as in src/linux/tests.rs.
    let bytes = std::fs::read(fixture("tests/linux-elf/bin/text-store-segv.elf")).unwrap();
    let opts = RunOptions {
        guest_args: vec!["primes".into(), "1000".into()],
        ..RunOptions::default()
    };
    let report = run_elf(&bytes, &opts);
    assert_eq!(report.stop_class(), StopClass::MemoryFault);
    // `memory_fault` is exit code 11 in docs/OUNCE_RUN_V1_SCHEMA.md.
    assert_eq!(report.exit_code, 11);
    assert_eq!(report.guest_exit_status, None);
    assert_eq!(report.to_json()["stop_kind"], "memory_fault");
}
