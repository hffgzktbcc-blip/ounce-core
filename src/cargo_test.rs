//! `ounce-core cargo-test`: `cargo test` for an aarch64 crate with no config files. It runs
//! `cargo test --target aarch64-unknown-linux-musl <args>` and passes the runner, linker and rustflags as
//! `--config` overrides, so every test binary runs under `ounce-core run-elf` on any host. It writes no file.
//! With --budget-file, each test binary's instruction count is checked against its budget (insn.budgets).

use crate::linux::runner::DEFAULT_INSTRUCTION_BUDGET;
use std::path::PathBuf;
use std::process::Command;

const TARGET: &str = "aarch64-unknown-linux-musl";

const USAGE: &str = "usage: ounce-core cargo-test [--budget N | --max-insns=N] [--cpu=interpreter|tier3|tier4] [--budget-file=PATH] [--report-dir=PATH] [cargo test args...]\n\
  Runs `cargo test --target aarch64-unknown-linux-musl` with each test binary run by `ounce-core run-elf --deterministic`.\n\
  Each test binary gets 2000000000 instructions; pass --budget N (or --max-insns=N) for larger suites.\n\
  With --budget-file, instruction counts are checked against per-test budgets (schema: ounce.insn-budgets.v1).\n\
  Needs: rustup target add aarch64-unknown-linux-musl";

#[derive(Debug, PartialEq, Eq)]
struct Args {
    max_insns: u64,
    cpu: Option<String>,
    budget_file: Option<PathBuf>,
    report_dir: Option<PathBuf>,
    cargo_args: Vec<String>,
}

/// Reads `--max-insns=N` (or `--budget N`, `--budget=N`), `--cpu=`, `--budget-file=`, `--report-dir=` from the front; the first other argument starts the `cargo test` arguments.
fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        max_insns: DEFAULT_INSTRUCTION_BUDGET,
        cpu: None,
        budget_file: None,
        report_dir: None,
        cargo_args: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--max-insns=") {
            parsed.max_insns = parse_budget("--max-insns", v)?;
        } else if let Some(v) = a.strip_prefix("--budget=") {
            parsed.max_insns = parse_budget("--budget", v)?;
        } else if a == "--budget" {
            i += 1;
            let v = args.get(i).ok_or("--budget needs a value")?;
            parsed.max_insns = parse_budget("--budget", v)?;
        } else if let Some(v) = a.strip_prefix("--cpu=") {
            if !matches!(v, "interpreter" | "tier3" | "tier4") {
                return Err(format!(
                    "--cpu={v} is not supported here (use interpreter, tier3 or tier4)"
                ));
            }
            parsed.cpu = Some(v.to_string());
        } else if let Some(v) = a.strip_prefix("--budget-file=") {
            parsed.budget_file = Some(PathBuf::from(v));
        } else if let Some(v) = a.strip_prefix("--report-dir=") {
            parsed.report_dir = Some(PathBuf::from(v));
        } else {
            break;
        }
        i += 1;
    }
    parsed.cargo_args = args[i..].to_vec();
    Ok(parsed)
}

fn parse_budget(flag: &str, value: &str) -> Result<u64, String> {
    value
        .replace('_', "")
        .parse()
        .map_err(|_| format!("bad {flag} value '{value}'"))
}

/// Budget entry for a single test binary and engine (insn.budgets).
#[derive(Debug, Clone, serde::Deserialize)]
struct BudgetEntry {
    baseline: u64,
    budget: u64,
    stop_kind: String,
}

/// Budget file schema (insn.budgets).
#[derive(Debug, serde::Deserialize)]
#[allow(dead_code)]
struct BudgetFile {
    schema: String,
    #[serde(default)]
    headroom_percent: u8,
    budgets: std::collections::HashMap<String, std::collections::HashMap<String, BudgetEntry>>,
}

/// Check instruction count against budget (insn.budgets).
fn check_budget(
    budget_file: &BudgetFile,
    test_binary: &str,
    engine: &str,
    insns: u64,
    stop_kind: &str,
) -> Option<String> {
    let prog_budgets = budget_file.budgets.get(test_binary)?;
    let engine_budget = prog_budgets.get(engine)?;
    if stop_kind != engine_budget.stop_kind {
        return Some(format!(
            "stopped with {stop_kind}, recorded {}: instruction count not comparable",
            engine_budget.stop_kind
        ));
    }
    if insns > engine_budget.budget {
        return Some(format!(
            "{insns} guest instructions is over its budget of {} (vs baseline of {})",
            engine_budget.budget, engine_budget.baseline
        ));
    }
    None
}

