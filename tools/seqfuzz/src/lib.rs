//! Seeded A64 instruction sequences, compared between real hardware and the
//! `ounce-core` engines.

#![forbid(unsafe_code)]

mod atomic;
mod elf;
mod r#gen;
mod minimise;
mod run;
mod stateful;
mod structured;
mod vector;
mod vector_fp;

pub use elf::{ITERATIONS, MAX_LEN, build};
pub use r#gen::generate;
pub use minimise::minimise;
pub use run::{Outcome, execute, native_insns};
pub use structured::{Profile, Unit, build_profile, generate_units};
