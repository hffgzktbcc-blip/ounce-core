//! Local verification workbench: `ounce-core ui`.
//!
//! A small localhost-only web server (safe Rust, `std::net`, no new dependencies). The page it serves
//! (`assets/lab/index.html`) lets a person drop an AArch64 Linux ELF; the server runs it with `run-elf` on Tier-3 and
//! Tier-4 as child processes of this same binary and compares what each one did. `run-elf` has no native engine, so
//! there is no run on this computer's CPU.
//!
//! "Compared" means: how each run stopped, its exit code and its console output (by SHA-256, with the first differing
//! line), and, when asked, the output checked against a recorded host reference. That is evidence for one run of one
//! program. It is not a proof of correctness, and the page says so.
//!
//! Security: bound to 127.0.0.1 only; every API call needs a per-session random token; requests whose `Host`
//! or `Origin` is not this server are refused (DNS rebinding, cross-site posts); uploads are capped; the program
//! never runs in this process.

use crate::linux::runner::DEFAULT_INSTRUCTION_BUDGET;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_UPLOAD: usize = 64 * 1024 * 1024;
const MAX_HEADER: usize = 16 * 1024;
const STDOUT_TEXT_CAP: usize = 4 * 1024 * 1024;
const STDERR_CAP: usize = 512 * 1024;
const PINNED_TLE_SHA256: &str = "dca6f900fd0501eb9fc0d769ce9d848d1320ffcd84af571f7515b831fe97b4cb";
const PINNED_ARM_OUT_SHA256: &str = "530a725b7f1198bc24f4733e1040dc9e933f5caf2b065c1332d0766d35f9d26b";
const ARM_RUN_DATE: &str = "2026-12-02";
const ARM_RUN_ID: &str = "46833157538";
const SCIENCE_NOTE: &str = "Recorded 2 Dec, outside ounce-core, not in the receipt: another program of the same model (Vallado Python 2.27) differed by at most 0.000049 m or 0.0125 m, depending on constants. No pass mark.";
const PAGE: &str = include_str!("../assets/lab/index.html");
const SCRIPT: &str = include_str!("../assets/lab/app.js");
const REPORT_SCRIPT: &str = include_str!("../assets/lab/report.js");
const STYLE: &str = include_str!("../assets/lab/app.css");

/// Command-line options for `ounce-core ui`.
pub struct Options {
    pub port: u16,
    pub open_browser: bool,
    pub dir: PathBuf,
    pub budget: u64,
    pub timeout_secs: u64,
    /// Exit when stdin closes, so a parent process that holds a pipe to the server cannot leave it running.
    pub parent_pipe: bool,
    /// Folder holding `differential.json` and `<harness>/expected-host.txt` for the committed-reference check.
    pub verify_dir: Option<PathBuf>,
}

impl Options {
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let mut options = Options {
            port: 0,
            open_browser: true,
            dir: default_dir(),
            budget: DEFAULT_INSTRUCTION_BUDGET,
            timeout_secs: 120,
            parent_pipe: false,
            verify_dir: default_verify_dir(),
        };
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
            match arg.as_str() {
                "--no-open" => options.open_browser = false,
                "--parent-pipe" => options.parent_pipe = true,
                "--verify-dir" => options.verify_dir = Some(PathBuf::from(value("--verify-dir")?)),
                "--port" => options.port = value("--port")?.parse().map_err(|_| "--port must be 0-65535")?,
                "--dir" => options.dir = PathBuf::from(value("--dir")?),
                "--budget" => options.budget = value("--budget")?.parse().map_err(|_| "--budget must be a number")?,
                "--timeout" => {
                    options.timeout_secs = value("--timeout")?.parse().map_err(|_| "--timeout must be seconds")?
                }
                other => {
                    return Err(format!(
                        "unknown option '{other}' (try --port N, --no-open, --dir DIR, --budget N, --timeout SECS, --verify-dir DIR, --parent-pipe)"
                    ));
                }
            }
        }
        Ok(options)
    }
}

fn default_verify_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("OUNCE_VERIFY_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("docs/verify"));
    dir.join("differential.json").is_file().then_some(dir)
}

fn default_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OUNCE_LAB_DIR") {
        return PathBuf::from(dir);
    }
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        // Windows has no HOME; keep results somewhere that survives a reboot.
        if let Some(base) = var("LOCALAPPDATA").or_else(|| var("USERPROFILE").map(|p| p.join("AppData/Local"))) {
            return base.join("Ounce Core").join("Checks");
        }
    } else if let Some(home) = var("HOME") {
        return if cfg!(target_os = "macos") {
            home.join("Library/Application Support/Ounce Core/Checks")
        } else {
            home.join(".ounce-core/checks")
        };
    }
    std::env::temp_dir().join("ounce-core-checks")
}

/// Accepts a 64-bit little-endian AArch64 ELF, recognised by content, never by file name.
fn detect(bytes: &[u8]) -> Result<(), String> {
    if bytes.starts_with(b"\x7fELF") {
        let (class, data) = (bytes.get(4).copied(), bytes.get(5).copied());
        let machine = bytes.get(18..20).map(|m| u16::from_le_bytes([m[0], m[1]]));
        return if class == Some(2) && data == Some(1) && machine == Some(0xB7) {
            Ok(())
        } else {
            Err(
                "That is a Linux program, but not for 64-bit ARM (AArch64). Ounce Core checks AArch64 Linux programs."
                    .into(),
            )
        };
    }
    Err("That isn't a program Ounce Core can check. Choose an AArch64 Linux program (.elf).".into())
}

/// One engine's run of the program.
struct EngineRun {
    engine: String,
    status: &'static str, // "exited" (the process ended on its own) | "timeout" | "error"
    exit_code: Option<i32>,
    seconds: f64,
    stop_kind: &'static str,
    stop_line: String,
    log_tail: Vec<String>,
    files: BTreeMap<String, (String, u64)>,
    texts: BTreeMap<String, String>,
    note: String,
}

impl EngineRun {
    fn to_json(&self) -> Value {
        let files: BTreeMap<&String, Value> = self
            .files
            .iter()
            .map(|(k, (sha, size))| (k, json!({"sha256": sha, "bytes": size})))
            .collect();
        json!({
            "engine": self.engine, "status": self.status, "exit_code": self.exit_code,
            "seconds": (self.seconds * 10.0).round() / 10.0, "stop": {"kind": self.stop_kind, "line": self.stop_line},
            "log_tail": self.log_tail, "files": files, "note": self.note,
        })
    }
    fn finished(&self) -> bool {
        self.stop_kind == "exited"
    }
    fn faulted(&self) -> bool {
        matches!(
            self.stop_kind,
            "fault" | "unimplemented" | "unhandled-svc" | "break" | "halt" | "loader"
        )
    }
}

/// Reads how a `run-elf` process ended. `run-elf` prints one `run-elf: DIAGNOSIS:` line when it stops for any
/// reason other than the guest exiting, so a guest that exits with a non-zero code still counts as finished.
fn classify_elf(stderr: &str) -> (&'static str, String) {
    let Some(line) = stderr.lines().find_map(|l| l.strip_prefix("run-elf: DIAGNOSIS:")) else {
        let summary = stderr.lines().rev().find(|l| l.starts_with("[run-elf] engine="));
        return if summary.is_some() {
            ("exited", String::new())
        } else {
            ("unknown", String::new())
        };
    };
    let line = line.trim();
    let kind = if line.starts_with("instruction budget") {
        "budget"
    } else if line.starts_with("cannot load ELF")
        || line.starts_with("cannot build process stack")
        || line.contains("--cpu=native")
    {
        "loader"
    } else if line.contains("syscall") || line.contains("is not a Linux syscall") {
        "unhandled-svc"
    } else if line.starts_with("fault at pc=")
        && (line.contains("nimplemented") || line.contains("not implemented") || line.contains("Unsupported"))
    {
        "unimplemented"
    } else {
        "fault"
    };
    (kind, line.to_string())
}

