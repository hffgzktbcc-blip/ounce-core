//! `ounce-core diverge <program.elf>`: check whether engines (or this machine's CPU) disagree on an AArch64 Linux
//! program. It runs `ounce-core run-elf --deterministic` on `interpreter`, `tier3` and `tier4` and compares exit codes,
//! stdout/stderr and stop diagnoses, plus a native run when the host is Linux AArch64.

use crate::linux::runner::DEFAULT_INSTRUCTION_BUDGET;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ROOT_CAUSE_CHUNK: u64 = 16_384;
const INCONCLUSIVE: &str = "inconclusive (budget reached)";
const USAGE: &str = "usage: ounce-core diverge <program.elf> [--budget N] [--engine interpreter,tier3,tier4] [--root DIR] [--stdin PATH] [--root-cause] [--json out.json] [-- program_args...]";

#[derive(Debug, PartialEq, Eq)]
struct Options {
    program: PathBuf,
    budget: u64,
    json: Option<PathBuf>,
    engines: Vec<Engine>,
    root: Option<PathBuf>,
    stdin: Option<PathBuf>,
    root_cause: bool,
    program_args: Vec<String>,
}

/// Which execution engine produced the recorded trace or ELF run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Interpreter,
    Tier3,
    Tier4,
}

impl Engine {
    fn label(self) -> &'static str {
        match self {
            Engine::Interpreter => "interpreter",
            Engine::Tier3 => "Tier-3",
            Engine::Tier4 => "Tier-4",
        }
    }

    /// The `--cpu=` value for `run-elf` (which defaults to Tier-3 when `--cpu=` is omitted).
    fn elf_cpu_flag(self) -> &'static str {
        match self {
            Engine::Interpreter => "interpreter",
            Engine::Tier3 => "tier3",
            Engine::Tier4 => "tier4",
        }
    }

    /// The engine name `run-elf` prints in `[run-elf] engine=<name>`.
    fn elf_banner(self) -> &'static str {
        match self {
            Engine::Interpreter => "Interpreter",
            Engine::Tier3 => "Tier-3",
            Engine::Tier4 => "Tier-4",
        }
    }
}

fn parse_engines(list: &str) -> Result<Vec<Engine>, String> {
    let mut out = Vec::new();
    for name in list.split(',') {
        if name.trim().eq_ignore_ascii_case("all") {
            out.extend([Engine::Interpreter, Engine::Tier3, Engine::Tier4]);
            continue;
        }
        let engine = match crate::cpu::CpuTier::parse_arg(name).map_err(|e| format!("{e}, or all"))? {
            crate::cpu::CpuTier::Interpreter => Engine::Interpreter,
            crate::cpu::CpuTier::Tier3 => Engine::Tier3,
            crate::cpu::CpuTier::Tier4 => Engine::Tier4,
            crate::cpu::CpuTier::Native => {
                return Err(
                    "diverge compares block engines; native is not one (use interpreter, tier3, tier4 or all)".into(),
                );
            }
        };
        out.push(engine);
    }
    out.dedup();
    if out.is_empty() {
        return Err("--engine needs at least one engine".into());
    }
    Ok(out)
}

/// `Ok(None)` means the arguments asked for usage: `--help` before `--`, or `-h` before the program path
/// (after the path a bare `-h` is a program argument).
fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let mut program = None;
    let mut budget = DEFAULT_INSTRUCTION_BUDGET;
    let mut json = None;
    let mut engines = vec![Engine::Interpreter, Engine::Tier3, Engine::Tier4];
    let mut root = None;
    let mut stdin = None;
    let mut root_cause = false;
    let mut program_args = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--" => {
                program_args.extend(it.cloned());
                break;
            }
            "--budget" => {
                budget = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--budget needs a positive number")?
            }
            "--help" => return Ok(None),
            "-h" if program.is_none() => return Ok(None),
            "--engine" => engines = parse_engines(it.next().ok_or("--engine needs a value")?)?,
            "--root" => {
                let v = it.next().ok_or("--root needs a directory")?;
                if v.is_empty() {
                    return Err("--root needs a directory".into());
                }
                root = Some(PathBuf::from(v));
            }
            other if other.starts_with("--root=") => {
                let v = &other["--root=".len()..];
                if v.is_empty() {
                    return Err("--root needs a directory".into());
                }
                root = Some(PathBuf::from(v));
            }
            "--stdin" => {
                let v = it.next().ok_or("--stdin needs a path")?;
                if v.is_empty() {
                    return Err("--stdin needs a path".into());
                }
                stdin = Some(PathBuf::from(v));
            }
            other if other.starts_with("--stdin=") => {
                let v = &other["--stdin=".len()..];
                if v.is_empty() {
                    return Err("--stdin needs a path".into());
                }
                stdin = Some(PathBuf::from(v));
            }
            "--root-cause" => root_cause = true,
            "--json" => json = Some(PathBuf::from(it.next().ok_or("--json needs a path")?)),
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other if program.is_none() => program = Some(PathBuf::from(other)),
            other => program_args.push(other.to_string()),
        }
    }
    Ok(Some(Options {
        program: program.ok_or(USAGE)?,
        budget,
        json,
        engines,
        root,
        stdin,
        root_cause,
        program_args,
    }))
}

