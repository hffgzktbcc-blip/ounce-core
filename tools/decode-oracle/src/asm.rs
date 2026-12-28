//! Tier B for the variants with no field-by-field arm in `check`: the assembly text of an ounce-core
//! decode, built from its decoded fields alone, must equal the oracle's text for the same word.
//!
//! Every operand of the oracle's text is therefore compared. More than one spelling is listed only
//! where ounce-core does not record the bit that tells them apart (memory ordering, `LDUR` against
//! `LDR`, the HINT form of a pointer-authentication instruction) or where one immediate has several
//! assembly forms. `None` means the variant is not compared and is counted UNCHECKED.

use exarmo_aarch64::SysReg;
use ounce_core::decode_oracle_hook::Instruction;

/// Spelled when the decoded fields have no assembly form at all; never equals oracle text.
const NO_FORM: &str = "<no assembly form for these fields>";

fn no_form() -> Vec<String> {
    vec![NO_FORM.into()]
}

fn ins(mnemonic: impl AsRef<str>, operands: &[String]) -> String {
    if operands.is_empty() {
        mnemonic.as_ref().into()
    } else {
        format!("{} {}", mnemonic.as_ref(), operands.join(", "))
    }
}

fn one(mnemonic: impl AsRef<str>, operands: &[String]) -> Vec<String> {
    vec![ins(mnemonic, operands)]
}

fn name<T: std::fmt::Debug>(t: T) -> String {
    format!("{t:?}").to_lowercase()
}

/// General register; 31 is the zero register.
fn gp(n: u8, is64: bool) -> String {
    match (n, is64) {
        (31, true) => "xzr".into(),
        (31, false) => "wzr".into(),
        (n, true) => format!("x{n}"),
        (n, false) => format!("w{n}"),
    }
}

/// 64-bit general register; 31 is the stack pointer.
fn xsp(n: u8) -> String {
    if n == 31 { "sp".into() } else { format!("x{n}") }
}

fn imm(v: i64) -> String {
    if v < 0 {
        format!("#-0x{:x}", v.unsigned_abs())
    } else {
        format!("#0x{v:x}")
    }
}

fn uimm(v: u64) -> String {
    format!("#0x{v:x}")
}

fn letter(bits: u32) -> &'static str {
    match bits {
        8 => "b",
        16 => "h",
        32 => "s",
        64 => "d",
        128 => "q",
        _ => "?",
    }
}

/// Scalar SIMD&FP register of `bits` bits.
fn sc(n: u8, bits: u32) -> String {
    format!("{}{n}", letter(bits))
}

/// `Vn.<lanes><size>`.
fn va(n: u8, lanes: u32, bits: u32) -> String {
    format!("v{n}.{lanes}{}", letter(bits))
}

/// Vector register filling 128 (`q`) or 64 bits with `bits`-wide lanes.
fn vv(n: u8, bits: u32, q: bool) -> String {
    va(n, if q { 128 } else { 64 } / bits.max(1), bits)
}

/// `Vn.<size>[index]`.
fn elem(n: u8, bits: u32, index: u8) -> String {
    format!("v{n}.{}[{index}]", letter(bits))
}

/// `{Vt.<T>, Vt+1.<T>, ..}`: consecutive registers, wrapping at 32.
fn vlist(first: u8, count: u8, suffix: &str) -> String {
    let regs: Vec<String> = (0..count).map(|i| format!("v{}.{suffix}", (first + i) % 32)).collect();
    format!("{{{}}}", regs.join(", "))
}

/// The `2` of the upper-half forms.
fn hi(q: bool) -> &'static str {
    if q { "2" } else { "" }
}

fn size_suffix(size_bytes: u8) -> &'static str {
    match size_bytes {
        1 => "b",
        2 => "h",
        _ => "",
    }
}

/// `[base]`, `[base, #off]`, `[base, #off]!` or `[base], #off`.
fn address(rn: u8, offset: i64, writeback: bool, post: bool) -> String {
    let base = xsp(rn);
    match (writeback, post) {
        (true, true) => format!("[{base}], {}", imm(offset)),
        (true, false) => format!("[{base}, {}]!", imm(offset)),
        (false, _) if offset == 0 => format!("[{base}]"),
        (false, _) => format!("[{base}, {}]", imm(offset)),
    }
}

/// Register-offset address. A zero `shift` on a byte access leaves the S bit unrecorded, so the
/// form with `#0x0` and the form without are both listed.
fn register_addresses(rn: u8, rm: u8, option: u8, shift: u8, size_bytes: u8) -> Vec<String> {
    let base = xsp(rn);
    let (index, ext) = match option {
        2 => (gp(rm, false), "uxtw"),
        3 => (gp(rm, true), "lsl"),
        6 => (gp(rm, false), "sxtw"),
        7 => (gp(rm, true), "sxtx"),
        _ => return no_form(),
    };
    if shift != 0 {
        return vec![format!("[{base}, {index}, {ext} #0x{shift:x}]")];
    }
    let mut v = vec![if option == 3 {
        format!("[{base}, {index}]")
    } else {
        format!("[{base}, {index}, {ext}]")
    }];
    if size_bytes == 1 {
        v.push(format!("[{base}, {index}, {ext} #0x0]"));
    }
    v
}

/// An access that does not sign-extend names an X register exactly when it moves 8 bytes; the
/// mnemonic alone does not tell 4 bytes from 8.
fn width_agrees(size_bytes: u8, is_signed: bool, is_64_target: bool) -> bool {
    is_signed || is_64_target == (size_bytes == 8)
}

/// The `LDR`/`LDUR` spellings of a plain base-plus-offset access of `size` bytes.
fn scaled_or_unscaled(load: bool, offset: i64, size: i64) -> Vec<&'static str> {
    let mut m = vec![];
    if offset >= 0 && offset % size == 0 && offset / size < 4096 {
        m.push(if load { "ldr" } else { "str" });
    }
    if (-256..=255).contains(&offset) {
        m.push(if load { "ldur" } else { "stur" });
    }
    if m.is_empty() {
        m.push(NO_FORM);
    }
    m
}

/// Element `value` of `bits` bits repeated across 64 bits.
fn replicate(value: u64, bits: u32) -> u64 {
    (0..64 / bits).fold(0, |acc, i| acc | (value << (i * bits)))
}

/// The element of `bits` bits that `pattern` repeats, if it does.
fn element_of(pattern: u64, bits: u32) -> Option<u64> {
    let v = if bits == 64 {
        pattern
    } else {
        pattern & ((1 << bits) - 1)
    };
    (replicate(v, bits) == pattern).then_some(v)
}

/// IEEE bits of the given width as a value.
fn float_value(bits_value: u64, bits: u32) -> f64 {
    match bits {
        64 => f64::from_bits(bits_value),
        32 => f64::from(f32::from_bits(bits_value as u32)),
        _ => {
            let (sign, exp, frac) = (bits_value >> 15, (bits_value >> 10) & 31, bits_value & 0x3ff);
            let mag = match exp {
                0 => frac as f64 * 2f64.powi(-24),
                31 => f64::NAN,
                e => (1.0 + frac as f64 / 1024.0) * 2f64.powi(e as i32 - 15),
            };
            if sign == 1 { -mag } else { mag }
        }
    }
}

/// Whether `v` is one of the 8-bit floating-point immediates: `±(16..31)/16 * 2^(-3..4)`.
fn is_fp8(v: f64) -> bool {
    (-3..=4).any(|e| (16..32).any(|m| v.abs() == f64::from(m) / 16.0 * 2f64.powi(e)))
}

/// Every `MOVI`/`MVNI`/`FMOV`/`ORR`/`BIC` (vector, immediate) spelling of a 64-bit lane pattern.
fn mod_imm(rd: u8, pattern: u64, op: &str, q: bool) -> Vec<String> {
    let mut out = vec![];
    // `<mnemonic> Vd.<T>, #imm8{, lsl|msl #n}` for 16- and 32-bit lanes.
    let mut shifted = |mnemonic: &str, value: u64, msl: bool| {
        for bits in [16u32, 32] {
            let Some(e) = element_of(value, bits) else { continue };
            let dst = vv(rd, bits, q);
            for s in (0..bits).step_by(8) {
                if e & !(0xffu64 << s) == 0 {
                    let mut ops = vec![dst.clone(), uimm(e >> s)];
                    if s != 0 {
                        ops.push(format!("lsl #0x{s:x}"));
                    }
                    out.push(ins(mnemonic, &ops));
                }
            }
            if msl && bits == 32 {
                for s in [8u32, 16] {
                    let ones = (1u64 << s) - 1;
                    if e & ones == ones && (e >> s) <= 0xff {
                        out.push(ins(mnemonic, &[dst.clone(), uimm(e >> s), format!("msl #0x{s:x}")]));
                    }
                }
            }
        }
    };
    match op {
        "orr" | "bic" => shifted(op, pattern, false),
        _ => {
            shifted("movi", pattern, true);
            shifted("mvni", !pattern, true);
            if let Some(e) = element_of(pattern, 8) {
                out.push(ins("movi", &[vv(rd, 8, q), uimm(e)]));
            }
            if pattern.to_le_bytes().iter().all(|&b| b == 0 || b == 0xff) {
                let dst = if q { va(rd, 2, 64) } else { sc(rd, 64) };
                out.push(ins("movi", &[dst, uimm(pattern)]));
            }
            // `FMOV Sd, #imm` / `FMOV Hd, #imm` are decoded here too: one lane, the rest zero.
            for bits in [16u32, 32] {
                if !q && pattern >> bits == 0 && is_fp8(float_value(pattern, bits)) {
                    out.push(ins(
                        "fmov",
                        &[sc(rd, bits), format!("#{:?}", float_value(pattern, bits))],
                    ));
                }
            }
            for bits in [16u32, 32, 64] {
                let Some(e) = element_of(pattern, bits) else { continue };
                let v = float_value(e, bits);
                // There is no 1D form of the vector FMOV; with Q = 0 that word is the scalar FMOV.
                if is_fp8(v) {
                    let dst = if bits == 64 && !q { sc(rd, 64) } else { vv(rd, bits, q) };
                    out.push(ins("fmov", &[dst, format!("#{v:?}")]));
                }
            }
        }
    }
    if out.is_empty() { no_form() } else { out }
}

fn fp_round(op: u8) -> Option<&'static str> {
    ["frintn", "frintp", "frintm", "frintz", "frinta", "", "frintx", "frinti"]
        .get(op as usize)
        .copied()
        .filter(|m| !m.is_empty())
}

/// `FCVT*`/`SCVTF`/`UCVTF` between a general register and a scalar of `fbits_` bits.
fn int_conv(rd: u8, rn: u8, opcode: u8, rmode: u8, is_64: bool, bits: u32) -> Vec<String> {
    let round = ["n", "p", "m", "z"][(rmode & 3) as usize];
    let (m, to_int) = match (opcode, rmode) {
        (0, _) => (format!("fcvt{round}s"), true),
        (1, _) => (format!("fcvt{round}u"), true),
        (2, 0) => ("scvtf".into(), false),
        (3, 0) => ("ucvtf".into(), false),
        (4, 0) => ("fcvtas".into(), true),
        (5, 0) => ("fcvtau".into(), true),
        _ => return no_form(),
    };
    if to_int {
        one(m, &[gp(rd, is_64), sc(rn, bits)])
    } else {
        one(m, &[sc(rd, bits), gp(rn, is_64)])
    }
}

fn fixed_conv(rd: u8, rn: u8, opcode: u8, fbits: u8, is_64: bool, bits: u32) -> Vec<String> {
    let f = uimm(fbits.into());
    match opcode {
        0 => one("fcvtzs", &[gp(rd, is_64), sc(rn, bits), f]),
        1 => one("fcvtzu", &[gp(rd, is_64), sc(rn, bits), f]),
        2 => one("scvtf", &[sc(rd, bits), gp(rn, is_64), f]),
        3 => one("ucvtf", &[sc(rd, bits), gp(rn, is_64), f]),
        _ => no_form(),
    }
}

/// Mnemonic of a two-register misc op, and whether it writes `#0x0` as a third operand.
fn simd_op2(op: String) -> (String, bool) {
    match op.strip_suffix('0') {
        Some(cmp) => (cmp.to_string(), true),
        None if op == "not" => ("mvn".into(), false),
        None => (op, false),
    }
}

/// The same for the FP compares with zero, which write `#0.0`.
fn fp_op2(op: String) -> (String, bool) {
    match op.strip_suffix('0') {
        Some(cmp) => (cmp.to_string(), true),
        None => (op, false),
    }
}

fn with_zero(mut ops: Vec<String>, zero: bool, text: &str) -> Vec<String> {
    if zero {
        ops.push(text.into());
    }
    ops
}

/// The register of a lower-cased `PacModifier`: `reg(n)`, or `None` for `zero`.
fn modifier_register(modifier: &str) -> Option<u8> {
    modifier.strip_prefix("reg(")?.strip_suffix(')')?.parse().ok()
}

