//! CPU tier selection: `--cpu=interpreter|tier3|tier4|native` or `OUNCE_CPU` (default `tier3`). Every command parses
//! engine names with [`CpuTier::parse_arg`], so the accepted names and aliases are the same everywhere and an unknown
//! name is a usage error (exit 2).
//!
//! Fallback policy (one for every command): an engine that is not built in or cannot run on this host never runs
//! silently as another one. The run prints a one-line `[CPU]`/`[Tier-4]` warning on stderr, and `ounce.run.v1` reports
//! the engine that ran in `tier`. `silent_fallback` is true when the engine that ran is not the engine requested (e.g.
//! Tier-4 without `native-jit`); it does not report per-instruction fallback (see `insns_native`/`insns_fallback`).
//! Tier-4 needs the `native-jit` feature (and a host the recompiler supports); without it Tier-3 runs.
//! `native` (native execution, `--features nce`, Linux AArch64 hosts) is being ported to `run-elf`: the loader
//! and the engine exist, but no command runs it yet, so block-engine callers get Tier-3 for it.

use super::interpreter::Cpu;
use super::tier2_jit::BlockExit;
use super::tier3_jit::{Tier3Code, Tier3JitEngine};
#[cfg(feature = "native-jit")]
use super::tier4::{Tier4Code, Tier4JitEngine};
use crate::mmu::Memory;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuTier {
    Interpreter,
    Tier3,
    Tier4,
    Native,
}

static CLI_TIER: OnceLock<CpuTier> = OnceLock::new();

impl CpuTier {
    /// The engine names every command accepts (case-insensitive), with their aliases. This is the single list the
    /// usage errors print.
    pub const VALID_NAMES: &'static str =
        "interpreter (alias interp, tier1), tier3 (alias 3), tier4 (alias 4), native (alias nce)";

    /// The one engine-name parser: `--cpu=`, `OUNCE_CPU`, `fuzz-replay --engine`, `diverge --engine` and the lab all
    /// use it.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "interpreter" | "interp" | "tier1" => Some(Self::Interpreter),
            "tier3" | "3" => Some(Self::Tier3),
            "tier4" | "4" => Some(Self::Tier4),
            "native" | "nce" => Some(Self::Native),
            _ => None,
        }
    }

    /// [`CpuTier::parse`] with the usage-error text for an unknown name.
    pub fn parse_arg(value: &str) -> Result<Self, String> {
        Self::parse(value).ok_or_else(|| format!("unknown engine '{value}'; valid engines: {}", Self::VALID_NAMES))
    }

    /// Validates `OUNCE_CPU` if it is set and non-empty.
    pub fn check_env() -> Result<(), String> {
        match std::env::var("OUNCE_CPU") {
            Ok(v) if !v.trim().is_empty() => Self::parse_arg(&v)
                .and_then(|t| t.check_built())
                .map_err(|e| format!("OUNCE_CPU: {e}")),
            _ => Ok(()),
        }
    }

    /// Err when this engine cannot run in this build at all: Tier-4 needs `native-jit`.
    /// (A build with the feature but an unsupported host still falls back, reported as `silent_fallback`.)
    pub fn check_built(self) -> Result<(), String> {
        if self == Self::Tier4 && !cfg!(feature = "native-jit") {
            return Err("Tier-4 needs a build with --features native-jit".into());
        }
        Ok(())
    }

    /// The `--cpu=` choice if one was given, else `OUNCE_CPU`, else [`CpuTier::Tier3`].
    pub fn from_env() -> Self {
        if let Some(tier) = CLI_TIER.get() {
            return *tier;
        }
        std::env::var("OUNCE_CPU")
            .ok()
            .and_then(|v| Self::parse(&v))
            .unwrap_or(Self::Tier3)
    }

    /// The tier the user asked for with `--cpu=` or `OUNCE_CPU`, or `None` when neither was given
    /// (callers then keep their default execution path).
    pub fn explicit() -> Option<Self> {
        CLI_TIER
            .get()
            .copied()
            .or_else(|| std::env::var("OUNCE_CPU").ok().and_then(|v| Self::parse(&v)))
    }

    pub fn set_cli_override(tier: Self) {
        let _ = CLI_TIER.set(tier);
    }

    /// The `tier` value written to `ounce.run.v1` reports.
    pub fn report_label(self) -> &'static str {
        match self {
            Self::Interpreter => "interpreter",
            Self::Tier3 => "tier3",
            Self::Tier4 => "tier4",
            Self::Native => "nce",
        }
    }
}