/// Checks for the ELF magic, so a wrong file fails with a clear message before any engine runs.
fn check_elf(path: &Path) -> Result<(), String> {
    let mut header = [0u8; 4];
    let mut file = std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    file.read_exact(&mut header)
        .ok()
        .filter(|_| &header == b"\x7fELF")
        .ok_or_else(|| {
            format!(
                "{} is not an ELF file (diverge checks AArch64 Linux programs)",
                path.display()
            )
        })
}

fn write_json_report(path: Option<&Path>, report: &Value) -> Result<(), String> {
    let Some(path) = path else { return Ok(()) };
    let text = serde_json::to_string_pretty(report).unwrap_or_default();
    std::fs::write(path, text).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Returns the process exit code: 0 no disagreement, 1 disagreement found, 2 could not run.
pub fn run_cli(args: &[String]) -> i32 {
    let options = match parse(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            println!("{USAGE}");
            return 0;
        }
        Err(e) => {
            eprintln!("diverge: {e}");
            return 2;
        }
    };
    if !options.program.is_file() {
        eprintln!("diverge: {} is not a file", options.program.display());
        return 2;
    }
    if let Err(e) = check_elf(&options.program) {
        eprintln!("diverge: {e}");
        return 2;
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("diverge: cannot find this program: {e}");
            return 2;
        }
    };
    let outcome = diverge_elf(&options, &exe);
    outcome.unwrap_or_else(|e| {
        eprintln!("diverge: {e}");
        2
    })
}

fn build_elf_command_args(options: &Options, engine: Engine) -> Vec<String> {
    let mut args = vec![
        "run-elf".to_string(),
        options.program.display().to_string(),
        format!("--cpu={}", engine.elf_cpu_flag()),
        "--deterministic".to_string(),
        format!("--max-insns={}", options.budget),
    ];
    if let Some(root) = &options.root {
        args.push(format!("--root={}", root.display()));
    }
    if let Some(stdin) = &options.stdin {
        args.push(format!("--stdin={}", stdin.display()));
    }
    if !options.program_args.is_empty() {
        args.push("--".to_string());
        args.extend(options.program_args.iter().cloned());
    }
    args
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ElfSummary {
    engine: Option<String>,
    instructions: u64,
    syscalls: u64,
    diagnosis: Option<String>,
    stop_kind: &'static str,
    guest_stderr: Vec<u8>,
}

fn parse_run_elf_stderr(stderr: &[u8]) -> ElfSummary {
    let text = String::from_utf8_lossy(stderr);
    let mut out = ElfSummary {
        stop_kind: "unknown",
        ..Default::default()
    };
    let mut guest = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("[run-elf] engine=") {
            let mut fields = rest.split_whitespace();
            out.engine = fields.next().map(str::to_string);
            for kv in fields {
                if let Some(v) = kv.strip_prefix("instructions=") {
                    out.instructions = v.parse().unwrap_or(0);
                } else if let Some(v) = kv.strip_prefix("syscalls=") {
                    out.syscalls = v.parse().unwrap_or(0);
                }
            }
        } else if let Some(diag) = line.strip_prefix("run-elf: DIAGNOSIS:") {
            out.diagnosis = Some(diag.trim().to_string());
        } else if line.starts_with("[Tier-4] ") || line.starts_with("[CPU] ") {
            // Runtime engine-selection notices are not guest stderr.
        } else {
            guest.push_str(line);
            guest.push('\n');
        }
    }
    out.stop_kind = match out.diagnosis.as_deref() {
        None if out.engine.is_some() => "exited",
        None => "unknown",
        Some(d) if d.starts_with("instruction budget") => "budget",
        Some(d) if d.starts_with("cannot load ELF") || d.starts_with("cannot build process stack") => "loader",
        Some(d) if d.contains("syscall") => "unhandled-svc",
        Some(d) if d.contains("Unimplemented") => "unimplemented",
        Some(_) => "fault",
    };
    out.guest_stderr = guest.into_bytes();
    out
}

/// Why a `run-elf` child that printed no `[run-elf]` summary counts as a crash: killed by a signal (no exit code),
/// or Rust's panic exit status 101. `None` for any other status, which stays "could not be checked".
fn crashed_child(code: Option<i32>, stderr: &[u8]) -> Option<String> {
    let last = String::from_utf8_lossy(stderr)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(|l| format!("; last stderr line: {}", l.trim()))
        .unwrap_or_default();
    match code {
        None => Some(format!("run-elf was killed by a signal before it reported{last}")),
        Some(101) => Some(format!("run-elf panicked (exit status 101) before it reported{last}")),
        Some(_) => None,
    }
}