pub fn spellings(inst: &Instruction) -> Option<Vec<String>> {
    use Instruction as I;
    Some(match *inst {
        I::LoadLiteral {
            rt,
            offset,
            size_bytes,
            is_signed,
            simd,
        } => {
            let (m, reg) = match (simd, is_signed, size_bytes) {
                (true, false, 4 | 8 | 16) => ("ldr", sc(rt, u32::from(size_bytes) * 8)),
                (false, true, 4) => ("ldrsw", gp(rt, true)),
                (false, false, 4) => ("ldr", gp(rt, false)),
                (false, false, 8) => ("ldr", gp(rt, true)),
                _ => return Some(no_form()),
            };
            one(m, &[reg, format!("0x{:x}", offset as u64)])
        }
        I::LoadStoreReg {
            rt,
            rn,
            rm,
            option,
            shift,
            size_bytes,
            is_load,
            is_signed,
            is_64_target,
        } => {
            if !width_agrees(size_bytes, is_signed, is_64_target) {
                return Some(no_form());
            }
            let m = format!(
                "{}{}{}",
                if is_load { "ldr" } else { "str" },
                if is_signed { "s" } else { "" },
                match size_bytes {
                    4 if is_signed => "w",
                    n => size_suffix(n),
                }
            );
            register_addresses(rn, rm, option, shift, size_bytes)
                .into_iter()
                .map(|a| ins(&m, &[gp(rt, is_64_target), a]))
                .collect()
        }
        I::SimdLoadStoreReg {
            rt,
            rn,
            rm,
            option,
            shift,
            size_bytes,
            is_load,
        } => register_addresses(rn, rm, option, shift, size_bytes)
            .into_iter()
            .map(|a| {
                ins(
                    if is_load { "ldr" } else { "str" },
                    &[sc(rt, u32::from(size_bytes) * 8), a],
                )
            })
            .collect(),
        I::FpLoadStoreImm {
            rt,
            rn,
            offset,
            is_load,
            is_double,
        } => one(
            if is_load { "ldr" } else { "str" },
            &[
                sc(rt, if is_double { 64 } else { 32 }),
                address(rn, offset, false, false),
            ],
        ),
        I::SimdLoadStoreQ {
            rt,
            rn,
            offset,
            is_load,
        } => scaled_or_unscaled(is_load, offset, 16)
            .into_iter()
            .map(|m| ins(m, &[sc(rt, 128), address(rn, offset, false, false)]))
            .collect(),
        I::SimdLoadStore {
            rt,
            rn,
            offset,
            size_bytes,
            is_load,
            writeback,
            post_index,
        } => {
            let ms = if writeback {
                vec![if is_load { "ldr" } else { "str" }]
            } else {
                scaled_or_unscaled(is_load, offset, size_bytes.into())
            };
            ms.into_iter()
                .map(|m| {
                    ins(
                        m,
                        &[
                            sc(rt, u32::from(size_bytes) * 8),
                            address(rn, offset, writeback, post_index),
                        ],
                    )
                })
                .collect()
        }
        I::SimdLoadStorePair {
            rt1,
            rt2,
            rn,
            offset,
            size_bytes,
            is_load,
            writeback,
            post_index,
        } => {
            let bits = u32::from(size_bytes) * 8;
            let ops = [sc(rt1, bits), sc(rt2, bits), address(rn, offset, writeback, post_index)];
            let mut v = vec![ins(if is_load { "ldp" } else { "stp" }, &ops)];
            if !writeback {
                v.push(ins(if is_load { "ldnp" } else { "stnp" }, &ops));
            }
            v
        }
        // LD1/ST1 multiple: the element size does not change the bytes moved and is not recorded.
        I::SimdLoadStoreMulti {
            rt,
            rn,
            rm,
            regs,
            q,
            is_load,
            post_index,
        } => [8u32, 16, 32, 64]
            .into_iter()
            .map(|bits| {
                let lanes = if q { 128 } else { 64 } / bits;
                let mut ops = vec![
                    vlist(rt, regs, &format!("{lanes}{}", letter(bits))),
                    format!("[{}]", xsp(rn)),
                ];
                if post_index {
                    ops.push(if rm == 31 {
                        uimm(u64::from(regs) * if q { 16 } else { 8 })
                    } else {
                        gp(rm, true)
                    });
                }
                ins(if is_load { "ld1" } else { "st1" }, &ops)
            })
            .collect(),
        I::SimdLoadStoreStruct {
            rt,
            rn,
            rm,
            selem,
            esize,
            q,
            is_load,
            post_index,
        } => {
            let bits = u32::from(esize);
            let lanes = if q { 128 } else { 64 } / bits.max(1);
            let mut ops = vec![
                vlist(rt, selem, &format!("{lanes}{}", letter(bits))),
                format!("[{}]", xsp(rn)),
            ];
            if post_index {
                ops.push(if rm == 31 {
                    uimm(u64::from(selem) * if q { 16 } else { 8 })
                } else {
                    gp(rm, true)
                });
            }
            one(format!("{}{selem}", if is_load { "ld" } else { "st" }), &ops)
        }
        I::SimdLoadStoreSingle {
            rt,
            rn,
            rm,
            esize,
            index,
            replicate,
            q,
            is_load,
            post_index,
            nregs,
        } => {
            let bits = u32::from(esize);
            let list = if replicate {
                let lanes = if q { 128 } else { 64 } / bits.max(1);
                vlist(rt, nregs, &format!("{lanes}{}", letter(bits)))
            } else {
                format!("{}[{index}]", vlist(rt, nregs, letter(bits)))
            };
            let mut ops = vec![list, format!("[{}]", xsp(rn))];
            if post_index {
                ops.push(if rm == 31 {
                    uimm(u64::from(nregs) * u64::from(esize) / 8)
                } else {
                    gp(rm, true)
                });
            }
            let m = format!(
                "{}{nregs}{}",
                if is_load { "ld" } else { "st" },
                if replicate { "r" } else { "" }
            );
            if replicate && !is_load { no_form() } else { one(m, &ops) }
        }
        I::Pauth { rd, op, key, modifier } => {
            let (op, key, modifier) = (name(op), name(key), name(modifier));
            let reg = modifier_register(&modifier);
            let x = gp(rd, true);
            if op == "strip" {
                let data = key.starts_with('d');
                let mut v = one(if data { "xpacd" } else { "xpaci" }, std::slice::from_ref(&x));
                if rd == 30 && !data {
                    v.push("xpaclri".into());
                }
                return Some(v);
            }
            let stem = format!("{}{}", if op == "sign" { "pac" } else { "aut" }, &key[..1]);
            let k = &key[1..];
            let mut v = match reg {
                Some(n) => one(format!("{stem}{k}"), &[x, xsp(n)]),
                None => one(format!("{stem}z{k}"), &[x]),
            };
            if key.starts_with('i') {
                match (rd, reg) {
                    (30, Some(31)) => v.push(format!("{stem}{k}sp")),
                    (30, None) => v.push(format!("{stem}{k}z")),
                    (17, Some(16)) => v.push(format!("{stem}{k}1716")),
                    _ => {}
                }
            }
            v
        }
        I::Pacga { rd, rn, rm } => one("pacga", &[gp(rd, true), gp(rn, true), xsp(rm)]),
        I::BranchRegAuth { rn, op, key, modifier } => {
            let (op, key, modifier) = (name(op), name(key), name(modifier));
            let k = &key[1..];
            let reg = modifier_register(&modifier);
            match (op.as_str(), reg) {
                ("ret", Some(31)) if rn == 30 => one(format!("reta{k}"), &[]),
                ("br" | "blr", Some(n)) => one(format!("{op}a{k}"), &[gp(rn, true), xsp(n)]),
                ("br" | "blr", None) => one(format!("{op}a{k}z"), &[gp(rn, true)]),
                _ => no_form(),
            }
        }
        I::LoadAuth {
            rt,
            rn,
            offset,
            key,
            writeback,
        } => {
            // The offset is optional in `LDRAA`/`LDRAB`, so a zero one is left out before `!` too.
            let a = if writeback && offset == 0 {
                format!("[{}]!", xsp(rn))
            } else {
                address(rn, offset, writeback, false)
            };
            one(format!("ldra{}", &name(key)[1..]), &[gp(rt, true), a])
        }
        I::SystemReg { rt, sysreg, is_read } => {
            // op0 is 2 or 3; ounce-core keeps its low bit on top of op1:CRn:CRm:op2.
            let enc = 0x8000 | sysreg;
            let reg = if is_read { SysReg::read(enc) } else { SysReg::write(enc) };
            let sys = reg.name().map(str::to_lowercase).unwrap_or_else(|| {
                format!(
                    "s{}_{}_c{}_c{}_{}",
                    reg.op0(),
                    reg.op1(),
                    reg.crn(),
                    reg.crm(),
                    reg.op2()
                )
            });
            if sysreg > 0x7fff {
                no_form()
            } else if is_read {
                one("mrs", &[gp(rt, true), sys])
            } else {
                one("msr", &[sys, gp(rt, true)])
            }
        }
        I::Brk { imm: v } => one("brk", &[uimm(v.into())]),
        // CLREX takes an optional immediate (default 15, not written) that has no effect and is not recorded.
        I::Clrex => std::iter::once("clrex".to_string())
            .chain((0..15u64).map(|n| ins("clrex", &[uimm(n)])))
            .collect(),
        I::Cfinv => vec!["cfinv".into()],
        I::Xaflag => vec!["xaflag".into()],
        I::Axflag => vec!["axflag".into()],
        I::Setf { rn, is_16 } => one(if is_16 { "setf16" } else { "setf8" }, &[gp(rn, false)]),
        I::Rmif { rn, shift, mask } => one("rmif", &[gp(rn, true), uimm(shift.into()), uimm(mask.into())]),

        I::FpData1 { rd, rn, op, esize } => {
            let e = u32::from(esize);
            let (m, to) = match op {
                0 => ("fmov", e),
                1 => ("fabs", e),
                2 => ("fneg", e),
                3 => ("fsqrt", e),
                4 if e != 32 => ("fcvt", 32),
                5 if e != 64 => ("fcvt", 64),
                7 if e != 16 => ("fcvt", 16),
                _ => return Some(no_form()),
            };
            one(m, &[sc(rd, to), sc(rn, e)])
        }
        I::FpData2 { rd, rn, rm, op, esize } => {
            let e = esize.into();
            one(name(op), &[sc(rd, e), sc(rn, e), sc(rm, e)])
        }
        I::FpData3 {
            rd,
            rn,
            rm,
            ra,
            o1,
            o0,
            esize,
        } => {
            let e = esize.into();
            let m = match (o1, o0) {
                (false, false) => "fmadd",
                (false, true) => "fmsub",
                (true, false) => "fnmadd",
                (true, true) => "fnmsub",
            };
            one(m, &[sc(rd, e), sc(rn, e), sc(rm, e), sc(ra, e)])
        }
        I::FpRound { rd, rn, op, is_double } => {
            let e = if is_double { 64 } else { 32 };
            match fp_round(op) {
                Some(m) => one(m, &[sc(rd, e), sc(rn, e)]),
                None => no_form(),
            }
        }
        I::FpRoundHalf { rd, rn, op } => match fp_round(op) {
            Some(m) => one(m, &[sc(rd, 16), sc(rn, 16)]),
            None => no_form(),
        },
        I::FpIntConv {
            rd,
            rn,
            opcode,
            rmode,
            is_64,
            is_double,
        } => int_conv(rd, rn, opcode, rmode, is_64, if is_double { 64 } else { 32 }),
        I::FpIntConvHalf {
            rd,
            rn,
            opcode,
            rmode,
            is_64,
        } => int_conv(rd, rn, opcode, rmode, is_64, 16),
        I::FpFixedConv {
            rd,
            rn,
            opcode,
            fbits,
            is_64,
            is_double,
        } => fixed_conv(rd, rn, opcode, fbits, is_64, if is_double { 64 } else { 32 }),
        I::FpFixedConvHalf {
            rd,
            rn,
            opcode,
            fbits,
            is_64,
        } => fixed_conv(rd, rn, opcode, fbits, is_64, 16),
        I::Fjcvtzs { rd, rn } => one("fjcvtzs", &[gp(rd, false), sc(rn, 64)]),
        I::FpCondSelect {
            rd,
            rn,
            rm,
            cond,
            esize,
        } => {
            let e = esize.into();
            one("fcsel", &[sc(rd, e), sc(rn, e), sc(rm, e), name(cond)])
        }
        I::FpCompare {
            rn,
            rm,
            is_zero,
            esize,
            signalling,
        } => {
            let e = esize.into();
            let m = if signalling { "fcmpe" } else { "fcmp" };
            // The zero form ignores Rm, so no register is compared for it.
            let second = if is_zero { "#0.0".into() } else { sc(rm, e) };
            one(m, &[sc(rn, e), second])
        }
        I::FpCondCompare {
            rn,
            rm,
            nzcv,
            cond,
            esize,
            signalling,
        } => {
            let e = esize.into();
            let m = if signalling { "fccmpe" } else { "fccmp" };
            one(m, &[sc(rn, e), sc(rm, e), uimm(nzcv.into()), name(cond)])
        }
        I::FpMovGen { rd, rn, to_fp, is_64 } => {
            let e = if is_64 { 64 } else { 32 };
            if to_fp {
                one("fmov", &[sc(rd, e), gp(rn, is_64)])
            } else {
                one("fmov", &[gp(rd, is_64), sc(rn, e)])
            }
        }
        I::FpMovTopHalf { rd, rn, to_fp } => {
            if to_fp {
                one("fmov", &[elem(rd, 64, 1), gp(rn, true)])
            } else {
                one("fmov", &[gp(rd, true), elem(rn, 64, 1)])
            }
        }
        I::FpMovGenHalf { rd, rn, to_fp, is_64 } => {
            if to_fp {
                one("fmov", &[sc(rd, 16), gp(rn, is_64)])
            } else {
                one("fmov", &[gp(rd, is_64), sc(rn, 16)])
            }
        }
        I::Bfcvt { rd, rn } => one("bfcvt", &[sc(rd, 16), sc(rn, 32)]),
        I::Bfcvtn { rd, rn, q } => one(format!("bfcvtn{}", hi(q)), &[vv(rd, 16, q), va(rn, 4, 32)]),
        I::Bfmlal { rd, rn, rm, top, index } => {
            let m = if top { "bfmlalt" } else { "bfmlalb" };
            let third = index.map_or_else(|| va(rm, 8, 16), |i| elem(rm, 16, i));
            one(m, &[va(rd, 4, 32), va(rn, 8, 16), third])
        }
        I::Bfdot { rd, rn, rm, q, index } => {
            let third = index.map_or_else(|| vv(rm, 16, q), |i| format!("v{rm}.2h[{i}]"));
            one("bfdot", &[vv(rd, 32, q), vv(rn, 16, q), third])
        }
        I::Bfmmla { rd, rn, rm } => one("bfmmla", &[va(rd, 4, 32), va(rn, 8, 16), va(rm, 8, 16)]),
        I::SimdMmla {
            rd,
            rn,
            rm,
            n_signed,
            m_signed,
        } => {
            let m = match (n_signed, m_signed) {
                (true, true) => "smmla",
                (false, false) => "ummla",
                (false, true) => "usmmla",
                (true, false) => return Some(no_form()),
            };
            one(m, &[va(rd, 4, 32), va(rn, 16, 8), va(rm, 16, 8)])
        }
        I::FpAbd { rd, rn, rm, esize } => {
            let e = esize.into();
            one("fabd", &[sc(rd, e), sc(rn, e), sc(rm, e)])
        }
        I::FpMulx { rd, rn, rm, is_double } => {
            let e = if is_double { 64 } else { 32 };
            one("fmulx", &[sc(rd, e), sc(rn, e), sc(rm, e)])
        }
        I::FpScalarThreeSame { rd, rn, rm, op, esize } => {
            let e = esize.into();
            one(name(op), &[sc(rd, e), sc(rn, e), sc(rm, e)])
        }
        I::FpScalarTwoMisc { rd, rn, op, esize } => {
            let e = esize.into();
            let (m, zero) = fp_op2(name(op));
            one(m, &with_zero(vec![sc(rd, e), sc(rn, e)], zero, "#0.0"))
        }
        I::FpHalfMinMax { rd, rn, rm, op } => one(name(op), &[sc(rd, 16), sc(rn, 16), sc(rm, 16)]),
        I::SimdVec2D { rd, rn, rm, op } => one(name(op), &[va(rd, 2, 64), va(rn, 2, 64), va(rm, 2, 64)]),
        I::SimdVec4S { rd, rn, rm, op } => one(name(op), &[va(rd, 4, 32), va(rn, 4, 32), va(rm, 4, 32)]),
        I::SimdFpThreeSame {
            rd,
            rn,
            rm,
            op,
            double,
            q,
        } => {
            let m = name(op);
            let e = if double { 64 } else { 32 };
            // FMLAL/FMLSL read half as many bits of each source, in 16-bit lanes.
            let widening = m.starts_with("fmlal") || m.starts_with("fmlsl");
            let source = |n: u8| {
                if widening {
                    va(n, if q { 4 } else { 2 }, 16)
                } else {
                    vv(n, e, q)
                }
            };
            one(&m, &[vv(rd, e, q), source(rn), source(rm)])
        }
        I::SimdFpThreeSameHalf { rd, rn, rm, op, q } => one(name(op), &[vv(rd, 16, q), vv(rn, 16, q), vv(rm, 16, q)]),
        I::SimdFpTwoMisc {
            rd,
            rn,
            op,
            double,
            q,
            scalar,
        } => {
            let (m, zero) = fp_op2(name(op));
            let e: u32 = if double { 64 } else { 32 };
            match m.as_str() {
                "fcvtxn" if scalar && double => one(m, &[sc(rd, 32), sc(rn, 64)]),
                _ if scalar => no_form(),
                "fcvtl" => one(format!("fcvtl{}", hi(q)), &[va(rd, 128 / e, e), vv(rn, e / 2, q)]),
                "fcvtn" | "fcvtxn" => one(format!("{m}{}", hi(q)), &[vv(rd, e / 2, q), va(rn, 128 / e, e)]),
                _ => one(m, &with_zero(vec![vv(rd, e, q), vv(rn, e, q)], zero, "#0.0")),
            }
        }
        I::SimdFpTwoMiscHalf { rd, rn, op, q } => {
            let (m, zero) = fp_op2(name(op));
            one(m, &with_zero(vec![vv(rd, 16, q), vv(rn, 16, q)], zero, "#0.0"))
        }
        I::SimdScalarTwoMisc { rd, rn, op, esize } => {
            let e = esize.into();
            let (m, zero) = simd_op2(name(op));
            one(m, &with_zero(vec![sc(rd, e), sc(rn, e)], zero, "#0x0"))
        }
        I::SimdTwoMisc { rd, rn, op, esize, q } => {
            let e = esize.into();
            let (m, zero) = simd_op2(name(op));
            one(m, &with_zero(vec![vv(rd, e, q), vv(rn, e, q)], zero, "#0x0"))
        }
        I::SimdFixedConv {
            rd,
            rn,
            op,
            esize,
            fbits,
            q,
        } => {
            let e = esize.into();
            one(name(op), &[vv(rd, e, q), vv(rn, e, q), uimm(fbits.into())])
        }
        I::ScalarFixedConv {
            rd,
            rn,
            op,
            esize,
            fbits,
        } => {
            let e = esize.into();
            one(name(op), &[sc(rd, e), sc(rn, e), uimm(fbits.into())])
        }
        I::SimdFpReduce {
            rd,
            rn,
            op,
            esize,
            lanes,
        } => {
            let (e, m) = (u32::from(esize), name(op));
            let m = match (m.as_str(), lanes) {
                ("faddp", 2) => m,
                ("fmax" | "fmin" | "fmaxnm" | "fminnm", 2) => format!("{m}p"),
                ("fmax" | "fmin" | "fmaxnm" | "fminnm", 4 | 8) => format!("{m}v"),
                _ => return Some(no_form()),
            };
            one(m, &[sc(rd, e), va(rn, lanes.into(), e)])
        }
        I::SimdByElement {
            rd,
            rn,
            rm,
            index,
            op,
            esize,
            q,
            scalar,
        } => {
            let e = u32::from(esize);
            let op = name(op);
            // `op3(mla)`, `long(mlal, true)`, `satlong(sqdmlal)` or `dot { n_signed: .., m_signed: .. }`.
            if let Some(m) = op.strip_prefix("op3(").and_then(|s| s.strip_suffix(')')) {
                let src = |n: u8| if scalar { sc(n, e) } else { vv(n, e, q) };
                one(m, &[src(rd), src(rn), elem(rm, e, index)])
            } else if scalar && !op.starts_with("satlong(") {
                no_form()
            } else if let Some(s) = op.strip_prefix("long(").and_then(|s| s.strip_suffix(')')) {
                let (m, signed) = s.split_once(", ")?;
                let sign = if signed == "true" { "s" } else { "u" };
                one(
                    format!("{sign}{m}{}", hi(q)),
                    &[va(rd, 64 / e, 2 * e), vv(rn, e, q), elem(rm, e, index)],
                )
            } else if let Some(m) = op.strip_prefix("satlong(").and_then(|s| s.strip_suffix(')')) {
                if scalar {
                    one(m, &[sc(rd, 2 * e), sc(rn, e), elem(rm, e, index)])
                } else {
                    one(
                        format!("{m}{}", hi(q)),
                        &[va(rd, 64 / e, 2 * e), vv(rn, e, q), elem(rm, e, index)],
                    )
                }
            } else {
                let m = match (op.contains("n_signed: true"), op.contains("m_signed: true")) {
                    (true, true) => "sdot",
                    (false, false) => "udot",
                    (false, true) => "usdot",
                    (true, false) => "sudot",
                };
                let third = if index == 0xff {
                    vv(rm, 8, q)
                } else {
                    format!("v{rm}.4b[{index}]")
                };
                one(m, &[vv(rd, 32, q), vv(rn, 8, q), third])
            }
        }
        I::SimdFpByElement {
            rd,
            rn,
            rm,
            index,
            op,
            esize,
            q,
            scalar,
        } => {
            let e = u32::from(esize);
            let m = name(op);
            if m.starts_with("fmlal") || m.starts_with("fmlsl") {
                if scalar {
                    return Some(no_form());
                }
                one(
                    m,
                    &[vv(rd, 32, q), va(rn, if q { 4 } else { 2 }, 16), elem(rm, 16, index)],
                )
            } else {
                let src = |n: u8| if scalar { sc(n, e) } else { vv(n, e, q) };
                one(m, &[src(rd), src(rn), elem(rm, e, index)])
            }
        }
        I::Fcmla {
            rd,
            rn,
            rm,
            esize,
            q,
            rot,
            index,
        } => {
            let e = u32::from(esize);
            let third = index.map_or_else(|| vv(rm, e, q), |i| elem(rm, e, i));
            one("fcmla", &[vv(rd, e, q), vv(rn, e, q), third, uimm(u64::from(rot) * 90)])
        }
        I::Fcadd {
            rd,
            rn,
            rm,
            esize,
            q,
            rot90,
        } => {
            let e = u32::from(esize);
            let rot = if rot90 { 90 } else { 270 };
            one("fcadd", &[vv(rd, e, q), vv(rn, e, q), vv(rm, e, q), uimm(rot)])
        }

        I::SimdThreeSame {
            rd,
            rn,
            rm,
            op,
            esize,
            q,
        } => {
            let e = esize.into();
            let m = name(op);
            if m == "orr" && rn == rm {
                one("mov", &[vv(rd, e, q), vv(rn, e, q)])
            } else {
                one(m, &[vv(rd, e, q), vv(rn, e, q), vv(rm, e, q)])
            }
        }
        I::SimdScalarThreeSame { rd, rn, rm, op, esize } => {
            let e = esize.into();
            one(name(op), &[sc(rd, e), sc(rn, e), sc(rm, e)])
        }
        I::SimdDupGeneral { rd, rn, esize, q } => one("dup", &[vv(rd, esize.into(), q), gp(rn, esize == 64)]),
        I::SimdMovToGeneral { rd, rn, esize, index } => {
            let e = u32::from(esize);
            one(
                if e >= 32 { "mov" } else { "umov" },
                &[gp(rd, e == 64), elem(rn, e, index)],
            )
        }
        I::SimdSmov {
            rd,
            rn,
            esize,
            index,
            x,
        } => one("smov", &[gp(rd, x), elem(rn, esize.into(), index)]),
        I::SimdDupElement {
            rd,
            rn,
            esize,
            index,
            q,
        } => {
            let e = esize.into();
            one("dup", &[vv(rd, e, q), elem(rn, e, index)])
        }
        I::SimdDupScalar { rd, rn, esize, index } => {
            let e = esize.into();
            one("mov", &[sc(rd, e), elem(rn, e, index)])
        }
        I::SimdInsGeneral { rd, rn, esize, index } => one("mov", &[elem(rd, esize.into(), index), gp(rn, esize == 64)]),
        I::SimdInsElement {
            rd,
            rn,
            esize,
            dst_index,
            src_index,
        } => {
            let e = esize.into();
            one("mov", &[elem(rd, e, dst_index), elem(rn, e, src_index)])
        }
        I::SimdExt { rd, rn, rm, index, q } => {
            one("ext", &[vv(rd, 8, q), vv(rn, 8, q), vv(rm, 8, q), uimm(index.into())])
        }
        I::SimdTbl {
            rd,
            rn,
            rm,
            regs,
            is_tbx,
            q,
        } => one(
            if is_tbx { "tbx" } else { "tbl" },
            &[vv(rd, 8, q), vlist(rn, regs, "16b"), vv(rm, 8, q)],
        ),
        I::SimdPermute {
            rd,
            rn,
            rm,
            op,
            esize,
            q,
        } => {
            let e = esize.into();
            one(name(op), &[vv(rd, e, q), vv(rn, e, q), vv(rm, e, q)])
        }
        I::SimdNarrow {
            rd,
            rn,
            rm,
            op,
            esize,
            q,
        } => {
            let e = u32::from(esize);
            one(
                format!("{}{}", name(op), hi(q)),
                &[vv(rd, e, q), va(rn, 64 / e, 2 * e), va(rm, 64 / e, 2 * e)],
            )
        }
        I::SimdSatLong {
            rd,
            rn,
            rm,
            op,
            esize,
            q,
            scalar,
        } => {
            let (e, m) = (u32::from(esize), name(op));
            if scalar {
                one(m, &[sc(rd, 2 * e), sc(rn, e), sc(rm, e)])
            } else {
                one(
                    format!("{m}{}", hi(q)),
                    &[va(rd, 64 / e, 2 * e), vv(rn, e, q), vv(rm, e, q)],
                )
            }
        }
        I::SimdLong {
            rd,
            rn,
            rm,
            op,
            signed,
            esize,
            q,
        } => {
            let (e, op) = (u32::from(esize), name(op));
            let m = format!("{}{op}{}", if signed { "s" } else { "u" }, hi(q));
            let wide = va(rn, 64 / e, 2 * e);
            let first = if op.ends_with('w') { wide } else { vv(rn, e, q) };
            one(m, &[va(rd, 64 / e, 2 * e), first, vv(rm, e, q)])
        }
        I::Pmull { rd, rn, rm, wide, q } => {
            let (d, e) = if wide { (va(rd, 1, 128), 64) } else { (va(rd, 8, 16), 8) };
            one(format!("pmull{}", hi(q)), &[d, vv(rn, e, q), vv(rm, e, q)])
        }
        I::SimdPairwiseLong {
            rd,
            rn,
            signed,
            acc,
            esize,
            q,
        } => {
            let e = u32::from(esize);
            let m = format!(
                "{}{}",
                if signed { "s" } else { "u" },
                if acc { "adalp" } else { "addlp" }
            );
            one(m, &[vv(rd, 2 * e, q), vv(rn, e, q)])
        }
        I::SimdAcross { rd, rn, op, esize, q } => {
            let (e, m) = (u32::from(esize), name(op));
            match m.as_str() {
                "saddlv" | "uaddlv" => one(m, &[sc(rd, 2 * e), vv(rn, e, q)]),
                // The scalar pairwise `ADDP Dd, Vn.2D` is decoded as a 64-bit ADDV.
                "addv" if e == 64 && q => one("addp", &[sc(rd, 64), va(rn, 2, 64)]),
                _ => one(m, &[sc(rd, e), vv(rn, e, q)]),
            }
        }
        I::SimdShiftImm {
            rd,
            rn,
            op,
            esize,
            shift,
            q,
        } => {
            let (e, m) = (u32::from(esize), name(op));
            let s = uimm(shift.into());
            match m.as_str() {
                "shrn" => {
                    let ops = vec![vv(rd, e, q), va(rn, 64 / e, 2 * e)];
                    if shift == 0 {
                        one(format!("xtn{}", hi(q)), &ops)
                    } else {
                        one(format!("shrn{}", hi(q)), &[ops[0].clone(), ops[1].clone(), s])
                    }
                }
                "sshll" | "ushll" => {
                    let ops = [va(rd, 64 / e, 2 * e), vv(rn, e, q)];
                    if shift == 0 {
                        one(format!("{}xtl{}", &m[..1], hi(q)), &ops)
                    } else if u32::from(shift) == e {
                        // SHLL: a shift of the whole source width, the same for either signedness.
                        one(format!("shll{}", hi(q)), &[ops[0].clone(), ops[1].clone(), s])
                    } else {
                        one(format!("{m}{}", hi(q)), &[ops[0].clone(), ops[1].clone(), s])
                    }
                }
                // There is no 1D vector form: a 64-bit lane without Q is the scalar instruction.
                _ if e == 64 && !q => one(m, &[sc(rd, 64), sc(rn, 64), s]),
                _ => one(m, &[vv(rd, e, q), vv(rn, e, q), s]),
            }
        }
        I::SimdShiftExt {
            rd,
            rn,
            op,
            esize,
            shift,
            q,
            scalar,
        } => {
            let (e, m) = (u32::from(esize), name(op));
            let s = uimm(shift.into());
            if m.ends_with("rn") || m.ends_with("run") {
                if scalar {
                    one(m, &[sc(rd, e), sc(rn, 2 * e), s])
                } else {
                    one(format!("{m}{}", hi(q)), &[vv(rd, e, q), va(rn, 64 / e, 2 * e), s])
                }
            } else if scalar {
                one(m, &[sc(rd, e), sc(rn, e), s])
            } else {
                one(m, &[vv(rd, e, q), vv(rn, e, q), s])
            }
        }
        I::SimdQNarrow {
            rd,
            rn,
            op,
            esize,
            q,
            scalar,
        } => {
            let e = u32::from(esize);
            // The plain extract narrow is the zero-shift case of the narrowing right shifts.
            let m = match name(op).as_str() {
                "sqshrn" => "sqxtn",
                "uqshrn" => "uqxtn",
                "sqshrun" => "sqxtun",
                _ => return Some(no_form()),
            };
            if scalar {
                one(m, &[sc(rd, e), sc(rn, 2 * e)])
            } else {
                one(format!("{m}{}", hi(q)), &[vv(rd, e, q), va(rn, 64 / e, 2 * e)])
            }
        }
        I::SimdModImm { rd, imm: v, op, q } => mod_imm(rd, v, &name(op), q),
        I::Sha3 { rd, rn, rm, ra, op } => {
            let op = name(op);
            let b = |n: u8| va(n, 16, 8);
            let d = |n: u8| va(n, 2, 64);
            match op.as_str() {
                "eor3" | "bcax" => one(op, &[b(rd), b(rn), b(rm), b(ra)]),
                "rax1" => one(op, &[d(rd), d(rn), d(rm)]),
                _ => {
                    let n: u64 = op.strip_prefix("xar(")?.strip_suffix(')')?.parse().ok()?;
                    one("xar", &[d(rd), d(rn), d(rm), uimm(n)])
                }
            }
        }
        I::Crypto { rd, rn, rm, op } => {
            let m = name(op);
            let b = |n: u8| va(n, 16, 8);
            let s4 = |n: u8| va(n, 4, 32);
            let d2 = |n: u8| va(n, 2, 64);
            let ops = match m.as_str() {
                "aese" | "aesd" | "aesmc" | "aesimc" => vec![b(rd), b(rn)],
                "sha1c" | "sha1p" | "sha1m" => vec![sc(rd, 128), sc(rn, 32), s4(rm)],
                "sha1h" => vec![sc(rd, 32), sc(rn, 32)],
                "sha1su1" | "sha256su0" => vec![s4(rd), s4(rn)],
                "sha1su0" | "sha256su1" => vec![s4(rd), s4(rn), s4(rm)],
                "sha256h" | "sha256h2" => vec![sc(rd, 128), sc(rn, 128), s4(rm)],
                "sha512h" | "sha512h2" => vec![sc(rd, 128), sc(rn, 128), d2(rm)],
                "sha512su0" => vec![d2(rd), d2(rn)],
                "sha512su1" => vec![d2(rd), d2(rn), d2(rm)],
                _ => return None,
            };
            one(m, &ops)
        }
        I::Sm3 { rd, rn, rm, ra, op } => {
            let op = name(op);
            let s = |n: u8| va(n, 4, 32);
            match op.as_str() {
                "ss1" => one("sm3ss1", &[s(rd), s(rn), s(rm), s(ra)]),
                "partw1" => one("sm3partw1", &[s(rd), s(rn), s(rm)]),
                "partw2" => one("sm3partw2", &[s(rd), s(rn), s(rm)]),
                "sm4e" => one(op, &[s(rd), s(rn)]),
                "sm4ekey" => one(op, &[s(rd), s(rn), s(rm)]),
                _ => {
                    // `tt1a(2)` and the like.
                    let (tt, i) = op.strip_suffix(')')?.split_once('(')?;
                    one(format!("sm3{tt}"), &[s(rd), s(rn), elem(rm, 32, i.parse().ok()?)])
                }
            }
        }

        I::DataProc1 { rd, rn, op, is_64 } => {
            let m = match name(op).as_str() {
                "rev32" if !is_64 => "rev".into(),
                "rev64" if is_64 => "rev".into(),
                "rev64" => return Some(no_form()),
                o => o.to_string(),
            };
            one(m, &[gp(rd, is_64), gp(rn, is_64)])
        }
        I::Crc32 {
            rd,
            rn,
            rm,
            size,
            castagnoli,
        } => {
            let m = format!(
                "crc32{}{}",
                if castagnoli { "c" } else { "" },
                ["b", "h", "w", "x"].get(size as usize)?
            );
            one(m, &[gp(rd, false), gp(rn, false), gp(rm, size == 3)])
        }
        I::CondCompare {
            rn,
            rm_or_imm,
            nzcv,
            cond,
            is_imm,
            is_sub,
            is_64,
        } => {
            let second = if is_imm {
                uimm(rm_or_imm.into())
            } else {
                gp(rm_or_imm, is_64)
            };
            let m = if is_sub { "ccmp" } else { "ccmn" };
            one(m, &[gp(rn, is_64), second, uimm(nzcv.into()), name(cond)])
        }
        I::AddSubCarry {
            rd,
            rn,
            rm,
            is_sub,
            set_flags,
            is_64,
        } => {
            let s = if set_flags { "s" } else { "" };
            if is_sub && rn == 31 {
                one(format!("ngc{s}"), &[gp(rd, is_64), gp(rm, is_64)])
            } else {
                let m = format!("{}{s}", if is_sub { "sbc" } else { "adc" });
                one(m, &[gp(rd, is_64), gp(rn, is_64), gp(rm, is_64)])
            }
        }
        I::Extract { rd, rn, rm, lsb, is_64 } => {
            if rn == rm {
                one("ror", &[gp(rd, is_64), gp(rn, is_64), uimm(lsb.into())])
            } else {
                one("extr", &[gp(rd, is_64), gp(rn, is_64), gp(rm, is_64), uimm(lsb.into())])
            }
        }
        I::ShiftReg {
            rd,
            rn,
            rm,
            shift_type,
            is_64,
        } => one(name(shift_type), &[gp(rd, is_64), gp(rn, is_64), gp(rm, is_64)]),
        I::Divide {
            rd,
            rn,
            rm,
            is_signed,
            is_64,
        } => one(
            if is_signed { "sdiv" } else { "udiv" },
            &[gp(rd, is_64), gp(rn, is_64), gp(rm, is_64)],
        ),
        I::MultiplyAddSub {
            rd,
            rn,
            rm,
            ra,
            is_sub,
            is_64,
        } => {
            let ops = [gp(rd, is_64), gp(rn, is_64), gp(rm, is_64)];
            if ra == 31 {
                one(if is_sub { "mneg" } else { "mul" }, &ops)
            } else {
                one(
                    if is_sub { "msub" } else { "madd" },
                    &[ops[0].clone(), ops[1].clone(), ops[2].clone(), gp(ra, is_64)],
                )
            }
        }
        I::MultiplyHigh { rd, rn, rm, is_signed } => one(
            if is_signed { "smulh" } else { "umulh" },
            &[gp(rd, true), gp(rn, true), gp(rm, true)],
        ),
        I::MultiplyLong {
            rd,
            rn,
            rm,
            ra,
            is_signed,
            is_sub,
        } => {
            let s = if is_signed { "s" } else { "u" };
            let ops = [gp(rd, true), gp(rn, false), gp(rm, false)];
            if ra == 31 {
                one(format!("{s}{}", if is_sub { "mnegl" } else { "mull" }), &ops)
            } else {
                one(
                    format!("{s}{}", if is_sub { "msubl" } else { "maddl" }),
                    &[ops[0].clone(), ops[1].clone(), ops[2].clone(), gp(ra, true)],
                )
            }
        }
        // Offset 0 with no sign extension is LDAPR or LDAPUR; the two are not told apart.
        I::LoadStoreRcpc {
            rt,
            rn,
            offset,
            size_bytes,
            is_load,
            is_signed,
            is_64_target,
        } => {
            let ops = [gp(rt, is_64_target), address(rn, offset, false, false)];
            let suffix = match size_bytes {
                4 if is_signed => "w",
                n => size_suffix(n),
            };
            if !width_agrees(size_bytes, is_signed, is_64_target) || (is_signed && !is_load) {
                no_form()
            } else if is_signed {
                one(format!("ldapurs{suffix}"), &ops)
            } else if is_load {
                let mut v = one(format!("ldapur{suffix}"), &ops);
                if offset == 0 {
                    v.push(ins(format!("ldapr{suffix}"), &ops));
                }
                v
            } else {
                one(format!("stlur{suffix}"), &ops)
            }
        }
        // The acquire/release bit is not recorded.
        I::LoadStoreExclusive {
            rt,
            rn,
            rs,
            size_bytes,
            is_load,
            is_exclusive,
        } => {
            let suffix = size_suffix(size_bytes);
            let t = gp(rt, size_bytes == 8);
            let base = format!("[{}]", xsp(rn));
            let (stems, ops): ([&str; 2], Vec<String>) = match (is_load, is_exclusive) {
                (true, true) => (["ldxr", "ldaxr"], vec![t, base]),
                (false, true) => (["stxr", "stlxr"], vec![gp(rs, false), t, base]),
                (true, false) => (["ldar", "ldlar"], vec![t, base]),
                (false, false) => (["stlr", "stllr"], vec![t, base]),
            };
            stems.iter().map(|m| ins(format!("{m}{suffix}"), &ops)).collect()
        }
        I::LoadStoreExclusivePair {
            rt,
            rt2,
            rn,
            rs,
            is_64,
            is_load,
        } => {
            let mut ops = vec![gp(rt, is_64), gp(rt2, is_64), format!("[{}]", xsp(rn))];
            let stems = if is_load {
                ["ldxp", "ldaxp"]
            } else {
                ops.insert(0, gp(rs, false));
                ["stxp", "stlxp"]
            };
            stems.iter().map(|m| ins(m, &ops)).collect()
        }
        // The acquire and release bits are not recorded.
        I::AtomicRmw {
            rs,
            rt,
            rn,
            size_bytes,
            op,
        } => {
            let (op, x) = (name(op), size_bytes == 8);
            let suffix = size_suffix(size_bytes);
            let base = format!("[{}]", xsp(rn));
            let stem = if op == "swp" { op.clone() } else { format!("ld{op}") };
            let ops = [gp(rs, x), gp(rt, x), base.clone()];
            let mut v: Vec<String> = ["", "a", "l", "al"]
                .iter()
                .map(|o| ins(format!("{stem}{o}{suffix}"), &ops))
                .collect();
            if rt == 31 && op != "swp" {
                for o in ["", "l"] {
                    v.push(ins(format!("st{op}{o}{suffix}"), &[gp(rs, x), base.clone()]));
                }
            }
            v
        }
        I::Cas { rs, rt, rn, size_bytes } => {
            let x = size_bytes == 8;
            let ops = [gp(rs, x), gp(rt, x), format!("[{}]", xsp(rn))];
            ["", "a", "l", "al"]
                .iter()
                .map(|o| ins(format!("cas{o}{}", size_suffix(size_bytes)), &ops))
                .collect()
        }
        I::Casp { rs, rt, rn, is_64 } => {
            let ops = [
                gp(rs, is_64),
                gp((rs + 1) % 32, is_64),
                gp(rt, is_64),
                gp((rt + 1) % 32, is_64),
                format!("[{}]", xsp(rn)),
            ];
            ["", "a", "l", "al"]
                .iter()
                .map(|o| ins(format!("casp{o}"), &ops))
                .collect()
        }
        I::Sve(op) => return sve::spellings(&format!("{op:?}")),
        _ => return None,
    })
}

