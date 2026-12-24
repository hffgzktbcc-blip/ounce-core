//! Ounce-Core library API (`ounce.run.v1`).
//!
//! The runtime core contains no `unsafe` code; the compiler enforces it here.
//! Any host-level exception (a native code emitter, a raw graphics driver) lives
//! in its own workspace crate, per `AGENTS.md` "Unsafe Boundary".
#![forbid(unsafe_code)]
// Explicit zero terms (`t * 3 + 0`, `0 << 5`, `ALL_ONES & MASK`) spell out register, lane and
// bit-field layouts next to their non-zero neighbours; they are documentation, not mistakes.
#![allow(clippy::identity_op)]

// While `--report-json=-` owns stdout, every `print!`/`println!` in this crate goes to stderr so stdout stays pure
// `ounce.run.v1` JSON. These shadow the std macros for all modules declared below.
macro_rules! print {
    ($($arg:tt)*) => {
        if crate::run_report::is_stdout_report() {
            ::std::eprint!($($arg)*)
        } else {
            ::std::print!($($arg)*)
        }
    };
}
macro_rules! println {
    ($($arg:tt)*) => {
        if crate::run_report::is_stdout_report() {
            ::std::eprintln!($($arg)*)
        } else {
            ::std::println!($($arg)*)
        }
    };
}

mod cargo_test;
mod census;
mod cli;
mod cli_flow;
mod cpu;
mod disasm;
mod diverge;
mod fuzz_replay;
// Framing only until the interpreter hook and `--gdb=PORT` land (#1093 M2).
#[cfg_attr(not(test), allow(dead_code))]
mod gdb;
mod lab;
mod linux;
mod mmu;
mod run_report;
mod trace;
mod trace_summary;

/// Opt-in access to the A64 decoder for `tools/decode-oracle`. Not part of the stable API.
#[cfg(feature = "decode-oracle")]
#[doc(hidden)]
pub mod decode_oracle_hook {
    pub use crate::cpu::decoder::decode;
    pub use crate::cpu::instructions::Instruction;
}

use cli::*;
use std::env;

/// Execution engine selection for [`RunOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    Interpreter,
    Tier3,
    Tier4,
    Native,
}

impl From<EngineKind> for cpu::CpuTier {
    fn from(kind: EngineKind) -> Self {
        match kind {
            EngineKind::Interpreter => Self::Interpreter,
            EngineKind::Tier3 => Self::Tier3,
            EngineKind::Tier4 => Self::Tier4,
            EngineKind::Native => Self::Native,
        }
    }
}

/// Configuration for running a static or static-PIE (`ET_DYN` without a program interpreter) Linux
/// AArch64 ELF via the library API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub engine: EngineKind,
    pub max_instructions: u64,
    pub deterministic: bool,
    pub guest_args: Vec<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            engine: EngineKind::Tier3,
            max_instructions: 100_000_000,
            deterministic: false,
            guest_args: Vec::new(),
        }
    }
}

/// Typed classification of an [`ounce.run.v1`](StopReport) stop reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopClass {
    CleanExit,
    UnimplementedInsn,
    MemoryFault,
    CpuError,
    UnhandledSvc,
    CpuHalted,
    BudgetExhausted,
    LoaderError,
}

/// Structured stop report matching `ounce.run.v1`.
pub type StopReport = run_report::RunReport;

impl StopReport {
    /// Returns the typed [`StopClass`] for this report's `stop_kind`.
    pub fn stop_class(&self) -> StopClass {
        match self.stop_kind {
            "clean_exit" => StopClass::CleanExit,
            "unimplemented_insn" => StopClass::UnimplementedInsn,
            "memory_fault" => StopClass::MemoryFault,
            "unhandled_svc" => StopClass::UnhandledSvc,
            "cpu_halted" => StopClass::CpuHalted,
            "budget_exhausted" => StopClass::BudgetExhausted,
            "loader_error" => StopClass::LoaderError,
            _ => StopClass::CpuError,
        }
    }

    /// Serializes this report into the flat `ounce.run.v1` JSON object.
    pub fn to_json(&self) -> serde_json::Value {
        run_report::to_json(self)
    }
}

