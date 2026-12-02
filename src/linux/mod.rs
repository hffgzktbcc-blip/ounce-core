//! Linux user-mode runner (vision step 1): AArch64 Linux ELF executables (static, PIE, and dynamically linked musl programs under `--root`) on the CPU engines.
//!
//! `ounce-core run-elf <elf> [-- args]`. Programs that need anything outside the small, listed syscall
//! surface stop with a one-line diagnosis naming the syscall number or instruction word. See
//! `docs/verify/linux-elf/README.md` for the supported surface and honest limits.

pub mod elf;
pub mod layout;
// Native driver: no command calls it until stage 4 wires `run-elf --engine nce`.
#[cfg(feature = "nce")]
#[allow(dead_code)]
mod native;
pub mod runner;
mod signals;
pub mod syscalls;
mod threads;

#[cfg(test)]
mod tests;
