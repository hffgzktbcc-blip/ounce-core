//! Seeded A64 instruction sequences, compared between real hardware and the
//! `ounce-core` engines.

#![forbid(unsafe_code)]

mod elf;
mod r#gen;

pub use elf::{ITERATIONS, MAX_LEN, build};
pub use r#gen::generate;
