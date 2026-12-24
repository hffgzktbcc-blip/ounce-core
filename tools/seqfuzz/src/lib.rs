//! Seeded A64 instruction sequences, compared between real hardware and the
//! `ounce-core` engines.

#![forbid(unsafe_code)]

mod r#gen;

pub use r#gen::generate;
