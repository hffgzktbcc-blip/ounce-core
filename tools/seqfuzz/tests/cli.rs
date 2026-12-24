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
    seqfuzz_with(name, count, engine, &[])
}

fn seqfuzz_with(name: &str, count: u32, engine: &str, extra: &[&str]) -> (i32, String) {
    seqfuzz_against(REFERENCE, name, count, engine, extra)
}

fn seqfuzz_against(stand_in: &str, name: &str, count: u32, engine: &str, extra: &[&str]) -> (i32, String) {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("run-elf"), format!("{ENGINE}{engine}")).unwrap();
    let reference = dir.join("reference");
    std::fs::write(&reference, stand_in).unwrap();
    let chmod = Command::new("chmod").arg("755").arg(&reference).status();
    assert!(chmod.unwrap().success());
    let output = Command::new(env!("CARGO_BIN_EXE_seqfuzz"))
        .current_dir(&dir)
        .args(["--ounce", "/bin/sh", "--count", &count.to_string()])
        .arg("--reference-runner")
        .arg(&reference)
        .arg("--keep-dir")
        .arg(dir.join("elf"))
        .args(extra)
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

/// Writes a wrong digest for every ELF but the control.
const WRONG: &str = r#"
case "$1" in
    */elf/control-*) digest "$1" ;;
    *) printf BBBBBBBB ;;
esac
histogram 9
"#;

#[test]
fn mismatch_exits_1_with_replay() {
    let (status, out) = seqfuzz_with("mismatch", 1, WRONG, &["--profile", "structured"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("replay: --profile structured --seed 1 --count 1 --len 48"),
        "{out}"
    );
    assert!(!out.contains(".inst"), "not asked to minimise:\n{out}");
}

#[test]
fn minimise_prints_words_digests_and_elf() {
    let args = ["--profile", "structured", "--minimise", "--len", "8"];
    let (status, out) = seqfuzz_with("minimise", 1, WRONG, &args);
    assert_eq!(status, 1, "{out}");
    // Every word can go, since the stand-in is wrong whatever the words are.
    assert_eq!(out.matches(".inst 0xd503201f").count(), 8, "{out}");
    assert!(out.contains("minimised: interpreter reference=exit 0/"), "{out}");
    assert!(out.contains("engine=exit 0/4242424242424242"), "{out}");
    assert!(out.contains("min-1.elf"), "{out}");
}

#[test]
fn mismatch_that_does_not_repeat_is_not_minimised() {
    // Wrong on the first run only.
    let engine = r#"
case "$1 $2" in
    */elf/control-*) digest "$1" ;;
    *interpreter) if [ -e first ]; then digest "$1"; else : > first; printf BBBBBBBB; fi ;;
    *) digest "$1" ;;
esac
histogram 9
"#;
    let (status, out) = seqfuzz_with("flaky", 1, engine, &["--minimise"]);
    assert_eq!(status, 1, "{out}");
    assert!(out.contains("not reproducible"), "{out}");
}

#[test]
fn minimise_does_not_switch_to_another_failure() {
    // A wrong digest with the words, a crash without them.
    let engine = r#"
if LC_ALL=C grep -q -a -F "$(printf '\037\040\003\325\037\040\003\325')" "$1"; then
    kill -SEGV $$
fi
printf BBBBBBBB
histogram 9
"#;
    let args = ["--minimise", "--len", "2"];
    let (status, out) = seqfuzz_with("same-failure", 1, engine, &args);
    assert_eq!(status, 1, "{out}");
    assert_eq!(out.matches(".inst 0xd503201f").count(), 1, "{out}");
}

/// Shell condition: the ELF `$1` holds two `NOP`s in a row.
macro_rules! two_nops {
    () => {
        r#"LC_ALL=C grep -q -a -F "$(printf '\037\040\003\325\037\040\003\325')" "$1""#
    };
}

/// With two words, the tier4 failure lasts while one of them is left. With
/// neither, only the interpreter differs, which must not count.
#[test]
fn minimise_follows_the_engine_that_failed() {
    let engine = concat!(
        "if ",
        two_nops!(),
        r#"; then
    case "$2" in *interpreter) printf BBBBBBBB ;; *) digest "$1" ;; esac
else
    case "$1 $2" in
        */elf/control-*) digest "$1" ;;
        *tier4) printf BBBBBBBB ;;
        *) digest "$1" ;;
    esac
fi
histogram 9
"#
    );
    let (status, out) = seqfuzz_with("tier4-only", 1, engine, &["--minimise", "--len", "2"]);
    assert_eq!(status, 1, "{out}");
    assert!(out.contains("seed 1: minimised: tier4 "), "{out}");
    assert_eq!(out.matches(".inst 0xd503201f").count(), 1, "{out}");
}

