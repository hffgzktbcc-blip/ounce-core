//! Tier A (accept/reject) and Tier B (field parity) comparison of one A64 word.

use crate::{aliases, asm};
use exarmo_aarch64::{DecodeError, Offset, Operand, decode_word};
use ounce_core::decode_oracle_hook::{Instruction, decode};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bucket {
    BothOk,
    BothUndef,
    /// Never fails this tool; CI caps the count per mnemonic (scripts/check_decode_gaps.py).
    OracleOkOunceUndef,
    /// Hard fail.
    OunceOkOracleUndef,
    /// Oracle flags the word architecturally UNPREDICTABLE: excluded from both failure and coverage.
    ExcludedUnpredictable,
    /// The ounce decoder panicked: hard fail.
    OuncePanic,
}

impl Bucket {
    pub fn name(self) -> &'static str {
        match self {
            Bucket::BothOk => "BOTH_OK",
            Bucket::BothUndef => "BOTH_UNDEF",
            Bucket::OracleOkOunceUndef => "ORACLE_OK_OUNCE_UNDEF",
            Bucket::OunceOkOracleUndef => "OUNCE_OK_ORACLE_UNDEF",
            Bucket::ExcludedUnpredictable => "EXCLUDED_ORACLE_UNPREDICTABLE",
            Bucket::OuncePanic => "OUNCE_PANIC",
        }
    }
}

pub enum Tier {
    NotApplicable,
    /// Variant not modelled by Tier B (named). Counted, never treated as a pass.
    Unchecked(String),
    Pass,
    /// Prefetch decoded as `Nop` on purpose (see `aliases::intentional_hint_nop`).
    IntentionalHintNop,
    /// BTI or a barrier decoded as `Nop` on purpose (see `aliases::intentional_system_nop`).
    IntentionalSystemNop,
    Fail(Vec<String>),
}

pub struct Outcome {
    pub bucket: Bucket,
    pub tier: Tier,
    pub ounce_text: String,
    pub oracle_text: String,
    pub oracle_mnemonic: Option<String>,
    pub ounce_variant: String,
}

impl Outcome {
    pub fn is_failure(&self) -> bool {
        matches!(self.bucket, Bucket::OunceOkOracleUndef | Bucket::OuncePanic) || matches!(self.tier, Tier::Fail(_))
    }
}

type Modifier = Option<(String, Option<u32>)>;

/// What the oracle says about a word it decodes.
struct O {
    mnem: String,
    regs: Vec<String>,
    /// Modifier (kind, amount) on the last register operand.
    reg_mod: Modifier,
    imm: Option<(i64, Modifier)>,
    /// Every immediate operand, in order.
    imms: Vec<i64>,
    label: Option<i64>,
    cond: Option<String>,
    /// Memory operand: (base register, immediate offset, writeback `none`/`pre`/`post`).
    mem: Option<(String, i64, String)>,
    /// Named system operation (DC/IC/AT/TLBI), e.g. `cvac` or `ivau`.
    sys_op: Option<String>,
    writes_flags: bool,
    /// The whole assembly text, register names normalised: what `asm::spellings` is compared with.
    text: String,
}

/// `mnemonic operands` with one space and x29 / x30 spelled as registers.
fn norm_text(asm: &str) -> String {
    let asm = asm.replace('\t', " ");
    let mut out = String::with_capacity(asm.len());
    let mut word = String::new();
    for c in asm.chars().chain(['\0']) {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            out.push_str(match word.as_str() {
                "fp" => "x29",
                "lr" => "x30",
                w => w,
            });
            word.clear();
            if c != '\0' {
                out.push(c);
            }
        }
    }
    out
}

fn norm_cond(s: &str) -> String {
    match s.to_lowercase().as_str() {
        "hs" => "cs".into(),
        "lo" => "cc".into(),
        o => o.to_string(),
    }
}

fn invert_cond(c: &str) -> String {
    let pairs = [
        ("eq", "ne"),
        ("cs", "cc"),
        ("mi", "pl"),
        ("vs", "vc"),
        ("hi", "ls"),
        ("ge", "lt"),
        ("gt", "le"),
        ("al", "nv"),
    ];
    for (a, b) in pairs {
        if c == a {
            return b.into();
        }
        if c == b {
            return a.into();
        }
    }
    c.into()
}

/// The oracle prints x29 / x30 under their ABI names.
fn norm_name(n: String) -> String {
    match n.to_lowercase().as_str() {
        "fp" => "x29".into(),
        "lr" => "x30".into(),
        o => o.to_string(),
    }
}

fn oracle_info(i: &exarmo_aarch64::Instruction) -> O {
    let mut o = O {
        mnem: i.mnemonic().name().to_lowercase(),
        regs: vec![],
        reg_mod: None,
        imm: None,
        imms: vec![],
        label: None,
        cond: None,
        mem: None,
        sys_op: None,
        writes_flags: !i.flags().writes.is_empty(),
        text: norm_text(&i.at(0).to_string()),
    };
    for op in i.operands().as_slice() {
        match op {
            Operand::Reg(r) => {
                o.regs.push(norm_name(r.reg.to_string()));
                o.reg_mod = r.modifier.map(|m| (format!("{:?}", m.kind).to_lowercase(), m.amount));
            }
            Operand::Imm { value, modifier } => {
                o.imms.push(*value);
                if o.imm.is_none() {
                    o.imm = Some((
                        *value,
                        modifier.map(|m| (format!("{:?}", m.kind).to_lowercase(), m.amount)),
                    ));
                }
            }
            Operand::Label { offset, .. } => o.label = Some(*offset),
            Operand::Mem(m) => {
                let off = match m.offset {
                    Offset::None => 0,
                    Offset::Imm { value, .. } => value,
                    _ => i64::MIN,
                };
                o.mem = Some((
                    norm_name(m.base.to_string()),
                    off,
                    format!("{:?}", m.writeback).to_lowercase(),
                ));
            }
            Operand::Cond(c) => o.cond = Some(norm_cond(&format!("{c:?}"))),
            Operand::SysOp(s) => o.sys_op = Some(s.def().name.to_string()),
            _ => {}
        }
    }
    o
}

