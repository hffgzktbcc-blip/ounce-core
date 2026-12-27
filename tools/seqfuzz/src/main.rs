//! Runs seeded sequences on an AArch64 reference and on every `ounce-core`
//! engine, and prints whether each seed agrees.
//!
//! Exit status: 1 on any mismatch (or if Tier-4 compiled none of the words),
//! else 2 if anything could not be checked, else 0. Once the arguments are
//! accepted, the last line is `RESULT ...` with the counts and that status.

#![forbid(unsafe_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use seqfuzz::{MAX_LEN, Outcome, Profile, Unit, build_profile, execute, generate_units, minimise, native_insns};

const USAGE: &str = "usage: seqfuzz --ounce PATH [--seed N] [--count N] [--len N] \
                     [--reference-runner PATH] [--keep-dir DIR] \
                     [--profile basic|structured|stateful|vector|atomic|vector-fp] [--minimise]";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Time for minimising, over all seeds of a run.
const MINIMISE_BUDGET: Duration = Duration::from_secs(150);
const HARDWARE_HOST: bool = cfg!(all(target_os = "linux", target_arch = "aarch64"));
const PROFILES: [Profile; 6] = [
    Profile::Basic,
    Profile::Structured,
    Profile::Stateful,
    Profile::Vector,
    Profile::Atomic,
    Profile::VectorFp,
];

#[derive(Debug)]
struct Args {
    ounce: PathBuf,
    seed: u64,
    count: u64,
    len: usize,
    reference_runner: Option<PathBuf>,
    keep_dir: Option<PathBuf>,
    profile: Profile,
    minimise: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut ounce, mut reference_runner, mut keep_dir) = (None, None, None);
    let (mut seed, mut count, mut len) = (1u64, 100u64, 48usize);
    let (mut profile, mut minimise) = (Profile::Basic, false);
    while let Some(flag) = args.next() {
        if flag == "--minimise" {
            minimise = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
        let bad = || format!("bad {flag} value '{value}'");
        match flag.as_str() {
            "--ounce" => ounce = Some(PathBuf::from(value)),
            "--seed" => seed = value.parse().map_err(|_| bad())?,
            "--count" => count = value.parse().map_err(|_| bad())?,
            "--len" => len = value.parse().map_err(|_| bad())?,
            "--profile" => profile = PROFILES.into_iter().find(|p| p.name() == value).ok_or_else(bad)?,
            "--reference-runner" => reference_runner = Some(PathBuf::from(value)),
            "--keep-dir" if value.is_empty() => return Err("--keep-dir needs a directory".into()),
            "--keep-dir" => keep_dir = Some(PathBuf::from(value)),
            _ => return Err(format!("unknown option '{flag}'\n{USAGE}")),
        }
    }
    if len == 0 || len > MAX_LEN {
        return Err(format!("--len must be 1 to {MAX_LEN}, not {len}"));
    }
    if count == 0 || seed.checked_add(count - 1).is_none() {
        return Err("--count must be at least 1, and --seed + --count must fit a u64".into());
    }
    Ok(Args {
        ounce: ounce.ok_or_else(|| format!("--ounce is required\n{USAGE}"))?,
        seed,
        count,
        len,
        reference_runner,
        keep_dir,
        profile,
        minimise,
    })
}

/// Both sides must finish normally with the same 8 bytes.
fn agrees(reference: &Outcome, engine: &Outcome) -> bool {
    is_digest(reference) && is_digest(engine) && reference.digest == engine.digest
}

fn is_digest(o: &Outcome) -> bool {
    o.status == "exit 0" && o.digest.len() == 8
}

/// `status/hex`
fn show(o: &Outcome) -> String {
    let hex: String = o.digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}/{hex}", o.status)
}

fn print_stderr(o: &Outcome) {
    let lines: Vec<&str> = o.stderr.lines().collect();
    for line in &lines[lines.len().saturating_sub(5)..] {
        println!("  stderr: {line}");
    }
}

/// Tier-4's `(native, all)` instruction counts.
fn coverage(o: &Outcome) -> Option<(u64, u64)> {
    let native = native_insns(&o.stderr)?;
    let (_, rest) = o.stderr.split_once("tier4-fallback-histogram (native=")?;
    let fallback: u64 = rest.split_once("fallback=")?.1.split_once(')')?.0.parse().ok()?;
    Some((native, native + fallback))
}