/// A TOML basic string.
fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The `cargo test` command line (after `cargo`): the target, the three `--config` overrides and the user's arguments.
fn cargo_args(exe: &str, args: &Args) -> Vec<String> {
    let cpu = args.cpu.as_deref().unwrap_or("tier3");
    let report_dir = args
        .report_dir
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "target/ounce-cargo-test-reports".to_string());

    // Shell wrapper that generates a per-test-binary JSON report (insn.budgets).
    // Cargo invokes runner as: runner <test_binary> <test_args...>
    // The wrapper extracts the test binary name and runs ounce-core with --report-json.
    let runner_script = format!(
        r#"sh -c 'set -e; binary="$1"; shift; report_dir="{report_dir}"; mkdir -p "$report_dir"; report="$report_dir/$(basename "$binary").json"; exec "{exe}" run-elf --deterministic --cpu={cpu} --max-insns={} --report-json="$report" --root=/ --inherit-env --host-cwd -- "$binary" "$@"'"#,
        args.max_insns
    );

    let flags: Vec<String> = ["-C", "target-feature=+crt-static", "-C", "relocation-model=static"]
        .map(String::from)
        .to_vec();
    let mut out: Vec<String> = vec!["test".into(), "--target".into(), TARGET.into()];
    for (key, value) in [
        ("runner", toml_str(&runner_script)),
        ("linker", toml_str("rust-lld")),
        (
            "rustflags",
            format!("[{}]", flags.iter().map(|s| toml_str(s)).collect::<Vec<_>>().join(",")),
        ),
    ] {
        out.push("--config".into());
        out.push(format!("target.{TARGET}.{key}={value}"));
    }
    out.extend(args.cargo_args.iter().cloned());
    out
}

/// Whether the standard library for [`TARGET`] is installed, or `None` when `rustc` cannot say.
fn target_installed() -> Option<bool> {
    let out = Command::new("rustc")
        .args(["--print", "target-libdir", "--target", TARGET])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(std::path::Path::new(String::from_utf8_lossy(&out.stdout).trim()).is_dir())
}