fn r(n: u8, is64: bool, sp: bool) -> String {
    match (n, sp, is64) {
        (31, true, true) => "sp".into(),
        (31, true, false) => "wsp".into(),
        (31, false, true) => "xzr".into(),
        (31, false, false) => "wzr".into(),
        (n, _, true) => format!("x{n}"),
        (n, _, false) => format!("w{n}"),
    }
}

fn is_zr(s: &str) -> bool {
    s == "xzr" || s == "wzr"
}

/// The oracle operands must be a subsequence of the ounce operands (assembly order); each ounce register
/// the oracle's alias dropped must be a zero register.
fn regs_match(o: &O, expect: &[String]) -> Result<(), String> {
    let mut oi = 0;
    for e in expect {
        if oi < o.regs.len() && &o.regs[oi] == e {
            oi += 1;
        } else if !is_zr(e) {
            return Err(format!("registers: ounce={expect:?} oracle={:?}", o.regs));
        }
    }
    if oi == o.regs.len() {
        Ok(())
    } else {
        Err(format!("registers: ounce={expect:?} oracle={:?}", o.regs))
    }
}

fn mask(v: u64, is64: bool) -> u64 {
    if is64 { v } else { v & 0xffff_ffff }
}

fn shifted_imm(o: &O, is64: bool) -> Option<u64> {
    o.imm.as_ref().map(|(v, m)| {
        let sh = m.as_ref().and_then(|(_, a)| *a).unwrap_or(0);
        mask((*v as u64) << sh, is64)
    })
}

fn flags_match(sets: bool, o: &O, out: &mut Vec<String>) {
    if sets != o.writes_flags {
        out.push(format!("flags: ounce_sets={sets} oracle_writes={}", o.writes_flags));
    }
}

/// Shift / extend operand parity. `ext_opt` is `Some(option)` for the extended-register form.
fn modifier_match(o: &O, shift: &str, amount: u8, ext_opt: Option<u8>, is64: bool, out: &mut Vec<String>) {
    let (kind, amt) = match &o.reg_mod {
        Some((k, a)) => (k.as_str(), a.unwrap_or(0)),
        None => ("", 0),
    };
    match ext_opt {
        None => {
            let (ek, ea) = if o.reg_mod.is_none() { ("lsl", 0) } else { (kind, amt) };
            if !(ek == shift && ea == amount as u32) {
                out.push(format!("shift: ounce={shift} #{amount} oracle={ek} #{ea}"));
            }
        }
        Some(opt) => {
            const N: [&str; 8] = ["uxtb", "uxth", "uxtw", "uxtx", "sxtb", "sxth", "sxtw", "sxtx"];
            let name = N[(opt & 7) as usize];
            let default = (opt == 3 && is64) || (opt == 2 && !is64);
            let ok = if o.reg_mod.is_none() {
                amount == 0 && default
            } else {
                (kind == name || (kind == "lsl" && default)) && amt == amount as u32
            };
            if !ok {
                out.push(format!("extend: ounce={name} #{amount} oracle={kind} #{amt}"));
            }
        }
    }
}

fn dbg_lower<T: std::fmt::Debug>(t: &T) -> String {
    format!("{t:?}").to_lowercase()
}

fn mem_match(o: &O, base: &str, offset: i64, writeback: bool, post: bool, out: &mut Vec<String>) {
    let wb = match (writeback, post) {
        (false, _) => "none",
        (true, true) => "post",
        (true, false) => "pre",
    };
    let want = (base.to_string(), offset, wb.to_string());
    if o.mem.as_ref() != Some(&want) {
        out.push(format!("memory: ounce={want:?} oracle={:?}", o.mem));
    }
}

fn label_match(offset: i64, o: &O, out: &mut Vec<String>) {
    if o.label != Some(offset) {
        out.push(format!("immediate: ounce_offset={offset} oracle={:?}", o.label));
    }
}

/// EL0 DC/IC cache operations (SYS op1=3, CRn=7): (CRm, op2) -> (oracle mnemonic, oracle operation).
/// The oracle names all of them; ounce-core decodes the non-MTE ones as `Nop` (or `DcZva` for DC
/// ZVA) and the ten that require FEAT_MTE as `Undefined`, because this CPU does not implement MTE.
fn el0_cache_op(word: u32) -> Option<(&'static str, &'static str)> {
    if (word & 0xFFFF_F000) != 0xD50B_7000 {
        return None;
    }
    Some(match ((word >> 8) & 0xF, (word >> 5) & 0x7) {
        (4, 1) => ("dc", "zva"),
        (4, 3) => ("dc", "gva"),
        (4, 4) => ("dc", "gzva"),
        (5, 1) => ("ic", "ivau"),
        (10, 1) => ("dc", "cvac"),
        (10, 3) => ("dc", "cgvac"),
        (10, 5) => ("dc", "cgdvac"),
        (11, 1) => ("dc", "cvau"),
        (12, 1) => ("dc", "cvap"),
        (12, 3) => ("dc", "cgvap"),
        (12, 5) => ("dc", "cgdvap"),
        (13, 1) => ("dc", "cvadp"),
        (13, 3) => ("dc", "cgvadp"),
        (13, 5) => ("dc", "cgdvadp"),
        (14, 1) => ("dc", "civac"),
        (14, 3) => ("dc", "cigvac"),
        (14, 5) => ("dc", "cigdvac"),
        _ => return None,
    })
}