/// Reads the whole stream to compute an exact SHA-256 and byte count, keeping up to `capture_cap` bytes in memory.
fn drain_hashed<R: Read>(reader: Option<R>, capture_cap: usize) -> (Vec<u8>, String, u64) {
    let mut out = Vec::new();
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    if let Some(mut reader) = reader {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = reader.read(&mut chunk) {
            if n == 0 {
                break;
            }
            hasher.update(&chunk[..n]);
            total += n as u64;
            if out.len() < capture_cap {
                let take = n.min(capture_cap - out.len());
                out.extend_from_slice(&chunk[..take]);
            }
        }
    }
    (out, hex(&hasher.finalize()), total)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The child `run-elf` that one engine's comparison runs.
fn run_elf_command(exe: &Path, program: &Path, engine: &str, budget: u64, stdin_path: Option<&Path>) -> Command {
    let mut command = Command::new(exe);
    command
        .arg("run-elf")
        .arg(program)
        .arg(format!("--cpu={engine}"))
        .arg(format!("--max-insns={budget}"));
    if let Some(stdin) = stdin_path {
        command.arg(format!("--stdin={}", stdin.display()));
    }
    command
        .env_remove("OUNCE_CPU")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::linux::runner::compare_compiled_code(&mut command);
    command
}

fn run_engine(exe: &Path, program: &Path, engine: &str, budget: u64, timeout: u64) -> EngineRun {
    run_engine_with_stdin(exe, program, engine, budget, timeout, None)
}

fn run_engine_with_stdin(
    exe: &Path,
    program: &Path,
    engine: &str,
    budget: u64,
    timeout: u64,
    stdin_path: Option<&Path>,
) -> EngineRun {
    let mut run = EngineRun {
        engine: engine.to_string(),
        status: "error",
        exit_code: None,
        seconds: 0.0,
        stop_kind: "unknown",
        stop_line: String::new(),
        log_tail: Vec::new(),
        files: BTreeMap::new(),
        texts: BTreeMap::new(),
        note: String::new(),
    };
    let start = Instant::now();
    let mut command = run_elf_command(exe, program, engine, budget, stdin_path);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            run.note = format!("could not start the runtime: {e}");
            return run;
        }
    };
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let readers = (
        thread::spawn(move || drain_hashed(stdout, STDOUT_TEXT_CAP)),
        thread::spawn(move || drain_hashed(stderr, STDERR_CAP)),
    );
    let deadline = start + Duration::from_secs(timeout + 15);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                run.status = "exited";
                run.exit_code = status.code();
                break;
            }
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                run.status = "timeout";
                break;
            }
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(_) => break,
        }
    }
    run.seconds = start.elapsed().as_secs_f64();
    let (out_bytes, out_sha, out_total) = readers.0.join().unwrap_or_default();
    let (err_bytes, _, _) = readers.1.join().unwrap_or_default();
    let out_text = String::from_utf8_lossy(&out_bytes).into_owned();
    let err_text = String::from_utf8_lossy(&err_bytes).into_owned();
    let mut log = out_text.clone();
    log.push_str(&err_text);
    let (kind, line) = classify_elf(&err_text);
    run.stop_kind = if run.status == "timeout" { "timeout" } else { kind };
    run.stop_line = line;
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    run.log_tail = lines[lines.len().saturating_sub(30)..]
        .iter()
        .map(|l| l.chars().take(240).collect())
        .collect();
    // What the program writes to stdout is its output, byte for byte.
    if out_total > 0 {
        run.files.insert(CONSOLE.into(), (out_sha, out_total));
        run.texts.insert(CONSOLE.into(), out_text);
    }
    run
}

const CONSOLE: &str = "(guest console output)";

fn label(engine: &str) -> &'static str {
    match engine {
        "tier3" => "Tier-3",
        "tier4" => "Tier-4",
        _ => "interpreter",
    }
}

/// The first output difference between two runs, as the page shows it.
fn first_diff(a: &EngineRun, b: &EngineRun) -> Option<Value> {
    let mut paths: Vec<&String> = a.files.keys().chain(b.files.keys()).collect();
    paths.sort();
    paths.dedup();
    for path in paths {
        match (a.files.get(path), b.files.get(path)) {
            (Some(x), Some(y)) if x.0 == y.0 => continue,
            (Some(_), Some(_)) => {
                if let (Some(ta), Some(tb)) = (a.texts.get(path), b.texts.get(path)) {
                    let (la, lb): (Vec<&str>, Vec<&str>) = (ta.lines().collect(), tb.lines().collect());
                    let n = la.len().max(lb.len());
                    for i in 0..n {
                        let (x, y) = (
                            la.get(i).copied().unwrap_or("(no line)"),
                            lb.get(i).copied().unwrap_or("(no line)"),
                        );
                        if x != y {
                            let cut = |s: &str| s.chars().take(200).collect::<String>();
                            return Some(
                                json!({"path": path, "line": i + 1, "a_label": label(&a.engine), "a": cut(x), "b_label": label(&b.engine), "b": cut(y)}),
                            );
                        }
                    }
                }
                return Some(
                    json!({"path": path, "note": "the files differ (binary or larger than the compare limit)"}),
                );
            }
            (Some(_), None) => {
                return Some(json!({"path": path, "note": format!("only {} wrote this file", label(&a.engine))}));
            }
            (None, _) => {
                return Some(json!({"path": path, "note": format!("only {} wrote this file", label(&b.engine))}));
            }
        }
    }
    None
}

fn same_outcome(a: &EngineRun, b: &EngineRun) -> bool {
    a.stop_kind == b.stop_kind && a.exit_code == b.exit_code && first_diff(a, b).is_none()
}

fn verdict(runs: &[EngineRun]) -> Value {
    let verdict = |kind: &str, headline: &str, detail: String, diff: Option<Value>| json!({"kind": kind, "headline": headline, "detail": detail, "diff": diff, "reference": false});
    let unfinished = |r: &&EngineRun| !r.finished() && !r.faulted();
    let describe = |r: &EngineRun| {
        format!(
            "{}: {}",
            label(&r.engine),
            if r.stop_line.is_empty() {
                r.stop_kind.to_string()
            } else {
                r.stop_line.clone()
            }
        )
    };
    let tiers: Vec<&EngineRun> = runs.iter().collect();

    if let Some(t) = tiers.iter().find(|t| t.faulted()) {
        return if tiers.iter().all(|x| x.stop_kind == t.stop_kind) {
            match t.stop_kind {
                "unhandled-svc" => verdict(
                    "fails",
                    "The program called a Linux system call Ounce-Core does not handle yet",
                    format!(
                        "{} Report the system call using .github/ISSUE_TEMPLATE/emulation_bug.yml.",
                        describe(t)
                    ),
                    None,
                ),
                "unimplemented" => verdict(
                    "fails",
                    "The program used an instruction Ounce-Core could not decode",
                    format!(
                        "{} Report the instruction word using .github/ISSUE_TEMPLATE/emulation_bug.yml.",
                        describe(t)
                    ),
                    None,
                ),
                _ => verdict(
                    "fails",
                    "The program stops with an error",
                    format!(
                        "{} Both engines stop the same way, so this can't say whether the program or Ounce-Core is at fault. If the program is one of the known test programs, 'Compare with the recorded reference' shows what it should write.",
                        describe(t)
                    ),
                    None,
                ),
            }
        } else {
            verdict(
                "diverges",
                "The two engines gave different results",
                format!(
                    "{} | Report this with .github/ISSUE_TEMPLATE/emulation_bug.yml.",
                    tiers.iter().map(|x| describe(x)).collect::<Vec<_>>().join(" | ")
                ),
                None,
            )
        };
    }
    if let Some(t) = tiers.iter().find(|t| unfinished(t)) {
        return verdict(
            "unfinished",
            "The program didn't finish within the limit",
            describe(t),
            None,
        );
    }
    if tiers.len() >= 2 {
        for other in tiers.iter().skip(1) {
            if !same_outcome(tiers[0], other) {
                return verdict(
                    "diverges",
                    "The engines gave different results",
                    "An emulator bug between engines. Report this with .github/ISSUE_TEMPLATE/emulation_bug.yml, including the program and the first differing line.".into(),
                    first_diff(tiers[0], other),
                );
            }
        }
    }
    let names = tiers.iter().map(|r| label(&r.engine)).collect::<Vec<_>>().join(", ");
    verdict(
        "agrees",
        if tiers.len() > 2 {
            "All engines agreed"
        } else {
            "Both engines agreed"
        },
        format!(
            "{names} ended the same way and printed the same output. Turn on 'Compare with the recorded reference' to check a known test program's output. This is one run, not a proof."
        ),
        None,
    )
}

/// The verdict the page shows. Agreement counts only if there was output and a comparison was made;
/// otherwise the check is `unchecked` ("Could not check"). `reference` is `Null` when none was asked for.
fn check_verdict(runs: &[EngineRun], reference: &Value) -> Value {
    let found = verdict(runs);
    if found["kind"] != "agrees" {
        return found;
    }
    let printed = |r: &EngineRun| r.texts.get(CONSOLE).map(|t| t.trim().to_string()).unwrap_or_default();
    let status = reference["status"].as_str();
    let why = if runs.iter().all(|r| printed(r).is_empty()) {
        "The program printed nothing, so there is no result to check."
    } else if runs
        .iter()
        .any(|r| printed(r).split_whitespace().any(|w| w == "points=0"))
    {
        "The program reported zero points (points=0), so it computed nothing to check. It may need input data, which the workbench does not supply."
    } else if status.is_some_and(|s| s != "matches" && s != "differs") {
        "The comparison with the recorded reference was asked for and did not happen."
    } else if runs.len() < 2 && status.is_none() {
        "Only one engine ran and no reference was compared, so the output was not compared with anything."
    } else {
        return found;
    };
    json!({"kind": "unchecked", "headline": "Could not check", "detail": why, "diff": null, "reference": false})
}

/// What one check should do. Defaults reproduce the original behaviour: both emulator tiers, the server's budget.
struct CheckOptions {
    /// The page asked for a run on this computer's CPU, which `run-elf` cannot do; the result says so.
    native_requested: bool,
    engines: Vec<&'static str>,
    budget: Option<u64>,
    reference: bool,
}

/// One known harness the committed reference can be checked against.
struct Harness {
    dir: String,
}