/// The selected block engine. Same `run_slice` contract for every tier.
pub enum CpuEngine {
    Interpreter,
    Tier3(Tier3JitEngine),
    #[cfg(feature = "native-jit")]
    Tier4(Box<Tier4JitEngine>),
}

/// The compiled code of an address space that is not running, in the form its engine keeps it.
pub(super) enum EngineCode {
    Interpreter,
    Tier3(Tier3Code),
    #[cfg(feature = "native-jit")]
    Tier4(Box<Tier4Code>),
}

impl CpuEngine {
    /// Builds the engine for `tier`, printing why if Tier-4 cannot run here.
    pub fn new(tier: CpuTier) -> Self {
        match tier {
            CpuTier::Interpreter => CpuEngine::Interpreter,
            CpuTier::Tier3 => CpuEngine::Tier3(Tier3JitEngine::new()),
            #[cfg(feature = "native-jit")]
            CpuTier::Tier4 => {
                let engine = Tier4JitEngine::new();
                match &engine.unavailable {
                    None => CpuEngine::Tier4(Box::new(engine)),
                    Some(why) => {
                        eprintln!("[Tier-4] Not available on this host ({why}); running Tier-3.");
                        CpuEngine::Tier3(Tier3JitEngine::new())
                    }
                }
            }
            CpuTier::Native => {
                eprintln!(
                    "[CPU] Native execution runs whole programs (`run-elf --cpu=native`), not single blocks; running Tier-3."
                );
                CpuEngine::Tier3(Tier3JitEngine::new())
            }
            #[cfg(not(feature = "native-jit"))]
            CpuTier::Tier4 => {
                eprintln!("[Tier-4] Not available: rebuild with `--features native-jit`; running Tier-3.");
                CpuEngine::Tier3(Tier3JitEngine::new())
            }
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            CpuEngine::Interpreter => "Interpreter",
            CpuEngine::Tier3(_) => "Tier-3",
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(_) => "Tier-4",
        }
    }

    /// Tier-4's (native, interpreter fallback) instruction counts, or `None` on every other engine.
    pub fn tier4_counters(&self) -> Option<(u64, u64)> {
        match self {
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(e) => Some((e.native_insns, e.fallback_insns)),
            _ => None,
        }
    }

    /// Tier-4's per-reason fallback histogram `(name, events, insns)` when `OUNCE_TIER4_FALLBACK_HIST=1` is set.
    pub fn tier4_fallback_histogram(&self) -> Option<Vec<(&'static str, u64, u64)>> {
        match self {
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(e) if e.fallback_tracking_enabled() => Some(e.fallback_histogram()),
            _ => None,
        }
    }

    /// An empty set of compiled code for this engine, for an address space it has not run yet.
    pub(super) fn new_code(&self) -> EngineCode {
        match self {
            CpuEngine::Interpreter => EngineCode::Interpreter,
            CpuEngine::Tier3(_) => EngineCode::Tier3(Default::default()),
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(_) => EngineCode::Tier4(Default::default()),
        }
    }

    /// Exchanges the compiled code of the current address space for `code`, which [`Self::new_code`] of this engine made.
    pub(super) fn swap_code(&mut self, code: &mut EngineCode) {
        match (self, code) {
            (CpuEngine::Interpreter, EngineCode::Interpreter) => {}
            (CpuEngine::Tier3(e), EngineCode::Tier3(code)) => e.swap_code(code),
            #[cfg(feature = "native-jit")]
            (CpuEngine::Tier4(e), EngineCode::Tier4(code)) => e.swap_code(code),
            _ => unreachable!("compiled code of another engine"),
        }
    }

    /// How much the engine holds for the current address space, one count for each of [`Self::caps`].
    pub(super) fn usage(&self) -> [usize; 5] {
        match self {
            CpuEngine::Interpreter => [0; 5],
            CpuEngine::Tier3(e) => {
                let [blocks, insns, hot] = e.usage();
                [blocks, insns, hot, 0, 0]
            }
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(e) => {
                let ([blocks, insns, hot], [regions, hot4]) = (e.tier3.usage(), e.usage());
                [blocks, insns, hot, regions, hot4]
            }
        }
    }