fn write_elf(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes)
        .and_then(|()| fs::set_permissions(path, fs::Permissions::from_mode(0o755)))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Runs a child; one that cannot start ends the whole run.
fn start(cmd: Command) -> Result<Outcome, String> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let outcome = execute(cmd, TIMEOUT);
    if outcome.status == "spawn failed" {
        return Err(format!("cannot run {name}: {}", outcome.stderr));
    }
    Ok(outcome)
}

fn run_engine(ounce: &Path, engine: &str, elf: &Path) -> Result<Outcome, String> {
    let mut cmd = Command::new(ounce);
    cmd.arg("run-elf").arg(elf).arg(format!("--cpu={engine}"));
    if engine == "tier4" {
        cmd.env("OUNCE_TIER4_FALLBACK_HIST", "1");
        // The generated loops are shorter than run-elf's own compile point, and they are here to test compiled code.
        cmd.env("OUNCE_TIER4_THRESHOLD", "64");
    }
    let outcome = start(cmd)?;
    // A run that ended normally (0) or refused its arguments (2) without the
    // histogram means this binary cannot run Tier-4. A crash is a mismatch.
    if engine == "tier4" && matches!(outcome.status.as_str(), "exit 0" | "exit 2") && coverage(&outcome).is_none() {
        print_stderr(&outcome);
        return Err("no Tier-4 histogram: build ounce-core with --features native-jit".into());
    }
    Ok(outcome)
}

#[derive(Default)]
struct Tally {
    agree: u64,
    mismatch: u64,
    unchecked: u64,
    /// Tier-4 instructions beyond the control's, over the agreeing seeds.
    native: u64,
    total: u64,
    /// Time spent minimising.
    minimising: Duration,
}

/// Tier-4 compiled none of the words of the agreeing seeds.
fn no_coverage(tally: &Tally) -> bool {
    tally.agree > 0 && tally.native == 0
}

/// 1 on any mismatch or no Tier-4 coverage, else 2 if anything is unchecked, else 0.
fn exit_status(tally: &Tally) -> u8 {
    if tally.mismatch > 0 || no_coverage(tally) {
        1
    } else if tally.unchecked > 0 {
        2
    } else {
        0
    }
}

/// The counts and Tier-4's native share.
fn print_summary(tally: &Tally, reference: &str) {
    println!(
        "{} agree, {} mismatch, {} could_not_check; reference={reference}",
        tally.agree, tally.mismatch, tally.unchecked
    );
    let share = 100.0 * tally.native as f64 / tally.total.max(1) as f64;
    println!(
        "tier4 native share of generated-word instructions, agreeing seeds: {}/{} ({share:.1}%)",
        tally.native, tally.total
    );
}

/// The last line of every run whose arguments were accepted, for scripts.
fn print_result(args: &Args, tally: &Tally, exit: u8) {
    println!(
        "RESULT profile={} seed={} count={} len={} agree={} mismatch={} unchecked={} tier4_native={}/{} exit={exit}",
        args.profile.name(),
        args.seed,
        args.count,
        args.len,
        tally.agree,
        tally.mismatch,
        tally.unchecked,
        tally.native,
        tally.total
    );
}

fn run_reference(args: &Args, elf: &Path) -> Result<Outcome, String> {
    start(match &args.reference_runner {
        Some(runner) if !HARDWARE_HOST => {
            let mut cmd = Command::new(runner);
            cmd.arg(elf);
            cmd
        }
        _ => Command::new(elf),
    })
}

/// `minimise` that runs no more candidates after an error or from `deadline`
/// on. Also says whether the deadline cut it short.
fn minimise_until(
    units: &[Unit],
    deadline: Instant,
    mut attempt: impl FnMut(&[Unit]) -> Result<bool, String>,
) -> Result<(Vec<Unit>, bool), String> {
    let (mut error, mut late) = (None, false);
    let small = minimise(units, |candidate| {
        late |= Instant::now() >= deadline;
        if late || error.is_some() {
            return false;
        }
        attempt(candidate).unwrap_or_else(|why| {
            error = Some(why);
            false
        })
    });
    match error {
        Some(why) => Err(why),
        None => Ok((small, late)),
    }
}