/// On AArch64 Linux the reference is the chip, which cannot be made to die.
#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
#[test]
fn minimise_needs_a_reference_digest() {
    let reference = concat!(
        "#!/bin/sh\nif ",
        two_nops!(),
        "; then kill -SEGV $$; fi\nprintf AAAAAAAA\n"
    );
    let args = ["--minimise", "--len", "2"];
    let (status, out) = seqfuzz_against(reference, "reference-dies", 1, WRONG, &args);
    assert_eq!(status, 1, "{out}");
    assert_eq!(out.matches(".inst 0xd503201f").count(), 1, "{out}");
    assert!(out.contains("minimised: interpreter reference=exit 0/"), "{out}");
}

/// On AArch64 Linux the reference is the chip, which cannot be made to vary.
#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
#[test]
fn unrepeatable_reference_is_unchecked() {
    let reference = "#!/bin/sh\nif [ -e again ]; then printf BBBBBBBB; else : > again; printf AAAAAAAA; fi\n";
    let engine = "digest \"$1\"\nhistogram 9\n";
    let (status, out) = seqfuzz_against(reference, "unrepeatable", 1, engine, &["--profile", "stateful"]);
    assert_eq!(status, 2, "{out}");
    assert!(
        out.contains("seed 1: could_not_check: reference does not repeat"),
        "{out}"
    );
    assert!(out.contains("0 agree, 0 mismatch, 1 could_not_check"), "{out}");
}

#[test]
fn vector_profile_is_accepted_and_replayed() {
    let (status, out) = seqfuzz_with("vector", 1, WRONG, &["--profile", "vector"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("replay: --profile vector --seed 1 --count 1 --len 48"),
        "{out}"
    );
    assert!(out.contains("RESULT profile=vector seed=1"), "{out}");
}

#[test]
fn atomic_profile_is_accepted_and_replayed() {
    let (status, out) = seqfuzz_with("atomic", 1, WRONG, &["--profile", "atomic"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("replay: --profile atomic --seed 1 --count 1 --len 48"),
        "{out}"
    );
    assert!(out.contains("RESULT profile=atomic seed=1"), "{out}");
}

#[test]
fn vector_fp_profile_is_accepted_and_replayed() {
    let (status, out) = seqfuzz_with("vector-fp", 1, WRONG, &["--profile", "vector-fp"]);
    assert_eq!(status, 1, "{out}");
    assert!(
        out.contains("replay: --profile vector-fp --seed 1 --count 1 --len 48"),
        "{out}"
    );
    assert!(out.contains("RESULT profile=vector-fp seed=1"), "{out}");
}

fn last_line(out: &str) -> &str {
    out.lines().last().unwrap_or_default()
}

#[test]
fn result_line_matches_exit_status() {
    let agree = "digest \"$1\"\ncase \"$1\" in */elf/control-*) histogram 1 ;; *) histogram 9 ;; esac\n";
    let (status, out) = seqfuzz("result-agree", 2, agree);
    assert_eq!(status, 0, "{out}");
    assert_eq!(
        last_line(&out),
        "RESULT profile=basic seed=1 count=2 len=48 agree=2 mismatch=0 unchecked=0 tier4_native=16/16 exit=0"
    );
    let (status, out) = seqfuzz("result-mismatch", 1, WRONG);
    assert_eq!(status, 1, "{out}");
    assert_eq!(
        last_line(&out),
        "RESULT profile=basic seed=1 count=1 len=48 agree=0 mismatch=1 unchecked=0 tier4_native=0/0 exit=1"
    );
    // No control digest: unchecked.
    let engine = "digest \"$1\"\ncase \"$1\" in */elf/control-*) printf x >&2; exit 0 ;; esac\nhistogram 9\n";
    let (status, out) = seqfuzz("result-unchecked", 1, engine);
    assert_eq!(status, 2, "{out}");
    assert!(last_line(&out).ends_with(" exit=2"), "{out}");
}

#[test]
fn early_stop_still_prints_result() {
    let (status, out) = seqfuzz_with("missing-engine", 3, "", &["--ounce", "/no/such/engine"]);
    assert_eq!(status, 2, "{out}");
    assert_eq!(
        last_line(&out),
        "RESULT profile=basic seed=1 count=3 len=48 agree=0 mismatch=0 unchecked=0 tier4_native=0/0 exit=2"
    );
}

/// The reference repeats once, then changes: it cannot judge the engine.
#[cfg(not(all(target_os = "linux", target_arch = "aarch64")))]
#[test]
fn reference_that_changes_before_a_mismatch_is_unchecked() {
    let reference = "#!/bin/sh\nif [ -e two ]; then printf CCCCCCCC; exit; fi\n\
                     if [ -e one ]; then : > two; else : > one; fi\nprintf AAAAAAAA\n";
    let (status, out) = seqfuzz_against(reference, "late-change", 1, WRONG, &[]);
    assert_eq!(status, 2, "{out}");
    assert!(
        out.contains("seed 1: could_not_check: reference does not repeat"),
        "{out}"
    );
    assert!(!out.contains("MISMATCH"), "{out}");
    assert!(out.contains("0 agree, 0 mismatch, 1 could_not_check"), "{out}");
    assert!(
        out.contains("replay: --profile basic --seed 1 --count 1 --len 48"),
        "{out}"
    );
}