    /// The caps on what [`Self::usage`] counts.
    pub(super) fn caps(&self) -> [usize; 5] {
        match self {
            CpuEngine::Interpreter => [0; 5],
            CpuEngine::Tier3(e) => {
                let [blocks, insns, hot] = e.caps();
                [blocks, insns, hot, 0, 0]
            }
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(e) => {
                let ([blocks, insns, hot], [regions, hot4]) = (e.tier3.caps(), e.caps());
                [blocks, insns, hot, regions, hot4]
            }
        }
    }

    pub fn run_slice(&mut self, cpu: &mut Cpu, mmu: &mut Memory, max_instructions: usize) -> (usize, BlockExit) {
        // A pending BTI check (indirect branch into a guarded page) runs before any native block;
        // Tier-4 does not check landing pads itself yet.
        if cpu.check_landing_pad(mmu).is_err() {
            return (0, BlockExit::Fault { pc: cpu.regs.pc });
        }
        match self {
            CpuEngine::Interpreter => {
                for executed in 0..max_instructions {
                    let pc = cpu.regs.pc;
                    match cpu.step(mmu) {
                        Ok(super::interpreter::StepResult::Continue) => {}
                        Ok(super::interpreter::StepResult::Svc(svc_id)) => {
                            return (executed + 1, BlockExit::Svc { svc_id });
                        }
                        _ => return (executed, BlockExit::Fault { pc }),
                    }
                }
                (max_instructions, BlockExit::BudgetExceeded)
            }
            CpuEngine::Tier3(e) => e.run_slice(cpu, mmu, max_instructions),
            #[cfg(feature = "native-jit")]
            CpuEngine::Tier4(e) => e.run_slice(cpu, mmu, max_instructions),
        }
    }

    /// [`Self::run_slice`] for a guest thread's turn: Tier-3 and Tier-4 also come back at a `RET`, where the turn must
    /// not end. Runs on until the budget is spent, or a system call or a fault.
    pub fn run_turn(&mut self, cpu: &mut Cpu, mmu: &mut Memory, max_instructions: usize) -> (usize, BlockExit) {
        let mut executed = 0;
        loop {
            let (n, exit) = self.run_slice(cpu, mmu, max_instructions - executed);
            executed += n;
            match exit {
                BlockExit::Return { .. } if executed < max_instructions => {}
                BlockExit::Return { .. } => return (executed, BlockExit::BudgetExceeded),
                other => return (executed, other),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_return_does_not_end_a_turn_on_any_engine() {
        // loop: bl f; b loop; f: ret
        const CODE: u64 = 0x8000_0000;
        let code = [0x9400_0002u32, 0x17FF_FFFF, 0xD65F_03C0];
        let tiers = [
            CpuTier::Interpreter,
            CpuTier::Tier3,
            #[cfg(feature = "native-jit")]
            CpuTier::Tier4,
        ];
        for tier in tiers {
            let mut mmu = Memory::new();
            mmu.map_range(CODE, 4096, crate::mmu::Permission::READ_WRITE_EXECUTE);
            for (i, word) in code.iter().enumerate() {
                mmu.write_u32(CODE + 4 * i as u64, *word).unwrap();
            }
            let mut cpu = Cpu::new();
            cpu.regs.pc = CODE;
            let mut engine = CpuEngine::new(tier);
            // often enough for every block to be compiled
            for turn in 0..200 {
                let got = engine.run_turn(&mut cpu, &mut mmu, 300);
                assert_eq!(got, (300, BlockExit::BudgetExceeded), "{tier:?} turn {turn}");
                assert_eq!(cpu.regs.pc, CODE, "{tier:?} turn {turn}");
            }
        }
    }

    #[test]
    fn parses_tier_names() {
        assert_eq!(CpuTier::parse("interpreter"), Some(CpuTier::Interpreter));
        assert_eq!(CpuTier::parse("tier3"), Some(CpuTier::Tier3));
        assert_eq!(CpuTier::parse(" Tier4 "), Some(CpuTier::Tier4));
        assert_eq!(CpuTier::parse("native"), Some(CpuTier::Native));
        assert_eq!(CpuTier::parse("tier5"), None);
    }
}
