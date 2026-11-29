---
name: architecture
description: Use when you need to know where code lives in ounce-core, what the engines are, or where the unsafe boundary sits before changing anything.
---

# ounce-core architecture

`ounce-core run-elf program.elf` loads a supported AArch64 Linux ELF (static, PIE or dynamic musl), models its memory and system calls, and runs it on one of three engines. Long version: [docs/DETAILS.md](../../../docs/DETAILS.md#architecture).

## Engines

- **Interpreter**: `src/cpu/interpreter.rs`.
- **Tier-3**: a decoded-instruction block cache that falls back to the interpreter (`src/cpu/tier3_jit.rs`; the name is historical).
- **Tier-4**: Cranelift JIT, only with `--features native-jit` (`src/cpu/tier4.rs`, crate `crates/ounce-recompiler`). Off by default.

All three share one decoder (`src/cpu/decoder.rs`). Engine agreement is a regression check, not independent proof. The independent part is the named reference (host build, `qemu-aarch64`, Apple M3 or the suite's expected values).

## Where things live

- `src/cpu/`: decoder, instructions, SIMD, soft float, engines.
- `src/linux/`: `elf.rs` (loader), `runner.rs` (process model), `syscalls.rs`, `threads.rs`, `signals.rs`.
- `src/mmu/`: paged guest memory.
- `src/cli/`, `src/diverge.rs`, `src/trace.rs`, `src/run_report.rs`: commands, `diverge`, `trace-diff`, `ounce.run.v1` reports.
- `tests/linux-elf/`: ELF fixtures and sources. `conformance/`: saved conformance suites.

## Crates and the unsafe boundary

Workspace members (`Cargo.toml`): the root crate, `crates/ounce-recompiler`, `crates/ounce-nce`. `crates/ounce-learn` is not a member.

- `src/` is safe Rust. `src/main.rs` has `#![forbid(unsafe_code)]`.
- `unsafe` is allowed only in `crates/ounce-recompiler/src/exec.rs` and `crates/ounce-nce/src/{arena,exec}.rs`.
- Check with `bash scripts/check_unsafe_boundary.sh`. Every unsafe block needs a `// SAFETY:` comment (clippy denies undocumented ones).

## Keep ounce-nce

`ounce-nce` (feature `nce`, `src/cpu/nce.rs`) is native execution on AArch64 hosts. It is kept for a planned port to `run-elf`. No command uses it today. Do not delete the crate, the feature or the file.

## Never add back

Switch homebrew, NRO and Horizon support were removed (owner decision, 29 Nov 2026). Do not add NRO, Horizon, GPU or audio code again. Decisions: [AGENTS.md](../../../AGENTS.md).