/// Shrinks the units of a seed on which `engine` differed, ending with status
/// `status`. A candidate counts only if the reference still gives a digest and
/// the same engine still differs in the same way, so the failure cannot change.
fn report_minimised(
    args: &Args,
    seed: u64,
    units: &[Unit],
    (engine, status): (&str, &str),
    dir: &Path,
    deadline: Instant,
) -> Result<(), String> {
    let elf = dir.join(format!("min-{seed}.elf"));
    let attempt = |units: &[Unit]| -> Result<(bool, Outcome, Outcome), String> {
        write_elf(&elf, &build_profile(args.profile, seed, &units.concat()))?;
        let reference = run_reference(args, &elf)?;
        let outcome = run_engine(&args.ounce, engine, &elf)?;
        let same = is_digest(&reference) && !agrees(&reference, &outcome) && outcome.status == status;
        Ok((same, reference, outcome))
    };
    if !attempt(units)?.0 {
        println!("seed {seed}: not reproducible: {engine} did not fail the same way again");
        let _ = fs::remove_file(&elf);
        return Ok(());
    }
    let (small, late) = minimise_until(units, deadline, |candidate| Ok(attempt(candidate)?.0))?;
    if late {
        println!(
            "seed {seed}: minimisation budget of {} s used up; the words below may shrink further",
            MINIMISE_BUDGET.as_secs()
        );
    }
    // The last candidate tried may have been rejected: write and run the result.
    let (same, reference, outcome) = attempt(&small)?;
    println!(
        "seed {seed}: minimised: {engine} reference={} engine={}{}",
        show(&reference),
        show(&outcome),
        if same { "" } else { " (did not repeat)" }
    );
    for word in small.concat() {
        println!("  .inst {word:#010x}");
    }
    println!("  elf: {}", elf.display());
    Ok(())
}

fn check_seed(args: &Args, seed: u64, dir: &Path, tally: &mut Tally) -> Result<(), String> {
    let elf = dir.join(format!("seed-{seed}.elf"));
    let units = generate_units(args.profile, seed, args.len);
    write_elf(&elf, &build_profile(args.profile, seed, &units.concat()))?;
    let replay = || {
        println!(
            "seed {seed}: replay: --profile {} --seed {seed} --count 1 --len {}",
            args.profile.name(),
            args.len
        );
    };

    let reference = run_reference(args, &elf)?;
    if !is_digest(&reference) {
        tally.unchecked += 1;
        println!("seed {seed}: could_not_check: reference={}", show(&reference));
        print_stderr(&reference);
        replay();
        println!("  elf: {}", elf.display());
        return Ok(());
    }

    // A reference that varies cannot judge an engine.
    let varies = |again: &Outcome, tally: &mut Tally| {
        if agrees(&reference, again) {
            return false;
        }
        tally.unchecked += 1;
        println!(
            "seed {seed}: could_not_check: reference does not repeat: {} then {}",
            show(&reference),
            show(again)
        );
        replay();
        println!("  elf: {}", elf.display());
        true
    };
    if varies(&run_reference(args, &elf)?, tally) {
        return Ok(());
    }

    // The first engine that differed, and how it ended.
    let mut failed = None;
    let mut tier4 = None;
    for engine in ["interpreter", "tier3", "tier4"] {
        let outcome = run_engine(&args.ounce, engine, &elf)?;
        if !agrees(&reference, &outcome) {
            if failed.is_none() {
                // Once more before blaming an engine.
                if varies(&run_reference(args, &elf)?, tally) {
                    return Ok(());
                }
                failed = Some((engine, outcome.status.clone()));
                // Counted and located now, in case a later engine stops the run.
                tally.mismatch += 1;
                println!("seed {seed}: elf kept: {}", elf.display());
                replay();
            }
            println!(
                "seed {seed}: MISMATCH {engine} reference={} engine={}",
                show(&reference),
                show(&outcome)
            );
            print_stderr(&outcome);
        }
        if engine == "tier4" {
            tier4 = coverage(&outcome);
        }
    }
    if let Some((engine, status)) = failed {
        if args.minimise {
            let begun = Instant::now();
            let deadline = begun + MINIMISE_BUDGET.saturating_sub(tally.minimising);
            let result = report_minimised(args, seed, &units, (engine, &status), dir, deadline);
            tally.minimising += begun.elapsed();
            result?;
        }
        return Ok(());
    }

    // The loop's own instructions always compile: subtract a run without words.
    let control_elf = dir.join(format!("control-{seed}.elf"));
    write_elf(&control_elf, &build_profile(args.profile, seed, &[]))?;
    let control = run_engine(&args.ounce, "tier4", &control_elf)?;
    // The words agreed, so a crash or hang here is Tier-4's failure.
    if !is_digest(&control) {
        tally.mismatch += 1;
        println!("seed {seed}: MISMATCH tier4 control={}", show(&control));
        replay();
        print_stderr(&control);
        println!("  elf: {}", control_elf.display());
        return Ok(());
    }
    match (tier4, coverage(&control)) {
        (Some((native, total)), Some((control_native, control_total))) => {
            tally.agree += 1;
            tally.native += native.saturating_sub(control_native);
            tally.total += total.saturating_sub(control_total);
            println!("seed {seed}: agree");
            let _ = fs::remove_file(&elf);
            let _ = fs::remove_file(&control_elf);
        }
        _ => {
            tally.unchecked += 1;
            println!("seed {seed}: could_not_check: Tier-4 control={}", show(&control));
            print_stderr(&control);
            replay();
            println!("  elf: {}", control_elf.display());
        }
    }
    Ok(())
}

