use std::process::Command;

#[test]
fn linux_deterministic_clock_cli_repeats_the_same_output() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/clock.elf");
    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(["run-elf", fixture, "--deterministic", "--cpu=tier3"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(
            output.stdout,
            b"realtime=1700000000:0\nmonotonic=0:1000000\nraw=0:2000000\nboottime=0:3000000\n"
        );
    }
}

#[test]
fn linux_seed_flag_replays_the_same_thread_schedule() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/threads.elf");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(["run-elf", fixture, "--cpu=tier3"])
            .args(extra)
            .output()
            .unwrap()
    };
    let a = run(&["--seed=42"]);
    let b = run(&["--seed=42"]);
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    assert_eq!(a.stdout, b.stdout, "the same seed replays the same guest output");
    assert_eq!(
        a.stderr, b.stderr,
        "the same seed replays the same engine line (instruction count)"
    );
    let bad = run(&["--seed=not-a-number"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("bad --seed value"));
}

#[test]
fn linux_guest_arguments_after_separator_are_not_host_options() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/args.elf");
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "run-elf",
            fixture,
            "--cpu=tier3",
            "--",
            "--cpu=tier4",
            "--present=headless",
            "--sdmc=/guest",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4)); // fixture exits with argc
    let expected = format!(
        "argc=4\nargv: {fixture}\nargv: --cpu=tier4\nargv: --present=headless\nargv: --sdmc=/guest\npagesz=4096\n"
    );
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(String::from_utf8_lossy(&output.stderr).contains("engine=Tier-3"));
}

#[test]
fn fuzzer_rejects_empty_trace_instead_of_reporting_zero_mismatches_as_success() {
    let path = std::env::temp_dir().join(format!("ounce_empty_trace_{}.txt", std::process::id()));
    std::fs::write(&path, b"").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["fuzz-replay", path.to_str().unwrap()])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("no cases"));
}

