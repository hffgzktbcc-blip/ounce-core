//! Small explicit table of A64 preferred-disassembly aliases.
//!
//! The ounce decoder reports the underlying encoding (for example `ORR`), while the oracle prints the
//! preferred alias (`mov`). A pair `(base, alias)` means: when ounce decoded `base`, the oracle may
//! legitimately print `alias`. Nothing else is accepted; the table is not a blanket allowlist.

/// `(canonical mnemonic ounce decodes, alias the oracle may print instead)`.
pub const ALIASES: &[(&str, &str)] = &[
    ("orr", "mov"),
    ("orn", "mvn"),
    ("add", "mov"),
    ("sub", "neg"),
    ("subs", "cmp"),
    ("subs", "negs"),
    ("adds", "cmn"),
    ("ands", "tst"),
    ("csinc", "cset"),
    ("csinc", "cinc"),
    ("csinv", "csetm"),
    ("csinv", "cinv"),
    ("csneg", "cneg"),
    ("movz", "mov"),
    ("movn", "mov"),
];

/// Whether `oracle` is `base` itself or a listed alias of it.
pub fn accepts(base: &str, oracle: &str) -> bool {
    base == oracle || ALIASES.iter().any(|&(b, a)| b == base && a == oracle)
}

/// Mnemonics whose condition operand the assembly writes inverted relative to the encoded field.
pub fn inverts_condition(oracle: &str) -> bool {
    matches!(oracle, "cset" | "csetm" | "cinc" | "cinv" | "cneg")
}