mod sve {
    //! `SveOp` is not exported by the decoder hook, so its fields are read back from its `Debug` text.

    use super::{element_of, float_value, gp, imm, ins, is_fp8, no_form, one, uimm, xsp};
    use std::collections::BTreeMap;

    struct Fields<'a>(BTreeMap<&'a str, &'a str>);

    impl Fields<'_> {
        fn text(&self, k: &str) -> Option<&str> {
            self.0.get(k).copied()
        }
        fn u(&self, k: &str) -> Option<u8> {
            self.text(k)?.parse().ok()
        }
        fn i(&self, k: &str) -> Option<i64> {
            self.text(k)?.parse().ok()
        }
        fn w(&self, k: &str) -> Option<u64> {
            self.text(k)?.parse().ok()
        }
        fn b(&self, k: &str) -> Option<bool> {
            self.text(k)?.parse().ok()
        }
        fn kind(&self, k: &str) -> Option<String> {
            self.text(k).map(str::to_lowercase)
        }
        /// An `Option<u8>` field: `Some(None)` when it is absent from the instruction.
        fn opt(&self, k: &str) -> Option<Option<u8>> {
            match self.text(k)? {
                "None" => Some(None),
                some => some.strip_prefix("Some(")?.strip_suffix(')')?.parse().ok().map(Some),
            }
        }
    }

    /// Element size as log2 bytes.
    fn sz(esize: u8) -> &'static str {
        ["b", "h", "s", "d", "q"].get(esize as usize).copied().unwrap_or("?")
    }

    fn z(n: u8, esize: u8) -> String {
        format!("z{n}.{}", sz(esize))
    }

    fn p(n: u8, esize: u8) -> String {
        format!("p{n}.{}", sz(esize))
    }

    fn pn(n: u8) -> String {
        format!("p{n}")
    }

    fn merge(n: u8, merging: bool) -> String {
        format!("p{n}/{}", if merging { "m" } else { "z" })
    }

    /// A scalar register of the element size.
    fn v(n: u8, esize: u8) -> String {
        format!("{}{n}", sz(esize))
    }

    fn bt(top: bool) -> &'static str {
        if top { "t" } else { "b" }
    }

    fn su(signed: bool) -> &'static str {
        if signed { "s" } else { "u" }
    }

    fn mul_vl(rn: u8, offset: i64) -> String {
        if offset == 0 {
            format!("[{}]", xsp(rn))
        } else {
            format!("[{}, {}, mul vl]", xsp(rn), imm(offset))
        }
    }

    /// The pattern and `mul #n` operands of `CNT*`/`INC*`/`DEC*`; the defaults are not written.
    fn pattern(pattern: u8, mul: u8) -> Vec<String> {
        let p = match pattern {
            0 => "pow2".into(),
            1..=8 => format!("vl{pattern}"),
            9..=13 => format!("vl{}", 16u32 << (pattern - 9)),
            29 => "mul4".into(),
            30 => "mul3".into(),
            31 => "all".into(),
            n => uimm(n.into()),
        };
        if mul != 1 {
            vec![p, format!("mul {}", uimm(mul.into()))]
        } else if pattern != 31 {
            vec![p]
        } else {
            vec![]
        }
    }

    fn predicated(m: impl AsRef<str>, zdn: u8, pg: u8, zm: u8, esize: u8) -> Vec<String> {
        one(m, &[z(zdn, esize), merge(pg, true), z(zdn, esize), z(zm, esize)])
    }

    /// `imm8` with an optional `lsl #8`, as the value it stands for in a lane.
    fn shifted_imm8(value: i64, esize: u8) -> Vec<Vec<String>> {
        let mut out = vec![];
        if (-128..=255).contains(&value) {
            out.push(vec![imm(value)]);
        }
        if esize > 0 && value % 256 == 0 && (-128..=255).contains(&(value / 256)) {
            out.push(vec![imm(value / 256), "lsl #0x8".into()]);
        }
        out
    }

    /// `head` followed by each spelling of the immediate.
    fn with_imm(m: &str, head: &[String], tails: Vec<Vec<String>>) -> Vec<String> {
        if tails.is_empty() {
            return no_form();
        }
        tails
            .into_iter()
            .map(|t| ins(m, &[head, t.as_slice()].concat()))
            .collect()
    }

    pub fn spellings(debug: &str) -> Option<Vec<String>> {
        // The one variant with no fields.
        if debug == "SetFfr" {
            return Some(one("setffr", &[]));
        }
        let (variant, rest) = debug.split_once(" { ")?;
        let body = rest.strip_suffix(" }")?;
        let f = Fields(body.split(", ").filter_map(|kv| kv.split_once(": ")).collect());
        Some(match variant {
            "Rdvl" => one("rdvl", &[gp(f.u("rd")?, true), imm(f.i("imm6")?)]),
            "Addvl" => one(
                if f.b("pl")? { "addpl" } else { "addvl" },
                &[xsp(f.u("rd")?), xsp(f.u("rn")?), imm(f.i("imm6")?)],
            ),
            "Cnt" => {
                let mut ops = vec![gp(f.u("rd")?, true)];
                ops.extend(pattern(f.u("pattern")?, f.u("mul")?));
                one(
                    format!("cnt{}", ["b", "h", "w", "d"].get(f.u("esize")? as usize)?),
                    &ops,
                )
            }
            "IncDec" => {
                let mut ops = vec![gp(f.u("rd")?, true)];
                ops.extend(pattern(f.u("pattern")?, f.u("mul")?));
                let stem = if f.b("dec")? { "dec" } else { "inc" };
                one(
                    format!("{stem}{}", ["b", "h", "w", "d"].get(f.u("esize")? as usize)?),
                    &ops,
                )
            }
            "CountVec" => {
                let mut ops = vec![z(f.u("zdn")?, f.u("esize")?)];
                ops.extend(pattern(f.u("pattern")?, f.u("mul")?));
                let stem = if f.b("dec")? { "dec" } else { "inc" };
                let size = ["b", "h", "w", "d"].get(f.u("esize")? as usize)?;
                let prefix = match f.text("saturate")? {
                    "None" => "",
                    "Some(false)" => "sq",
                    "Some(true)" => "uq",
                    _ => return Some(no_form()),
                };
                one(format!("{prefix}{stem}{size}"), &ops)
            }
            "CountSat" => {
                let (rdn, unsigned, sf) = (f.u("rdn")?, f.b("unsigned")?, f.b("sf")?);
                // The signed 32-bit form writes both views: `sqincb x0, w0`.
                let mut ops = if sf {
                    vec![gp(rdn, true)]
                } else if unsigned {
                    vec![gp(rdn, false)]
                } else {
                    vec![gp(rdn, true), gp(rdn, false)]
                };
                ops.extend(pattern(f.u("pattern")?, f.u("mul")?));
                let stem = if f.b("dec")? { "dec" } else { "inc" };
                let size = ["b", "h", "w", "d"].get(f.u("esize")? as usize)?;
                one(format!("{}q{stem}{size}", su(!unsigned)), &ops)
            }
            "Ptrue" => {
                let pat = f.u("pattern")?;
                let mut ops = vec![p(f.u("pd")?, f.u("esize")?)];
                if pat != 31 {
                    ops.extend(pattern(pat, 1));
                }
                one(if f.b("set_flags")? { "ptrues" } else { "ptrue" }, &ops)
            }
            "While" => {
                // In the decrementing forms `eq` marks the strict comparison, the reverse of the incrementing ones.
                let m = match (f.b("down")?, f.b("unsigned")?, f.b("eq")?) {
                    (false, false, false) => "whilelt",
                    (false, false, true) => "whilele",
                    (false, true, false) => "whilelo",
                    (false, true, true) => "whilels",
                    (true, false, false) => "whilege",
                    (true, false, true) => "whilegt",
                    (true, true, false) => "whilehs",
                    (true, true, true) => "whilehi",
                };
                let sf = f.b("sf")?;
                one(
                    m,
                    &[p(f.u("pd")?, f.u("esize")?), gp(f.u("rn")?, sf), gp(f.u("rm")?, sf)],
                )
            }
            "WhileHazard" => one(
                if f.b("read_after_write")? { "whilerw" } else { "whilewr" },
                &[p(f.u("pd")?, f.u("esize")?), gp(f.u("rn")?, true), gp(f.u("rm")?, true)],
            ),
            "DupElem" => {
                let (esize, index) = (f.u("esize")?, f.u("index")?);
                let zn = f.u("zn")?;
                let src = if index == 0 {
                    v(zn, esize)
                } else {
                    format!("{}[{index}]", z(zn, esize))
                };
                one("mov", &[z(f.u("zd")?, esize), src])
            }
            "DupGpr" => {
                let (esize, rn) = (f.u("esize")?, f.u("rn")?);
                let src = if rn == 31 {
                    if esize == 3 { "sp".into() } else { "wsp".into() }
                } else {
                    gp(rn, esize == 3)
                };
                one("mov", &[z(f.u("zd")?, esize), src])
            }
            "LdrZ" | "StrZ" => one(
                if variant == "LdrZ" { "ldr" } else { "str" },
                &[format!("z{}", f.u("zt")?), mul_vl(f.u("rn")?, f.i("simm9")?)],
            ),
            "LdrP" | "StrP" => one(
                if variant == "LdrP" { "ldr" } else { "str" },
                &[pn(f.u("pt")?), mul_vl(f.u("rn")?, f.i("simm9")?)],
            ),
            "Ld1Reg" | "Ld1Imm" | "St1Reg" | "St1Imm" => {
                let load = variant.starts_with("Ld");
                let (msz, pg) = (f.u("msz")?, f.u("pg")?);
                let signed = load && f.b("signed")?;
                let m = format!(
                    "{}{}{}",
                    if load { "ld1" } else { "st1" },
                    if signed { "s" } else { "" },
                    ["b", "h", "w", "d"].get(msz as usize)?
                );
                let address = if variant.ends_with("Reg") {
                    let shift = if msz == 0 {
                        String::new()
                    } else {
                        format!(", lsl #0x{msz:x}")
                    };
                    format!("[{}, {}{shift}]", xsp(f.u("rn")?), gp(f.u("rm")?, true))
                } else {
                    mul_vl(f.u("rn")?, f.i("simm4")?)
                };
                let pred = if load { merge(pg, false) } else { pn(pg) };
                one(m, &[format!("{{{}}}", z(f.u("zt")?, f.u("esize")?)), pred, address])
            }
            "Ldff1Reg" | "Ldnf1Imm" => {
                let first = variant == "Ldff1Reg";
                let msz = f.u("msz")?;
                let m = format!(
                    "{}{}{}",
                    if first { "ldff1" } else { "ldnf1" },
                    if f.b("signed")? { "s" } else { "" },
                    ["b", "h", "w", "d"].get(msz as usize)?
                );
                let rn = f.u("rn")?;
                let address = if !first {
                    mul_vl(rn, f.i("simm4")?)
                } else {
                    match f.u("rm")? {
                        31 => format!("[{}]", xsp(rn)),
                        rm if msz == 0 => format!("[{}, {}]", xsp(rn), gp(rm, true)),
                        rm => format!("[{}, {}, lsl #0x{msz:x}]", xsp(rn), gp(rm, true)),
                    }
                };
                one(m, &[format!("{{{}}}", z(f.u("zt")?, f.u("esize")?)), merge(f.u("pg")?, false), address])
            }
            "WrFfr" => one("wrffr", &[p(f.u("pn")?, 0)]),
            "RdFfr" => {
                let mut operands = vec![p(f.u("pd")?, 0)];
                // `pg: None` is the unpredicated form.
                if let Some(rest) = debug.split("pg: Some(").nth(1) {
                    operands.push(merge(rest.split(')').next()?.parse().ok()?, false));
                }
                one(if f.b("set_flags")? { "rdffrs" } else { "rdffr" }, &operands)
            }
            "PredCount" => {
                let (rdn, pm, esize) = (f.u("rdn")?, f.u("pm")?, f.u("esize")?);
                let (vector, sf) = (f.b("vector")?, f.b("sf")?);
                let unsigned = match () {
                    () if debug.contains("saturate: Some(false)") => Some(false),
                    () if debug.contains("saturate: Some(true)") => Some(true),
                    () => None,
                };
                let m = format!(
                    "{}{}p",
                    match unsigned {
                        Some(false) => "sq",
                        Some(true) => "uq",
                        None => "",
                    },
                    if f.b("dec")? { "dec" } else { "inc" }
                );
                let mut operands = Vec::new();
                if vector {
                    operands.push(z(rdn, esize));
                } else {
                    // A signed 32-bit saturation writes the X register and names its W source; an unsigned one
                    // writes the W register.
                    operands.push(gp(rdn, sf || unsigned != Some(true)));
                }
                operands.push(p(pm, esize));
                if !vector && !sf && unsigned == Some(false) {
                    operands.push(gp(rdn, false));
                }
                one(m, &operands)
            }
            "Ld1Broadcast" => {
                let msz = f.u("msz")?;
                let m = format!(
                    "ld1r{}{}",
                    if f.b("signed")? { "s" } else { "" },
                    ["b", "h", "w", "d"].get(msz as usize)?
                );
                let offset = i64::from(f.u("imm")?) << msz;
                let address = if offset == 0 {
                    format!("[{}]", xsp(f.u("rn")?))
                } else {
                    format!("[{}, {}]", xsp(f.u("rn")?), imm(offset))
                };
                one(m, &[format!("{{{}}}", z(f.u("zt")?, f.u("esize")?)), merge(f.u("pg")?, false), address])
            }
            "HistSeg" => one("histseg", &[z(f.u("zd")?, 0), z(f.u("zn")?, 0), z(f.u("zm")?, 0)]),
            "HistCnt" => {
                let e = f.u("esize")?;
                let operands = [z(f.u("zd")?, e), merge(f.u("pg")?, false), z(f.u("zn")?, e), z(f.u("zm")?, e)];
                one("histcnt", &operands)
            }
            "Match" => {
                let e = f.u("esize")?;
                let m = if f.b("negate")? { "nmatch" } else { "match" };
                one(m, &[p(f.u("pd")?, e), merge(f.u("pg")?, false), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "Gather" | "Scatter" => {
                let load = variant == "Gather";
                let (esize, msz) = (f.u("esize")?, f.u("msz")?);
                // The address is a nested value, `Offsets { rn: 0, zm: 1, extend: Uxtw, scaled: true }` or
                // `Bases { zn: 1, imm: 2 }`: read it from the whole text, since its fields repeat the outer separator.
                let inner = |key: &str| {
                    let rest = debug.split(&format!("{key}: ")).nth(1)?;
                    rest.split([',', ' ', '}']).next()
                };
                let address = if debug.contains("address: Offsets") {
                    let rn = inner("rn")?.parse().ok()?;
                    let zm = inner("zm")?.parse().ok()?;
                    let shift = if inner("scaled")? == "true" {
                        format!(" #0x{msz:x}")
                    } else {
                        String::new()
                    };
                    let extend = match inner("extend")? {
                        "Uxtw" => format!(", uxtw{shift}"),
                        "Sxtw" => format!(", sxtw{shift}"),
                        _ if shift.is_empty() => String::new(),
                        _ => format!(", lsl{shift}"),
                    };
                    format!("[{}, {}{extend}]", xsp(rn), z(zm, esize))
                } else if debug.contains("address: BaseScalar") {
                    let (zn, rm) = (inner("zn")?.parse().ok()?, inner("rm")?.parse().ok()?);
                    if rm == 31 {
                        format!("[{}]", z(zn, esize))
                    } else {
                        format!("[{}, {}]", z(zn, esize), gp(rm, true))
                    }
                } else {
                    let zn = inner("zn")?.parse().ok()?;
                    match inner("imm")?.parse::<i64>().ok()? << msz {
                        0 => format!("[{}]", z(zn, esize)),
                        bytes => format!("[{}, {}]", z(zn, esize), imm(bytes)),
                    }
                };
                let m = format!(
                    "{}{}{}",
                    match load {
                        true if f.b("first_fault")? => "ldff1",
                        true if debug.contains("address: BaseScalar") => "ldnt1",
                        true => "ld1",
                        false if debug.contains("address: BaseScalar") => "stnt1",
                        false => "st1",
                    },
                    if load && f.b("signed")? { "s" } else { "" },
                    ["b", "h", "w", "d"].get(msz as usize)?
                );
                let pred = if load {
                    merge(f.u("pg")?, false)
                } else {
                    pn(f.u("pg")?)
                };
                one(m, &[format!("{{{}}}", z(f.u("zt")?, esize)), pred, address])
            }
            "BitReduce" => {
                let e = f.u("esize")?;
                one(f.kind("kind")?, &[v(f.u("vd")?, e), pn(f.u("pg")?), z(f.u("zn")?, e)])
            }
            "Last" => {
                let (rdn, e) = (f.u("rdn")?, f.u("esize")?);
                let conditional = f.b("conditional")?;
                let m = format!(
                    "{}last{}",
                    if conditional { "c" } else { "" },
                    if f.b("after")? { "a" } else { "b" }
                );
                let dest = match f.text("dest")? {
                    "Gpr" => gp(rdn, e == 3),
                    "Fp" => v(rdn, e),
                    _ => z(rdn, e),
                };
                let mut operands = vec![dest.clone(), pn(f.u("pg")?)];
                if conditional {
                    operands.push(dest);
                }
                operands.push(z(f.u("zm")?, e));
                one(m, &operands)
            }
            "CpyScalar" => {
                let (esize, rn) = (f.u("esize")?, f.u("rn")?);
                let src = if f.b("simd")? {
                    v(rn, esize)
                } else if rn == 31 {
                    if esize == 3 { "sp".into() } else { "wsp".into() }
                } else {
                    gp(rn, esize == 3)
                };
                one("mov", &[z(f.u("zd")?, esize), merge(f.u("pg")?, true), src])
            }
            "VecInt" => {
                let e = f.u("esize")?;
                one(f.kind("op")?, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "Tbl2" => {
                let (e, zn) = (f.u("esize")?, f.u("zn")?);
                let table = format!("{{{}, {}}}", z(zn, e), z((zn + 1) % 32, e));
                one("tbl", &[z(f.u("zd")?, e), table, z(f.u("zm")?, e)])
            }
            "Tbx" => {
                let e = f.u("esize")?;
                one("tbx", &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "LdStruct" | "StStruct" => {
                let load = variant == "LdStruct";
                let (msz, nregs, rn) = (f.u("msz")?, f.u("nregs")?, f.u("rn")?);
                let zt = f.u("zt")?;
                let offset = f.text("offset")?.strip_suffix(')')?;
                let address = if let Some(simm4) = offset.strip_prefix("Imm(") {
                    mul_vl(rn, simm4.parse::<i64>().ok()? * i64::from(nregs))
                } else {
                    let rm = offset.strip_prefix("Reg(")?.parse().ok()?;
                    let shift = if msz == 0 {
                        String::new()
                    } else {
                        format!(", lsl #0x{msz:x}")
                    };
                    format!("[{}, {}{shift}]", xsp(rn), gp(rm, true))
                };
                let registers: Vec<String> = (0..nregs).map(|r| z((zt + r) % 32, msz)).collect();
                let pred = if load {
                    merge(f.u("pg")?, false)
                } else {
                    pn(f.u("pg")?)
                };
                // One register is the non-temporal form.
                let name = match (load, nregs) {
                    (true, 1) => "ldnt1".to_string(),
                    (false, 1) => "stnt1".to_string(),
                    (true, _) => format!("ld{nregs}"),
                    (false, _) => format!("st{nregs}"),
                };
                let m = format!("{name}{}", ["b", "h", "w", "d"].get(msz as usize)?);
                one(m, &[format!("{{{}}}", registers.join(", ")), pred, address])
            }
            "Ld1Quadword" => {
                let (msz, rn) = (f.u("msz")?, f.u("rn")?);
                let offset = f.text("offset")?.strip_suffix(')')?;
                let address = if let Some(simm4) = offset.strip_prefix("Imm(") {
                    match simm4.parse::<i64>().ok()? * 16 {
                        0 => format!("[{}]", xsp(rn)),
                        bytes => format!("[{}, {}]", xsp(rn), imm(bytes)),
                    }
                } else {
                    let rm = offset.strip_prefix("Reg(")?.parse().ok()?;
                    let shift = if msz == 0 {
                        String::new()
                    } else {
                        format!(", lsl #0x{msz:x}")
                    };
                    format!("[{}, {}{shift}]", xsp(rn), gp(rm, true))
                };
                let size = ["b", "h", "w", "d"].get(msz as usize)?;
                one(
                    format!("ld1rq{size}"),
                    &[format!("{{{}}}", z(f.u("zt")?, msz)), merge(f.u("pg")?, false), address],
                )
            }
            "Add" | "Sub" | "Fadd" | "Fsub" | "Fmul" => {
                let e = f.u("esize")?;
                one(
                    variant.to_lowercase(),
                    &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)],
                )
            }
            "PredInt" => predicated(f.kind("op")?, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?),
            "PredFp" => predicated(
                format!("f{}", f.kind("op")?),
                f.u("zdn")?,
                f.u("pg")?,
                f.u("zm")?,
                f.u("esize")?,
            ),
            "PredFpExtra" => predicated(
                format!("f{}", f.kind("op")?),
                f.u("zdn")?,
                f.u("pg")?,
                f.u("zm")?,
                f.u("esize")?,
            ),
            "Pfirst" => {
                let pdn = p(f.u("pdn")?, 0);
                one("pfirst", &[pdn.clone(), pn(f.u("pg")?), pdn])
            }
            "FmlaIndexed" | "FmulIndexed" => {
                let e = f.u("esize")?;
                let element = format!("{}[{}]", z(f.u("zm")?, e), f.u("index")?);
                let (m, zd) = match variant {
                    "FmulIndexed" => ("fmul", f.u("zd")?),
                    _ => (if f.b("sub")? { "fmls" } else { "fmla" }, f.u("zda")?),
                };
                one(m, &[z(zd, e), z(f.u("zn")?, e), element])
            }
            "FpRound" => {
                let e = f.u("esize")?;
                let m = match f.kind("mode")?.as_str() {
                    "nearest" => "frintn",
                    "up" => "frintp",
                    "down" => "frintm",
                    "zero" => "frintz",
                    "away" => "frinta",
                    "exact" => "frintx",
                    "current" => "frinti",
                    _ => return Some(no_form()),
                };
                one(m, &[z(f.u("zd")?, e), merge(f.u("pg")?, true), z(f.u("zn")?, e)])
            }
            "FpEstimate" => {
                let e = f.u("esize")?;
                let m = if f.b("rsqrt")? { "frsqrte" } else { "frecpe" };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e)])
            }
            "MulSame" => {
                let e = f.u("esize")?;
                let zm = z(f.u("zm")?, e);
                let third = match f.opt("index")? {
                    Some(i) => format!("{zm}[{i}]"),
                    None => zm,
                };
                one(f.kind("op")?, &[z(f.u("zda")?, e), z(f.u("zn")?, e), third])
            }
            "MulLongElem" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(1)?;
                let element = format!("{}[{}]", z(f.u("zm")?, n), f.u("index")?);
                let m = format!("{}{}", f.kind("op")?, bt(f.b("top")?));
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, n), element])
            }
            "IntDot" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(2)?;
                let m = match (f.b("n_signed")?, f.b("m_signed")?) {
                    (true, true) => "sdot",
                    (false, false) => "udot",
                    (false, true) => "usdot",
                    (true, false) => "sudot",
                };
                let zm = z(f.u("zm")?, n);
                let third = match f.opt("index")? {
                    Some(i) => format!("{zm}[{i}]"),
                    None => zm,
                };
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, n), third])
            }
            "ComplexInt" => {
                let e = f.u("esize")?;
                let op = f.kind("op")?;
                let source = if op == "cdot" { e.checked_sub(2)? } else { e };
                let zm = z(f.u("zm")?, source);
                let third = match f.opt("index")? {
                    Some(i) => format!("{zm}[{i}]"),
                    None => zm,
                };
                let rot = uimm(u64::from(f.u("rot")?) * 90);
                one(op, &[z(f.u("zda")?, e), z(f.u("zn")?, source), third, rot])
            }
            "MatMul" => {
                let m = match (f.b("n_signed")?, f.b("m_signed")?) {
                    (true, true) => "smmla",
                    (false, false) => "ummla",
                    (false, true) => "usmmla",
                    (true, false) => return Some(no_form()),
                };
                one(m, &[z(f.u("zda")?, 2), z(f.u("zn")?, 0), z(f.u("zm")?, 0)])
            }
            "ShiftWide" => {
                let e = f.u("esize")?;
                one(f.kind("kind")?, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, 3)])
            }
            "PmulVec" => one("pmul", &[z(f.u("zd")?, 0), z(f.u("zn")?, 0), z(f.u("zm")?, 0)]),
            "PmullQuad" => {
                let m = format!("pmull{}", bt(f.b("top")?));
                one(m, &[z(f.u("zd")?, 4), z(f.u("zn")?, 3), z(f.u("zm")?, 3)])
            }
            "Xar" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let shift = uimm(f.u("shift")?.into());
                one("xar", &[z(zdn, e), z(zdn, e), z(f.u("zm")?, e), shift])
            }
            "Rax1" => one("rax1", &[z(f.u("zd")?, 3), z(f.u("zn")?, 3), z(f.u("zm")?, 3)]),
            "AddCarryLong" => {
                let e = f.u("esize")?;
                let m = format!("{}cl{}", if f.b("sub")? { "sb" } else { "ad" }, bt(f.b("top")?));
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "EorInterleaved" => {
                let e = f.u("esize")?;
                let m = if f.b("tb")? { "eortb" } else { "eorbt" };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "BitPerm" => {
                let e = f.u("esize")?;
                one(f.kind("op")?, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "ComplexAdd" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let m = if f.b("saturating")? { "sqcadd" } else { "cadd" };
                let rot = uimm(if f.b("rot90")? { 90 } else { 270 });
                one(m, &[z(zdn, e), z(zdn, e), z(f.u("zm")?, e), rot])
            }
            "PairAccumLong" => {
                let e = f.u("esize")?;
                let m = format!("{}adalp", su(f.b("signed")?));
                one(m, &[z(f.u("zda")?, e), merge(f.u("pg")?, true), z(f.u("zn")?, e.checked_sub(1)?)])
            }
            "UnsignedEstimate" => {
                let m = if f.b("rsqrt")? { "ursqrte" } else { "urecpe" };
                one(m, &[z(f.u("zd")?, 2), merge(f.u("pg")?, true), z(f.u("zn")?, 2)])
            }
            "Crypto" => {
                let (zd, zn, zm) = (f.u("zd")?, f.u("zn")?, f.u("zm")?);
                let op = f.kind("op")?;
                match op.as_str() {
                    "aese" | "aesd" => one(op, &[z(zd, 0), z(zn, 0), z(zm, 0)]),
                    "aesmc" | "aesimc" => one(op, &[z(zd, 0), z(zn, 0)]),
                    _ => one(op, &[z(zd, 2), z(zn, 2), z(zm, 2)]),
                }
            }
            "ExtPair" => {
                let zn = f.u("zn")?;
                let pair = format!("{{{}, {}}}", z(zn, 0), z((zn + 1) % 32, 0));
                one("ext", &[z(f.u("zd")?, 0), pair, uimm(f.u("imm")?.into())])
            }
            "Splice" => {
                let e = f.u("esize")?;
                let (zd, zn, zm) = (f.u("zd")?, f.u("zn")?, f.u("zm")?);
                let head = [z(zd, e), pn(f.u("pv")?)];
                let tail = if f.b("pair")? {
                    vec![format!("{{{}, {}}}", z(zn, e), z(zm, e))]
                } else {
                    vec![z(zn, e), z(zm, e)]
                };
                one("splice", &[head.as_slice(), tail.as_slice()].concat())
            }
            "Insert" => {
                let (zdn, rm, e) = (f.u("zdn")?, f.u("rm")?, f.u("esize")?);
                let scalar = if f.b("from_simd")? { v(rm, e) } else { gp(rm, e == 3) };
                one("insr", &[z(zdn, e), scalar])
            }
            "BrkPair" => {
                let m = format!(
                    "brkp{}{}",
                    if f.b("before")? { "b" } else { "a" },
                    if f.b("set_flags")? { "s" } else { "" }
                );
                let operands = [
                    p(f.u("pd")?, 0),
                    merge(f.u("pg")?, false),
                    p(f.u("pn")?, 0),
                    p(f.u("pm")?, 0),
                ];
                one(m, &operands)
            }
            "BrkNext" => {
                let m = if f.b("set_flags")? { "brkns" } else { "brkn" };
                let pdm = f.u("pdm")?;
                one(m, &[p(pdm, 0), merge(f.u("pg")?, false), p(f.u("pn")?, 0), p(pdm, 0)])
            }
            "Pnext" => {
                let (pdn, e) = (f.u("pdn")?, f.u("esize")?);
                one("pnext", &[p(pdn, e), pn(f.u("pg")?), p(pdn, e)])
            }
            "Cterm" => {
                let sf = f.b("sf")?;
                let m = if f.b("ne")? { "ctermne" } else { "ctermeq" };
                one(m, &[gp(f.u("rn")?, sf), gp(f.u("rm")?, sf)])
            }
            "FpPairwise" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let operands = [z(zdn, e), merge(f.u("pg")?, true), z(zdn, e), z(f.u("zm")?, e)];
                one(f.kind("op")?, &operands)
            }
            "FpComplexAdd" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let rot = uimm(if f.b("rot90")? { 90 } else { 270 });
                let operands = [z(zdn, e), merge(f.u("pg")?, true), z(zdn, e), z(f.u("zm")?, e), rot];
                one("fcadd", &operands)
            }
            "FpComplexMla" => {
                let e = f.u("esize")?;
                let rot = uimm(u64::from(f.u("rot")?) * 90);
                let pg = merge(f.u("pg")?, true);
                one("fcmla", &[z(f.u("zda")?, e), pg, z(f.u("zn")?, e), z(f.u("zm")?, e), rot])
            }
            "FpComplexMlaElem" => {
                let e = f.u("esize")?;
                let rot = uimm(u64::from(f.u("rot")?) * 90);
                let element = format!("{}[{}]", z(f.u("zm")?, e), f.u("index")?);
                one("fcmla", &[z(f.u("zda")?, e), z(f.u("zn")?, e), element, rot])
            }
            "FpMulLong" => {
                let zm = z(f.u("zm")?, 1);
                let third = match f.opt("index")? {
                    Some(i) => format!("{zm}[{i}]"),
                    None => zm,
                };
                let prefix = if f.b("bfloat")? { "b" } else { "" };
                let kind = if f.b("sub")? { "mls" } else { "mla" };
                let m = format!("{prefix}f{kind}l{}", bt(f.b("top")?));
                one(m, &[z(f.u("zda")?, 2), z(f.u("zn")?, 1), third])
            }
            "BfDot" => {
                let zm = z(f.u("zm")?, 1);
                let third = match f.opt("index")? {
                    Some(i) => format!("{zm}[{i}]"),
                    None => zm,
                };
                one("bfdot", &[z(f.u("zda")?, 2), z(f.u("zn")?, 1), third])
            }
            "BfMatMul" => one("bfmmla", &[z(f.u("zda")?, 2), z(f.u("zn")?, 1), z(f.u("zm")?, 1)]),
            "FpPart" => {
                let (m, to, from) = match f.text("op")? {
                    "FcvtntH" => ("fcvtnt", 1, 2),
                    "FcvtntS" => ("fcvtnt", 2, 3),
                    "FcvtltS" => ("fcvtlt", 2, 1),
                    "FcvtltD" => ("fcvtlt", 3, 2),
                    "Fcvtx" => ("fcvtx", 2, 3),
                    "Fcvtxnt" => ("fcvtxnt", 2, 3),
                    "Bfcvt" => ("bfcvt", 1, 2),
                    "Bfcvtnt" => ("bfcvtnt", 1, 2),
                    _ => return None,
                };
                one(m, &[z(f.u("zd")?, to), merge(f.u("pg")?, true), z(f.u("zn")?, from)])
            }
            "Flogb" | "Frecpx" => {
                let e = f.u("esize")?;
                let m = if variant == "Flogb" { "flogb" } else { "frecpx" };
                one(m, &[z(f.u("zd")?, e), merge(f.u("pg")?, true), z(f.u("zn")?, e)])
            }
            "Fadda" => {
                let (vdn, e) = (f.u("vdn")?, f.u("esize")?);
                one("fadda", &[v(vdn, e), pn(f.u("pg")?), v(vdn, e), z(f.u("zm")?, e)])
            }
            "Adr" => {
                let e = f.u("esize")?;
                let shift = f.u("shift")?;
                let amount = |m: &str| if shift == 0 { m.to_string() } else { format!("{m} {}", uimm(shift.into())) };
                let mut tail = vec![];
                match f.text("extend")? {
                    "Some(true)" => tail.push(amount("sxtw")),
                    "Some(false)" => tail.push(amount("uxtw")),
                    "None" if shift != 0 => tail.push(amount("lsl")),
                    "None" => {}
                    _ => return Some(no_form()),
                }
                let address = [vec![z(f.u("zn")?, e), z(f.u("zm")?, e)], tail].concat().join(", ");
                one("adr", &[z(f.u("zd")?, e), format!("[{address}]")])
            }
            "FpStep" | "Ftsmul" | "Ftssel" => {
                let e = f.u("esize")?;
                let m = match variant {
                    "Ftsmul" => "ftsmul",
                    "Ftssel" => "ftssel",
                    _ if f.b("rsqrt")? => "frsqrts",
                    _ => "frecps",
                };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "Ftmad" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let ops = [z(zdn, e), z(zdn, e), z(f.u("zm")?, e), uimm(f.u("imm")?.into())];
                one("ftmad", &ops)
            }
            "Fexpa" => {
                let e = f.u("esize")?;
                one("fexpa", &[z(f.u("zd")?, e), z(f.u("zn")?, e)])
            }
            "PredFpMinMax" => predicated(f.kind("kind")?, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?),
            // zn is bits 9:5 and zm bits 20:16. MAD writes `Zdn, Pg/M, Zm, Za` with Za in bits 9:5.
            "PredIntMla" => {
                let e = f.u("esize")?;
                let (mad, sub) = (f.b("mad")?, f.b("sub")?);
                let (first, second) = if mad {
                    (f.u("zm")?, f.u("zn")?)
                } else {
                    (f.u("zn")?, f.u("zm")?)
                };
                let m = match (mad, sub) {
                    (false, false) => "mla",
                    (false, true) => "mls",
                    (true, false) => "mad",
                    (true, true) => "msb",
                };
                one(
                    m,
                    &[z(f.u("zda")?, e), merge(f.u("pg")?, true), z(first, e), z(second, e)],
                )
            }
            // FMAD writes `Zdn, Pg/M, Zm, Za` with Zm in bits 9:5 and Za in bits 20:16.
            "PredFma" => {
                let e = f.u("esize")?;
                let m = match (f.b("mad")?, f.b("neg")?, f.b("sub")?) {
                    (false, false, false) => "fmla",
                    (false, false, true) => "fmls",
                    (false, true, false) => "fnmla",
                    (false, true, true) => "fnmls",
                    (true, false, false) => "fmad",
                    (true, false, true) => "fmsb",
                    (true, true, false) => "fnmad",
                    (true, true, true) => "fnmsb",
                };
                one(
                    m,
                    &[
                        z(f.u("zda")?, e),
                        merge(f.u("pg")?, true),
                        z(f.u("zn")?, e),
                        z(f.u("zm")?, e),
                    ],
                )
            }
            "Addv" => one(
                if f.b("unsigned")? { "uaddv" } else { "saddv" },
                &[format!("d{}", f.u("vd")?), pn(f.u("pg")?), z(f.u("zn")?, f.u("esize")?)],
            ),
            "IntReduce" | "FpReduce" => {
                let e = f.u("esize")?;
                // `IntReduceKind` is named without the `v` of `SMAXV`; `FpReduceKind` carries it.
                let v_suffix = if variant == "IntReduce" { "v" } else { "" };
                one(
                    format!("{}{v_suffix}", f.kind("kind")?),
                    &[v(f.u("vd")?, e), pn(f.u("pg")?), z(f.u("zn")?, e)],
                )
            }
            "Cvt" => one(
                f.kind("kind")?,
                &[
                    z(f.u("zd")?, f.u("dst")?),
                    merge(f.u("pg")?, true),
                    z(f.u("zn")?, f.u("src")?),
                ],
            ),
            "Index" => {
                let e = f.u("esize")?;
                let mut ops = vec![z(f.u("zd")?, e)];
                for (reg, value) in [("op1_reg", "op1"), ("op2_reg", "op2")] {
                    let n = f.u(value)?;
                    ops.push(if f.b(reg)? {
                        gp(n, e == 3)
                    } else {
                        // Signed 5-bit immediate.
                        imm(i64::from(((n << 3) as i8) >> 3))
                    });
                }
                one("index", &ops)
            }
            "Sel" => {
                let e = f.u("esize")?;
                let (zd, pg, zn, zm) = (f.u("zd")?, f.u("pg")?, f.u("zn")?, f.u("zm")?);
                if zd == zm {
                    one("mov", &[z(zd, e), merge(pg, true), z(zn, e)])
                } else {
                    one("sel", &[z(zd, e), pn(pg), z(zn, e), z(zm, e)])
                }
            }
            "Movprfx" => one("movprfx", &[format!("z{}", f.u("zd")?), format!("z{}", f.u("zn")?)]),
            "MovprfxPred" => {
                let e = f.u("esize")?;
                one(
                    "movprfx",
                    &[z(f.u("zd")?, e), merge(f.u("pg")?, f.b("merging")?), z(f.u("zn")?, e)],
                )
            }
            "BitwiseUnpred" => {
                let (zd, zn, zm, m) = (f.u("zd")?, f.u("zn")?, f.u("zm")?, f.kind("op")?);
                if m == "orr" && zn == zm {
                    one("mov", &[z(zd, 3), z(zn, 3)])
                } else {
                    one(m, &[z(zd, 3), z(zn, 3), z(zm, 3)])
                }
            }
            "BitwisePred" => predicated(f.kind("op")?, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?),
            "BitwiseTernary" => {
                let zdn = f.u("zdn")?;
                one(
                    f.kind("op")?,
                    &[z(zdn, 3), z(zdn, 3), z(f.u("zm")?, 3), z(f.u("zk")?, 3)],
                )
            }
            "AbsDiffAccum" => {
                let e = f.u("esize")?;
                let m = format!("{}aba", su(f.b("signed")?));
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "HalvingPred" => {
                let s = su(f.b("signed")?);
                let m = match f.u("kind")? {
                    0 => format!("{s}hadd"),
                    1 => format!("{s}hsub"),
                    2 => format!("{s}rhadd"),
                    3 => format!("{s}hsubr"),
                    _ => return Some(no_form()),
                };
                predicated(m, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?)
            }
            "SatPred" => {
                let m = [
                    "sqadd", "uqadd", "sqsub", "uqsub", "suqadd", "usqadd", "sqsubr", "uqsubr",
                ]
                .get(f.u("code")? as usize)?;
                predicated(m, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?)
            }
            "ShiftPred" => {
                // Q N R U.
                let c = f.u("code")?;
                let bit = |n: u8| c & (1 << n) != 0;
                if c > 15 || (!bit(3) && !bit(1)) {
                    return Some(no_form());
                }
                let m = format!(
                    "{}{}{}shl{}",
                    su(!bit(0)),
                    if bit(3) { "q" } else { "" },
                    if bit(1) { "r" } else { "" },
                    if bit(2) { "r" } else { "" }
                );
                predicated(m, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?)
            }
            "SatShiftImm" => {
                let m = match f.u("code")? {
                    6 => "sqshl",
                    7 => "uqshl",
                    12 => "srshr",
                    13 => "urshr",
                    15 => "sqshlu",
                    _ => return Some(no_form()),
                };
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                one(
                    m,
                    &[
                        z(zdn, e),
                        merge(f.u("pg")?, true),
                        z(zdn, e),
                        uimm(f.u("shift")?.into()),
                    ],
                )
            }
            "Pairwise" => {
                let m = match f.u("code")? {
                    1 => "addp",
                    4 => "smaxp",
                    5 => "umaxp",
                    6 => "sminp",
                    7 => "uminp",
                    _ => return Some(no_form()),
                };
                predicated(m, f.u("zdn")?, f.u("pg")?, f.u("zm")?, f.u("esize")?)
            }
            "SatUnary" | "PredIntUnary" | "PredFpUnary" | "PredFpSqrt" => {
                let e = f.u("esize")?;
                let m = match variant {
                    "SatUnary" if f.b("neg")? => "sqneg",
                    "SatUnary" => "sqabs",
                    "PredIntUnary" if f.b("neg")? => "neg",
                    "PredIntUnary" => "abs",
                    "PredFpUnary" if f.b("neg")? => "fneg",
                    "PredFpUnary" => "fabs",
                    _ => "fsqrt",
                };
                one(m, &[z(f.u("zd")?, e), merge(f.u("pg")?, true), z(f.u("zn")?, e)])
            }
            "SatDoublingMulHigh" => {
                let e = f.u("esize")?;
                let m = if f.b("round")? { "sqrdmulh" } else { "sqdmulh" };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            // For the widening and narrowing groups `esize` is the wide size.
            "WideningAdd" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(1)?;
                let wide = f.b("wide")?;
                let m = format!(
                    "{}{}{}{}",
                    su(f.b("signed")?),
                    if f.b("sub")? { "sub" } else { "add" },
                    if wide { "w" } else { "l" },
                    bt(f.b("top")?)
                );
                let first = z(f.u("zn")?, if wide { e } else { n });
                one(m, &[z(f.u("zd")?, e), first, z(f.u("zm")?, n)])
            }
            "WideningAddInterleaved" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(1)?;
                let m = match (f.b("sub")?, f.b("tb")?) {
                    (false, false) => "saddlbt",
                    (true, false) => "ssublbt",
                    (true, true) => "ssubltb",
                    (false, true) => return Some(no_form()),
                };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, n), z(f.u("zm")?, n)])
            }
            "WideningMul" | "WideningPolyMul" | "WideningAbsDiff" | "WideningDblMul" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(1)?;
                let t = bt(f.b("top")?);
                let m = match variant {
                    "WideningMul" => format!("{}mull{t}", su(f.b("signed")?)),
                    "WideningPolyMul" => format!("pmull{t}"),
                    "WideningAbsDiff" => format!("{}abdl{t}", su(f.b("signed")?)),
                    _ => format!("sqdmull{t}"),
                };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, n), z(f.u("zm")?, n)])
            }
            "WideningAbsDiffAccum" | "WideningMulAccum" | "WideningDblMulAccum" | "WideningDblMulAccumInterleaved" => {
                let e = f.u("esize")?;
                let n = e.checked_sub(1)?;
                let addsub = |sub: bool| if sub { "s" } else { "a" };
                let m = match variant {
                    "WideningAbsDiffAccum" => format!("{}abal{}", su(f.b("signed")?), bt(f.b("top")?)),
                    "WideningMulAccum" => {
                        format!("{}ml{}l{}", su(f.b("signed")?), addsub(f.b("sub")?), bt(f.b("top")?))
                    }
                    "WideningDblMulAccum" => format!("sqdml{}l{}", addsub(f.b("sub")?), bt(f.b("top")?)),
                    _ => format!("sqdml{}lbt", addsub(f.b("sub")?)),
                };
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, n), z(f.u("zm")?, n)])
            }
            "SatExtractNarrow" => {
                let e = f.u("esize")?;
                let m = ["sqxtn", "uqxtn", "sqxtun"].get(f.u("kind")? as usize)?;
                one(
                    format!("{m}{}", bt(f.b("top")?)),
                    &[z(f.u("zd")?, e.checked_sub(1)?), z(f.u("zn")?, e)],
                )
            }
            "ShiftRightNarrow" => {
                let e = f.u("esize")?;
                let opc = f.u("opc")?;
                let r = if opc & 1 != 0 { "r" } else { "" };
                let m = match opc >> 1 {
                    0 => format!("sq{r}shrun"),
                    1 => format!("{r}shrn"),
                    2 => format!("sq{r}shrn"),
                    3 => format!("uq{r}shrn"),
                    _ => return Some(no_form()),
                };
                one(
                    format!("{m}{}", bt(f.b("top")?)),
                    &[
                        z(f.u("zd")?, e.checked_sub(1)?),
                        z(f.u("zn")?, e),
                        uimm(f.u("shift")?.into()),
                    ],
                )
            }
            "AddSubNarrowHigh" => {
                let e = f.u("esize")?;
                let m = format!(
                    "{}{}hn{}",
                    if f.b("round")? { "r" } else { "" },
                    if f.b("sub")? { "sub" } else { "add" },
                    bt(f.b("top")?)
                );
                one(
                    m,
                    &[z(f.u("zd")?, e.checked_sub(1)?), z(f.u("zn")?, e), z(f.u("zm")?, e)],
                )
            }
            "ShiftLeftLong" => {
                let e = f.u("esize")?;
                let m = format!("{}shll{}", su(f.b("signed")?), bt(f.b("top")?));
                one(
                    m,
                    &[
                        z(f.u("zd")?, e),
                        z(f.u("zn")?, e.checked_sub(1)?),
                        uimm(f.u("shift")?.into()),
                    ],
                )
            }
            "ShiftRightAccum" => {
                let e = f.u("esize")?;
                let m = format!("{}{}sra", su(f.b("signed")?), if f.b("round")? { "r" } else { "" });
                one(m, &[z(f.u("zda")?, e), z(f.u("zn")?, e), uimm(f.u("shift")?.into())])
            }
            "ShiftInsert" => {
                let e = f.u("esize")?;
                let m = if f.b("left")? { "sli" } else { "sri" };
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e), uimm(f.u("shift")?.into())])
            }
            "ShiftImm" => {
                let e = f.u("esize")?;
                one(
                    f.kind("kind")?,
                    &[z(f.u("zd")?, e), z(f.u("zn")?, e), uimm(f.u("shift")?.into())],
                )
            }
            "PredShiftImm" | "Asrd" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let m = if variant == "Asrd" {
                    "asrd".into()
                } else {
                    f.kind("kind")?
                };
                one(
                    m,
                    &[
                        z(zdn, e),
                        merge(f.u("pg")?, true),
                        z(zdn, e),
                        uimm(f.u("shift")?.into()),
                    ],
                )
            }
            "Pfalse" => one("pfalse", &[p(f.u("pd")?, 0)]),
            "Ptest" => one("ptest", &[pn(f.u("pg")?), p(f.u("pn")?, 0)]),
            "PredLogic" => {
                let (pd, pg, n, m) = (f.u("pd")?, f.u("pg")?, f.u("pn")?, f.u("pm")?);
                let op = f.kind("op")?;
                let s = if f.b("set_flags")? { "s" } else { "" };
                let b = |r: u8| p(r, 0);
                match op.as_str() {
                    "sel" if pd == m => one("mov", &[b(pd), merge(pg, true), b(n)]),
                    "sel" => one("sel", &[b(pd), pn(pg), b(n), b(m)]),
                    "orr" if n == m && n == pg => one(format!("mov{s}"), &[b(pd), b(n)]),
                    "and" if n == m => one(format!("mov{s}"), &[b(pd), merge(pg, false), b(n)]),
                    "eor" if m == pg => one(format!("not{s}"), &[b(pd), merge(pg, false), b(n)]),
                    _ => one(format!("{op}{s}"), &[b(pd), merge(pg, false), b(n), b(m)]),
                }
            }
            "IntCmpReg" | "IntCmpImm" | "FpCmp" | "FpCmpZero" => {
                let e = f.u("esize")?;
                let stem = if variant.starts_with("Int") { "cmp" } else { "fcm" };
                let last = match variant {
                    "IntCmpImm" => imm(f.i("imm")?),
                    "FpCmpZero" => "#0.0".into(),
                    _ => z(f.u("zm")?, e),
                };
                // the absolute compares are `facge` and `facgt`, not `fcm*`
                let m = match f.kind("op")?.as_str() {
                    "age" => "facge".to_string(),
                    "agt" => "facgt".to_string(),
                    op => format!("{stem}{op}"),
                };
                one(m, &[p(f.u("pd")?, e), merge(f.u("pg")?, false), z(f.u("zn")?, e), last])
            }
            "DupImm" => {
                let e = f.u("esize")?;
                with_imm("mov", &[z(f.u("zd")?, e)], shifted_imm8(f.i("imm")?, e))
            }
            "CpyImm" => {
                let e = f.u("esize")?;
                let head = [z(f.u("zd")?, e), merge(f.u("pg")?, f.b("merging")?)];
                with_imm("mov", &head, shifted_imm8(f.i("imm")?, e))
            }
            "IntImm" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let op = f.kind("op")?;
                let tails = match op.as_str() {
                    // Signed or unsigned imm8 with no shift.
                    "smax" | "smin" | "mul" | "umax" | "umin" => vec![vec![imm(f.i("imm")?)]],
                    _ => shifted_imm8(f.i("imm")?, e),
                };
                with_imm(&op, &[z(zdn, e), z(zdn, e)], tails)
            }
            "LogicalImm" => {
                let zdn = f.u("zdn")?;
                let (op, pattern) = (f.kind("op")?, f.w("imm")?);
                // The assembly may name any lane size the pattern repeats at.
                (0u8..4)
                    .filter_map(|e| {
                        let value = element_of(pattern, 8 << e)?;
                        Some(ins(&op, &[z(zdn, e), z(zdn, e), uimm(value)]))
                    })
                    .collect()
            }
            "DupPattern" => {
                let (zd, pattern) = (f.u("zd")?, f.w("imm")?);
                let mut out = vec![];
                for e in 0u8..4 {
                    let bits = 8 << e;
                    let Some(value) = element_of(pattern, bits) else {
                        continue;
                    };
                    // DUPM, its MOV alias, and FDUP.
                    for m in ["dupm", "mov"] {
                        out.push(ins(m, &[z(zd, e), uimm(value)]));
                    }
                    let fp = float_value(value, bits);
                    if e > 0 && is_fp8(fp) {
                        out.push(ins("fmov", &[z(zd, e), format!("#{fp:?}")]));
                    }
                }
                out
            }
            "FcpyImm" => {
                let e = f.u("esize")?;
                let fp = float_value(f.w("imm")?, 8 << e);
                one("fmov", &[z(f.u("zd")?, e), merge(f.u("pg")?, true), format!("#{fp:?}")])
            }
            "PredFpImm" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let m = match f.kind("op")?.as_str() {
                    "add" => "fadd",
                    "sub" => "fsub",
                    "mul" => "fmul",
                    "subr" => "fsubr",
                    "maxnm" => "fmaxnm",
                    "minnm" => "fminnm",
                    "max" => "fmax",
                    "min" => "fmin",
                    _ => return Some(no_form()),
                };
                let fp = float_value(f.w("imm")?, 8 << e);
                one(m, &[z(zdn, e), merge(f.u("pg")?, true), z(zdn, e), format!("#{fp:?}")])
            }
            "PredShiftVec" => {
                let (zdn, e) = (f.u("zdn")?, f.u("esize")?);
                let reversed = if f.b("reversed")? { "r" } else { "" };
                let m = format!("{}{reversed}", f.kind("kind")?);
                let amount = if f.b("wide")? { 3 } else { e };
                one(m, &[z(zdn, e), merge(f.u("pg")?, true), z(zdn, e), z(f.u("zm")?, amount)])
            }
            "PredUnary" => {
                let e = f.u("esize")?;
                one(f.kind("op")?, &[z(f.u("zd")?, e), merge(f.u("pg")?, true), z(f.u("zn")?, e)])
            }
            "Cntp" => one(
                "cntp",
                &[gp(f.u("rd")?, true), pn(f.u("pg")?), p(f.u("pn")?, f.u("esize")?)],
            ),
            "Compact" => {
                let e = f.u("esize")?;
                one("compact", &[z(f.u("zd")?, e), pn(f.u("pg")?), z(f.u("zn")?, e)])
            }
            "Brk" => {
                let m = format!(
                    "brk{}{}",
                    if f.b("before")? { "b" } else { "a" },
                    if f.b("set_flags")? { "s" } else { "" }
                );
                one(
                    m,
                    &[p(f.u("pd")?, 0), merge(f.u("pg")?, f.b("merging")?), p(f.u("pn")?, 0)],
                )
            }
            "Perm" => {
                let e = f.u("esize")?;
                one(f.kind("kind")?, &[z(f.u("zd")?, e), z(f.u("zn")?, e), z(f.u("zm")?, e)])
            }
            "PermPred" => {
                let e = f.u("esize")?;
                one(f.kind("kind")?, &[p(f.u("pd")?, e), p(f.u("pn")?, e), p(f.u("pm")?, e)])
            }
            "Ext" => {
                let zdn = f.u("zdn")?;
                one(
                    "ext",
                    &[z(zdn, 0), z(zdn, 0), z(f.u("zm")?, 0), uimm(f.u("imm")?.into())],
                )
            }
            "Tbl" => {
                let e = f.u("esize")?;
                one(
                    "tbl",
                    &[z(f.u("zd")?, e), format!("{{{}}}", z(f.u("zn")?, e)), z(f.u("zm")?, e)],
                )
            }
            "Rev" => {
                let e = f.u("esize")?;
                one("rev", &[z(f.u("zd")?, e), z(f.u("zn")?, e)])
            }
            "RevPred" => {
                let e = f.u("esize")?;
                one("rev", &[p(f.u("pd")?, e), p(f.u("pn")?, e)])
            }
            "Unpack" => {
                let e = f.u("esize")?;
                let m = format!("{}unpk{}", su(!f.b("unsigned")?), if f.b("hi")? { "hi" } else { "lo" });
                one(m, &[z(f.u("zd")?, e), z(f.u("zn")?, e.checked_sub(1)?)])
            }
            "PredUnpack" => one(
                if f.b("hi")? { "punpkhi" } else { "punpklo" },
                &[p(f.u("pd")?, 1), p(f.u("pn")?, 0)],
            ),
            _ => return None,
        })
    }
}