/// The ten EL0 DC operations that require FEAT_MTE, which ounce-core does not implement:
/// (CRm, op2) -> (oracle mnemonic, oracle operation). They are UNDEFINED in ounce-core, so a
/// `Nop` decode of one is a regression, not a passing cache op (DC GZVA would also zero memory).
fn mte_dc_op(word: u32) -> Option<(&'static str, &'static str)> {
    match el0_cache_op(word)? {
        op @ (("dc", "gva")
        | ("dc", "gzva")
        | ("dc", "cgvac")
        | ("dc", "cgdvac")
        | ("dc", "cgvap")
        | ("dc", "cgdvap")
        | ("dc", "cgvadp")
        | ("dc", "cgdvadp")
        | ("dc", "cigvac")
        | ("dc", "cigdvac")) => Some(op),
        _ => None,
    }
}

/// `None` when the variant is not compared; otherwise the list of mismatches (empty = pass).
fn check(inst: &Instruction, o: &O, word: u32) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let fam = |b: &str, out: &mut Vec<String>| {
        if !aliases::accepts(b, &o.mnem) {
            out.push(format!("mnemonic: ounce={b} oracle={}", o.mnem));
        }
    };
    let push = |res: Result<(), String>, out: &mut Vec<String>| {
        if let Err(e) = res {
            out.push(e);
        }
    };
    match *inst {
        Instruction::AddSubImm {
            rd,
            rn,
            imm,
            is_sub,
            set_flags,
            is_64,
        } => {
            let base = format!(
                "{}{}",
                if is_sub { "sub" } else { "add" },
                if set_flags { "s" } else { "" }
            );
            fam(&base, &mut out);
            push(regs_match(o, &[r(rd, is_64, !set_flags), r(rn, is_64, true)]), &mut out);
            let oi = shifted_imm(o, is_64);
            if oi.unwrap_or(0) != mask(imm, is_64) {
                out.push(format!("immediate: ounce=0x{imm:x} oracle={oi:?}"));
            }
            flags_match(set_flags, o, &mut out);
        }
        Instruction::AddSubReg {
            rd,
            rn,
            rm,
            shift_type,
            shift_amount,
            is_extended,
            extend_option,
            is_sub,
            set_flags,
            is_64,
        } => {
            let base = format!(
                "{}{}",
                if is_sub { "sub" } else { "add" },
                if set_flags { "s" } else { "" }
            );
            fam(&base, &mut out);
            let regs = if is_extended {
                let rm64 = is_64 && extend_option & 3 == 3;
                [r(rd, is_64, !set_flags), r(rn, is_64, true), r(rm, rm64, false)]
            } else {
                [r(rd, is_64, false), r(rn, is_64, false), r(rm, is_64, false)]
            };
            push(regs_match(o, &regs), &mut out);
            let st = dbg_lower(&shift_type);
            modifier_match(
                o,
                &st,
                shift_amount,
                is_extended.then_some(extend_option),
                is_64,
                &mut out,
            );
            flags_match(set_flags, o, &mut out);
        }
        Instruction::LogicalReg {
            rd,
            rn,
            rm,
            shift_type,
            shift_amount,
            invert_rm,
            op,
            set_flags,
            is_64,
        } => {
            let n = dbg_lower(&op);
            let base = match (n.as_str(), invert_rm) {
                ("and", false) => "and",
                ("and", true) => "bic",
                ("orr", false) => "orr",
                ("orr", true) => "orn",
                ("eor", false) => "eor",
                ("eor", true) => "eon",
                ("ands", false) => "ands",
                ("ands", true) => "bics",
                _ => return None,
            };
            fam(base, &mut out);
            push(
                regs_match(o, &[r(rd, is_64, false), r(rn, is_64, false), r(rm, is_64, false)]),
                &mut out,
            );
            modifier_match(o, &dbg_lower(&shift_type), shift_amount, None, is_64, &mut out);
            flags_match(set_flags, o, &mut out);
        }
        Instruction::LogicalImm {
            rd,
            rn,
            imm,
            op,
            set_flags,
            is_64,
        } => {
            fam(&dbg_lower(&op), &mut out);
            push(
                regs_match(o, &[r(rd, is_64, !set_flags), r(rn, is_64, false)]),
                &mut out,
            );
            let oi = o.imm.as_ref().map(|(v, _)| mask(*v as u64, is_64));
            if oi != Some(mask(imm, is_64)) {
                out.push(format!("immediate: ounce=0x{:x} oracle={oi:?}", mask(imm, is_64)));
            }
            flags_match(set_flags, o, &mut out);
        }
        Instruction::MoveWide {
            rd,
            imm,
            shift,
            op,
            is_64,
        } => {
            let base = dbg_lower(&op);
            fam(&base, &mut out);
            push(regs_match(o, &[r(rd, is_64, false)]), &mut out);
            let raw = (imm as u64) << shift;
            let expect = if base == "movn" && o.mnem == "mov" { !raw } else { raw };
            let oi = shifted_imm(o, is_64);
            if oi != Some(mask(expect, is_64)) {
                out.push(format!("immediate: ounce=0x{:x} oracle={oi:?}", mask(expect, is_64)));
            }
            flags_match(false, o, &mut out);
        }
        Instruction::CondSelect {
            rd,
            rn,
            rm,
            cond,
            op,
            is_64,
        } => {
            let base = ["csel", "csinc", "csinv", "csneg"].get(op as usize).copied()?;
            fam(base, &mut out);
            let regs: Vec<String> = match o.mnem.as_str() {
                "cset" | "csetm" => vec![r(rd, is_64, false), r(31, is_64, false), r(31, is_64, false)],
                "cinc" | "cinv" | "cneg" => {
                    if rn != rm {
                        out.push(format!(
                            "registers: alias {} needs rn==rm, ounce rn={rn} rm={rm}",
                            o.mnem
                        ));
                    }
                    vec![r(rd, is_64, false), r(rn, is_64, false)]
                }
                _ => vec![r(rd, is_64, false), r(rn, is_64, false), r(rm, is_64, false)],
            };
            push(regs_match(o, &regs), &mut out);
            let c = norm_cond(&format!("{cond:?}"));
            let c = if aliases::inverts_condition(&o.mnem) {
                invert_cond(&c)
            } else {
                c
            };
            if o.cond.as_deref() != Some(c.as_str()) {
                out.push(format!("condition: ounce={c} oracle={:?}", o.cond));
            }
            flags_match(false, o, &mut out);
        }
        Instruction::BranchImm { offset, link } => {
            fam(if link { "bl" } else { "b" }, &mut out);
            label_match(offset, o, &mut out);
        }
        Instruction::BranchCond { offset, cond } => {
            let c = norm_cond(&format!("{cond:?}"));
            // The oracle may spell the mnemonic `b.eq` or `b` plus a condition operand; accept either spelling.
            if let Some(suffix) = o.mnem.strip_prefix("b.") {
                if norm_cond(suffix) != c {
                    out.push(format!("condition: ounce={c} oracle={}", o.mnem));
                }
            } else {
                if o.mnem != "b" {
                    out.push(format!("mnemonic: ounce=b.cond oracle={}", o.mnem));
                }
                if o.cond.as_deref() != Some(c.as_str()) {
                    out.push(format!("condition: ounce={c} oracle={:?}", o.cond));
                }
            }
            label_match(offset, o, &mut out);
        }
        Instruction::BranchReg { rn, op } => {
            let base = dbg_lower(&op);
            fam(&base, &mut out);
            push(regs_match(o, &[r(rn, true, false)]), &mut out);
        }
        Instruction::CompareBranch {
            rt,
            offset,
            is_cbnz,
            is_64,
        } => {
            fam(if is_cbnz { "cbnz" } else { "cbz" }, &mut out);
            push(regs_match(o, &[r(rt, is_64, false)]), &mut out);
            label_match(offset, o, &mut out);
        }
        Instruction::TestBranch {
            rt,
            bit,
            offset,
            is_tbnz,
        } => {
            fam(if is_tbnz { "tbnz" } else { "tbz" }, &mut out);
            push(regs_match(o, &[r(rt, bit >= 32, false)]), &mut out);
            let ob = o.imm.as_ref().map(|(v, _)| *v);
            if ob != Some(bit as i64) {
                out.push(format!("immediate: ounce_bit={bit} oracle={ob:?}"));
            }
            label_match(offset, o, &mut out);
        }
        Instruction::Adr { rd, imm, is_page } => {
            fam(if is_page { "adrp" } else { "adr" }, &mut out);
            push(regs_match(o, &[r(rd, true, false)]), &mut out);
            if o.label != Some(imm) {
                out.push(format!("immediate: ounce={imm} oracle={:?}", o.label));
            }
        }
        Instruction::LoadStoreImm {
            rt,
            rn,
            offset,
            size_bytes,
            is_load,
            is_signed,
            is_64_target,
            writeback,
            post_index,
        } => {
            let suffix = match (is_signed, size_bytes) {
                (false, 1) => "b",
                (false, 2) => "h",
                (false, 4 | 8) => "",
                (true, 1) => "sb",
                (true, 2) => "sh",
                (true, 4) => "sw",
                _ => {
                    return Some(vec![format!(
                        "mnemonic: ounce has no form for signed={is_signed} size={size_bytes}"
                    )]);
                }
            };
            fam(&format!("{}{suffix}", if is_load { "ldr" } else { "str" }), &mut out);
            push(regs_match(o, &[r(rt, is_64_target, false)]), &mut out);
            mem_match(o, &r(rn, true, true), offset, writeback, post_index, &mut out);
        }
        Instruction::LoadStorePair {
            rt1,
            rt2,
            rn,
            offset,
            is_load,
            is_64,
            signed_word,
            writeback,
            post_index,
        } => {
            let base = match (signed_word, is_load) {
                (true, _) => "ldpsw",
                (false, true) => "ldp",
                (false, false) => "stp",
            };
            fam(base, &mut out);
            let wide = is_64 || signed_word;
            push(regs_match(o, &[r(rt1, wide, false), r(rt2, wide, false)]), &mut out);
            mem_match(o, &r(rn, true, true), offset, writeback, post_index, &mut out);
        }
        Instruction::Bitfield {
            rd,
            rn,
            immr,
            imms,
            opc,
            is_64,
        } => {
            let base = ["sbfm", "bfm", "ubfm"].get(opc as usize).copied()?;
            fam(base, &mut out);
            let w: i64 = if is_64 { 64 } else { 32 };
            let (ir, is) = (immr as i64, imms as i64);
            // SXTB / SXTH / SXTW read a W source even for the 64-bit form.
            let rn_wide = is_64 && !matches!(o.mnem.as_str(), "sxtb" | "sxth" | "sxtw");
            push(regs_match(o, &[r(rd, is_64, false), r(rn, rn_wide, false)]), &mut out);
            // (expected immediates, structural condition the alias relies on)
            let expect: Option<(Vec<i64>, bool)> = match o.mnem.as_str() {
                "sbfm" | "ubfm" | "bfm" => Some((vec![ir, is], true)),
                "asr" | "lsr" => Some((vec![ir], is == w - 1)),
                "lsl" => Some((vec![(w - ir) % w], is != w - 1 && is + 1 == ir)),
                "sxtb" | "uxtb" => Some((vec![], ir == 0 && is == 7)),
                "sxth" | "uxth" => Some((vec![], ir == 0 && is == 15)),
                "sxtw" => Some((vec![], ir == 0 && is == 31)),
                "sbfx" | "ubfx" | "bfxil" => Some((vec![ir, is - ir + 1], is >= ir)),
                "sbfiz" | "ubfiz" | "bfi" | "bfc" => Some((vec![(w - ir) % w, is + 1], is < ir)),
                _ => None,
            };
            if let Some((imms, structural)) = expect
                && (!structural || o.imms != imms)
            {
                out.push(format!(
                    "immediate: ounce immr={ir} imms={is} expects {imms:?} (alias ok={structural}) oracle={:?}",
                    o.imms
                ));
            }
            flags_match(false, o, &mut out);
        }
        Instruction::Nop => {
            if matches!(o.mnem.as_str(), "dc" | "ic") {
                let found = o.sys_op.as_deref().unwrap_or("?");
                match el0_cache_op(word) {
                    Some(("dc", "zva")) => out.push(format!(
                        "mnemonic: ounce=nop oracle={} {found} (DC ZVA must decode as DcZva)",
                        o.mnem
                    )),
                    Some((mnem, op)) if mte_dc_op(word).is_some() => out.push(format!(
                        "mnemonic: ounce=nop oracle={} {found} (no FEAT_MTE: {mnem} {op} must be Undefined)",
                        o.mnem
                    )),
                    Some((mnem, op)) if o.mnem == mnem && o.sys_op.as_deref() == Some(op) => {
                        push(regs_match(o, &[r((word & 0x1F) as u8, true, false)]), &mut out);
                        flags_match(false, o, &mut out);
                    }
                    Some((mnem, op)) => out.push(format!(
                        "mnemonic: ounce=nop (word is {mnem} {op}) oracle={} {found}",
                        o.mnem
                    )),
                    None => out.push(format!(
                        "mnemonic: ounce=nop oracle={} {found} (not an allocated EL0 cache op)",
                        o.mnem
                    )),
                }
            } else {
                fam("nop", &mut out);
            }
        }
        Instruction::DcZva { rt } => {
            let found = o.sys_op.as_deref().unwrap_or("?");
            if el0_cache_op(word) != Some(("dc", "zva")) {
                out.push(format!(
                    "mnemonic: ounce=dczva oracle={} {found} (word is not DC ZVA)",
                    o.mnem
                ));
            } else if o.mnem != "dc" || o.sys_op.as_deref() != Some("zva") {
                out.push(format!("mnemonic: ounce=dczva oracle={} {found}", o.mnem));
            }
            push(regs_match(o, &[r(rt, true, false)]), &mut out);
            flags_match(false, o, &mut out);
        }
        Instruction::Svc { imm } => {
            fam("svc", &mut out);
            let oi = o.imm.as_ref().map(|(v, _)| *v);
            if oi != Some(imm as i64) {
                out.push(format!("immediate: ounce={imm} oracle={oi:?}"));
            }
        }
        _ => {
            let want = asm::spellings(inst)?;
            if !want.contains(&o.text) {
                out.push(format!("assembly: ounce={want:?} oracle={:?}", o.text));
            }
        }
    }
    Some(out)
}