fn norm(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

/// Harness programs are matched by file name, as `scripts/verify_differential.py` names them.
/// A program may be named after a harness that has no recorded reference file, which `host_reference` reports.
fn find_harness(verify_dir: &Path, name: &str) -> Option<Harness> {
    let doc: Value = serde_json::from_slice(&std::fs::read(verify_dir.join("differential.json")).ok()?).ok()?;
    let lower = name.to_lowercase();
    let suffix = ".elf";
    let stem = norm(if lower.ends_with(suffix) {
        &name[..name.len() - suffix.len()]
    } else {
        name
    });
    doc["harnesses"].as_array()?.iter().find_map(|h| {
        let (name, dir) = (norm(h["name"].as_str()?), norm(h["dir"].as_str()?));
        (stem == name || stem == dir || stem == format!("{name}-harness")).then(|| Harness {
            dir: h["dir"].as_str().unwrap_or_default().to_string(),
        })
    })
}

/// Byte-for-byte comparison of a harness's output with the committed host reference.
fn compare_reference(harness: &str, expected: &str, actual: &str) -> Value {
    let (want, got): (Vec<&str>, Vec<&str>) = (expected.lines().collect(), actual.lines().collect());
    let first = (0..want.len().max(got.len())).find(|&i| want.get(i) != got.get(i));
    let same = expected == actual;
    json!({
        "status": if same { "matches" } else { "differs" }, "harness": harness,
        "expected_lines": want.len(), "actual_lines": got.len(), "expected_sha256": hex(&Sha256::digest(expected.as_bytes())),
        "first_difference": first.map(|i| json!({"line": i + 1, "expected": want.get(i), "actual": got.get(i)})),
    })
}

fn host_reference(verify_dir: Option<&Path>, name: &str, runs: &[EngineRun]) -> Value {
    let Some(dir) = verify_dir else {
        return json!({"status": "unavailable", "note": "The recorded reference data is not installed with this copy."});
    };
    let Some(harness) = find_harness(dir, name) else {
        return json!({"status": "unknown-program", "note": "This program is not one of the known test programs, so there is no recorded reference to compare with."});
    };
    let Ok(expected) = std::fs::read_to_string(dir.join(&harness.dir).join("expected-host.txt")) else {
        return json!({"status": "unavailable", "harness": harness.dir, "note": "The recorded reference for this test program is missing."});
    };
    let Some(run) = runs.iter().find(|r| r.finished()) else {
        return json!({"status": "not-run", "harness": harness.dir, "note": "The program did not finish, so there is no output to compare."});
    };
    let Some(actual) = run.texts.get(CONSOLE) else {
        return json!({"status": "no-output", "harness": harness.dir, "note": "The program finished but printed nothing."});
    };
    compare_reference(&harness.dir, &expected, actual)
}

/// What an issue report needs to know about this computer: operating system, version and chip. Best effort:
/// a field the system does not answer is left empty, never guessed.
fn host_info() -> Value {
    fn run(program: &str, args: &[&str]) -> String {
        std::process::Command::new(program)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }
    let (os, version, chip) = if cfg!(target_os = "macos") {
        (
            "macOS".to_string(),
            run("sw_vers", &["-productVersion"]),
            run("sysctl", &["-n", "machdep.cpu.brand_string"]),
        )
    } else {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let pretty = release
            .lines()
            .find_map(|l| l.strip_prefix("PRETTY_NAME="))
            .map(|v| v.trim_matches('"').to_string())
            .unwrap_or_default();
        let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let chip = cpu
            .lines()
            .find(|l| l.starts_with("model name"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default();
        (
            if pretty.is_empty() {
                std::env::consts::OS.to_string()
            } else {
                pretty
            },
            String::new(),
            chip,
        )
    };
    json!({"os": os, "os_version": version, "arch": std::env::consts::ARCH, "chip": chip})
}

struct OrbitsAssets {
    program: Option<PathBuf>,
    data: Option<PathBuf>,
    arm_ref: Option<PathBuf>,
}

/// A demo file comes only from its environment variable; the workbench never guesses at a home
/// directory. `OUNCE_ORBITS_PROGRAM` is the `sgp4_O2` program, `OUNCE_ORBITS_DATA` the Space-Track
/// TLE file and `OUNCE_ORBITS_ARM_REF` the recorded ARM hardware output (`scripts/reproduce.sh`
/// fetches the public data).
fn env_file(var: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(var)?);
    path.is_file().then_some(path)
}

fn resolve_orbits_assets() -> OrbitsAssets {
    OrbitsAssets {
        program: env_file("OUNCE_ORBITS_PROGRAM"),
        data: env_file("OUNCE_ORBITS_DATA"),
        arm_ref: env_file("OUNCE_ORBITS_ARM_REF"),
    }
}

fn sha256_file(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((hex(&hasher.finalize()), total))
}

fn orbits_assets_ready() -> bool {
    let assets = resolve_orbits_assets();
    let Some(prog) = assets.program else {
        return false;
    };
    let Some(data) = assets.data else {
        return false;
    };
    let Ok(prog_bytes) = std::fs::read(&prog) else {
        return false;
    };
    if detect(&prog_bytes).is_err() {
        return false;
    }
    matches!(sha256_file(&data), Ok((sha, _)) if sha == PINNED_TLE_SHA256)
}

fn satellite_label(norad_id: &str) -> String {
    match norad_id {
        "20580" => "Hubble (20580)".into(),
        "25544" => "ISS (25544)".into(),
        "27424" => "Aqua (27424)".into(),
        "33591" => "NOAA-19 (33591)".into(),
        "39084" => "Landsat 8 (39084)".into(),
        "41866" => "GOES-16 (41866)".into(),
        other => format!("NORAD {other}"),
    }
}

fn parse_tle_satellites(tle_text: &str) -> (Vec<String>, Vec<usize>) {
    let mut sats = Vec::new();
    let mut record_to_sat = Vec::new();
    let lines: Vec<&str> = tle_text
        .lines()
        .map(str::trim_end)
        .filter(|l| l.len() > 60 && (l.starts_with('1') || l.starts_with('2')))
        .collect();
    for pair in lines.chunks_exact(2) {
        if pair[0].starts_with('1') && pair[1].starts_with('2') {
            let norad = pair[0].get(2..7).unwrap_or("").trim();
            let lbl = if norad.is_empty() {
                "Unknown".into()
            } else {
                satellite_label(norad)
            };
            let sat_idx = if let Some(pos) = sats.iter().position(|s| s == &lbl) {
                pos
            } else {
                sats.push(lbl);
                sats.len() - 1
            };
            record_to_sat.push(sat_idx);
        }
    }
    (sats, record_to_sat)
}

fn decode_hex_f64(word: &str) -> Option<f64> {
    if word.len() != 16 {
        return None;
    }
    u64::from_str_radix(word, 16).ok().map(f64::from_bits)
}

fn round_to(v: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (v * scale).round() / scale
}

fn parse_orbits_output(stdout: &str, satellites: &[String], record_to_sat: &[usize]) -> Value {
    let mut points: u64 = 0;
    let mut ok: u64 = 0;
    let mut seen_sat = vec![false; satellites.len()];
    let mut positions = Vec::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("points=") {
            for part in rest.split_whitespace() {
                if let Some(v) = part.strip_prefix("points=") {
                    points = v.parse().unwrap_or(points);
                } else if let Some(v) = part.strip_prefix("ok=") {
                    ok = v.parse().unwrap_or(ok);
                }
            }
            if let Some((p_str, ok_str)) = rest.split_once(" ok=") {
                points = p_str.trim().parse().unwrap_or(points);
                ok = ok_str.trim().parse().unwrap_or(ok);
            }
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() != 8 {
            continue;
        }
        let Ok(rec_idx) = cols[0].parse::<usize>() else {
            continue;
        };
        let Some(&sat_idx) = record_to_sat.get(rec_idx) else {
            continue;
        };
        let Ok(minutes) = cols[1].parse::<i64>() else {
            continue;
        };
        if sat_idx < satellites.len()
            && !seen_sat[sat_idx]
            && let (Some(x), Some(y), Some(z), Some(vx), Some(vy), Some(vz)) = (
                decode_hex_f64(cols[2]),
                decode_hex_f64(cols[3]),
                decode_hex_f64(cols[4]),
                decode_hex_f64(cols[5]),
                decode_hex_f64(cols[6]),
                decode_hex_f64(cols[7]),
            )
        {
            seen_sat[sat_idx] = true;
            let r = (x * x + y * y + z * z).sqrt();
            let alt = r - 6371.0;
            let speed = (vx * vx + vy * vy + vz * vz).sqrt();
            positions.push(json!({
                "satellite": satellites[sat_idx],
                "minutes": minutes,
                "x_km": round_to(x, 3),
                "y_km": round_to(y, 3),
                "z_km": round_to(z, 3),
                "alt_km": round_to(alt, 1),
                "speed_kms": round_to(speed, 3),
            }));
        }
    }
    json!({
        "points": points,
        "ok": ok,
        "satellites": satellites,
        "positions": positions,
    })
}

/// Pure-Rust UTC date formatter from Unix seconds (Howard Hinnant's civil-from-days).
fn utc_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    let h = sod / 3600;
    let min = (sod % 3600) / 60;
    let s = sod % 60;
    format!("{year:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02} UTC")
}

struct Lab {
    exe: PathBuf,
    dir: PathBuf,
    token: String,
    port: u16,
    budget: u64,
    timeout: u64,
    verify_dir: Option<PathBuf>,
    checks: Mutex<Vec<(String, Value)>>,
    counter: Mutex<u32>,
}

impl Lab {
    fn start_check(
        self: &Arc<Self>,
        name: &str,
        bytes: Vec<u8>,
        options: CheckOptions,
    ) -> Result<String, (u16, String)> {
        let CheckOptions {
            native_requested,
            engines,
            budget,
            reference,
        } = options;
        let budget = budget.unwrap_or(self.budget);
        detect(&bytes).map_err(|message| (400, message))?;
        let sha = hex(&Sha256::digest(&bytes));
        let id = {
            let mut n = self.counter.lock().unwrap();
            *n += 1;
            format!("{:04}-{}", *n, &sha[..10])
        };
        let work = self.dir.join(&id);
        std::fs::create_dir_all(&work).map_err(|e| (500, format!("could not create {}: {e}", work.display())))?;
        let program = work.join("program.elf");
        std::fs::write(&program, &bytes).map_err(|e| (500, format!("could not save the program: {e}")))?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
        let bytes_len = bytes.len();
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.checks.lock().unwrap().push((id.clone(), json!({
            "schema_version": "ounce-core/workbench-check-v1",
            "id": id, "name": name, "sha256": sha, "bytes": bytes_len, "native": false, "budget": budget, "format": "elf",
            "status": "running", "started": started, "engines": [], "verdict": null,
        })));
        let lab = Arc::clone(self);
        let check_id = id.clone();
        let check_name = name;
        let check_sha = sha;
        thread::spawn(move || {
            let names = engines;
            let runs: Vec<EngineRun> = thread::scope(|scope| {
                let handles: Vec<_> = names
                    .iter()
                    .map(|n| scope.spawn(|| run_engine(&lab.exe, &program, n, budget, lab.timeout)))
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let host = if reference {
                host_reference(lab.verify_dir.as_deref(), &check_name, &runs)
            } else {
                Value::Null
            };
            let result = json!({
                "schema_version": "ounce-core/workbench-check-v1",
                "id": check_id,
                "name": check_name,
                "sha256": check_sha,
                "bytes": bytes_len,
                "native": false,
                "native_note": if native_requested { Value::from("Linux programs can't be run on this computer's CPU by Ounce Core (run-elf has no native engine), so they were checked on Tier-3 and Tier-4 only.") } else { Value::Null },
                "format": "elf",
                "budget": budget,
                "started": started,
                "engines": runs.iter().map(EngineRun::to_json).collect::<Vec<_>>(),
                "verdict": check_verdict(&runs, &host),
                "host_reference": host,
                "status": "done"
            });
            let _ = std::fs::write(
                work.join("result.json"),
                serde_json::to_vec_pretty(&result).unwrap_or_default(),
            );
            let mut checks = lab.checks.lock().unwrap();
            if let Some((_, value)) = checks.iter_mut().find(|(i, _)| *i == check_id) {
                for key in ["engines", "verdict", "host_reference", "native_note", "status"] {
                    value[key] = result[key].clone();
                }
            }
        });
        Ok(id)
    }

    fn push_unchecked_preset(
        self: &Arc<Self>,
        name: &str,
        sha: String,
        bytes_len: usize,
        budget: u64,
        why: &str,
        cmd: &str,
    ) -> Result<String, (u16, String)> {
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let id = {
            let mut n = self.counter.lock().unwrap();
            *n += 1;
            format!("{:04}-{}", *n, &sha[..10.min(sha.len())])
        };
        let work = self.dir.join(&id);
        std::fs::create_dir_all(&work).map_err(|e| (500, format!("could not create {}: {e}", work.display())))?;
        let verdict = json!({
            "kind": "unchecked",
            "headline": "Could not check",
            "detail": why,
            "diff": Value::Null,
            "reference": false,
        });
        let result = json!({
            "schema_version": "ounce-core/workbench-check-v1",
            "preset": "real-orbits",
            "id": id,
            "name": name,
            "sha256": sha,
            "bytes": bytes_len,
            "native": false,
            "native_note": Value::Null,
            "format": "elf",
            "budget": budget,
            "started": started,
            "engines": [],
            "verdict": verdict,
            "host_reference": Value::Null,
            "machine_check": {
                "status": "unchecked",
                "headline": "Could not check",
                "detail": why,
                "live_engines": [],
                "live_agreed": false,
                "arm_hardware": {
                    "recorded": true,
                    "date": ARM_RUN_DATE,
                    "run_id": ARM_RUN_ID,
                    "expected_sha256": PINNED_ARM_OUT_SHA256,
                    "status": "not-compared",
                }
            },
            "science_check": {
                "status": "not_compared",
                "headline": "Not compared with a paper.",
                "note": SCIENCE_NOTE,
            },
            "orbits": {
                "points": 0,
                "ok": 0,
                "satellites": [],
                "positions": [],
            },
            "receipt": {
                "program": name,
                "program_sha256": sha,
                "data": "none",
                "data_sha256": Value::Null,
                "output_sha256": Value::Null,
                "command": cmd,
                "machine": host_info(),
                "date_utc": utc_timestamp(started),
            },
            "status": "done",
        });
        let _ = std::fs::write(
            work.join("result.json"),
            serde_json::to_vec_pretty(&result).unwrap_or_default(),
        );
        self.checks.lock().unwrap().push((id.clone(), result));
        Ok(id)
    }

    fn start_real_orbits(self: &Arc<Self>, no_data: bool) -> Result<String, (u16, String)> {
        let assets = resolve_orbits_assets();
        let budget = self.budget.max(2_000_000_000);
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let check_name = if no_data {
            "Real satellite orbits (no data)"
        } else {
            "Real satellite orbits (Space-Track)"
        };
        let cmd_desc = if no_data {
            "ounce-core run-elf sgp4_O2 --cpu=interpreter|tier3|tier4"
        } else {
            "ounce-core run-elf sgp4_O2 --cpu=interpreter|tier3|tier4 --stdin=spacetrack-tles.tle"
        };

        let Some(prog_path) = assets.program else {
            return self.push_unchecked_preset(
                check_name,
                "0".repeat(64),
                0,
                budget,
                "Could not check: the satellite orbit program (sgp4_O2) was not found. Set OUNCE_ORBITS_PROGRAM to its path.",
                cmd_desc,
            );
        };
        let Ok(prog_bytes) = std::fs::read(&prog_path) else {
            return self.push_unchecked_preset(
                check_name,
                "0".repeat(64),
                0,
                budget,
                "Could not check: failed to read the stored satellite orbit program.",
                cmd_desc,
            );
        };
        let prog_sha = hex(&Sha256::digest(&prog_bytes));
        let prog_len = prog_bytes.len();
        if let Err(reason) = detect(&prog_bytes) {
            return self.push_unchecked_preset(
                check_name,
                prog_sha,
                prog_len,
                budget,
                &format!("Could not check: {reason}"),
                cmd_desc,
            );
        }

        let (data_path_opt, data_sha_opt, satellites, record_to_sat) = if no_data {
            (None, None, Vec::new(), Vec::new())
        } else {
            let Some(data_path) = assets.data else {
                return self.push_unchecked_preset(
                    check_name,
                    prog_sha,
                    prog_len,
                    budget,
                    "Could not check: Space-Track orbit records (spacetrack-tles.tle) were not found. Set OUNCE_ORBITS_DATA to the file's path.",
                    cmd_desc,
                );
            };
            let Ok(tle_bytes) = std::fs::read(&data_path) else {
                return self.push_unchecked_preset(
                    check_name,
                    prog_sha,
                    prog_len,
                    budget,
                    "Could not check: failed to read stored Space-Track orbit records.",
                    cmd_desc,
                );
            };
            let data_sha = hex(&Sha256::digest(&tle_bytes));
            if data_sha != PINNED_TLE_SHA256 {
                return self.push_unchecked_preset(
                    check_name,
                    prog_sha,
                    prog_len,
                    budget,
                    "Could not check: the local TLE file does not match the pinned 407-record Space-Track dataset.",
                    cmd_desc,
                );
            }
            let tle_text = String::from_utf8_lossy(&tle_bytes);
            let (sats, rec_map) = parse_tle_satellites(&tle_text);
            (Some(data_path), Some(data_sha), sats, rec_map)
        };
        let records = record_to_sat.len();

        let id = {
            let mut n = self.counter.lock().unwrap();
            *n += 1;
            format!("{:04}-{}", *n, &prog_sha[..10])
        };
        let work = self.dir.join(&id);
        std::fs::create_dir_all(&work).map_err(|e| (500, format!("could not create {}: {e}", work.display())))?;
        let program_copy = work.join("program.elf");
        std::fs::write(&program_copy, &prog_bytes).map_err(|e| (500, format!("could not save the program: {e}")))?;

        self.checks.lock().unwrap().push((
            id.clone(),
            json!({
                "schema_version": "ounce-core/workbench-check-v1",
                "preset": "real-orbits",
                "id": id,
                "name": check_name,
                "sha256": prog_sha,
                "bytes": prog_len,
                "native": false,
                "budget": budget,
                "format": "elf",
                "status": "running",
                "started": started,
                "engines": [],
                "verdict": Value::Null,
            }),
        ));

        let lab = Arc::clone(self);
        let check_id = id.clone();
        let arm_ref = assets.arm_ref;
        thread::spawn(move || {
            // Tier-4 only runs when this build has it; otherwise the check runs the engines it can.
            let engine_names: Vec<&str> = ["interpreter", "tier3", "tier4"]
                .into_iter()
                .filter(|n| *n != "tier4" || cfg!(feature = "native-jit"))
                .collect();
            let exe_ref = &lab.exe;
            let prog_ref = &program_copy;
            let timeout = lab.timeout;
            let stdin_ref = data_path_opt.as_deref();
            let runs: Vec<EngineRun> = thread::scope(|scope| {
                let handles: Vec<_> = engine_names
                    .iter()
                    .map(|n| {
                        scope.spawn(move || run_engine_with_stdin(exe_ref, prog_ref, n, budget, timeout, stdin_ref))
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });

            let mut verdict = check_verdict(&runs, &Value::Null);
            let stdout_text = runs
                .iter()
                .find(|r| r.finished())
                .and_then(|r| r.texts.get(CONSOLE))
                .map(String::as_str)
                .unwrap_or("");
            let orbits = parse_orbits_output(stdout_text, &satellites, &record_to_sat);
            let pts = orbits["points"].as_u64().unwrap_or(0);
            if pts == 0 && verdict["kind"] == "agrees" {
                verdict = json!({
                    "kind": "unchecked",
                    "headline": "Could not check",
                    "detail": "The orbit program computed 0 points because no orbit records were supplied.",
                    "diff": Value::Null,
                    "reference": false,
                });
            }

            let live_out_sha = runs
                .iter()
                .find(|r| r.finished())
                .and_then(|r| r.files.get(CONSOLE))
                .map(|(s, _)| s.clone());
            let live_agreed = verdict["kind"] == "agrees" && pts > 0;

            let arm_status = if no_data || pts == 0 {
                "not-compared"
            } else if let (Some(arm_path), Some(out_sha)) = (arm_ref.as_deref(), live_out_sha.as_deref()) {
                match sha256_file(arm_path) {
                    Ok((ref_sha, _)) if ref_sha == PINNED_ARM_OUT_SHA256 && ref_sha == out_sha => "matches",
                    Ok(_) => "differs",
                    Err(_) => "unavailable",
                }
            } else {
                "unavailable"
            };

            let machine_status = if no_data || pts == 0 {
                "unchecked"
            } else if !live_agreed {
                if verdict["kind"] == "diverges" || arm_status == "differs" {
                    "differs"
                } else {
                    "fails"
                }
            } else if arm_status == "matches" {
                "matches"
            } else {
                "live_agrees"
            };

            let machine_detail = if no_data || pts == 0 {
                "0 positions worked out because no satellite data was provided. Refused to mark as a pass.".to_string()
            } else if machine_status == "matches" {
                format!(
                    "Live run across interpreter, Tier-3, and Tier-4 agreed on all {pts} positions ({records} Space-Track orbit records, {} satellites) and matched the recorded real ARM hardware output from {ARM_RUN_DATE} (run {ARM_RUN_ID}).",
                    satellites.len()
                )
            } else if machine_status == "live_agrees" {
                format!(
                    "Live run across interpreter, Tier-3, and Tier-4 agreed on all {pts} positions ({records} Space-Track orbit records). Recorded 2 Dec ARM hardware output file was not present on disk to compare."
                )
            } else {
                verdict["detail"]
                    .as_str()
                    .unwrap_or("Machine check did not pass.")
                    .to_string()
            };

            let machine_check = json!({
                "status": machine_status,
                "headline": if machine_status == "unchecked" {
                    "Could not check"
                } else if machine_status == "matches" {
                    "Live engines agreed and matched recorded ARM hardware"
                } else if machine_status == "live_agrees" {
                    "Live engines agreed"
                } else {
                    "Machine check failed or differed"
                },
                "detail": machine_detail,
                "live_engines": engine_names,
                "live_agreed": live_agreed,
                "arm_hardware": {
                    "recorded": true,
                    "date": ARM_RUN_DATE,
                    "run_id": ARM_RUN_ID,
                    "expected_sha256": PINNED_ARM_OUT_SHA256,
                    "status": arm_status,
                },
            });

            let science_check = json!({
                "status": "not_compared",
                "headline": "Not compared with a paper.",
                "note": SCIENCE_NOTE,
            });

            let data_label = if no_data {
                "none (no-data honesty test)".to_string()
            } else {
                format!(
                    "spacetrack-tles.tle ({} satellites, {records} orbit records, USSPACECOM via Space-Track.org)",
                    satellites.len()
                )
            };

            let receipt = json!({
                "program": "sgp4_O2",
                "program_sha256": prog_sha,
                "data": data_label,
                "data_sha256": data_sha_opt,
                "output_sha256": live_out_sha,
                "command": cmd_desc,
                "machine": host_info(),
                "date_utc": utc_timestamp(started),
            });

            let result = json!({
                "schema_version": "ounce-core/workbench-check-v1",
                "preset": "real-orbits",
                "id": check_id,
                "name": check_name,
                "sha256": prog_sha,
                "bytes": prog_len,
                "native": false,
                "native_note": Value::Null,
                "format": "elf",
                "budget": budget,
                "started": started,
                "engines": runs.iter().map(EngineRun::to_json).collect::<Vec<_>>(),
                "verdict": verdict,
                "host_reference": Value::Null,
                "machine_check": machine_check,
                "science_check": science_check,
                "orbits": orbits,
                "receipt": receipt,
                "status": "done",
            });
            let _ = std::fs::write(
                work.join("result.json"),
                serde_json::to_vec_pretty(&result).unwrap_or_default(),
            );
            let mut checks = lab.checks.lock().unwrap();
            if let Some((_, value)) = checks.iter_mut().find(|(i, _)| *i == check_id) {
                for key in [
                    "engines",
                    "verdict",
                    "host_reference",
                    "native_note",
                    "machine_check",
                    "science_check",
                    "orbits",
                    "receipt",
                    "status",
                ] {
                    value[key] = result[key].clone();
                }
            }
        });
        Ok(id)
    }

    fn summary(value: &Value) -> Value {
        json!({"id": value["id"], "name": value["name"], "status": value["status"], "native": value["native"],
               "started": value["started"], "kind": value["verdict"]["kind"], "headline": value["verdict"]["headline"]})
    }
}

struct Req {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn read_request(stream: &mut TcpStream) -> Result<Req, (u16, &'static str)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let (mut buf, mut chunk) = (Vec::new(), [0u8; 8192]);
    let head_end = loop {
        if let Some(p) = find(&buf, b"\r\n\r\n") {
            break p;
        }
        if buf.len() > MAX_HEADER {
            return Err((431, "headers too large"));
        }
        let n = stream.read(&mut chunk).map_err(|_| (408, "request timed out"))?;
        if n == 0 {
            return Err((400, "connection closed"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let headers: HashMap<String, String> = lines
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    if headers.contains_key("transfer-encoding") {
        return Err((411, "send a Content-Length"));
    }
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if len > MAX_UPLOAD {
        return Err((413, "that file is larger than the 64 MiB limit"));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).map_err(|_| (408, "upload timed out"))?;
        if n == 0 {
            return Err((400, "upload ended early"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    let (path, query_text) = target.split_once('?').unwrap_or((&target, ""));
    let query = query_text
        .split('&')
        .filter_map(|p| p.split_once('=').map(|(k, v)| (pct_decode(k), pct_decode(v))))
        .collect();
    Ok(Req {
        method,
        path: path.to_string(),
        query,
        headers,
        body,
    })
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src data:\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

/// Reads the optional settings of a new check: `native=1`, `engines=tier3,tier4`, `budget=N`, `reference=1`.
fn check_options(query: &HashMap<String, String>) -> Result<CheckOptions, String> {
    let engines = match query.get("engines").map(String::as_str) {
        None | Some("") if cfg!(feature = "native-jit") => vec!["tier3", "tier4"],
        None | Some("") => vec!["tier3"],
        Some(list) => {
            let mut out: Vec<&'static str> = Vec::new();
            for name in list.split(',') {
                let name = match name {
                    "tier3" => "tier3",
                    "tier4" => "tier4",
                    _ => return Err(format!("Unknown engine '{name}'. Choose tier3, tier4 or both.")),
                };
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            out
        }
    };
    let budget = match query.get("budget").map(String::as_str) {
        None | Some("") => None,
        Some(text) => match text.parse::<u64>() {
            Ok(n) if n > 0 => Some(n),
            _ => return Err("The instruction budget must be a whole number greater than zero.".into()),
        },
    };
    Ok(CheckOptions {
        native_requested: query.get("native").is_some_and(|v| v == "1"),
        engines,
        budget,
        reference: query.get("reference").is_some_and(|v| v == "1"),
    })
}

fn route(lab: &Arc<Lab>, req: &Req) -> (u16, &'static str, Vec<u8>) {
    let json_body = |status: u16, value: Value| {
        (
            status,
            "application/json",
            serde_json::to_vec(&value).unwrap_or_default(),
        )
    };
    let error = |status: u16, message: &str| json_body(status, json!({"error": message}));
    let (own_host, own_local) = (format!("127.0.0.1:{}", lab.port), format!("localhost:{}", lab.port));
    if !req
        .headers
        .get("host")
        .is_some_and(|h| *h == own_host || *h == own_local)
    {
        return error(403, "This server only answers requests addressed to it on localhost.");
    }
    if let Some(origin) = req.headers.get("origin")
        && *origin != format!("http://{own_host}")
        && *origin != format!("http://{own_local}")
    {
        return error(403, "Cross-site requests are refused.");
    }
    if req.method == "GET" && req.path == "/" {
        if req.query.get("t") != Some(&lab.token) {
            return (
                403,
                "text/plain; charset=utf-8",
                b"Open the address that `ounce-core ui` printed; it contains this session's key.".to_vec(),
            );
        }
        let page = PAGE.replace("__OUNCE_TOKEN__", &lab.token);
        return (200, "text/html; charset=utf-8", page.into_bytes());
    }
    if req.method == "GET" && req.path == "/app.js" {
        return (200, "text/javascript; charset=utf-8", SCRIPT.as_bytes().to_vec());
    }
    if req.method == "GET" && req.path == "/report.js" {
        return (200, "text/javascript; charset=utf-8", REPORT_SCRIPT.as_bytes().to_vec());
    }
    if req.method == "GET" && req.path == "/app.css" {
        return (200, "text/css; charset=utf-8", STYLE.as_bytes().to_vec());
    }
    if !req.path.starts_with("/api/") {
        return error(404, "Not found.");
    }
    if req.headers.get("x-ounce-token") != Some(&lab.token) {
        return error(403, "Missing or wrong session key.");
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/checks") => {
            let checks = lab.checks.lock().unwrap();
            json_body(
                200,
                json!({"checks": checks.iter().rev().map(|(_, v)| Lab::summary(v)).collect::<Vec<_>>()}),
            )
        }
        ("POST", "/api/checks") => {
            let name = req.query.get("name").map(String::as_str).unwrap_or("program.elf");
            let options = match check_options(&req.query) {
                Ok(options) => options,
                Err(message) => return error(400, &message),
            };
            match lab.start_check(name, req.body.clone(), options) {
                Ok(id) => json_body(202, json!({"id": id})),
                Err((status, message)) => error(status, &message),
            }
        }
        ("POST", "/api/presets/real-orbits") => {
            let no_data = req.query.get("no_data").is_some_and(|v| v == "1");
            match lab.start_real_orbits(no_data) {
                Ok(id) => json_body(202, json!({"id": id})),
                Err((status, message)) => error(status, &message),
            }
        }
        ("GET", "/api/config") => json_body(
            200,
            json!({
                "native": false,
                "default_budget": lab.budget,
                "timeout_seconds": lab.timeout,
                "engines": ["tier3", "tier4"],
                "reference_data": lab.verify_dir.is_some(),
                "orbits_ready": orbits_assets_ready(),
                "version": env!("CARGO_PKG_VERSION"),
                "commit": option_env!("OUNCE_GIT_COMMIT").unwrap_or(""),
                "host": host_info(),
            }),
        ),
        ("GET", path) if path.starts_with("/api/checks/") && path.ends_with("/program") => {
            // The program a check was started with, so the page can check it again after the app uploaded it.
            let id = &path["/api/checks/".len()..path.len() - "/program".len()];
            let known = lab.checks.lock().unwrap().iter().any(|(i, _)| i == id);
            if !known {
                return error(404, "No such check.");
            }
            let dir = lab.dir.join(id);
            match std::fs::read(dir.join("program.elf")) {
                Ok(bytes) => (200, "application/octet-stream", bytes),
                Err(_) => error(404, "No such check."),
            }
        }
        ("GET", path) if path.starts_with("/api/checks/") => {
            let id = &path["/api/checks/".len()..];
            match lab.checks.lock().unwrap().iter().find(|(i, _)| i == id) {
                Some((_, value)) => json_body(200, value.clone()),
                None => error(404, "No such check."),
            }
        }
        _ => error(404, "Not found."),
    }
}

fn token() -> String {
    let mut seed = Vec::new();
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let mut b = [0u8; 32];
        if f.read_exact(&mut b).is_ok() {
            seed.extend_from_slice(&b);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(&std::process::id().to_le_bytes());
    seed.extend_from_slice(format!("{:p}", &seed).as_bytes());
    hex(&Sha256::digest(&seed))[..32].to_string()
}

pub fn run_cli(args: &[String]) {
    let options = match Options::from_args(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("[ui] {message}");
            std::process::exit(2);
        }
    };
    if let Err(message) = serve(options) {
        eprintln!("[ui] {message}");
        std::process::exit(1);
    }
}

/// TEST ONLY. When OUNCE_LAB_TEST_FIXTURES names a folder, every `*.json` in it is shown as a finished check, so a
/// state the machine cannot produce on demand (such as "Results differ") can be looked at in the real window.
/// Fixtures are labelled by their own file names; nothing is run and nothing is saved.
fn load_test_fixtures() -> Vec<(String, Value)> {
    let Some(dir) = std::env::var_os("OUNCE_LAB_TEST_FIXTURES") else {
        return Vec::new();
    };
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| serde_json::from_slice::<Value>(&std::fs::read(p).ok()?).ok())
        .filter_map(|v| Some((v["id"].as_str()?.to_string(), v)))
        .collect()
}

fn serve(options: Options) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", options.port))
        .map_err(|e| format!("could not listen on 127.0.0.1:{}: {e}", options.port))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    std::fs::create_dir_all(&options.dir).map_err(|e| format!("could not create {}: {e}", options.dir.display()))?;
    let exe = std::env::current_exe().map_err(|e| format!("could not find this program: {e}"))?;
    let lab = Arc::new(Lab {
        exe,
        dir: options.dir.clone(),
        token: token(),
        port,
        budget: options.budget,
        timeout: options.timeout_secs,
        verify_dir: options.verify_dir.clone(),
        checks: Mutex::new(load_test_fixtures()),
        counter: Mutex::new(0),
    });
    let url = format!("http://127.0.0.1:{port}/?t={}", lab.token);
    // A caller may read only the first line and close the pipe (the test harness does); `println!` would panic on the next line and kill the server before it accepts.
    let mut out = std::io::stdout();
    let _ = writeln!(out, "  Workbench: {url}");
    let _ = out.flush();
    let _ = writeln!(out, "  Checks are saved under {}", options.dir.display());
    let _ = writeln!(out, "  Only this computer can reach it. Press Ctrl-C to stop.");
    let _ = out.flush();
    if options.parent_pipe {
        thread::spawn(|| {
            let mut sink = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut sink);
            std::process::exit(0);
        });
    }
    if options.open_browser {
        // `explorer <url>` is unreliable; `start` hands the URL to the default browser (the empty
        // string is start's window title, and the URL has no characters cmd treats specially).
        let mut opener = if cfg!(target_os = "macos") {
            Command::new("open")
        } else if cfg!(target_os = "windows") {
            let mut c = Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        } else {
            Command::new("xdg-open")
        };
        let _ = opener
            .arg(&url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    for stream in listener.incoming().flatten() {
        let lab = Arc::clone(&lab);
        thread::spawn(move || {
            let mut stream = stream;
            match read_request(&mut stream) {
                Ok(req) => {
                    let (status, content_type, body) = route(&lab, &req);
                    respond(&mut stream, status, content_type, &body);
                }
                Err((status, message)) => respond(
                    &mut stream,
                    status,
                    "application/json",
                    json!({"error": message}).to_string().as_bytes(),
                ),
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Comparing engines on a short program must still compile it under Tier-4.
    #[test]
    fn a_compared_child_compiles_where_the_engine_does() {
        let command = run_elf_command(Path::new("ounce-core"), Path::new("x.elf"), "tier4", 100, None);
        let set = command.get_envs().find(|(name, _)| *name == "OUNCE_TIER4_THRESHOLD");
        let chosen_by_caller = std::env::var_os("OUNCE_TIER4_THRESHOLD").is_some();
        let want = (!chosen_by_caller).then(|| ("OUNCE_TIER4_THRESHOLD".as_ref(), Some("64".as_ref())));
        assert_eq!(set, want);
    }

    fn run(engine: &str, kind: &'static str, files: &[(&str, &str)]) -> EngineRun {
        let mut r = EngineRun {
            engine: engine.into(),
            status: "exited",
            exit_code: Some(0),
            seconds: 1.0,
            stop_kind: kind,
            stop_line: if kind == "exited" {
                String::new()
            } else {
                format!("{kind} line")
            },
            log_tail: vec![],
            files: BTreeMap::new(),
            texts: BTreeMap::new(),
            note: String::new(),
        };
        for (path, text) in files {
            r.files.insert(
                (*path).into(),
                (hex(&Sha256::digest(text.as_bytes())), text.len() as u64),
            );
            r.texts.insert((*path).into(), (*text).into());
        }
        r
    }

    #[test]
    fn verdict_agrees_when_both_tiers_print_the_same() {
        let runs = [
            run("tier3", "exited", &[(CONSOLE, "a\nb\n")]),
            run("tier4", "exited", &[(CONSOLE, "a\nb\n")]),
        ];
        let v = verdict(&runs);
        assert_eq!(v["kind"], "agrees");
        assert_eq!(v["reference"], false);
    }

    #[test]
    fn agreement_on_nothing_to_check_is_never_a_pass() {
        let both = |files: &[(&str, &str)]| [run("tier3", "exited", files), run("tier4", "exited", files)];
        // What the orbit program prints when it is given no input data.
        let orbit = both(&[(CONSOLE, "points=0 ok=0\n")]);
        for runs in [both(&[]), both(&[(CONSOLE, " \n")]), orbit] {
            let v = check_verdict(&runs, &Value::Null);
            assert_eq!(v["kind"], "unchecked", "{v}");
            assert_eq!(v["headline"], "Could not check");
            assert_eq!(check_verdict(&runs, &json!({"status": "matches"}))["kind"], "unchecked");
        }
        assert_eq!(check_verdict(&[], &Value::Null)["kind"], "unchecked");
        let some = both(&[(CONSOLE, "points=10 ok=10\n")]);
        assert_eq!(check_verdict(&some, &Value::Null)["kind"], "agrees");
    }

    #[test]
    fn a_skipped_comparison_is_never_a_pass() {
        let both = [
            run("tier3", "exited", &[(CONSOLE, "a\n")]),
            run("tier4", "exited", &[(CONSOLE, "a\n")]),
        ];
        for status in ["unavailable", "unknown-program", "not-run", "no-output"] {
            let v = check_verdict(&both, &json!({"status": status}));
            assert_eq!(v["kind"], "unchecked", "{status}");
        }
        // One engine and no reference: nothing was compared with anything.
        let one = [run("tier3", "exited", &[(CONSOLE, "a\n")])];
        assert_eq!(check_verdict(&one, &Value::Null)["kind"], "unchecked");
        assert_eq!(check_verdict(&one, &json!({"status": "matches"}))["kind"], "agrees");
    }

    #[test]
    fn verdict_names_the_first_differing_line_between_tiers() {
        let runs = [
            run("tier3", "exited", &[(CONSOLE, "a\nWRONG\n")]),
            run("tier4", "exited", &[(CONSOLE, "a\nb\n")]),
        ];
        let v = verdict(&runs);
        assert_eq!(v["kind"], "diverges");
        assert_eq!(v["diff"]["line"], 2);
        assert_eq!(v["diff"]["a"], "WRONG");
        assert_eq!(v["diff"]["b_label"], "Tier-4");
    }

    #[test]
    fn verdict_identifies_missing_syscall_and_unimplemented_instruction_gaps() {
        let svc = verdict(&[run("tier3", "unhandled-svc", &[]), run("tier4", "unhandled-svc", &[])]);
        assert_eq!(svc["kind"], "fails");
        assert!(svc["headline"].as_str().unwrap().contains("Linux system call"));
        assert!(svc["detail"].as_str().unwrap().contains("emulation_bug.yml"));
        let insn = verdict(&[run("tier3", "unimplemented", &[]), run("tier4", "unimplemented", &[])]);
        assert!(
            insn["headline"]
                .as_str()
                .unwrap()
                .contains("instruction Ounce-Core could not decode")
        );
        assert_eq!(
            verdict(&[run("tier3", "unimplemented", &[]), run("tier4", "exited", &[])])["kind"],
            "diverges"
        );
    }

    #[test]
    fn unfinished_programs_are_not_called_divergent() {
        let runs = [run("tier3", "budget", &[]), run("tier4", "budget", &[])];
        assert_eq!(verdict(&runs)["kind"], "unfinished");
    }

    #[test]
    fn reference_comparison_names_the_first_differing_line() {
        assert_eq!(compare_reference("lz4", "a\nb\n", "a\nb\n")["status"], "matches");
        let d = compare_reference("lz4", "a\nb\nc\n", "a\nX\nc\n");
        assert_eq!(d["status"], "differs");
        assert_eq!(d["first_difference"]["line"], 2);
        assert_eq!(compare_reference("lz4", "a\n", "a\nb\n")["first_difference"]["line"], 2);
    }

    #[test]
    fn harnesses_are_matched_by_file_name() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/verify"));
        let h = find_harness(dir, "LZ4.elf").expect("lz4 is a known harness");
        assert!(dir.join(&h.dir).join("expected-host.txt").is_file());
        assert!(
            find_harness(dir, "integer_vector.elf").is_some(),
            "underscores and hyphens are interchangeable"
        );
        assert!(find_harness(dir, "hello.elf").is_none());
        assert_eq!(host_reference(Some(dir), "hello.elf", &[])["status"], "unknown-program");
        assert_eq!(host_reference(None, "lz4.elf", &[])["status"], "unavailable");
    }

    #[test]
    fn check_options_default_to_both_tiers_and_reject_bad_values() {
        let q = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<HashMap<_, _>>()
        };
        let o = check_options(&q(&[])).unwrap();
        if cfg!(feature = "native-jit") {
            assert_eq!(o.engines, vec!["tier3", "tier4"]);
        } else {
            // Tier-4 cannot run in this build, so it is not requested.
            assert_eq!(o.engines, vec!["tier3"]);
        }
        assert!(o.budget.is_none() && !o.native_requested && !o.reference);
        assert_eq!(
            check_options(&q(&[("engines", "tier3"), ("budget", "5000")]))
                .unwrap()
                .budget,
            Some(5000)
        );
        assert!(check_options(&q(&[("engines", "gpu")])).is_err());
        assert!(check_options(&q(&[("budget", "0")])).is_err());
        assert!(check_options(&q(&[("budget", "lots")])).is_err());
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(pct_decode("my%20prog%2Eelf+x"), "my prog.elf x");
        assert_eq!(pct_decode("100%"), "100%");
        assert_eq!(pct_decode("%zz"), "%zz");
    }

    #[test]
    fn rejects_foreign_hosts_origins_and_missing_tokens() {
        let lab = Arc::new(Lab {
            exe: PathBuf::from("x"),
            dir: std::env::temp_dir(),
            token: "tok".into(),
            port: 4000,
            budget: 1,
            timeout: 1,
            verify_dir: None,
            checks: Mutex::new(vec![]),
            counter: Mutex::new(0),
        });
        let req = |method: &str, path: &str, headers: &[(&str, &str)]| Req {
            method: method.into(),
            path: path.into(),
            query: HashMap::new(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: vec![],
        };
        assert_eq!(
            route(
                &lab,
                &req(
                    "GET",
                    "/api/checks",
                    &[("host", "evil.example"), ("x-ounce-token", "tok")]
                )
            )
            .0,
            403
        );
        assert_eq!(
            route(
                &lab,
                &req(
                    "GET",
                    "/api/checks",
                    &[("host", "127.0.0.1:4000"), ("origin", "http://evil.example")]
                )
            )
            .0,
            403
        );
        assert_eq!(
            route(&lab, &req("GET", "/api/checks", &[("host", "127.0.0.1:4000")])).0,
            403
        );
        assert_eq!(
            route(
                &lab,
                &req(
                    "GET",
                    "/api/checks",
                    &[("host", "127.0.0.1:4000"), ("x-ounce-token", "tok")]
                )
            )
            .0,
            200
        );
        assert_eq!(route(&lab, &req("GET", "/", &[("host", "127.0.0.1:4000")])).0, 403);
    }

    #[test]
    fn uploads_must_be_aarch64_elf_files() {
        let lab = Arc::new(Lab {
            exe: PathBuf::from("x"),
            dir: std::env::temp_dir(),
            token: "t".into(),
            port: 1,
            budget: 1,
            timeout: 1,
            verify_dir: None,
            checks: Mutex::new(vec![]),
            counter: Mutex::new(0),
        });
        // A truncated ELF header, an x86-64 ELF and plain bytes are all refused before anything runs.
        assert_eq!(
            lab.start_check("a.elf", b"\x7fELF".to_vec(), check_options(&HashMap::new()).unwrap())
                .unwrap_err()
                .0,
            400
        );
        assert_eq!(
            lab.start_check("a", vec![1, 2, 3], check_options(&HashMap::new()).unwrap())
                .unwrap_err()
                .0,
            400
        );
    }

    fn elf_header(machine: u16, class: u8, data: u8) -> Vec<u8> {
        let mut h = vec![0u8; 64];
        h[..4].copy_from_slice(b"\x7fELF");
        h[4] = class;
        h[5] = data;
        h[18..20].copy_from_slice(&machine.to_le_bytes());
        h
    }

    #[test]
    fn programs_are_recognised_by_content_not_name() {
        let mut nro = vec![0u8; 0x20];
        nro[0x10..0x14].copy_from_slice(b"NRO0");
        assert!(detect(&nro).is_err(), "a Switch homebrew file is not accepted");
        assert_eq!(detect(&elf_header(0xB7, 2, 1)), Ok(()));
        assert!(
            detect(&elf_header(0x3E, 2, 1))
                .unwrap_err()
                .contains("not for 64-bit ARM"),
            "x86-64 ELF"
        );
        assert!(detect(&elf_header(0xB7, 1, 1)).is_err(), "32-bit");
        assert!(detect(&elf_header(0xB7, 2, 2)).is_err(), "big-endian");
        assert!(detect(b"MZ\x90\0").unwrap_err().contains("isn't a program"));
    }

    #[test]
    fn elf_stop_messages_are_classified_from_the_diagnosis_line() {
        let ok = "[run-elf] engine=Tier-3 instructions=10 syscalls=2\n";
        assert_eq!(classify_elf(ok).0, "exited");
        assert_eq!(classify_elf("").0, "unknown");
        let d = |text: &str| classify_elf(&format!("{ok}run-elf: DIAGNOSIS: {text}\n"));
        assert_eq!(
            d("unimplemented syscall 278 (getrandom) at pc=0x400000").0,
            "unhandled-svc"
        );
        assert_eq!(
            d("instruction budget of 5 exhausted at pc=0x1 (raise with --max-insns=N)").0,
            "budget"
        );
        assert_eq!(d("cannot load ELF: not static").0, "loader");
        assert_eq!(d("fault at pc=0x10, instruction word 0x2e20dc00: Unimplemented instruction 0x2E20DC00 at PC: 0x0000000000000010").0, "unimplemented");
        assert_eq!(
            d("fault at pc=0x10, instruction word 0x00000000: memory fault").0,
            "fault"
        );
    }

    #[test]
    fn elf_verdicts_do_not_mention_removed_tools() {
        let agree = verdict(&[
            run("tier3", "exited", &[(CONSOLE, "ok\n")]),
            run("tier4", "exited", &[(CONSOLE, "ok\n")]),
        ]);
        assert_eq!(agree["kind"], "agrees");
        assert!(!agree["detail"].as_str().unwrap().contains("diverge"));
        let gap = verdict(&[run("tier3", "unimplemented", &[]), run("tier4", "unimplemented", &[])]);
        assert_eq!(gap["kind"], "fails");
        assert!(!gap["detail"].as_str().unwrap().contains(".nro"), "{gap}");
        let differ = verdict(&[
            run("tier3", "exited", &[(CONSOLE, "a\n")]),
            run("tier4", "exited", &[(CONSOLE, "b\n")]),
        ]);
        assert_eq!(differ["kind"], "diverges");
        assert_eq!(differ["diff"]["line"], 1);
    }

    #[test]
    fn an_elf_is_checked_against_the_recorded_reference_by_what_it_printed() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/verify");
        let expected = std::fs::read_to_string(dir.join("lz4-harness/expected-host.txt")).unwrap();
        let same = [run("tier3", "exited", &[(CONSOLE, expected.as_str())])];
        let matched = host_reference(Some(&dir), "lz4.elf", &same);
        assert_eq!(matched["status"], "matches");
        assert_eq!(
            matched["expected_sha256"].as_str().map(str::len),
            Some(64),
            "the expected output has a fingerprint for reports"
        );
        assert_eq!(
            host_reference(Some(&dir), "LZ4", &same)["status"],
            "matches",
            "extensionless names work too"
        );
        let other = [run("tier3", "exited", &[(CONSOLE, "case0 n=0\n")])];
        assert_eq!(host_reference(Some(&dir), "lz4.elf", &other)["status"], "differs");
        assert_eq!(
            host_reference(Some(&dir), "hello.elf", &same)["status"],
            "unknown-program"
        );
    }

    #[test]
    fn a_check_can_hand_its_program_back_but_only_for_known_ids() {
        let dir = std::env::temp_dir().join(format!("ounce-lab-program-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("0001-abc")).unwrap();
        std::fs::write(dir.join("0001-abc/program.elf"), b"bytes").unwrap();
        std::fs::write(dir.join("secret.txt"), b"no").unwrap();
        let lab = Arc::new(Lab {
            exe: PathBuf::from("x"),
            dir: dir.clone(),
            token: "t".into(),
            port: 1,
            budget: 1,
            timeout: 1,
            verify_dir: None,
            checks: Mutex::new(vec![("0001-abc".into(), json!({"id": "0001-abc"}))]),
            counter: Mutex::new(0),
        });
        let get = |path: &str| {
            route(
                &lab,
                &Req {
                    method: "GET".into(),
                    path: path.into(),
                    query: HashMap::new(),
                    headers: [
                        ("host".to_string(), "127.0.0.1:1".to_string()),
                        ("x-ounce-token".to_string(), "t".to_string()),
                    ]
                    .into_iter()
                    .collect(),
                    body: vec![],
                },
            )
        };
        let (status, kind, body) = get("/api/checks/0001-abc/program");
        assert_eq!(
            (status, kind, body.as_slice()),
            (200, "application/octet-stream", b"bytes".as_slice())
        );
        assert_eq!(get("/api/checks/nope/program").0, 404);
        assert_eq!(get("/api/checks/../secret.txt/program").0, 404);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn drain_hashed_computes_full_sha256_past_text_cap() {
        let data = vec![b'x'; 700_000];
        let expected_sha = hex(&Sha256::digest(&data));
        let (captured, actual_sha, total) = drain_hashed(Some(std::io::Cursor::new(&data)), 1024);
        assert_eq!(captured.len(), 1024);
        assert_eq!(total, 700_000);
        assert_eq!(actual_sha, expected_sha);
    }

    #[test]
    fn orbits_output_and_tle_parser_decode_positions_and_names() {
        let line1a = "1 25544U 98067A   26335.50000000  .00010000  00000-0  18000-3 0  9991";
        let line2a = "2 25544  51.6400 100.0000 0005000  90.0000 270.0000 15.50000000000010";
        let line1b = "1 41866U 16071A   26335.50000000 -.00000100  00000-0  00000-0 0  9991";
        let line2b = "2 41866   0.0500  75.0000 0001000  10.0000  20.0000  1.00270000000010";
        let (sats, rec_map) =
            parse_tle_satellites(&format!("{line1a}\n{line2a}\n{line1a}\n{line2a}\n{line1b}\n{line2b}\n"));
        assert_eq!(rec_map, vec![0, 0, 1]);
        assert_eq!(sats, vec!["ISS (25544)", "GOES-16 (41866)"]);

        let x = 6771.0_f64.to_bits();
        let y = 0.0_f64.to_bits();
        let z = 0.0_f64.to_bits();
        let vx = 0.0_f64.to_bits();
        let vy = 7.66_f64.to_bits();
        let vz = 0.0_f64.to_bits();
        let gx = 42164.0_f64.to_bits();
        let gvy = 3.075_f64.to_bits();
        let sample = format!(
            "0 0 {x:016x} {y:016x} {z:016x} {vx:016x} {vy:016x} {vz:016x}\n\
             2 0 {gx:016x} {y:016x} {z:016x} {vx:016x} {gvy:016x} {vz:016x}\n\
             points=2 ok=2\n"
        );
        let parsed = parse_orbits_output(&sample, &sats, &rec_map);
        assert_eq!(parsed["points"], 2);
        assert_eq!(parsed["ok"], 2);
        assert_eq!(parsed["positions"][0]["satellite"], "ISS (25544)");
        assert_eq!(parsed["positions"][0]["alt_km"], 400.0);
        assert_eq!(parsed["positions"][1]["satellite"], "GOES-16 (41866)");
        assert_eq!(parsed["positions"][1]["alt_km"], 35793.0);
    }

    #[test]
    fn real_orbits_missing_assets_is_unchecked_never_green() {
        let dir = std::env::temp_dir().join(format!("ounce-lab-orbits-miss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lab = Arc::new(Lab {
            exe: PathBuf::from("x"),
            dir: dir.clone(),
            token: "tok".into(),
            port: 1,
            budget: 1,
            timeout: 1,
            verify_dir: None,
            checks: Mutex::new(vec![]),
            counter: Mutex::new(0),
        });
        let id = lab
            .push_unchecked_preset(
                "Real satellite orbits (Space-Track)",
                "0".repeat(64),
                0,
                2_000_000_000,
                "Could not check: missing stored data.",
                "ounce-core run-elf sgp4_O2",
            )
            .unwrap();
        let checks = lab.checks.lock().unwrap();
        let (_, check) = checks.iter().find(|(i, _)| i == &id).unwrap();
        assert_eq!(check["verdict"]["kind"], "unchecked");
        assert_eq!(check["verdict"]["headline"], "Could not check");
        assert_eq!(check["machine_check"]["status"], "unchecked");
        assert_eq!(check["science_check"]["headline"], "Not compared with a paper.");
        assert_eq!(utc_timestamp(1_700_000_000), "2023-11-14 22:13:20 UTC");
        drop(checks);
        let _ = std::fs::remove_dir_all(dir);
    }
}
