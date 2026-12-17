#![allow(unused_imports)]
pub mod decoder;
pub mod engine;
pub mod instructions;
pub mod interpreter;
pub mod jit_cache;
#[cfg(feature = "nce")]
// Kept for the run-elf port of native execution; nothing constructs it until then.
#[allow(dead_code)]
pub mod nce;
pub mod pauth;
pub mod registers;
pub mod simd;
pub mod simd_crypto;
pub mod softfp;
pub mod sve;
pub mod tier2_jit;
pub mod tier3_jit;
#[cfg(feature = "native-jit")]
pub mod tier4;

pub use engine::{CpuEngine, CpuTier};
pub use instructions::{Condition, Instruction};
pub use interpreter::{Cpu, CpuError, StepResult};
pub use jit_cache::JitBlockCache;
pub use registers::{CpuRegisters, Pstate};
pub use tier2_jit::{BlockExit, Tier2Block, Tier2JitEngine};
pub use tier3_jit::{SuperBlock, Tier3JitEngine};
#[cfg(test)]
mod addsub_flags_tests;
#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod blindspot_neighbor_tests;
#[cfg(test)]
mod blindspot_tests;
#[cfg(test)]
mod fixed_conv_tests;
#[cfg(test)]
mod fuzz_insn_tests;
#[cfg(feature = "native-jit")]
pub use tier4::Tier4JitEngine;

#[cfg(test)]
mod rcpc2_tests;

#[cfg(test)]
mod sha3_tests;

#[cfg(test)]
mod crypto_tests;

#[cfg(test)]
mod flagm_tests;

#[cfg(test)]
mod sm3_tests;

#[cfg(test)]
mod sm4_tests;

#[cfg(test)]
mod sve_tests;