fn variant_name(inst: &Instruction) -> String {
    let d = format!("{inst:?}");
    d.split([' ', '{', '(']).next().unwrap_or("").to_string()
}

/// What the ounce-core decoder alone says about a word: (accepted, variant name).
/// "Accepted" means anything other than `Unimplemented` or `Undefined`. A decoder panic counts as
/// not accepted with the variant name `<panic>`. Used by the LLVM comparison dump.
pub fn ounce_verdict(word: u32) -> (bool, String) {
    match std::panic::catch_unwind(|| decode(word)) {
        Ok(inst) => (
            !matches!(inst, Instruction::Unimplemented { .. } | Instruction::Undefined { .. }),
            variant_name(&inst),
        ),
        Err(_) => (false, "<panic>".into()),
    }
}

enum Or {
    Ok(Box<O>, String),
    Hint(String),
    Undef(String),
    Unpredictable(String),
}

pub fn run(word: u32) -> Outcome {
    let inst = match std::panic::catch_unwind(|| decode(word)) {
        Ok(i) => i,
        Err(_) => {
            return Outcome {
                bucket: Bucket::OuncePanic,
                tier: Tier::NotApplicable,
                ounce_text: "<panic>".into(),
                oracle_text: String::new(),
                oracle_mnemonic: None,
                ounce_variant: "<panic>".into(),
            };
        }
    };
    let ounce_ok = !matches!(inst, Instruction::Unimplemented { .. } | Instruction::Undefined { .. });
    let variant = variant_name(&inst);
    let oracle = match decode_word(word) {
        Ok(i) if i.unpredictable() => Or::Unpredictable(i.at(0).to_string()),
        Ok(i) => Or::Ok(Box::new(oracle_info(&i)), i.at(0).to_string()),
        Err(DecodeError::Unpredictable) => Or::Unpredictable("unpredictable".into()),
        Err(e @ (DecodeError::NOP | DecodeError::ReservedHint)) => Or::Hint(e.to_string()),
        Err(e) => Or::Undef(e.to_string()),
    };
    let ounce_text = format!("{inst:?}");
    let mk = |bucket, tier, oracle_text: String, m: Option<String>| Outcome {
        bucket,
        tier,
        ounce_text: ounce_text.clone(),
        oracle_text,
        oracle_mnemonic: m,
        ounce_variant: variant.clone(),
    };
    match oracle {
        Or::Unpredictable(t) => mk(Bucket::ExcludedUnpredictable, Tier::NotApplicable, t, None),
        Or::Undef(t) if ounce_ok => mk(Bucket::OunceOkOracleUndef, Tier::NotApplicable, t, None),
        Or::Undef(t) => mk(Bucket::BothUndef, Tier::NotApplicable, t, None),
        Or::Hint(t) if !ounce_ok => mk(
            Bucket::OracleOkOunceUndef,
            Tier::NotApplicable,
            t,
            Some("nop(hint)".into()),
        ),
        Or::Ok(o, t) if !ounce_ok => mk(Bucket::OracleOkOunceUndef, Tier::NotApplicable, t, Some(o.mnem)),
        Or::Hint(t) => {
            // Architectural NOP / reserved hint: ounce must also treat it as a NOP.
            let o = O {
                mnem: "nop".into(),
                regs: vec![],
                reg_mod: None,
                imm: None,
                imms: vec![],
                label: None,
                cond: None,
                mem: None,
                sys_op: None,
                writes_flags: false,
                text: "nop".into(),
            };
            let tier = tier_of(&inst, &o, &variant, word);
            mk(Bucket::BothOk, tier, t, Some("nop".into()))
        }
        Or::Ok(o, t) => {
            let tier = tier_of(&inst, &o, &variant, word);
            mk(Bucket::BothOk, tier, t, Some(o.mnem.clone()))
        }
    }
}

