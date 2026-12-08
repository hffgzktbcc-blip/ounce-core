//! `ounce-core diverge` and `trace-diff` end to end on AArch64 Linux programs.

use std::process::Command;

#[test]
fn a_missing_program_is_an_error_not_a_pass() {
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", "/no/such/file.elf"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn an_unknown_engine_is_a_usage_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", "x.elf", "--engine", "tier9"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn static_elf_diverges_cleanly_across_engines() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/basic_math.elf");
    let report = std::env::temp_dir().join(format!("ounce-diverge-elf-{}.json", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", elf, "--json"])
        .arg(&report)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout:\n{text}\nstderr:\n{err}");
    assert!(text.contains("interpreter: exit Some(42)"), "{text}");
    assert!(text.contains("Tier-3: exit Some(42)"), "{text}");
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    let _ = std::fs::remove_file(&report);
    assert_eq!(json["mode"], "elf");
    assert_eq!(json["mismatched"], 0);
    assert!(json["checked"].as_u64().unwrap_or(0) >= 1);
    if !cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        assert!(text.contains("host (Linux AArch64): NOT CHECKED"), "{text}");
        assert!(
            json["not_checked"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["engine"] == "host (Linux AArch64)")
        );
    }
}

#[test]
fn static_elf_forwards_program_args_and_rejects_bad_format() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/args.elf");
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", elf, "--", "alpha", "beta"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout:\n{text}\nstderr:\n{err}");
    assert!(text.contains("exit Some(3)"), "{text}");

    let bad = std::env::temp_dir().join(format!("ounce-diverge-bad-{}.bin", std::process::id()));
    std::fs::write(&bad, b"NOT_A_VALID_BINARY").unwrap();
    let bad_out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("diverge")
        .arg(&bad)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&bad);
    assert_eq!(bad_out.status.code(), Some(2));
}

#[test]
fn diverge_root_cause_succeeds_on_matching_elf() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/basic_math.elf");
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", elf, "--root-cause"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn diverge_forwards_root_and_stdin_to_run_elf() {
    let bin_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin");
    let root = std::env::temp_dir().join(format!("ounce-diverge-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::copy(format!("{bin_dir}/fakeld.elf"), root.join("lib/fake-ld.so")).unwrap();

    let dyn_out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["diverge", &format!("{bin_dir}/dynmain.elf"), "--root"])
        .arg(&root)
        .output()
        .unwrap();
    let dyn_stdout = String::from_utf8_lossy(&dyn_out.stdout);
    let dyn_stderr = String::from_utf8_lossy(&dyn_out.stderr);
    assert_eq!(
        dyn_out.status.code(),
        Some(0),
        "stdout:\n{dyn_stdout}\nstderr:\n{dyn_stderr}"
    );
    assert!(dyn_stdout.contains("interpreter: exit Some(0)"), "{dyn_stdout}");
    assert!(dyn_stdout.contains("Tier-3: exit Some(0)"), "{dyn_stdout}");

    let stdin_file = root.join("input.txt");
    std::fs::write(&stdin_file, "hello stdin\n").unwrap();
    let stdin_out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "diverge",
            &format!("{bin_dir}/basic_math.elf"),
            &format!("--stdin={}", stdin_file.display()),
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(
        stdin_out.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&stdin_out.stderr)
    );
}

/// `trace-diff --elf` prints the actionable readout: step, `symbol+0xoff`, decoded instruction, the registers that
/// differ side by side and the NZCV/FPCR split. The traces are real `_start` addresses and opcodes of
/// `basic_math.elf`; the "actual" side is perturbed in step 2 (x0, nzcv and fpcr).
#[test]
fn trace_diff_readout_names_step_symbol_instruction_and_registers() {
    let elf = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/basic_math.elf");
    let dir = std::env::temp_dir().join(format!("ounce-diverge-readout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let trace = |engine: &str, x0: &str, extra: serde_json::Value| {
        let mut last = serde_json::json!({"x0": x0});
        last.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::json!({
            "schema": "ounce.trace.v1", "kind": "trace", "engine": engine, "engine_version": "0",
            "step_limit": 16, "steps_executed": 3, "steps_recorded": 3, "truncated": false,
            "steps": [
                {"i": 0, "pc": "0x000000000021013c", "opcode": "0xd10083ff", "regs": {}},
                {"i": 1, "pc": "0x0000000000210140", "opcode": "0x52800808", "regs": {"x8": "0x0000000000000040"}},
                {"i": 2, "pc": "0x0000000000210148", "opcode": "0x52800020", "regs": last},
            ],
        })
    };
    let (a, b) = (dir.join("expected.json"), dir.join("actual.json"));
    std::fs::write(
        &a,
        trace("interpreter", "0x0000000000000001", serde_json::json!({})).to_string(),
    )
    .unwrap();
    let extra = serde_json::json!({"nzcv": "0x60000000", "fpcr": "0x03400000"});
    std::fs::write(&b, trace("tier3", "0x0000000000000002", extra).to_string()).unwrap();
    let json = dir.join("out.json");
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("trace-diff")
        .args([&a, &b])
        .arg("--elf")
        .arg(elf)
        .arg("--json")
        .arg(&json)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("first divergence at step 2"), "{text}");
    assert!(text.contains("step     2"), "{text}");
    assert!(text.contains("0x0000000000210148 <_start+0xc>"), "{text}");
    assert!(text.contains("0x52800020 movz w0, #0x1"), "{text}");
    assert!(
        text.contains("x0       expected 0x0000000000000001 | actual 0x0000000000000002"),
        "{text}"
    );
    assert!(
        text.contains("nzcv     expected (unchanged) | actual 0x60000000"),
        "{text}"
    );
    assert!(text.contains("split    expected (unchanged) | actual nZCv"), "{text}");
    assert!(text.contains("RMode=RP DN|FZ"), "{text}");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(v["step"], 2, "existing fields are unchanged");
    assert_eq!(v["readout"]["symbol_actual"], "_start+0xc");
    assert_eq!(v["readout"]["reg_diffs"][0]["reg"], "x0");
    assert_eq!(v["readout"]["reg_diffs"].as_array().unwrap().len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