fn elf_engine_fallback(engine: Engine, summary: &ElfSummary) -> Option<String> {
    match summary.engine.as_deref() {
        Some("none") => None,
        Some(got) if got == engine.elf_banner() => None,
        Some(got) => Some(format!("it ran {got} instead")),
        None => Some("the run produced no [run-elf] engine summary".into()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ElfRun {
    engine: Engine,
    exit_code: Option<i32>,
    stop_kind: &'static str,
    instructions: u64,
    syscalls: u64,
    diagnosis: Option<String>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NativeRun {
    exit_code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ElfMismatch {
    engine: String,
    reference: String,
    kind: &'static str,
    detail: String,
    json: Value,
}

#[derive(Debug)]
struct ElfReport {
    checked: u64,
    mismatched: u64,
    reference_label: String,
    mismatches: Vec<ElfMismatch>,
    per_engine_mismatches: Vec<(Engine, Vec<Value>)>,
    /// Engines whose comparison with the first engine ended with both out of budget and no difference.
    inconclusive: Vec<Engine>,
}

fn byte_diff_preview(expected: &[u8], observed: &[u8]) -> (usize, Value) {
    let idx = expected
        .iter()
        .zip(observed.iter())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| expected.len().min(observed.len()));
    let slice = |bytes: &[u8]| {
        let start = idx.saturating_sub(16);
        let end = (idx + 32).min(bytes.len());
        String::from_utf8_lossy(&bytes[start..end]).into_owned()
    };
    (
        idx,
        serde_json::json!({
            "first_diff_byte": idx,
            "expected_len": expected.len(),
            "observed_len": observed.len(),
            "expected_preview": slice(expected),
            "observed_preview": slice(observed),
        }),
    )
}

struct ObservedRun<'a> {
    label: &'a str,
    exit_code: Option<i32>,
    stop_kind: Option<&'a str>,
    diagnosis: Option<&'a str>,
    stdout: &'a [u8],
    stderr: &'a [u8],
}

struct PairComparison {
    mismatches: Vec<ElfMismatch>,
    /// Both sides ran out of budget and nothing observed before that differs.
    inconclusive: bool,
}

fn compare_pair(obs: &ObservedRun<'_>, exp: &ObservedRun<'_>) -> PairComparison {
    // Engines cut off at different pcs (Tier-4 checks the budget per block), so the diagnoses are not comparable.
    let both_out_of_budget = exp.stop_kind == Some("budget") && obs.stop_kind == Some("budget");
    let mut diffs = Vec::new();
    if let (Some(es), Some(os)) = (exp.stop_kind, obs.stop_kind)
        && es != os
    {
        diffs.push(ElfMismatch {
            engine: obs.label.into(),
            reference: exp.label.into(),
            kind: "stop",
            detail: format!("{} stopped with '{es}', {} stopped with '{os}'", exp.label, obs.label),
            json: serde_json::json!({"engine": obs.label, "reference": exp.label, "kind": "stop", "expected": es, "observed": os}),
        });
    }
    if exp.exit_code != obs.exit_code {
        diffs.push(ElfMismatch {
            engine: obs.label.into(),
            reference: exp.label.into(),
            kind: "exit_code",
            detail: format!("{} exited {:?}, {} exited {:?}", exp.label, exp.exit_code, obs.label, obs.exit_code),
            json: serde_json::json!({"engine": obs.label, "reference": exp.label, "kind": "exit_code", "expected": exp.exit_code, "observed": obs.exit_code}),
        });
    }
    if exp.stdout != obs.stdout {
        let (idx, info) = byte_diff_preview(exp.stdout, obs.stdout);
        diffs.push(ElfMismatch {
            engine: obs.label.into(),
            reference: exp.label.into(),
            kind: "stdout",
            detail: format!(
                "stdout differs at byte {idx} ({} vs {} bytes)",
                exp.stdout.len(),
                obs.stdout.len()
            ),
            json: serde_json::json!({
                "engine": obs.label, "reference": exp.label, "kind": "stdout",
                "first_diff_byte": info["first_diff_byte"],
                "expected": info["expected_preview"], "observed": info["observed_preview"],
                "expected_len": info["expected_len"], "observed_len": info["observed_len"],
            }),
        });
    }
    if exp.stderr != obs.stderr {
        let (idx, info) = byte_diff_preview(exp.stderr, obs.stderr);
        diffs.push(ElfMismatch {
            engine: obs.label.into(),
            reference: exp.label.into(),
            kind: "stderr",
            detail: format!(
                "guest stderr differs at byte {idx} ({} vs {} bytes)",
                exp.stderr.len(),
                obs.stderr.len()
            ),
            json: serde_json::json!({
                "engine": obs.label, "reference": exp.label, "kind": "stderr",
                "first_diff_byte": info["first_diff_byte"],
                "expected": info["expected_preview"], "observed": info["observed_preview"],
            }),
        });
    }
    if let (Some(ed), Some(od)) = (exp.diagnosis, obs.diagnosis)
        && !both_out_of_budget
        && ed != od
    {
        diffs.push(ElfMismatch {
            engine: obs.label.into(),
            reference: exp.label.into(),
            kind: "diagnosis",
            detail: format!("{} diagnosed '{ed}', {} diagnosed '{od}'", exp.label, obs.label),
            json: serde_json::json!({"engine": obs.label, "reference": exp.label, "kind": "diagnosis", "expected": ed, "observed": od}),
        });
    }
    PairComparison {
        inconclusive: both_out_of_budget && diffs.is_empty(),
        mismatches: diffs,
    }
}

fn as_observed(r: &ElfRun) -> ObservedRun<'_> {
    ObservedRun {
        label: r.engine.label(),
        exit_code: r.exit_code,
        stop_kind: Some(r.stop_kind),
        diagnosis: r.diagnosis.as_deref(),
        stdout: &r.stdout,
        stderr: &r.stderr,
    }
}

fn compare_elf_runs(runs: &[ElfRun], native: Option<&NativeRun>) -> ElfReport {
    let mut mismatches = Vec::new();
    let mut per_engine: Vec<(Engine, Vec<Value>)> = runs.iter().map(|r| (r.engine, Vec::new())).collect();
    let mut checked = 0u64;
    let mut inconclusive = Vec::new();

    if let Some((first, rest)) = runs.split_first() {
        let ref_obs = as_observed(first);
        for (idx, run) in rest.iter().enumerate() {
            checked += 1;
            let pair = compare_pair(&as_observed(run), &ref_obs);
            if pair.inconclusive {
                inconclusive.push(run.engine);
            }
            for d in pair.mismatches {
                per_engine[idx + 1].1.push(d.json.clone());
                mismatches.push(d);
            }
        }
    }

    let reference_label = if let (Some(nat), Some(first)) = (native, runs.first()) {
        checked += 1;
        let nat_obs = ObservedRun {
            label: "host (Linux AArch64)",
            exit_code: nat.exit_code,
            stop_kind: None,
            diagnosis: None,
            stdout: &nat.stdout,
            stderr: &nat.stderr,
        };
        for d in compare_pair(&as_observed(first), &nat_obs).mismatches {
            per_engine[0].1.push(d.json.clone());
            mismatches.push(d);
        }
        "host (Linux AArch64)".to_string()
    } else {
        runs.first()
            .map(|r| r.engine.label().to_string())
            .unwrap_or_else(|| "none".to_string())
    };

    ElfReport {
        checked,
        mismatched: mismatches.len() as u64,
        reference_label,
        mismatches,
        per_engine_mismatches: per_engine,
        inconclusive,
    }
}

/// The child `run-elf` that one engine's comparison runs.
fn run_elf_command(options: &Options, exe: &Path, engine: Engine) -> Command {
    let mut command = Command::new(exe);
    command
        .args(build_elf_command_args(options, engine))
        .env_remove("OUNCE_CPU")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::linux::runner::compare_compiled_code(&mut command);
    command
}

fn run_elf_engine(options: &Options, exe: &Path, engine: Engine) -> Result<ElfRun, String> {
    println!(
        "Running {} on {} (--cpu={} --deterministic, budget {} instructions)...",
        options.program.display(),
        engine.label(),
        engine.elf_cpu_flag(),
        options.budget
    );
    let out = run_elf_command(options, exe, engine)
        .output()
        .map_err(|e| format!("could not start the {} run: {e}", engine.label()))?;
    let summary = parse_run_elf_stderr(&out.stderr);
    if summary.engine.as_deref() == Some("none") {
        let diag = summary
            .diagnosis
            .unwrap_or_else(|| format!("load failed with status {:?}", out.status.code()));
        return Err(diag);
    }
    if summary.engine.is_none()
        && let Some(why) = crashed_child(out.status.code(), &out.stderr)
    {
        // A run-elf that died without its summary line is a failure of that engine, never "not available": it
        // must not be skipped like a build without Tier-4.
        return Err(format!("{} crashed: {why}", engine.label()));
    }
    if let Some(why) = elf_engine_fallback(engine, &summary) {
        return Err(format!("{} could not be checked: {why}", engine.label()));
    }
    Ok(ElfRun {
        engine,
        exit_code: out.status.code(),
        stop_kind: summary.stop_kind,
        instructions: summary.instructions,
        syscalls: summary.syscalls,
        diagnosis: summary.diagnosis,
        stdout: out.stdout,
        stderr: summary.guest_stderr,
    })
}

fn try_run_native_elf(options: &Options) -> Result<NativeRun, String> {
    if !cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        return Err(format!(
            "native ELF execution requires a Linux AArch64 host (this host is {}/{}); compared emulated engines only",
            std::env::consts::OS,
            std::env::consts::ARCH,
        ));
    }
    if options.root.is_some() {
        return Err("native host execution does not apply --root=DIR; compared emulated engines only".into());
    }
    let stdin = match &options.stdin {
        Some(path) => {
            let file = std::fs::File::open(path).map_err(|e| format!("cannot open --stdin {}: {e}", path.display()))?;
            Stdio::from(file)
        }
        None => Stdio::null(),
    };
    let exec_path = if options.program.components().count() == 1 {
        Path::new(".").join(&options.program)
    } else {
        options.program.clone()
    };
    let out = Command::new(&exec_path)
        .args(&options.program_args)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("native Linux host could not execute {}: {e}", options.program.display()))?;
    Ok(NativeRun {
        exit_code: out.status.code(),
        stdout: out.stdout,
        stderr: out.stderr,
    })
}