/// `--keep-dir`, or a new temporary directory.
fn work_dir(keep: Option<&Path>) -> Result<PathBuf, String> {
    let (dir, made) = match keep {
        Some(dir) => (dir.to_path_buf(), fs::create_dir_all(dir)),
        None => {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!("seqfuzz-{}-{nanos}", std::process::id()));
            let made = fs::create_dir(&dir);
            (dir, made)
        }
    };
    made.map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

fn run(args: &Args) -> u8 {
    let mut tally = Tally::default();
    let status = check_seeds(args, &mut tally).unwrap_or_else(|why| {
        println!("could_not_check: {why}");
        // A mismatch already seen still decides the exit status.
        if tally.mismatch > 0 { 1 } else { 2 }
    });
    print_result(args, &tally, status);
    status
}

fn check_seeds(args: &Args, tally: &mut Tally) -> Result<u8, String> {
    let reference = match &args.reference_runner {
        _ if HARDWARE_HOST => "host hardware".to_string(),
        Some(runner) => format!("{} (not hardware)", runner.display()),
        None => return Err("no AArch64 Linux host".into()),
    };
    println!(
        "reference={reference} profile={} seed={} count={} len={}",
        args.profile.name(),
        args.seed,
        args.count,
        args.len
    );
    let dir = work_dir(args.keep_dir.as_deref())?;
    let stopped = (0..args.count).try_for_each(|i| check_seed(args, args.seed + i, &dir, tally));
    if args.keep_dir.is_none() {
        // Succeeds only if no ELF was kept.
        let _ = fs::remove_dir(&dir);
    }
    print_summary(tally, &reference);
    stopped?;
    if no_coverage(tally) {
        println!("FAIL: Tier-4 compiled none of the generated words");
    }
    Ok(exit_status(tally))
}

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)) {
        Ok(args) => ExitCode::from(run(&args)),
        Err(why) => {
            println!("could_not_check: {why}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHTLY: &str = include_str!("../../../.github/workflows/nightly-seqfuzz.yml");

    /// The seconds the nightly workflow gives `p`: the first arm of its
    /// `case $profile in` that matches, as in the shell.
    fn nightly_limit(p: Profile) -> u64 {
        NIGHTLY
            .split_once("case $profile in")
            .and_then(|(_, rest)| rest.split_once("esac"))
            .expect("the nightly workflow sets `limit` in `case $profile in`")
            .0
            .lines()
            .filter_map(|line| line.trim().split_once(") limit="))
            .find(|(arm, _)| arm.split('|').any(|a| [p.name(), "*"].contains(&a.trim())))
            .and_then(|(_, rest)| rest.split_whitespace().next()?.parse().ok())
            .unwrap_or_else(|| panic!("no limit for {}", p.name()))
    }

    /// The nightly run kills a profile at its limit, so that it prints no
    /// `RESULT` line. Each limit holds the profile's seeds and then all of the
    /// minimising.
    #[test]
    fn minimising_leaves_room_in_the_nightly_limit() {
        // What 5000 seeds of each took on the `ubuntu-24.04-arm` runner on
        // 2026-12-24. `atomic` and `vector-fp` had not run there: they get
        // `vector`'s, the longest.
        let seeds_took = [220, 239, 200, 491, 491, 491];
        for (p, seeds) in PROFILES.into_iter().zip(seeds_took) {
            let (all, limit) = (seeds + MINIMISE_BUDGET.as_secs(), nightly_limit(p));
            assert!(all <= limit, "{}: {all} s in a limit of {limit} s", p.name());
        }
    }

    #[test]
    fn nightly_runs_every_profile_inside_its_step() {
        let names = PROFILES.map(Profile::name).join(" ");
        // The run, the summary and the issue.
        assert_eq!(NIGHTLY.matches(&format!("for profile in {names}; do")).count(), 3);
        assert!(NIGHTLY.contains("timeout \"$limit\" cargo run"));
        let limits = PROFILES.map(nightly_limit);
        assert_eq!(limits, [400, 400, 400, 700, 700, 700], "{names}");
        let step: u64 = NIGHTLY
            .split_once("name: Compare the engines with this hardware")
            .and_then(|(_, rest)| rest.split_once("timeout-minutes: "))
            .and_then(|(_, rest)| rest.lines().next()?.parse().ok())
            .expect("the comparing step has a timeout");
        let all: u64 = limits.iter().sum();
        assert!(all <= step * 60, "{all} s of profiles in a step of {step} minutes");
        let pulls = include_str!("../../../.github/workflows/seqfuzz.yml");
        assert!(
            pulls.contains(&format!("profiles='{names}'")),
            "pull requests run {names}"
        );
    }

    #[test]
    fn only_equal_eight_byte_digests_agree() {
        let outcome = |status: &str, len| Outcome {
            status: status.into(),
            digest: vec![7; len],
            stderr: String::new(),
        };
        assert!(agrees(&outcome("exit 0", 8), &outcome("exit 0", 8)));
        assert!(!agrees(&outcome("exit 0", 0), &outcome("exit 0", 0)));
        assert!(!agrees(&outcome("signal 4", 8), &outcome("signal 4", 8)));
        assert!(!agrees(&outcome("exit 0", 8), &outcome("timeout", 8)));
    }

    #[test]
    fn oversized_len_is_rejected() {
        let parse = |len: usize| {
            let args = ["--ounce", "o", "--len", &len.to_string()].map(String::from);
            parse_args(args.into_iter())
        };
        assert!(parse(MAX_LEN).is_ok());
        assert!(parse(MAX_LEN + 1).unwrap_err().contains("--len"));
    }

    #[test]
    fn exit_status_ranks_failure_over_unchecked() {
        let status = |agree, mismatch, unchecked, native| {
            exit_status(&Tally {
                agree,
                mismatch,
                unchecked,
                native,
                total: native,
                ..Tally::default()
            })
        };
        assert_eq!(status(0, 1, 1, 0), 1, "mismatch and unchecked");
        assert_eq!(status(1, 0, 1, 5), 2, "unchecked only");
        assert_eq!(status(1, 0, 0, 0), 1, "agree with no native code");
        assert_eq!(status(0, 0, 3, 0), 2, "all unchecked");
        assert_eq!(status(3, 0, 0, 5), 0, "all agree");
    }

    #[test]
    fn minimisation_runs_nothing_after_an_error_or_the_deadline() {
        let units = vec![vec![1], vec![2], vec![3]];
        let mut runs = 0;
        let later = Instant::now() + Duration::from_secs(60);
        let result = minimise_until(&units, later, |_| {
            runs += 1;
            Err("gone".into())
        });
        assert_eq!((result, runs), (Err("gone".to_string()), 1));
        let (small, late) = minimise_until(&units, Instant::now(), |_| panic!("ran past the deadline")).unwrap();
        assert_eq!((small, late), (units.clone(), true));
        let (_, late) = minimise_until(&units, later, |_| Ok(true)).unwrap();
        assert!(!late);
    }

    #[test]
    fn empty_keep_dir_is_rejected() {
        let args = ["--ounce", "o", "--keep-dir", ""].map(String::from);
        let why = parse_args(args.into_iter()).unwrap_err();
        assert!(why.contains("--keep-dir"), "{why}");
    }
}
