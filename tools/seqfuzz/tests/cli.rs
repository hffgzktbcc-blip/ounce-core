//! The `seqfuzz` binary against a stand-in engine: `--ounce /bin/sh` runs the
//! script named `run-elf` in the child's directory as `run-elf ELF --cpu=NAME`.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// One test at a time: a fork while another test writes a script could fail it.
static SERIAL: Mutex<()> = Mutex::new(());

/// Writes the digest the reference writes and a Tier-4 histogram. On AArch64
/// Linux the reference is the chip, so the stand-in runs the ELF itself.
const ENGINE: &str = r#"
digest() {
    case "$(uname -s)-$(uname -m)" in
        Linux-aarch64) "$1" ;;
        *) printf AAAAAAAA ;;
    esac
}
histogram() {
    echo "tier4-fallback-histogram (native=$1 fallback=0)" >&2
}
"#;

/// The stand-in reference for other hosts.
const REFERENCE: &str = "#!/bin/sh\nprintf AAAAAAAA\n";

/// Runs `seqfuzz` over `count` seeds, with `engine` after `ENGINE` as the engine.
/// Returns the exit status and stdout.
fn seqfuzz(name: &str, count: u32, engine: &str) -> (i32, String) {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("run-elf"), format!("{ENGINE}{engine}")).unwrap();
    let reference = dir.join("reference");
    std::fs::write(&reference, REFERENCE).unwrap();
    let chmod = Command::new("chmod").arg("755").arg(&reference).status();
    assert!(chmod.unwrap().success());
    let output = Command::new(env!("CARGO_BIN_EXE_seqfuzz"))
        .current_dir(&dir)
        .args(["--ounce", "/bin/sh", "--count", &count.to_string()])
        .arg("--reference-runner")
        .arg(&reference)
        .arg("--keep-dir")
        .arg(dir.join("elf"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    (output.status.code().unwrap(), stdout)
}

#[test]
fn early_stop_prints_the_summary_first() {
    // Seed 2's Tier-4 run has no histogram.
    let engine = r#"
digest "$1"
case "$1 $2" in
    *seed-2.elf*tier4) ;;
    */elf/control-*) histogram 1 ;;
    *) histogram 9 ;;
esac
"#;
    let (status, out) = seqfuzz("early-stop", 3, engine);
    assert_eq!(status, 2, "{out}");
    let at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("no '{needle}':\n{out}"));
    let summary = at("1 agree, 0 mismatch, 0 could_not_check; reference=");
    let share = at("agreeing seeds: 8/");
    let why = at("could_not_check: no Tier-4 histogram");
    assert!(summary < share && share < why, "{out}");
}

#[test]
fn engine_crash_on_the_control_is_a_mismatch() {
    let engine = r#"
digest "$1"
case "$1" in
    */elf/control-*) kill -SEGV $$ ;;
esac
histogram 9
"#;
    let (status, out) = seqfuzz("control-crash", 1, engine);
    assert_eq!(status, 1, "{out}");
    assert!(out.contains("seed 1: MISMATCH tier4 control=signal 11/"), "{out}");
    assert!(out.contains("0 agree, 1 mismatch, 0 could_not_check"), "{out}");
}