#[test]
fn fuzzer_does_not_ignore_trace_read_errors() {
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["fuzz-replay", std::env::temp_dir().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn fuzzer_rejects_zero_generated_cases() {
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["fuzz-replay", "--engine-vs-engine", "--count", "0"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn fuzzer_fails_when_the_engine_accepts_a_host_undefined_word() {
    let path = std::env::temp_dir().join(format!("ounce_undefined_trace_{}.txt", std::process::id()));
    // A deliberately contradictory reference: MOV X0,#1 is implemented, not UNDEFINED.
    std::fs::write(&path, b"U d2800020\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["fuzz-replay", path.to_str().unwrap()])
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("emulator runs a word the host calls UNDEFINED: 1"));
}

fn mov_trace(expected_x0: u64) -> String {
    let input = vec!["0".to_string(); 63].join(" ");
    let mut output = vec!["0".to_string(); 63];
    output[0] = format!("{expected_x0:x}");
    format!("T d2800020 0 {input} => 0 0 {}\n", output.join(" "))
}

#[test]
fn first_instruction_difference_retains_the_actual_execution_and_replay_input() {
    let root = std::env::temp_dir().join(format!("ounce_dossier_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let trace = root.join("input.trace");
    let bundle = root.join("first-difference");
    // First case agrees; the second and third deliberately contradict MOV X0,#1.
    std::fs::write(&trace, mov_trace(1) + &mov_trace(2) + &mov_trace(3)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "fuzz-replay",
            "--engine",
            "tier3",
            "--first-difference",
            bundle.to_str().unwrap(),
            trace.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        bundle.join("diagnosis.json").exists(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(bundle.join("diagnosis.json")).unwrap()).unwrap();
    assert_eq!(report["line_number"], 2);
    assert_eq!(report["word"], "0xd2800020");
    assert_eq!(report["input"]["x"][0], "0x0000000000000000");
    assert_eq!(report["reference"]["x"][0], "0x0000000000000002");
    assert_eq!(report["actual"]["x"][0], "0x0000000000000001");
    assert_eq!(
        std::fs::read_to_string(bundle.join("case.trace")).unwrap(),
        mov_trace(2)
    );
    // The bundle is immutable; rerunning never overwrites the original diagnosis.
    let before = std::fs::read(bundle.join("diagnosis.json")).unwrap();
    let again = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "fuzz-replay",
            "--first-difference",
            bundle.to_str().unwrap(),
            trace.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(2));
    assert_eq!(std::fs::read(bundle.join("diagnosis.json")).unwrap(), before);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn instruction_dossier_replay_checks_bytes_and_distinguishes_reproduction_from_correctness() {
    let root = std::env::temp_dir().join(format!("ounce_replay_{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let trace = root.join("input.trace");
    let bundle = root.join("bundle");
    std::fs::write(&trace, mov_trace(2)).unwrap();
    let saved = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "fuzz-replay",
            "--engine",
            "tier3",
            "--first-difference",
            bundle.to_str().unwrap(),
            trace.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(saved.status.code(), Some(1));
    let replay = || {
        Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(["replay-instruction", bundle.to_str().unwrap()])
            .output()
            .unwrap()
    };
    let result = replay();
    assert_eq!(result.status.code(), Some(0));
    assert!(
        result.stdout.starts_with(b"{"),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["replay_verdict"], "reproduced");
    assert_eq!(report["reference_verdict"], "mismatch");
    // Corrupting retained input must fail before execution, even if it is valid ARM64.
    std::fs::write(bundle.join("case.trace"), mov_trace(3)).unwrap();
    let corrupt = replay();
    assert_eq!(corrupt.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&corrupt.stderr).contains("hash mismatch"));
    std::fs::write(bundle.join("case.trace"), mov_trace(2)).unwrap();
    let file = bundle.join("diagnosis.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    manifest["reference"]["x"][0] = "0x0000000000000063".into();
    std::fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert_eq!(replay().status.code(), Some(2));
    manifest["reference"]["x"][0] = "0x0000000000000002".into();
    manifest["actual"]["x"][0] = "0x0000000000000009".into();
    std::fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let changed = replay();
    assert_eq!(changed.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&changed.stdout).unwrap();
    assert_eq!(report["replay_verdict"], "changed");
    // Model a valid historical record whose word the current decoder cannot execute.
    // The record is synthetic; changed runtime behavior is distinct from corrupt bytes.
    use sha2::{Digest, Sha256};
    let unsupported = mov_trace(2).replace("d2800020", "00000000");
    std::fs::write(bundle.join("case.trace"), unsupported.as_bytes()).unwrap();
    manifest["word"] = "0x00000000".into();
    // sha2 0.11's digest array does not implement LowerHex; format the bytes directly.
    let case_sha256: String = Sha256::digest(unsupported.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    manifest["case_sha256"] = case_sha256.into();
    std::fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let stopped = replay();
    assert_eq!(stopped.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&stopped.stdout).unwrap();
    assert_eq!(report["replay_verdict"], "changed");
    assert_eq!(report["reference_verdict"], "not-compared");
    std::fs::remove_dir_all(root).unwrap();
}

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn run_elf_sve_vl_flag_refuses_what_it_cannot_run() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/args.elf");
    let bad = run_cli(&["run-elf", fixture, "--sve-vl=512"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("bad --sve-vl value '512' (128 or 256)"));
    let compiled = run_cli(&["run-elf", fixture, "--sve-vl=256", "--cpu=tier3"]);
    assert_eq!(compiled.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&compiled.stderr).contains("--sve-vl=256 runs on the interpreter"));
    let wide = run_cli(&["run-elf", fixture, "--sve-vl=256"]);
    assert_eq!(wide.status.code(), Some(1)); // fixture exits with argc
    assert!(String::from_utf8_lossy(&wide.stderr).contains("engine=Interpreter"));
}

#[test]
fn run_elf_missing_elf_names_the_path_and_is_a_load_error() {
    let output = run_cli(&["run-elf", "/nonexistent/x.elf"]);
    assert_eq!(output.status.code(), Some(72));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot read /nonexistent/x.elf"), "{stderr}");
}

#[test]
fn run_elf_extra_argument_names_it_and_points_at_the_separator() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/exitcode.elf");
    let output = run_cli(&["run-elf", fixture, "extra"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unexpected argument 'extra' (guest arguments go after `--`)"),
        "{stderr}"
    );
}

#[test]
fn run_elf_unreadable_stdin_file_names_the_path() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/exitcode.elf");
    let output = run_cli(&["run-elf", fixture, "--stdin=/nonexistent/in.txt"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("failed to open stdin file '/nonexistent/in.txt'"),
        "{stderr}"
    );
}

/// A reader that goes away (`run-elf prog 2>&1 | head -c0`) does not change the guest's exit status.
#[test]
fn run_elf_keeps_the_guest_exit_status_when_stderr_is_closed() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/exitcode.elf");
    let open = run_cli(&["run-elf", fixture]).status.code();
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let closed = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", fixture, "--dump-regs"])
        .stdout(std::process::Stdio::null())
        .stderr(writer)
        .status()
        .unwrap();
    assert_eq!(closed.code(), open);
}

#[test]
fn bare_command_prints_a_start_screen_and_runs_nothing() {
    let output = run_cli(&[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(stdout.contains("ounce-core ui") && stdout.contains("ounce-core help"));
    assert!(!stdout.contains("Stage 1/"), "the demo must not start");
    assert!(stdout.lines().count() < 14);
}

#[test]
fn unknown_command_is_a_usage_error_with_a_suggestion() {
    let output = run_cli(&["run-el"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown command 'run-el'") && stderr.contains("Did you mean 'run-elf'?"));
    let removed = run_cli(&["run-nro", "x.nro"]);
    assert_eq!(removed.status.code(), Some(2), "the Switch homebrew commands are gone");
}

/// `run-elf` writes an `ounce.run.v1` file; its field set must match the schema document (#473).
#[test]
fn run_elf_writes_an_ounce_run_v1_report_and_dumps_registers() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/exitcode.elf");
    let report = std::env::temp_dir().join(format!("ounce_run_elf_report_{}.json", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", elf, "--cpu=tier3", "--dump-regs"])
        .arg(format!("--report-json={}", report.display()))
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(42),
        "the process status is still the guest's"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("[run-elf] registers at stop: pc=0x") && stderr.contains("x0=0x000000000000002a"),
        "{stderr}"
    );
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    std::fs::remove_file(&report).unwrap();
    assert_eq!(json["schema"], "ounce.run.v1");
    assert_eq!(json["stop_kind"], "clean_exit");
    assert_eq!(json["exit_code"], 0);
    assert_eq!(json["guest_exit_status"], 42);
    assert_eq!(json["tier"], "tier3");
    assert!(json["insns_executed"].as_u64().unwrap() > 0);
    assert!(
        json["sp"].as_u64().is_some_and(|sp| sp != 0 && sp % 16 == 0),
        "run-elf reports the stack pointer: {json}"
    );
    assert!(json["lr"].is_u64(), "run-elf reports the link register: {json}");
    let doc = include_str!("../docs/OUNCE_RUN_V1_SCHEMA.md");
    let fields = doc
        .split("## Schema Fields")
        .nth(1)
        .unwrap()
        .split("\n---")
        .next()
        .unwrap();
    for key in json.as_object().unwrap().keys() {
        assert!(
            fields.contains(&format!("| `{key}` |")),
            "{key} is not in docs/OUNCE_RUN_V1_SCHEMA.md"
        );
    }
}

#[test]
fn version_banner_is_neutral_and_shows_features() {
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ARM64 EXECUTION & VERIFICATION RUNTIME"));
    assert!(!stdout.contains("TEGRA T239 HARDWARE & RUNTIME SYSTEM PROFILE"));
    assert!(stdout.contains("native-jit"));
    assert!(stdout.contains("Execution Engines"), "{stdout}");

    for forbidden in [
        "[ Graphics Emulation ]",
        "[ Guest Memory Model ]",
        "[ Audio and Input Emulation ]",
        "[ Homebrew Formats & Storage ]",
        "[ Horizon OS 64-bit Microkernel & HLE Services ]",
        "OunceCake",
        "Joy-Con",
        "Handheld",
        "Docked",
        "NRO",
        "Horizon",
        "Nintendo",
        "nce (native)",
        "host-io",
    ] {
        assert!(
            !stdout.contains(forbidden),
            "unexpected '{forbidden}' in --version output:\n{stdout}"
        );
    }
}

#[test]
fn help_and_info_describe_the_actual_execution_model() {
    let help = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    let run_elf_line = help
        .lines()
        .find(|line| line.contains("run-elf"))
        .unwrap_or_else(|| panic!("missing run-elf line:\n{help}"));
    for flag in [
        "--cpu=interpreter|tier3|tier4|native",
        "--max-insns=N",
        "--trace-syscalls",
        "--deterministic",
        "--dump-regs",
        "--report-json=<path>",
        "--stdin[=<path>]",
        "--root=<dir>",
    ] {
        assert!(run_elf_line.contains(flag), "missing '{flag}' in: {run_elf_line}");
    }
    for gone in ["run-nro", ".nro", "Joy-Con", "--present", "--sdmc", "demo game"] {
        assert!(!help.contains(gone), "{gone}: {help}");
    }
    assert!(help.contains("fuzz-replay"), "short help omits fuzz-replay:\n{help}");

    let info = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("info")
        .output()
        .unwrap();
    assert!(info.status.success());
    let info = String::from_utf8_lossy(&info.stdout);
    let arch_pos = info
        .find("Bounded program testing; guest threads run one at a time")
        .unwrap_or_else(|| panic!("missing arch line:\n{info}"));
    let engines_pos = info
        .find("Execution Engines")
        .unwrap_or_else(|| panic!("missing Execution Engines line:\n{info}"));
    assert!(arch_pos < engines_pos, "{info}");
    assert!(!info.contains("NRO homebrew runtime"), "{info}");
    assert!(!info.contains("Horizon"), "{info}");
    assert!(!info.contains("Octa-Core Preemptive Multi-Core Scheduler"), "{info}");
    assert!(!info.contains("Tegra T239 Custom"), "{info}");
    assert!(!info.contains("Preemptive Multi-Threaded Scheduler"), "{info}");
    assert!(!info.contains("Joy-Con"), "{info}");
    assert!(!info.contains("OunceCake"), "{info}");
    assert!(!info.contains("[ Graphics Emulation ]"), "{info}");
    assert!(
        !info.contains("[ Horizon OS 64-bit Microkernel & HLE Services ]"),
        "{info}"
    );
}

#[test]
fn run_elf_diverge_and_trace_diff_print_usage_on_help() {
    let help = [
        ["run-elf", "--help"],
        ["run-elf", "-h"],
        ["diverge", "--help"],
        ["diverge", "-h"],
        ["trace-diff", "--help"],
        ["trace-diff", "-h"],
    ];
    for args in help {
        let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(
            stdout.contains(&format!("usage: ounce-core {}", args[0])),
            "{args:?}: {stdout}"
        );
    }
}

#[test]
fn census_prints_usage_on_help_and_rejects_unknown_options() {
    const USAGE: &str = "usage: census [--min-count N] [--json] [--top N] [--mask HEX] <file-or-dir>...";

    for flag in ["--help", "-h"] {
        let output = run_cli(&["census", flag]);
        assert!(output.status.success(), "{flag}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), USAGE);
    }

    let output = run_cli(&["census", "--no-such-flag", "some.elf"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("census: unknown option '--no-such-flag'") && stderr.contains(USAGE),
        "{stderr}"
    );
}

#[test]
fn census_rejects_bad_and_missing_flag_values() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/hello.elf");
    for (flag, value) in [("--top", "abc"), ("--min-count", "abc"), ("--mask", "zz")] {
        let output = run_cli(&["census", flag, value, elf]);
        assert_eq!(output.status.code(), Some(2), "{flag} {value}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("census: bad value '{value}' for {flag}")),
            "{stderr}"
        );
    }
    let output = run_cli(&["census", "--top"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("census: --top needs a value"), "{stderr}");

    for mask in ["0xFFE0FC00", "FFE0FC00"] {
        let output = run_cli(&["census", "--top", "3", "--mask", mask, elf]);
        assert_eq!(output.status.code(), Some(0), "{mask}: {output:?}");
    }
}

#[test]
fn help_after_the_guest_separator_reaches_the_program() {
    let missing = std::env::temp_dir().join(format!("ounce_help_{}_not_created.elf", std::process::id()));
    let missing = missing.to_str().unwrap();
    for args in [
        ["run-elf", missing, "--", "--help"],
        ["diverge", missing, "--", "--help"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("usage:"),
            "{args:?}: {output:?}"
        );
    }
}

#[test]
fn unallocated_words_from_mutated_binaries_end_in_sigill_on_every_engine() {
    // A minimal static ELF: `movz x0, #0`, then the word. An Apple M3 under Linux dies with SIGILL (132).
    for word in [0xdb13_1908u32, 0xcc88_0169, 0x778a_8261, 0x0920_58a5] {
        let mut elf = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
        elf.resize(16, 0);
        elf.extend_from_slice(&[2, 0, 183, 0, 1, 0, 0, 0]); // ET_EXEC, EM_AARCH64, version
        for v in [0x40_0078u64, 64, 0] {
            elf.extend_from_slice(&v.to_le_bytes()); // entry, phoff, shoff
        }
        elf.extend_from_slice(&0u32.to_le_bytes()); // flags
        for v in [64u16, 56, 1, 0, 0, 0] {
            elf.extend_from_slice(&v.to_le_bytes());
        }
        elf.extend_from_slice(&[1, 0, 0, 0, 5, 0, 0, 0]); // PT_LOAD, R+X
        for v in [0u64, 0x40_0000, 0x40_0000, 0x80, 0x80, 0x1000] {
            elf.extend_from_slice(&v.to_le_bytes());
        }
        elf.extend_from_slice(&0xd280_0000u32.to_le_bytes());
        elf.extend_from_slice(&word.to_le_bytes());
        let path = std::env::temp_dir().join(format!("ounce_sigill_{word:08x}_{}.elf", std::process::id()));
        std::fs::write(&path, &elf).unwrap();
        for engine in ["interpreter", "tier3", "tier4"] {
            if engine == "tier4" && !cfg!(feature = "native-jit") {
                continue; // a Tier-4 request is refused without the feature
            }
            let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
                .args(["run-elf", path.to_str().unwrap(), &format!("--cpu={engine}")])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(132), "{word:#010x} {engine}: {stderr}");
        }
        std::fs::remove_file(path).unwrap();
    }
}

/// A Tier-4 request in a build without native-jit is a usage error, not a quiet Tier-3 run.
#[cfg(not(feature = "native-jit"))]
#[test]
fn tier4_request_without_the_feature_is_refused() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/args.elf");
    let output = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", fixture, "--cpu=tier4"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("Tier-4 needs a build with --features native-jit"), "{err}");
}
