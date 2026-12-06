//! `tools/stepcheck` parts that run on any host: the native-format trace writer feeds `ounce-core trace-diff`
//! unchanged, the state hash and the starting stack pointer agree with the emulator (docs/verify/stepcheck/README.md).
//! The ptrace loop itself runs only on an AArch64 Linux host: `scripts/verify/stepcheck.sh`, dispatched as
//! `target=stepcheck` in differential.yml.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

const PROGRAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/basic_math.elf");

fn dir(test: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ounce-stepcheck-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Builds `stepcheck_test` once with the host C compiler; `None` when there is no compiler (the test is skipped).
fn helper() -> Option<&'static Path> {
    static BIN: OnceLock<Option<PathBuf>> = OnceLock::new();
    BIN.get_or_init(|| {
        let d = dir("build");
        let bin = d.join("stepcheck_test");
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tools/stepcheck/stepcheck_test.c");
        let status = Command::new("cc")
            .args(["-std=gnu11", "-O2", "-Wall", "-Wextra", "-Werror", "-o"])
            .arg(&bin)
            .arg(src)
            .status()
            .ok()?;
        assert!(status.success(), "stepcheck_test.c did not compile");
        Some(bin)
    })
    .as_deref()
}

fn diff(expected: &Path, actual: &Path, json: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["trace-diff"])
        .arg(expected)
        .arg(actual)
        .arg("--json")
        .arg(json)
        .output()
        .unwrap()
}

/// The crafted program as the emulator would record it (emulator stack pointer 0x00007ffeffffee50).
fn emulator_view(path: &Path) {
    let step = |i: u64, pc: u64, op: u32, regs: Value| json!({"i": i, "pc": format!("0x{pc:016x}"), "opcode": format!("0x{op:08x}"), "regs": regs});
    let steps = vec![
        step(0, 0x200000, 0xD10083FF, json!({"sp": "0x00007ffeffffee30"})),
        step(1, 0x200004, 0x910003E1, json!({"x1": "0x00007ffeffffee30"})),
        step(2, 0x200008, 0xD28000E2, json!({"x2": "0x0000000000000007"})),
        step(3, 0x20000C, 0xF1001C5F, json!({"nzcv": "0x60000000"})),
        step(
            4,
            0x200010,
            0x4F000400,
            json!({"v0": "0x00000000000000220000000000000011"}),
        ),
        step(5, 0x200014, 0xD4000001, json!({})),
    ];
    let doc = json!({"schema": "ounce.trace.v1", "kind": "trace", "engine": "ounce-core", "engine_version": "0.0.0",
        "step_limit": 1024, "steps_executed": 6, "steps_recorded": 6, "truncated": false, "steps": steps});
    std::fs::write(path, serde_json::to_vec(&doc).unwrap()).unwrap();
}

fn emit(mode: &str, out: &Path) {
    let status = Command::new(helper().unwrap())
        .args(["emit", mode])
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success());
}

fn summary(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn native_format_trace_compares_equal_after_stack_rebasing_and_nzcv_masking() {
    if helper().is_none() {
        eprintln!("skipped: no C compiler");
        return;
    }
    let d = dir("equal");
    let (expected, actual, out) = (d.join("emu.json"), d.join("native.json"), d.join("diff.json"));
    emulator_view(&expected);
    emit("rebased", &actual);
    // the native-format document is a valid trace for the Rust reader (trace-diff exits 2 on bad input)
    let t = summary(&actual);
    assert_eq!(
        (
            t["engine"].as_str(),
            t["steps_recorded"].as_u64(),
            t["truncated"].as_bool()
        ),
        (Some("native-ptrace"), Some(6), Some(false))
    );
    assert_eq!(diff(&actual, &actual, &d.join("self.json")).status.code(), Some(0));
    let r = diff(&expected, &actual, &out);
    assert_eq!(r.status.code(), Some(0), "{}", String::from_utf8_lossy(&r.stdout));
    let s = summary(&out);
    assert_eq!(
        (s["match"].as_bool(), s["compared_steps"].as_u64()),
        (Some(true), Some(6))
    );
}

#[test]
fn a_missing_stack_rebase_is_a_divergence_at_the_first_stack_use() {
    if helper().is_none() {
        return;
    }
    let d = dir("unrebased");
    let (expected, actual, out) = (d.join("emu.json"), d.join("native.json"), d.join("diff.json"));
    emulator_view(&expected);
    emit("unrebased", &actual);
    assert_eq!(diff(&expected, &actual, &out).status.code(), Some(1));
    let s = summary(&out);
    assert_eq!(
        (s["step"].as_u64(), s["field"].as_str(), s["name"].as_str()),
        (Some(0), Some("register"), Some("sp"))
    );
}

#[test]
fn an_injected_flag_difference_is_a_divergence_at_its_step() {
    if helper().is_none() {
        return;
    }
    let d = dir("badflag");
    let (expected, actual, out) = (d.join("emu.json"), d.join("native.json"), d.join("diff.json"));
    emulator_view(&expected);
    emit("badflag", &actual);
    assert_eq!(diff(&expected, &actual, &out).status.code(), Some(1));
    let s = summary(&out);
    assert_eq!((s["step"].as_u64(), s["name"].as_str()), (Some(3), Some("nzcv")));
    assert_eq!(
        (s["expected"].as_str(), s["actual"].as_str()),
        (Some("0x60000000"), Some("0x70000000"))
    );
}

/// The start state of `run-elf` is all-zero registers, pc = e_entry and a stack pointer given by the argv0
/// length; `stepcheck` recomputes that hash on the hardware side, so a different value there would show at step 0.
#[test]
fn the_state_hash_and_initial_stack_pointer_match_the_emulator() {
    let Some(tool) = helper() else {
        return;
    };
    let d = dir("hash");
    let state = d.join("state");
    let argv0 = PROGRAM;
    let out = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", argv0, "--cpu=interpreter"])
        .env("OUNCE_TRACE_SUMMARY", d.join("t.json"))
        .env("OUNCE_TRACE_STEPS", "1")
        .env("OUNCE_TRACE_STATE_FILE", &state)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(42));
    let elf = std::fs::read(PROGRAM).unwrap();
    let entry = u64::from_le_bytes(elf[24..32].try_into().unwrap());
    // build_stack_with_auxv (src/linux/elf.rs): strings, 18 auxv pairs, argc/argv/envp words, 16-byte aligned
    let mut sp: u64 = 0x7fff_0000_0000 - 16;
    sp -= argv0.len() as u64 + 1 + 8 + 16 + argv0.len() as u64 + 1;
    sp &= !15;
    sp = (sp - (1 + 1 + 1 + 1 + 36) * 8) & !15;
    let hash = Command::new(tool)
        .args(["hash", &entry.to_string(), &sp.to_string()])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&hash.stdout).trim(),
        std::fs::read_to_string(&state).unwrap().trim(),
        "initial state hash (pc 0x{entry:x}, sp 0x{sp:x})"
    );
}