/// Runs a static or static-PIE (`ET_DYN` without a program interpreter) Linux AArch64 ELF image in
/// memory and returns its `ounce.run.v1` [`StopReport`]. Dynamically linked programs (`PT_INTERP`)
/// are not supported by this helper because no `--root` directory is attached.
pub fn run_elf(bytes: &[u8], options: &RunOptions) -> StopReport {
    run_elf_with(bytes, options, &mut NullOutput)
}

/// Per-stream cap for [`run_elf_captured`]: at most 16 MiB of stdout and 16 MiB of stderr are kept.
const CAPTURED_STREAM_CAP: usize = 16 * 1024 * 1024;

/// What [`run_elf_captured`] returns: the [`StopReport`] of the run, and what the run wrote to the
/// guest's standard output and error.
///
/// Each stream is capped at 16 MiB; when more was written, the rest is dropped and the matching
/// `*_truncated` flag is set. Everything the run sends to fd 2 is collected, which includes guest
/// stderr and the engine's own diagnostics (such as an unimplemented-syscall note).
#[derive(Debug, Clone)]
pub struct RunOutput {
    pub report: StopReport,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

struct NullOutput;

impl linux::syscalls::Output for NullOutput {
    fn write(&mut self, _fd: u64, _data: &[u8]) {}
}

#[derive(Default)]
struct CapturingOutput {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
}

impl CapturingOutput {
    fn stream(&mut self, fd: u64) -> Option<(&mut Vec<u8>, &mut bool)> {
        match fd {
            1 => Some((&mut self.stdout, &mut self.stdout_truncated)),
            2 => Some((&mut self.stderr, &mut self.stderr_truncated)),
            _ => None,
        }
    }
}

impl linux::syscalls::Output for CapturingOutput {
    fn write(&mut self, fd: u64, data: &[u8]) {
        let Some((stream, truncated)) = self.stream(fd) else {
            return;
        };
        let room = CAPTURED_STREAM_CAP.saturating_sub(stream.len());
        if data.len() > room {
            stream.extend_from_slice(&data[..room]);
            *truncated = true;
        } else {
            stream.extend_from_slice(data);
        }
    }
}

/// The shared body of [`run_elf`] and [`run_elf_captured`]: same options and contract, different
/// sink for what the guest writes to fd 1 and 2.
fn run_elf_with(bytes: &[u8], options: &RunOptions, sink: &mut dyn linux::syscalls::Output) -> StopReport {
    let tier: cpu::CpuTier = options.engine.into();
    let mut argv = vec!["ounce-core".to_string()];
    argv.extend(options.guest_args.iter().cloned());
    let linux_opts = linux::runner::Options {
        tier,
        max_instructions: options.max_instructions,
        trace_syscalls: false,
        deterministic: options.deterministic,
        root: None,
        envp: Vec::new(),
        cwd: None,
        // The v1.0.0 library contract: an unknown syscall is `StopClass::UnhandledSvc`.
        strict_syscalls: true,
        // The library API has no seed option: guest threads keep creation order.
        seed: None,
    };
    let report = linux::runner::run(bytes, &argv, &linux_opts, sink, &mut |_| {});
    report.to_run_report(tier)
}

/// Like [`run_elf`], but also returns what the run wrote to the guest's standard output and
/// standard error in a [`RunOutput`], each stream capped at 16 MiB.
pub fn run_elf_captured(bytes: &[u8], options: &RunOptions) -> RunOutput {
    let mut sink = CapturingOutput::default();
    let report = run_elf_with(bytes, options, &mut sink);
    RunOutput {
        report,
        stdout: sink.stdout,
        stderr: sink.stderr,
        stdout_truncated: sink.stdout_truncated,
        stderr_truncated: sink.stderr_truncated,
    }
}

/// CLI entrypoint used by `src/main.rs`.
pub fn cli_main() {
    if let Ok(path) = std::env::var("OUNCE_REPORT_JSON")
        && !path.is_empty()
    {
        run_report::set_report_path(std::path::PathBuf::from(path));
    }
    if let Err(e) = cpu::CpuTier::check_env() {
        eprintln!("[CPU] {e}");
        std::process::exit(2);
    }
    // `--cpu=<interpreter|tier3|tier4|native>` may appear anywhere; strip them so the
    // positional arguments of every command stay where they were.
    let mut args: Vec<String> = Vec::new();
    let mut after_separator = false;
    let mut raw_args = env::args().peekable();
    while let Some(arg) = raw_args.next() {
        if after_separator || arg == "--" {
            after_separator = true;
            args.push(arg);
            continue;
        }
        if let Some(value) = arg.strip_prefix("--report-json=") {
            run_report::set_report_path(std::path::PathBuf::from(value));
            continue;
        }
        if arg == "--report-json" {
            if let Some(value) = raw_args.next() {
                run_report::set_report_path(std::path::PathBuf::from(value));
            }
            continue;
        }
        if let Some(value) = arg.strip_prefix("--cpu=") {
            match cpu::CpuTier::parse_arg(value) {
                Ok(tier) => {
                    if let Err(e) = tier.check_built() {
                        eprintln!("[CPU] --cpu: {e}");
                        std::process::exit(2);
                    }
                    cpu::CpuTier::set_cli_override(tier)
                }
                Err(e) => {
                    eprintln!("[CPU] --cpu: {e}");
                    std::process::exit(2);
                }
            }
            continue;
        }
        args.push(arg);
    }

    if args.len() < 2 {
        print!("{}", cli_flow::getting_started(env!("CARGO_PKG_VERSION")));
        return;
    }

    match args[1].as_str() {
        "help" | "-h" | "--help" => {
            print_usage();
        }
        "info" | "--info" | "-v" | "--version" | "specs" => {
            print_specs();
        }
        "diverge" => {
            std::process::exit(diverge::run_cli(&args[2..]));
        }
        "trace-diff" => {
            std::process::exit(trace_summary::run_cli(&args[2..]));
        }
        "ui" | "lab" => {
            print_banner();
            lab::run_cli(&args[2..]);
        }
        "jit-selftest" => run_jit_selftest(),
        "replay-instruction" => std::process::exit(fuzz_replay::replay_bundle(&args[2..])),
        "run-elf" => std::process::exit(linux::runner::cli(&args[2..])),
        "cargo-test" => std::process::exit(cargo_test::run(&args[2..])),
        "fuzz-replay" => {
            std::process::exit(fuzz_replay::run(&args[2..]));
        }
        "census" => {
            std::process::exit(census::run(&args[2..]));
        }
        other => {
            eprint!("{}", cli_flow::unknown_command(other));
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod stop_class_tests {
    use super::{StopClass, StopReport};

    fn report_with(stop_kind: &'static str) -> StopReport {
        StopReport {
            tier: "interpreter",
            silent_fallback: false,
            stop_kind,
            exit_code: 0,
            pc: None,
            lr: None,
            sp: None,
            opcode: None,
            fault_addr: None,
            fault_symbol: None,
            backtrace: None,
            svc_id: None,
            insns_executed: 0,
            insns_counted: true,
            insns_native: None,
            insns_fallback: None,
            guest_exit_status: None,
            message: None,
        }
    }

    #[test]
    fn stop_class_maps_every_documented_stop_kind() {
        let cases = [
            ("clean_exit", StopClass::CleanExit),
            ("unimplemented_insn", StopClass::UnimplementedInsn),
            ("memory_fault", StopClass::MemoryFault),
            ("cpu_error", StopClass::CpuError),
            ("unhandled_svc", StopClass::UnhandledSvc),
            ("cpu_halted", StopClass::CpuHalted),
            ("budget_exhausted", StopClass::BudgetExhausted),
            ("loader_error", StopClass::LoaderError),
            // Any other string is the documented fallback to `CpuError`.
            ("something_new", StopClass::CpuError),
        ];
        for (stop_kind, expected) in cases {
            assert_eq!(report_with(stop_kind).stop_class(), expected, "stop_kind {stop_kind:?}");
        }
    }
}