/// CLI entry: `args` are everything after `cargo-test`. Returns the process exit status (cargo's, when it ran).
pub fn run(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--help" || a == "-h") && !args.iter().any(|a| a == "--") {
        println!("{USAGE}");
        return 0;
    }
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cargo-test: {e}\n{USAGE}");
            return 2;
        }
    };

    // Load budget file if provided (insn.budgets).
    let budget_file = if let Some(path) = &parsed.budget_file {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("cargo-test: cannot read budget file: {e}");
                return 2;
            }
        };
        let budget: BudgetFile = match serde_json::from_str(&content) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cargo-test: invalid budget file JSON: {e}");
                return 2;
            }
        };
        if budget.schema != "ounce.insn-budgets.v1" {
            eprintln!("cargo-test: budget file has invalid schema (expected ounce.insn-budgets.v1)");
            return 2;
        }
        Some(budget)
    } else {
        None
    };

    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().into_owned(),
        Err(e) => {
            eprintln!("cargo-test: cannot find the ounce-core executable: {e}");
            return 2;
        }
    };
    if target_installed() == Some(false) {
        eprintln!("cargo-test: the Rust target {TARGET} is not installed. Run:\n  rustup target add {TARGET}");
        return 2;
    }
    let rustflags_set = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if rustflags_set {
        eprintln!(
            "cargo-test: warning: RUSTFLAGS is set, so cargo ignores the rustflags (+crt-static, static relocation) that cargo-test passes. Unset it if the tests fail to load."
        );
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let cargo_status = match Command::new(&cargo).args(cargo_args(&exe, &parsed)).status() {
        Ok(status) => status,
        Err(e) => {
            eprintln!("cargo-test: cannot run {}: {e}", std::path::Path::new(&cargo).display());
            return 2;
        }
    };

    // Check instruction budgets after cargo test completes (insn.budgets).
    if let Some(budget) = budget_file {
        let report_dir = parsed
            .report_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "target/ounce-cargo-test-reports".to_string());
        let report_path = std::path::Path::new(&report_dir);
        if report_path.is_dir() {
            let mut budget_failures = Vec::new();
            for entry in std::fs::read_dir(report_path).unwrap_or_else(|_| std::fs::read_dir(".").unwrap()) {
                let entry = match entry {
                    Ok(e) => e,
                    Err(_) => continue,
                };
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let content = match std::fs::read_to_string(&path) {
                    Ok(c) => c,
                    Err(_) => continue,
                };
                let report: serde_json::Value = match serde_json::from_str(&content) {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                let test_binary = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let engine = report.get("tier").and_then(|v| v.as_str()).unwrap_or("");
                let insns = report.get("insns_executed").and_then(|v| v.as_u64());
                let stop_kind = report.get("stop_kind").and_then(|v| v.as_str()).unwrap_or("");
                if let Some(insns) = insns
                    && let Some(err) = check_budget(&budget, test_binary, engine, insns, stop_kind)
                {
                    budget_failures.push(format!("{test_binary} ({engine}): {err}"));
                }
            }
            if !budget_failures.is_empty() {
                eprintln!("cargo-test: instruction budget exceeded:");
                for f in budget_failures {
                    eprintln!("  {f}");
                }
                return 1;
            }
        }
    }

    cargo_status.code().unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn defaults_and_leading_options() {
        let a = parse_args(&v(&["--lib", "--", "--nocapture"])).unwrap();
        assert_eq!(a.max_insns, 2_000_000_000);
        assert_eq!((a.cpu, a.cargo_args), (None, v(&["--lib", "--", "--nocapture"])));
        let a = parse_args(&v(&["--max-insns=5_000", "--cpu=tier4", "foo"])).unwrap();
        assert_eq!(
            (a.max_insns, a.cpu.as_deref(), a.cargo_args),
            (5000, Some("tier4"), v(&["foo"]))
        );
        // options after the first cargo argument belong to cargo
        let a = parse_args(&v(&["foo", "--max-insns=1"])).unwrap();
        assert_eq!(
            (a.max_insns, a.cargo_args),
            (2_000_000_000, v(&["foo", "--max-insns=1"]))
        );
    }

    #[test]
    fn budget_is_an_alias_for_max_insns() {
        for args in [&["--budget=7_000", "foo"][..], &["--budget", "7_000", "foo"][..]] {
            let a = parse_args(&v(args)).unwrap();
            assert_eq!((a.max_insns, a.cargo_args), (7000, v(&["foo"])));
        }
        assert!(parse_args(&v(&["--budget=lots"])).unwrap_err().contains("--budget"));
        assert!(parse_args(&v(&["--budget"])).unwrap_err().contains("--budget"));
    }

    #[test]
    fn bad_options_are_refused() {
        assert!(
            parse_args(&v(&["--max-insns=lots"]))
                .unwrap_err()
                .contains("--max-insns")
        );
        assert!(parse_args(&v(&["--cpu=native"])).unwrap_err().contains("--cpu=native"));
    }

    #[test]
    fn command_line_carries_target_runner_linker_and_rustflags() {
        let a = parse_args(&v(&["--max-insns=7", "--lib"])).unwrap();
        let c = cargo_args("/opt/ounce core/ounce-core", &a);
        assert_eq!(&c[..4], &v(&["test", "--target", TARGET, "--config"])[..]);
        // Runner is now a shell command string (insn.budgets) that generates per-test JSON reports.
        assert!(c[4].starts_with("target.aarch64-unknown-linux-musl.runner=\"sh -c '"));
        assert!(c[4].contains("run-elf --deterministic --cpu=tier3 --max-insns=7"));
        assert!(c[4].contains("--report-json="));
        assert_eq!(c[6], format!("target.{TARGET}.linker=\"rust-lld\""));
        assert_eq!(
            c[8],
            format!(
                "target.{TARGET}.rustflags=[\"-C\",\"target-feature=+crt-static\",\"-C\",\"relocation-model=static\"]"
            )
        );
        assert_eq!(c.last().map(String::as_str), Some("--lib"));
    }

    #[test]
    fn toml_strings_escape_quotes_and_backslashes() {
        assert_eq!(toml_str(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
