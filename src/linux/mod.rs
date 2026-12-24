//! Linux user-mode runner (vision step 1): AArch64 Linux ELF executables (static, PIE, and dynamically linked musl programs under `--root`) on the CPU engines.
//!
//! `ounce-core run-elf <elf> [-- args]`. Programs that need anything outside the small, listed syscall
//! surface stop with a one-line diagnosis naming the syscall number or instruction word. See
//! `docs/verify/linux-elf/README.md` for the supported surface and honest limits.

pub mod elf;
pub mod layout;
// Native driver: `run-elf --cpu=native` (feature `nce`).
#[cfg(feature = "nce")]
mod native;
pub mod runner;
mod signals;
pub mod syscalls;
mod threads;

#[cfg(test)]
mod litmus_tests;
#[cfg(test)]
mod tests;

/// A varying 64-bit value for guest-visible randomness on runs that are not `--deterministic`.
/// Not cryptographic: a process-keyed `RandomState` mixed with the wall clock and the pid.
pub(crate) fn host_entropy() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        h.write_u128(d.as_nanos());
    }
    h.write_u32(std::process::id());
    h.finish()
}
