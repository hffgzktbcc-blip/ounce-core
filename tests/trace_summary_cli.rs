//! `OUNCE_TRACE_SUMMARY` and `ounce-core trace-diff` on the real binary (`ounce.trace.v1`,
//! docs/OUNCE_TRACE_V1_SCHEMA.md). The program is the in-repo `basic_math.elf`, which exits with status 42.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROGRAM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/basic_math.elf");

fn dir(test: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ounce-trace-cli-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn record(out: &Path, cpu: &str, steps: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args(["run-elf", PROGRAM, &format!("--cpu={cpu}")])
        .env("OUNCE_TRACE_SUMMARY", out)
        .env("OUNCE_TRACE_STEPS", steps)
        .output()
        .unwrap()
}

fn diff(expected: &Path, actual: &Path, json: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .args([
            "trace-diff",
            expected.to_str().unwrap(),
            actual.to_str().unwrap(),
            "--json",
            json.to_str().unwrap(),
        ])
        .output()
        .unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn trace_diff_reports_bad_input_with_exit_2() {
    let d = dir("bad-input");
    let missing = d.join("missing.json");
    let out = diff(&missing, &missing, &d.join("o.json"));
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
    let usage = Command::new(env!("CARGO_BIN_EXE_ounce-core"))
        .arg("trace-diff")
        .output()
        .unwrap();
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("usage: ounce-core trace-diff"));
}

#[test]
fn run_elf_records_a_trace_that_matches_across_engines() {
    let d = dir("engines");
    let (interp, tier3) = (d.join("interp.json"), d.join("tier3.json"));
    for (path, cpu) in [(&interp, "interpreter"), (&tier3, "tier3")] {
        let out = record(path, cpu, "100000");
        assert_eq!(
            out.status.code(),
            Some(42),
            "{cpu}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let t = read(&interp);
    assert_eq!(t["schema"], "ounce.trace.v1");
    assert_eq!(t["kind"], "trace");
    assert_eq!(t["truncated"], false, "the whole run fits in the bound");
    let executed = t["steps_executed"].as_u64().unwrap();
    assert!(
        executed > 10 && t["steps"].as_array().unwrap().len() as u64 == executed,
        "{t}"
    );
    assert_eq!(
        read(&tier3)["steps_executed"],
        executed,
        "Tier-3 traces one instruction per step"
    );
    let out = diff(&interp, &tier3, &d.join("diff.json"));
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(read(&d.join("diff.json"))["divergence"].is_null());
}

#[test]
fn a_bounded_trace_is_truncated_and_the_run_still_finishes() {
    let d = dir("bounded");
    let path = d.join("t.json");
    let out = record(&path, "tier3", "5");
    assert_eq!(out.status.code(), Some(42), "{}", String::from_utf8_lossy(&out.stderr));
    let t = read(&path);
    assert_eq!(t["steps"].as_array().unwrap().len(), 5);
    assert_eq!(t["truncated"], true);
    assert!(
        t["steps_executed"].as_u64().unwrap() > 5,
        "steps past the bound are still counted: {t}"
    );
}