fn probe_trace_window(
    options: &Options,
    exe: &Path,
    engine: Engine,
    skip: u64,
    steps: u64,
    dir: &Path,
    tag: &str,
) -> Result<(Option<String>, crate::trace_summary::Trace), String> {
    let trace_path = dir.join(format!("{tag}.trace.json"));
    let state_path = dir.join(format!("{tag}.state"));
    let _ = std::fs::remove_file(&trace_path);
    let _ = std::fs::remove_file(&state_path);
    let args = build_elf_command_args(options, engine);
    let mut child = Command::new(exe)
        .args(&args)
        .env("OUNCE_TRACE_SUMMARY", &trace_path)
        .env("OUNCE_TRACE_STEPS", steps.to_string())
        .env("OUNCE_TRACE_SKIP", skip.to_string())
        .env("OUNCE_TRACE_STATE_FILE", &state_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start {}: {e}", exe.display()))?;
    let _ = child.wait().map_err(|e| format!("wait failed: {e}"))?;
    let state = std::fs::read_to_string(&state_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let trace = crate::trace_summary::load_trace(&trace_path)?;
    Ok((state, trace))
}

fn bisect_root_cause(
    options: &Options,
    exe: &Path,
    expected_engine: Engine,
    actual_engine: Engine,
    total_insns: u64,
) -> Result<Option<(crate::trace_summary::Comparison, u32)>, String> {
    let dir = std::env::temp_dir().join(format!("ounce-root-cause-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let res = bisect_in_dir(options, exe, expected_engine, actual_engine, total_insns, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn bisect_in_dir(
    options: &Options,
    exe: &Path,
    expected_engine: Engine,
    actual_engine: Engine,
    total_insns: u64,
    dir: &Path,
) -> Result<Option<(crate::trace_summary::Comparison, u32)>, String> {
    let mut lo = 0u64;
    let mut hi = total_insns.max(1);
    let mut probes = 0u32;

    while hi.saturating_sub(lo) > ROOT_CAUSE_CHUNK {
        let mid = lo + (hi - lo) / 2;
        probes += 1;
        let (s_exp, t_exp) = probe_trace_window(options, exe, expected_engine, mid, ROOT_CAUSE_CHUNK, dir, "exp")?;
        let (s_act, t_act) = probe_trace_window(options, exe, actual_engine, mid, ROOT_CAUSE_CHUNK, dir, "act")?;
        let state_differs = match (&s_exp, &s_act) {
            (Some(a), Some(b)) => a != b,
            (None, None) => true,
            _ => true,
        };
        if state_differs {
            hi = mid;
            continue;
        }
        let mut cmp = crate::trace_summary::compare(&t_exp, &t_act, crate::trace_summary::DEFAULT_WINDOW);
        if cmp.divergence.is_some() {
            cmp.shift_steps(mid);
            return Ok(Some((cmp, probes)));
        }
        lo = mid + ROOT_CAUSE_CHUNK;
    }

    probes += 1;
    let (_, t_exp) = probe_trace_window(options, exe, expected_engine, lo, ROOT_CAUSE_CHUNK, dir, "exp")?;
    let (_, t_act) = probe_trace_window(options, exe, actual_engine, lo, ROOT_CAUSE_CHUNK, dir, "act")?;
    let mut cmp = crate::trace_summary::compare(&t_exp, &t_act, crate::trace_summary::DEFAULT_WINDOW);
    if cmp.divergence.is_some() {
        cmp.shift_steps(lo);
        return Ok(Some((cmp, probes)));
    }
    Ok(None)
}

fn diverge_elf(options: &Options, exe: &Path) -> Result<i32, String> {
    let explicit = options.engines.len() < 3;
    let mut runs = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();

    for &engine in &options.engines {
        match run_elf_engine(options, exe, engine) {
            Ok(r) => runs.push(r),
            Err(e) if !explicit && engine == Engine::Tier4 && e.contains("could not be checked") => {
                skipped.push((engine.label().to_string(), e));
            }
            Err(e) => return Err(e),
        }
    }

    let native = match try_run_native_elf(options) {
        Ok(n) => Some(n),
        Err(why) => {
            skipped.push(("host (Linux AArch64)".to_string(), why));
            None
        }
    };

    if runs.is_empty() || (runs.len() < 2 && native.is_none()) {
        return Err("need at least two engines (or a Linux AArch64 host) to compare an ELF for divergence".into());
    }

    let report = compare_elf_runs(&runs, native.as_ref());
    println!();
    for run in &runs {
        println!(
            "{}: exit {:?} ({}, {} instructions, {} syscalls), stdout {} bytes",
            run.engine.label(),
            run.exit_code,
            run.stop_kind,
            run.instructions,
            run.syscalls,
            run.stdout.len(),
        );
    }
    if let Some(nat) = &native {
        println!(
            "host (Linux AArch64): exit {:?}, stdout {} bytes",
            nat.exit_code,
            nat.stdout.len()
        );
    }
    if let Some(first) = report.mismatches.first() {
        println!(
            "\nFirst disagreement ({} vs {}, {}): {}",
            first.engine, first.reference, first.kind, first.detail
        );
    }
    for (name, why) in &skipped {
        println!("\n{name}: NOT CHECKED. {why}");
    }
    for engine in &report.inconclusive {
        println!("\n{} vs {}: {INCONCLUSIVE}", engine.label(), runs[0].engine.label());
    }

    let ref_run = &runs[0];
    let mut root_cause_json: Option<Value> = None;
    if options.root_cause
        && report.mismatched > 0
        && let Some((actual_run, _)) = runs
            .iter()
            .zip(report.per_engine_mismatches.iter())
            .skip(1)
            .find(|(_, (_, ms))| !ms.is_empty())
    {
        let total_insns = ref_run.instructions.max(actual_run.instructions).min(options.budget);
        if let Some((cmp, probes)) = bisect_root_cause(options, exe, ref_run.engine, actual_run.engine, total_insns)? {
            let symbols = std::fs::read(options.program.as_path())
                .ok()
                .map(|b| crate::linux::elf::SymbolTable::parse(&b));
            println!("\nRoot cause ({probes} probe(s)): {}", cmp.describe());
            for line in cmp.readout(symbols.as_ref()) {
                println!("{line}");
            }
            root_cause_json = Some(match &symbols {
                Some(t) => cmp.to_json_with_readout(t),
                None => cmp.to_json(),
            });
        }
    }

    let engines_json: Vec<Value> = runs
        .iter()
        .zip(report.per_engine_mismatches.iter())
        .map(|(r, (_, ms))| {
            let mut entry = serde_json::json!({
                "engine": r.engine.label(),
                "checked": 1,
                "mismatched": ms.len(),
                "exit_code": r.exit_code,
                "stop": r.stop_kind,
                "instructions": r.instructions,
                "syscalls": r.syscalls,
                "diagnosis": r.diagnosis,
                "mismatches": ms,
            });
            if report.inconclusive.contains(&r.engine) {
                entry["verdict"] = INCONCLUSIVE.into();
            }
            entry
        })
        .collect();
    let mut json = serde_json::json!({
        "mode": "elf",
        "checked": report.checked,
        "mismatched": report.mismatched,
        "inconclusive": report.inconclusive.len(),
        "mismatches": report.mismatches.iter().map(|m| m.json.clone()).collect::<Vec<_>>(),
        "reference": {
            "engine": report.reference_label,
            "exit_code": native.as_ref().map_or(ref_run.exit_code, |n| n.exit_code),
            "stop": if native.is_some() { "exited" } else { ref_run.stop_kind },
            "stdout_bytes": native.as_ref().map_or(ref_run.stdout.len(), |n| n.stdout.len()),
        },
        "engines": engines_json,
        "not_checked": skipped.iter().map(|(e, why)| serde_json::json!({"engine": e, "reason": why})).collect::<Vec<_>>(),
    });
    if let Some(rc) = root_cause_json {
        json["root_cause"] = rc;
    }
    write_json_report(options.json.as_deref(), &json)?;

    if report.mismatched == 0 {
        if !report.inconclusive.is_empty() {
            println!(
                "\n{} of {} comparison(s) {INCONCLUSIVE}: only what ran before the cutoff was compared. Raise --budget to compare complete runs.",
                report.inconclusive.len(),
                report.checked,
            );
        }
        println!(
            "\nNo disagreement in what was checked ({} comparison{}, 0 disagreed). ELF mode compares exit codes, stdout/stderr, and stop diagnoses under --deterministic; it does not replay single instructions on hardware.",
            report.checked,
            if report.checked == 1 { "" } else { "s" },
        );
        Ok(0)
    } else {
        Ok(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Comparing engines on a short program must still compile it under Tier-4.
    #[test]
    fn a_compared_child_compiles_where_the_engine_does() {
        let options = parse(&["x.elf".to_string()]).unwrap().unwrap();
        let command = run_elf_command(&options, Path::new("ounce-core"), Engine::Tier4);
        let set = command.get_envs().find(|(name, _)| *name == "OUNCE_TIER4_THRESHOLD");
        let chosen_by_caller = std::env::var_os("OUNCE_TIER4_THRESHOLD").is_some();
        let want = (!chosen_by_caller).then(|| ("OUNCE_TIER4_THRESHOLD".as_ref(), Some("64".as_ref())));
        assert_eq!(set, want);
    }

    /// A run-elf child that dies without its summary (panic status 101 or a signal) is a crash of that engine,
    /// reported as such, so default-mode `diverge` cannot skip it like a build without Tier-4.
    #[test]
    fn crashed_run_elf_child_is_a_crash_not_a_missing_engine() {
        let why = crashed_child(Some(101), b"thread 'main' panicked at src/x.rs:1:1:\nboom\n").unwrap();
        assert!(
            why.contains("panicked (exit status 101)") && why.ends_with("last stderr line: boom"),
            "{why}"
        );
        assert!(crashed_child(None, b"").unwrap().contains("killed by a signal"));
        assert_eq!(crashed_child(Some(2), b"usage"), None);
        assert_eq!(crashed_child(Some(0), b""), None);
    }

    #[test]
    fn parses_options_and_rejects_bad_ones() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let o = parse(&a(&["x.elf", "--budget", "100", "--json", "r.json"]))
            .unwrap()
            .unwrap();
        assert_eq!((o.budget, o.json.as_deref()), (100, Some(Path::new("r.json"))));
        assert!(o.program_args.is_empty());
        assert!(parse(&a(&[])).is_err());
        assert!(parse(&a(&["--help"])).unwrap().is_none());
        assert!(parse(&a(&["-h", "x.elf"])).unwrap().is_none());
        assert!(parse(&a(&["x.elf", "--help"])).unwrap().is_none());
        assert_eq!(parse(&a(&["x.elf", "-h"])).unwrap().unwrap().program_args, ["-h"]);
        assert_eq!(
            parse(&a(&["x.elf", "--", "--help"])).unwrap().unwrap().program_args,
            ["--help"]
        );
        assert_eq!(
            parse(&a(&["x.elf", "--json", "-h"])).unwrap().unwrap().json.as_deref(),
            Some(Path::new("-h"))
        );
        assert!(parse(&a(&["x.elf", "--budget", "0"])).is_err());
        assert!(parse(&a(&["x.elf", "--nope"])).is_err());
        assert_eq!(
            parse(&a(&["x.elf"])).unwrap().unwrap().engines,
            [Engine::Interpreter, Engine::Tier3, Engine::Tier4]
        );
        assert_eq!(
            parse(&a(&["x.elf", "--engine", "tier4,3"])).unwrap().unwrap().engines,
            [Engine::Tier4, Engine::Tier3]
        );
        assert!(parse(&a(&["x.elf", "--engine", "tier9"])).is_err());

        let elf = parse(&a(&["prog.elf", "--engine", "interp,tier3", "--", "--flag", "val"]))
            .unwrap()
            .unwrap();
        assert_eq!(elf.program, PathBuf::from("prog.elf"));
        assert_eq!(elf.engines, [Engine::Interpreter, Engine::Tier3]);
        assert_eq!(elf.program_args, ["--flag", "val"]);

        let positional = parse(&a(&["prog.elf", "one", "two"])).unwrap().unwrap();
        assert_eq!(positional.program_args, ["one", "two"]);
    }

    #[test]
    fn builds_elf_cli_args_with_deterministic_and_guest_args() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let opts = parse(&a(&[
            "tests/linux-elf/bin/args.elf",
            "--budget",
            "50000",
            "--",
            "one",
            "--cpu=ignored",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(
            build_elf_command_args(&opts, Engine::Interpreter),
            [
                "run-elf",
                "tests/linux-elf/bin/args.elf",
                "--cpu=interpreter",
                "--deterministic",
                "--max-insns=50000",
                "--",
                "one",
                "--cpu=ignored"
            ]
        );
        assert_eq!(
            build_elf_command_args(&opts, Engine::Tier3),
            [
                "run-elf",
                "tests/linux-elf/bin/args.elf",
                "--cpu=tier3",
                "--deterministic",
                "--max-insns=50000",
                "--",
                "one",
                "--cpu=ignored"
            ]
        );
    }

    #[test]
    fn parses_run_elf_stderr_and_catches_fallback() {
        let s = parse_run_elf_stderr(b"guest err\n[Tier-4] Not available: rebuild with `--features native-jit`; running Tier-3.\n[run-elf] engine=Tier-3 instructions=42 syscalls=3\n");
        assert_eq!(s.engine.as_deref(), Some("Tier-3"));
        assert_eq!((s.instructions, s.syscalls, s.stop_kind), (42, 3, "exited"));
        assert_eq!(s.guest_stderr, b"guest err\n");
        assert!(elf_engine_fallback(Engine::Tier3, &s).is_none());
        assert!(
            elf_engine_fallback(Engine::Tier4, &s)
                .unwrap()
                .contains("Tier-3 instead")
        );

        let load_err = parse_run_elf_stderr(
            b"[run-elf] engine=none instructions=0 syscalls=0\nrun-elf: DIAGNOSIS: cannot load ELF: malformed\n",
        );
        assert_eq!(load_err.stop_kind, "loader");
        assert!(elf_engine_fallback(Engine::Interpreter, &load_err).is_none());
    }

    #[test]
    fn compares_elf_runs_across_engines_and_native() {
        let mk = |engine, exit_code, stop_kind, stdout: &[u8]| ElfRun {
            engine,
            exit_code: Some(exit_code),
            stop_kind,
            instructions: 100,
            syscalls: 2,
            diagnosis: None,
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        };
        let r0 = mk(Engine::Interpreter, 42, "exited", b"hello 42\n");
        let r1 = mk(Engine::Tier3, 42, "exited", b"hello 42\n");
        let ok = compare_elf_runs(&[r0.clone(), r1.clone()], None);
        assert_eq!((ok.checked, ok.mismatched), (1, 0));

        let bad_exit = mk(Engine::Tier3, 41, "exited", b"hello 42\n");
        let diff_exit = compare_elf_runs(&[r0.clone(), bad_exit], None);
        assert_eq!(diff_exit.mismatched, 1);
        assert_eq!(diff_exit.mismatches[0].kind, "exit_code");

        let bad_out = mk(Engine::Tier4, 42, "exited", b"hello 99\n");
        let diff_out = compare_elf_runs(&[r0.clone(), r1, bad_out], None);
        assert_eq!(diff_out.mismatched, 1);
        assert_eq!(diff_out.mismatches[0].kind, "stdout");
        assert!(
            diff_out.mismatches[0].detail.contains("byte 6"),
            "{}",
            diff_out.mismatches[0].detail
        );

        let nat = NativeRun {
            exit_code: Some(42),
            stdout: b"hello 43\n".to_vec(),
            stderr: Vec::new(),
        };
        let diff_nat = compare_elf_runs(&[r0], Some(&nat));
        assert_eq!((diff_nat.checked, diff_nat.mismatched), (1, 1));
        assert_eq!(diff_nat.mismatches[0].reference, "host (Linux AArch64)");
    }

    #[test]
    fn default_budget_is_the_shared_instruction_budget() {
        let opts = parse(&["prog.elf".to_string()]).unwrap().unwrap();
        assert_eq!(opts.budget, 2_000_000_000);
    }

    /// Engines cut off at different pcs by design (Tier-4 checks the budget per block), so two budget stops with the
    /// same output are inconclusive, not a disagreement. Output that differs before the cutoff still is one.
    #[test]
    fn two_budget_stops_are_inconclusive_unless_output_differs() {
        let mk = |engine, pc: &str, stdout: &[u8]| ElfRun {
            engine,
            exit_code: Some(73),
            stop_kind: "budget",
            instructions: 3_000_000,
            syscalls: 2,
            diagnosis: Some(format!("instruction budget of 3000000 exhausted at pc={pc}")),
            stdout: stdout.to_vec(),
            stderr: Vec::new(),
        };
        let reference = mk(Engine::Interpreter, "0x2118f8", b"same\n");
        let tier4 = mk(Engine::Tier4, "0x211984", b"same\n");

        let pair = compare_pair(&as_observed(&tier4), &as_observed(&reference));
        assert!(pair.mismatches.is_empty(), "{:?}", pair.mismatches);
        assert!(pair.inconclusive);

        let report = compare_elf_runs(&[reference.clone(), tier4], None);
        assert_eq!((report.checked, report.mismatched), (1, 0));
        assert_eq!(report.inconclusive, vec![Engine::Tier4]);

        let other_output = mk(Engine::Tier4, "0x211984", b"diff\n");
        let report = compare_elf_runs(&[reference, other_output], None);
        assert_eq!(report.mismatched, 1);
        assert_eq!(report.mismatches[0].kind, "stdout");
        assert!(report.inconclusive.is_empty());
    }

    #[test]
    fn parse_accepts_root_cause_flag() {
        let args: Vec<String> = ["prog.elf", "--root-cause", "--budget", "5000"]
            .into_iter()
            .map(String::from)
            .collect();
        let opts = parse(&args).unwrap().unwrap();
        assert!(opts.root_cause);
        assert_eq!(opts.budget, 5000);
    }

    #[test]
    fn parse_and_build_accept_root_and_stdin_flags() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let opts = parse(&a(&[
            "prog.elf",
            "--root",
            "/srv/root",
            "--stdin=data.tle",
            "--",
            "arg1",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(opts.root.as_deref(), Some(Path::new("/srv/root")));
        assert_eq!(opts.stdin.as_deref(), Some(Path::new("data.tle")));
        assert_eq!(
            build_elf_command_args(&opts, Engine::Tier3),
            [
                "run-elf",
                "prog.elf",
                "--cpu=tier3",
                "--deterministic",
                "--max-insns=2000000000",
                "--root=/srv/root",
                "--stdin=data.tle",
                "--",
                "arg1",
            ]
        );
        let eq_root = parse(&a(&["prog.elf", "--root=/alt", "--stdin", "in.bin"]))
            .unwrap()
            .unwrap();
        assert_eq!(eq_root.root.as_deref(), Some(Path::new("/alt")));
        assert_eq!(eq_root.stdin.as_deref(), Some(Path::new("in.bin")));

        for bad in [
            ["prog.elf", "--root"].as_slice(),
            &["prog.elf", "--root="],
            &["prog.elf", "--stdin"],
            &["prog.elf", "--stdin="],
        ] {
            assert!(parse(&a(bad)).is_err(), "expected error for {bad:?}");
        }
    }
}