fn tier_of(inst: &Instruction, o: &O, variant: &str, word: u32) -> Tier {
    if matches!(inst, Instruction::Nop) && aliases::intentional_hint_nop("nop", &o.mnem) {
        return Tier::IntentionalHintNop;
    }
    if matches!(inst, Instruction::Nop) && aliases::intentional_system_nop(&o.mnem) {
        return Tier::IntentionalSystemNop;
    }
    match check(inst, o, word) {
        None => Tier::Unchecked(variant.to_string()),
        Some(v) if v.is_empty() => Tier::Pass,
        Some(v) => Tier::Fail(v),
    }
}

#[cfg(test)]
mod tests {
    use super::{Bucket, Tier, oracle_info, ounce_verdict, run};

    #[test]
    fn verdict_accepts_nop_and_add_rejects_all_ones_and_zero() {
        assert_eq!(ounce_verdict(0xd503_201f), (true, "Nop".to_string()));
        assert!(ounce_verdict(0x8b02_0020).0, "add x0, x1, x2");
        assert!(!ounce_verdict(0xffff_ffff).0, "all ones is unallocated");
        assert!(!ounce_verdict(0x0000_0000).0, "udf #0 raises SIGILL");
    }

    #[test]
    fn cache_op_tier_b_checks_word_operation_and_register() {
        use super::{O, check};
        use ounce_core::decode_oracle_hook::Instruction;

        let oracle = |mnem: &str, op: &str, reg: &str| O {
            mnem: mnem.into(),
            regs: vec![reg.into()],
            reg_mod: None,
            imm: None,
            imms: vec![],
            label: None,
            cond: None,
            mem: None,
            sys_op: Some(op.into()),
            writes_flags: false,
            text: String::new(),
        };
        let cvac = 0xD50B_7A20 | 9; // dc cvac, x9
        let reasons = check(&Instruction::Nop, &oracle("dc", "cvac", "x9"), cvac).unwrap();
        assert!(reasons.is_empty(), "{reasons:?}");
        // A different allocated word (crm 12 op2 1 is DC CVAP) claimed as cvac must fail.
        let cvap = 0xD50B_7C20 | 9;
        assert!(
            !check(&Instruction::Nop, &oracle("dc", "cvac", "x9"), cvap)
                .unwrap()
                .is_empty()
        );
        // Wrong operation name, family or register must fail.
        assert!(
            !check(&Instruction::Nop, &oracle("dc", "cvap", "x9"), cvac)
                .unwrap()
                .is_empty()
        );
        assert!(
            !check(&Instruction::Nop, &oracle("ic", "cvac", "x9"), cvac)
                .unwrap()
                .is_empty()
        );
        assert!(
            !check(&Instruction::Nop, &oracle("dc", "cvac", "x8"), cvac)
                .unwrap()
                .is_empty()
        );
        // An unallocated (CRm, op2) word must never pass Tier B as a cache op.
        let unalloc = 0xD50B_7C40 | 9;
        assert!(
            !check(&Instruction::Nop, &oracle("dc", "cvac", "x9"), unalloc)
                .unwrap()
                .is_empty()
        );
        // DC ZVA must decode as DcZva, with its register checked; plain Nop is a mismatch.
        let zva = 0xD50B_7420 | 9; // dc zva, x9
        assert!(
            !check(&Instruction::Nop, &oracle("dc", "zva", "x9"), zva)
                .unwrap()
                .is_empty()
        );
        assert!(
            check(&Instruction::DcZva { rt: 9 }, &oracle("dc", "zva", "x9"), zva)
                .unwrap()
                .is_empty()
        );
        assert!(
            !check(&Instruction::DcZva { rt: 9 }, &oracle("dc", "zva", "x8"), zva)
                .unwrap()
                .is_empty()
        );
        assert!(
            !check(&Instruction::DcZva { rt: 9 }, &oracle("dc", "cvac", "x9"), zva)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn allocated_el0_dc_ic_cache_ops_pass_tier_b() {
        // The EL0 DC/IC cache operations this CPU implements: (CRm, op2, oracle mnemonic,
        // oracle operation name, ounce variant).
        let ops: &[(u32, u32, &str, &str, &str)] = &[
            (4, 1, "dc", "zva", "DcZva"),
            (5, 1, "ic", "ivau", "Nop"),
            (10, 1, "dc", "cvac", "Nop"),
            (11, 1, "dc", "cvau", "Nop"),
            (12, 1, "dc", "cvap", "Nop"),
            (13, 1, "dc", "cvadp", "Nop"),
            (14, 1, "dc", "civac", "Nop"),
        ];
        for &(crm, op2, mnem, op, variant) in ops {
            let word = 0xD50B_7000 | (crm << 8) | (op2 << 5) | 5; // Xt = x5
            let o = run(word);
            assert_eq!(
                o.bucket,
                Bucket::BothOk,
                "0x{word:08x}: ounce={}, oracle={}",
                o.ounce_text,
                o.oracle_text
            );
            assert_eq!(
                o.oracle_mnemonic.as_deref(),
                Some(mnem),
                "0x{word:08x}: oracle={}",
                o.oracle_text
            );
            assert!(
                o.ounce_text.contains(variant),
                "0x{word:08x}: ounce={} lacks {variant}",
                o.ounce_text
            );
            assert!(
                matches!(o.tier, Tier::Pass),
                "0x{word:08x}: expected Tier B pass for {mnem} {op}, oracle={}",
                o.oracle_text
            );
        }
        // The ten FEAT_MTE operations: the oracle names them, ounce-core rejects them because
        // this CPU does not implement MTE. That difference is classified as
        // ORACLE_OK_OUNCE_UNDEF (tier n/a), never as a passing cache NOP.
        let mte: &[(u32, u32, &str, &str)] = &[
            (4, 3, "dc", "gva"),
            (4, 4, "dc", "gzva"),
            (10, 3, "dc", "cgvac"),
            (10, 5, "dc", "cgdvac"),
            (12, 3, "dc", "cgvap"),
            (12, 5, "dc", "cgdvap"),
            (13, 3, "dc", "cgvadp"),
            (13, 5, "dc", "cgdvadp"),
            (14, 3, "dc", "cigvac"),
            (14, 5, "dc", "cigdvac"),
        ];
        for &(crm, op2, mnem, op) in mte {
            let word = 0xD50B_7000 | (crm << 8) | (op2 << 5) | 5; // Xt = x5
            let o = run(word);
            assert_eq!(
                o.bucket,
                Bucket::OracleOkOunceUndef,
                "0x{word:08x}: ounce={}, oracle={}",
                o.ounce_text,
                o.oracle_text
            );
            assert_eq!(
                o.oracle_mnemonic.as_deref(),
                Some(mnem),
                "0x{word:08x}: oracle={}",
                o.oracle_text
            );
            assert!(
                o.ounce_text.contains("Undefined"),
                "0x{word:08x}: ounce={} is not Undefined",
                o.ounce_text
            );
            assert!(
                matches!(o.tier, Tier::NotApplicable),
                "0x{word:08x}: {mnem} {op} has no Tier B verdict"
            );
        }
    }

    #[test]
    fn mte_dc_op_decoded_as_nop_is_a_tier_b_mismatch() {
        use super::{O, check};
        use ounce_core::decode_oracle_hook::Instruction;
        for (crm, op2, mnem, op) in [
            (4u32, 3u32, "dc", "gva"),
            (4, 4, "dc", "gzva"),
            (13, 3, "dc", "cgvadp"),
            (13, 5, "dc", "cgdvadp"),
        ] {
            let word = 0xD50B_7000 | (crm << 8) | (op2 << 5) | 5;
            let o = O {
                mnem: mnem.into(),
                regs: vec!["x5".into()],
                reg_mod: None,
                imm: None,
                imms: vec![],
                label: None,
                cond: None,
                mem: None,
                sys_op: Some(op.into()),
                writes_flags: false,
                text: String::new(),
            };
            let reasons = check(&Instruction::Nop, &o, word).unwrap();
            assert!(
                reasons.iter().any(|r| r.contains("no FEAT_MTE")),
                "0x{word:08x}: {mnem} {op} as Nop was not flagged: {reasons:?}"
            );
        }
    }

    /// Words the 15 Dec audit found the random 100k sweeps had never sampled, one per encoding
    /// family a wholesale class rejection would silently lose. Each expectation comes from the Arm
    /// ARM encoding, not from the current decoder output, so a regression fails here
    /// deterministically instead of waiting for the random sweep to land on the word again.
    #[test]
    fn targeted_words_the_random_sweeps_missed() {
        // (word, expected bucket, oracle mnemonic, fragments the ounce-core decode must contain)
        let cases: &[(u32, Bucket, Option<&str>, &[&str])] = &[
            // Data-processing (1 source): sf=1, opcode=000101 -> CLS <Xd>, <Xn>.
            (0xdac0_1420, Bucket::BothOk, Some("cls"), &["Cls", "is_64: true"]),
            // Logical (shifted register): sf=1, opc=00, shift=ROR, imm6=3 -> ORR <Xd>, <Xn>, <Xm>, ROR #3.
            (0xaac2_0c20, Bucket::BothOk, Some("orr"), &["Ror"]),
            // Add/subtract (immediate): sf=0, op=1, S=1, imm12=1 -> SUBS <Wd>, <Wn>, #1.
            (
                0x7100_0420,
                Bucket::BothOk,
                Some("subs"),
                &["is_sub: true", "set_flags: true", "is_64: false"],
            ),
            // Add/subtract (shifted register) with shift=ROR: reserved by the Arm ARM, undefined.
            (0x8bc2_0020, Bucket::BothUndef, None, &["Undefined"]),
        ];
        for &(word, bucket, mnemonic, ounce_fragments) in cases {
            let o = run(word);
            assert_eq!(
                o.bucket, bucket,
                "0x{word:08x}: ounce={}, oracle={}",
                o.ounce_text, o.oracle_text
            );
            assert!(
                !o.is_failure(),
                "0x{word:08x} is a failure: ounce={}, oracle={}",
                o.ounce_text,
                o.oracle_text
            );
            assert_eq!(
                o.oracle_mnemonic.as_deref(),
                mnemonic,
                "0x{word:08x}: oracle={}",
                o.oracle_text
            );
            for fragment in ounce_fragments {
                assert!(
                    o.ounce_text.contains(fragment),
                    "0x{word:08x}: ounce decode {:?} lacks {fragment:?}",
                    o.ounce_text
                );
            }
        }
    }

    /// Each pair is a word and a neighbour differing in one operand. The word's own decode must match
    /// the oracle's text, and the neighbour's decode checked against that text must not.
    #[test]
    fn text_compared_variants_reject_a_wrong_operand() {
        use super::tier_of;
        use exarmo_aarch64::decode_word;
        use ounce_core::decode_oracle_hook::decode;

        let cases: &[(u32, u32, &str)] = &[
            (0x1e62_2820, 0x1e63_2820, "fadd d0, d1, d2: rm"),
            (0x1e62_2820, 0x1e22_2820, "fadd d0, d1, d2: size"),
            (0x1e62_2030, 0x1e62_2020, "fcmpe d1, d2: signalling"),
            (0x9e78_0020, 0x9e70_0020, "fcvtzs x0, d1: rounding"),
            (0x9e78_0020, 0x9e79_0020, "fcvtzs x0, d1: signedness"),
            (0x1e62_4020, 0x1e63_c020, "fcvt s0, d1: destination size"),
            (0x1f42_0c20, 0x1f42_8c20, "fmadd d0, d1, d2, d3: o0"),
            (0x1e6e_1000, 0x1e6f_1000, "fmov d0, #1.0: immediate"),
            (0x4f07_f600, 0x6f07_f600, "fmov v0.4s, #-1.0: element size"),
            (0xfd40_0420, 0xfd40_0820, "ldr d0, [x1, #8]: offset"),
            (0xad41_0440, 0xad41_0840, "ldp q0, q1, [x2, #32]: second register"),
            (0x4ea2_8420, 0x0ea2_8420, "add v0.4s, v1.4s, v2.4s: Q"),
            (0xdac1_0020, 0xdac1_0420, "pacia x0, x1: key"),
            (0xd53b_d040, 0xd53b_d060, "mrs x0, tpidr_el0: register number"),
            (0x9bc2_7c20, 0x9b42_7c20, "umulh x0, x1, x2: signedness"),
            (0x0420_e3e0, 0x0421_e3e0, "cntb x0: multiplier"),
            (0x65a2_0020, 0x65a2_0420, "fmla z0.s, p0/m, z1.s, z2.s: predicate"),
        ];
        for &(word, wrong, what) in cases {
            let oracle = oracle_info(&decode_word(word).unwrap_or_else(|e| panic!("{what}: {e}")));
            let verdict = |w: u32| tier_of(&decode(w), &oracle, "?", word);
            assert!(
                matches!(verdict(word), Tier::Pass),
                "{what}: 0x{word:08x} does not pass"
            );
            assert!(
                matches!(verdict(wrong), Tier::Fail(_)),
                "{what}: the decode of 0x{wrong:08x} is not a mismatch"
            );
        }
    }

    #[test]
    fn only_bti_and_barriers_go_in_the_system_nop_bucket() {
        use super::tier_of;
        use exarmo_aarch64::decode_word;
        use ounce_core::decode_oracle_hook::Instruction;

        for (word, what) in [
            (0xd503_245f, "bti c"),
            (0xd503_3bbf, "dmb ish"),
            (0xd503_3b9f, "dsb ish"),
            (0xd503_3fdf, "isb"),
        ] {
            assert!(matches!(run(word).tier, Tier::IntentionalSystemNop), "{what}");
            // The bucket needs ounce to say Nop: any other decode of the word is compared as usual.
            let oracle = oracle_info(&decode_word(word).unwrap());
            let other = tier_of(&Instruction::Clrex, &oracle, "Clrex", word);
            assert!(matches!(other, Tier::Fail(_)), "{what} decoded as CLREX");
        }
        // ounce gives Nop, but the oracle names neither BTI nor a barrier.
        for (word, what) in [(0xd503_203f, "yield"), (0xd503_251f, "chkfeat x16")] {
            assert!(matches!(run(word).tier, Tier::Fail(_)), "{what}");
        }
    }
}
