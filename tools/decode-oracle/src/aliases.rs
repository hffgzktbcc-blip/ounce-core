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
    // Bitfield move aliases.
    ("sbfm", "asr"),
    ("sbfm", "sxtb"),
    ("sbfm", "sxth"),
    ("sbfm", "sxtw"),
    ("sbfm", "sbfx"),
    ("sbfm", "sbfiz"),
    ("bfm", "bfi"),
    ("bfm", "bfxil"),
    ("bfm", "bfc"),
    ("ubfm", "lsl"),
    ("ubfm", "lsr"),
    ("ubfm", "uxtb"),
    ("ubfm", "uxth"),
    ("ubfm", "ubfx"),
    ("ubfm", "ubfiz"),
    // Load/store: ounce does not distinguish unscaled (LDUR) or unprivileged (LDTR) from the plain form,
    // nor non-temporal pairs (LDNP) from signed-offset pairs.
    ("ldr", "ldur"),
    ("ldr", "ldtr"),
    ("str", "stur"),
    ("str", "sttr"),
    ("ldrb", "ldurb"),
    ("ldrb", "ldtrb"),
    ("strb", "sturb"),
    ("strb", "sttrb"),
    ("ldrh", "ldurh"),
    ("ldrh", "ldtrh"),
    ("strh", "sturh"),
    ("strh", "sttrh"),
    ("ldrsb", "ldursb"),
    ("ldrsb", "ldtrsb"),
    ("ldrsh", "ldursh"),
    ("ldrsh", "ldtrsh"),
    ("ldrsw", "ldursw"),
    ("ldrsw", "ldtrsw"),
    ("ldp", "ldnp"),
    ("stp", "stnp"),
];

/// Whether `oracle` is `base` itself or a listed alias of it.
pub fn accepts(base: &str, oracle: &str) -> bool {
    base == oracle || ALIASES.iter().any(|&(b, a)| b == base && a == oracle)
}

/// Mnemonics whose condition operand the assembly writes inverted relative to the encoded field.
pub fn inverts_condition(oracle: &str) -> bool {
    matches!(oracle, "cset" | "csetm" | "cinc" | "cinv" | "cneg")
}

/// Intentional, documented decoder choice: prefetches (`PRFM`, `PRFUM`, FEAT_RPRFM `RPRFM`) have no architectural effect and
/// ounce decodes them as `Nop`, and the SVE `PRFB`/`PRFH`/`PRFW`/`PRFD` too. Counted separately as
/// `INTENTIONAL_HINT_NOP` in the report, never as a pass.
pub fn intentional_hint_nop(ounce_base: &str, oracle: &str) -> bool {
    ounce_base == "nop" && matches!(oracle, "prfm" | "prfum" | "rprfm" | "prfb" | "prfh" | "prfw" | "prfd")
}

/// Intentional decoder choice: `BTI` and the barriers `DMB`, `DSB` and `ISB` change no state on this
/// single-core emulator, and `CHKFEAT` is a hint that leaves `X16` alone without the features it asks about,
/// so ounce decodes them as `Nop`. Counted as `INTENTIONAL_SYSTEM_NOP`, never as a pass.
pub fn intentional_system_nop(oracle: &str) -> bool {
    matches!(oracle, "bti" | "chkfeat" | "dmb" | "dsb" | "isb")
}
