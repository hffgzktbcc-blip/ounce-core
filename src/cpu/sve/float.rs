//! The SVE and SVE2 floating-point instructions outside the auto-vectorisation subset and the maths library's
//! forms (#648): pairwise and complex arithmetic, the widening multiply-accumulates, BFloat16, the conversions that
//! fill or read the odd halves, `FLOGB`, `FRECPX` and the strictly ordered `FADDA`. `FADDA` sees the whole vector
//! and is written in terms of the vector length; the others work on each 128-bit segment alone.

use super::{CvtKind, SveOp, cvt_lane, lane_active, lane_mask, put_lane, sve_fp_minmax, z_lane};
use crate::cpu::interpreter::Cpu;
use crate::cpu::registers::FPSR_MASK;
use crate::cpu::simd::{self, fp_env};
use crate::cpu::softfp::{self, BinOp, Env, F16, F32, Fmt};

/// The SVE2 floating-point pairwise operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpPairOp {
    Faddp,
    Fmaxnmp,
    Fminnmp,
    Fmaxp,
    Fminp,
}

/// A predicated conversion that reads or writes the odd (top) halves, rounds to odd, or makes BFloat16.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpPartOp {
    /// `FCVTNT` to half from single, and to single from double.
    FcvtntH,
    FcvtntS,
    /// `FCVTLT` to single from half, and to double from single.
    FcvtltS,
    FcvtltD,
    Fcvtx,
    Fcvtxnt,
    Bfcvt,
    Bfcvtnt,
}

pub(super) fn decode(raw: u32) -> Option<SveOp> {
    match raw >> 24 {
        0x64 => decode_64(raw),
        0x65 => decode_65(raw),
        _ => None,
    }
}

fn reg(raw: u32, at: u32) -> u8 {
    ((raw >> at) & 31) as u8
}

fn part(raw: u32, op: FpPartOp) -> Option<SveOp> {
    Some(SveOp::FpPart {
        zd: reg(raw, 0),
        pg: ((raw >> 10) & 7) as u8,
        zn: reg(raw, 5),
        op,
    })
}

fn decode_64(raw: u32) -> Option<SveOp> {
    let (zd, zn, zm) = (reg(raw, 0), reg(raw, 5), reg(raw, 16));
    let size = ((raw >> 22) & 3) as u8;
    let pg = ((raw >> 10) & 7) as u8;
    match raw & 0xFFFF_E000 {
        0x6488_A000 => return part(raw, FpPartOp::FcvtntH),
        0x64CA_A000 => return part(raw, FpPartOp::FcvtntS),
        0x6489_A000 => return part(raw, FpPartOp::FcvtltS),
        0x64CB_A000 => return part(raw, FpPartOp::FcvtltD),
        0x640A_A000 => return part(raw, FpPartOp::Fcvtxnt),
        0x648A_A000 => return part(raw, FpPartOp::Bfcvtnt),
        _ => {}
    }
    // `FCADD`.
    if raw & 0xFF3E_E000 == 0x6400_8000 && size != 0 {
        return Some(SveOp::FpComplexAdd {
            zdn: zd,
            pg,
            zm: zn,
            esize: size,
            rot90: raw & (1 << 16) == 0,
        });
    }
    // `FADDP`, `FMAXNMP`, `FMINNMP`, `FMAXP`, `FMINP`.
    if raw & 0xFF38_E000 == 0x6410_8000 && size != 0 {
        let op = match (raw >> 16) & 7 {
            0 => FpPairOp::Faddp,
            4 => FpPairOp::Fmaxnmp,
            5 => FpPairOp::Fminnmp,
            6 => FpPairOp::Fmaxp,
            7 => FpPairOp::Fminp,
            _ => return None,
        };
        return Some(SveOp::FpPairwise {
            zdn: zd,
            pg,
            zm: zn,
            esize: size,
            op,
        });
    }
    // `FCMLA` on vectors.
    if raw & 0xFF20_8000 == 0x6400_0000 && size != 0 {
        return Some(SveOp::FpComplexMla {
            zda: zd,
            pg,
            zn,
            zm,
            esize: size,
            rot: ((raw >> 13) & 3) as u8,
        });
    }
    // `FCMLA` by element, `.H` (size 10) and `.S` (size 11).
    if raw & 0xFFA0_F000 == 0x64A0_1000 {
        let (index, zm) = if size == 2 {
            ((raw >> 19) & 3, (raw >> 16) & 7)
        } else {
            ((raw >> 20) & 1, (raw >> 16) & 15)
        };
        return Some(SveOp::FpComplexMlaElem {
            zda: zd,
            zn,
            zm: zm as u8,
            esize: size - 1,
            index: index as u8,
            rot: ((raw >> 10) & 3) as u8,
        });
    }
    // `FMLALB`/`T`, `FMLSLB`/`T` and `BFMLALB`/`T` (bit 22), on vectors and by element.
    let (top, sub, bfloat) = (raw & (1 << 10) != 0, raw & (1 << 13) != 0, raw & (1 << 22) != 0);
    let long = |zm: u8, index: Option<u8>| {
        if bfloat && sub {
            return None;
        }
        Some(SveOp::FpMulLong {
            zda: zd,
            zn,
            zm,
            index,
            top,
            sub,
            bfloat,
        })
    };
    if raw & 0xFFA0_D800 == 0x64A0_8000 {
        return long(zm, None);
    }
    if raw & 0xFFA0_D000 == 0x64A0_4000 {
        let index = (((raw >> 19) & 3) << 1) | ((raw >> 11) & 1);
        return long(((raw >> 16) & 7) as u8, Some(index as u8));
    }
    match raw & 0xFFE0_FC00 {
        0x6460_8000 => Some(SveOp::BfDot {
            zda: zd,
            zn,
            zm,
            index: None,
        }),
        0x6460_4000 => Some(SveOp::BfDot {
            zda: zd,
            zn,
            zm: ((raw >> 16) & 7) as u8,
            index: Some(((raw >> 19) & 3) as u8),
        }),
        0x6460_E400 => Some(SveOp::BfMatMul { zda: zd, zn, zm }),
        _ => None,
    }
}

fn decode_65(raw: u32) -> Option<SveOp> {
    let (zd, zn) = (reg(raw, 0), reg(raw, 5));
    let size = ((raw >> 22) & 3) as u8;
    let pg = ((raw >> 10) & 7) as u8;
    match raw & 0xFFFF_E000 {
        0x650A_A000 => return part(raw, FpPartOp::Fcvtx),
        0x658A_A000 => return part(raw, FpPartOp::Bfcvt),
        _ => {}
    }
    if raw & 0xFFF9_E000 == 0x6518_A000 && (raw >> 17) & 3 != 0 {
        return Some(SveOp::Flogb {
            zd,
            pg,
            zn,
            esize: ((raw >> 17) & 3) as u8,
        });
    }
    if raw & 0xFF3F_E000 == 0x650C_A000 && size != 0 {
        return Some(SveOp::Frecpx {
            zd,
            pg,
            zn,
            esize: size,
        });
    }
    if raw & 0xFF3F_E000 == 0x6518_2000 && size != 0 {
        return Some(SveOp::Fadda {
            vdn: zd,
            pg,
            zm: zn,
            esize: size,
        });
    }
    None
}

fn lane(v: u128, bits: u32, e: u32) -> u64 {
    ((v >> (e * bits)) as u64) & lane_mask(bits)
}

/// The segment with every lane for which `f` returns a value replaced; the others keep what `old` holds.
fn merge_lanes(old: u128, bits: u32, mut f: impl FnMut(u32) -> Option<u64>) -> u128 {
    (0..128 / bits).fold(0, |out, e| {
        let value = f(e).unwrap_or_else(|| lane(old, bits, e));
        out | (u128::from(value & lane_mask(bits)) << (e * bits))
    })
}

/// Arm `FPLogB`: the base-two exponent of `a` as an integer.
fn logb(f: Fmt, env: Env, a: u64, bits: u32) -> u64 {
    let a = softfp::flush_input(f, env, a);
    let fraction_bits: u32 = match bits {
        16 => 10,
        32 => 23,
        _ => 52,
    };
    let max_exponent = (1u64 << (bits - 1 - fraction_bits)) - 1;
    let fraction = a & ((1 << fraction_bits) - 1);
    let exponent = (a >> fraction_bits) & max_exponent;
    let bias = (max_exponent >> 1) as i64;
    let min_int = 1u64 << (bits - 1);
    let value = if f.is_nan(a) || f.is_zero(a) {
        softfp::raise(softfp::IOC);
        return min_int;
    } else if exponent == max_exponent {
        return min_int - 1;
    } else if exponent == 0 {
        // A denormal: the position of its highest set bit below the smallest normal exponent.
        1 - bias - i64::from(fraction_bits) + i64::from(63 - fraction.leading_zeros())
    } else {
        exponent as i64 - bias
    };
    value as u64 & lane_mask(bits)
}

/// Instructions that work on one 128-bit segment at a time.
pub(super) fn exec(cpu: &mut Cpu, op: SveOp) {
    let _ = softfp::take_flags();
    let fpcr = cpu.regs.fpcr;
    match op {
        SveOp::FpPairwise { zdn, pg, zm, esize, op } => {
            let bits = 8u32 << esize;
            let (f, env) = (Fmt::from_esize(bits), fp_env(bits, fpcr));
            let (n, m, mask) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm), cpu.regs.read_p(pg));
            let out = merge_lanes(n, bits, |e| {
                lane_active(mask, e, esize).then(|| {
                    let source = if e % 2 == 0 { n } else { m };
                    let (a, b) = (lane(source, bits, e & !1), lane(source, bits, e | 1));
                    match op {
                        FpPairOp::Faddp => softfp::binop(f, env, BinOp::Add, a, b),
                        FpPairOp::Fmaxnmp => sve_fp_minmax(f, env, a, b, bits, false, true),
                        FpPairOp::Fminnmp => sve_fp_minmax(f, env, a, b, bits, true, true),
                        FpPairOp::Fmaxp => sve_fp_minmax(f, env, a, b, bits, false, false),
                        FpPairOp::Fminp => sve_fp_minmax(f, env, a, b, bits, true, false),
                    }
                })
            });
            cpu.regs.write_q(zdn, out);
        }
        SveOp::FpComplexAdd {
            zdn,
            pg,
            zm,
            esize,
            rot90,
        } => {
            let bits = 8u32 << esize;
            let (f, env) = (Fmt::from_esize(bits), fp_env(bits, fpcr));
            let (n, m, mask) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm), cpu.regs.read_p(pg));
            let out = merge_lanes(n, bits, |e| {
                lane_active(mask, e, esize).then(|| {
                    let other = lane(m, bits, e ^ 1);
                    let negate = (e % 2 == 0) == rot90;
                    let other = if negate { f.neg(other) } else { other };
                    softfp::binop(f, env, BinOp::Add, lane(n, bits, e), other)
                })
            });
            cpu.regs.write_q(zdn, out);
        }
        SveOp::FpComplexMla {
            zda,
            pg,
            zn,
            zm,
            esize,
            rot,
        } => {
            let mask = cpu.regs.read_p(pg);
            complex_mla(cpu, (zda, zn, zm), esize, rot, None, |e| lane_active(mask, e, esize));
        }
        SveOp::FpComplexMlaElem {
            zda,
            zn,
            zm,
            esize,
            index,
            rot,
        } => complex_mla(cpu, (zda, zn, zm), esize, rot, Some(index), |_| true),
        SveOp::FpMulLong {
            zda,
            zn,
            zm,
            index,
            top,
            sub,
            bfloat,
        } => {
            let (env, env16) = (Env::from_fpcr(fpcr), Env::from_fpcr_f16(fpcr));
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            // A half or BFloat16 lane as the single it stands for; FPCR.FZ16 flushes half denormals.
            let widen = |x: u64| {
                if bfloat {
                    x << 16
                } else {
                    softfp::widen_f16_preserve_snan(env, softfp::flush_input(F16, env16, x))
                }
            };
            let out = merge_lanes(d, 32, |e| {
                let sel = 2 * e + u32::from(top);
                let a = widen(lane(n, 16, sel));
                let b = widen(lane(m, 16, index.map_or(sel, u32::from)));
                let a = if sub { F32.neg(a) } else { a };
                Some(softfp::fma(F32, env, a, b, lane(d, 32, e)))
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::BfDot { zda, zn, zm, index } => {
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = merge_lanes(d, 32, |e| {
                let p = index.map_or(e, u32::from);
                let ns = [lane(n, 16, 2 * e), lane(n, 16, 2 * e + 1)];
                let ms = [lane(m, 16, 2 * p), lane(m, 16, 2 * p + 1)];
                Some(simd::bf_dot_add(lane(d, 32, e), ns, ms))
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::BfMatMul { zda, zn, zm } => {
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            // Lane `2i + j` gains row `i` of `Zn` (2x4) times column `j` of the transposed `Zm`, two steps of two.
            let out = merge_lanes(d, 32, |e| {
                let (i, j) = (e / 2, e % 2);
                Some((0..2).fold(lane(d, 32, e), |sum, k| {
                    let ns = [lane(n, 16, 4 * i + 2 * k), lane(n, 16, 4 * i + 2 * k + 1)];
                    let ms = [lane(m, 16, 4 * j + 2 * k), lane(m, 16, 4 * j + 2 * k + 1)];
                    simd::bf_dot_add(sum, ns, ms)
                }))
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::FpPart { zd, pg, zn, op } => {
            let (d, n, mask) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn), cpu.regs.read_p(pg));
            let out = convert_part(op, fpcr, d, n, mask);
            cpu.regs.write_q(zd, out);
        }
        SveOp::Flogb { zd, pg, zn, esize } => {
            let bits = 8u32 << esize;
            let (f, env) = (Fmt::from_esize(bits), fp_env(bits, fpcr));
            let (d, n, mask) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn), cpu.regs.read_p(pg));
            let out = merge_lanes(d, bits, |e| {
                lane_active(mask, e, esize).then(|| logb(f, env, lane(n, bits, e), bits))
            });
            cpu.regs.write_q(zd, out);
        }
        SveOp::Frecpx { zd, pg, zn, esize } => {
            let bits = 8u32 << esize;
            let (f, env) = (Fmt::from_esize(bits), fp_env(bits, fpcr));
            let (d, n, mask) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn), cpu.regs.read_p(pg));
            let out = merge_lanes(d, bits, |e| {
                lane_active(mask, e, esize).then(|| softfp::frecpx(f, env, lane(n, bits, e)))
            });
            cpu.regs.write_q(zd, out);
        }
        _ => unreachable!("not a segment-wise SVE floating-point form: {op:?}"),
    }
    cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
}

/// `FCMLA`: as the Advanced SIMD form, but each half of a pair is governed by its own predicate element, so an
/// inactive half neither changes nor raises a flag.
fn complex_mla(
    cpu: &mut Cpu,
    (zda, zn, zm): (u8, u8, u8),
    esize: u8,
    rot: u8,
    index: Option<u8>,
    active: impl Fn(u32) -> bool,
) {
    let bits = 8u32 << esize;
    let (f, env) = (Fmt::from_esize(bits), fp_env(bits, cpu.regs.fpcr));
    let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
    let sel_a = u32::from(rot & 1);
    let (neg_re, neg_im) = (rot == 1 || rot == 2, rot >= 2);
    let out = merge_lanes(d, bits, |e| {
        active(e).then(|| {
            let (p, imaginary) = (e / 2, e % 2 == 1);
            let pair = index.map_or(p, u32::from);
            let a = lane(n, bits, 2 * p + sel_a);
            let b = lane(m, bits, 2 * pair + if imaginary { 1 - sel_a } else { sel_a });
            let negate = if imaginary { neg_im } else { neg_re };
            let b = if negate { f.neg(b) } else { b };
            softfp::fma(f, env, a, b, lane(d, bits, e))
        })
    });
    cpu.regs.write_q(zda, out);
}

/// The conversions between lane widths. The predicate element is that of the wider of the two formats.
fn convert_part(op: FpPartOp, fpcr: u32, d: u128, n: u128, mask: u32) -> u128 {
    use FpPartOp::{Bfcvt, Bfcvtnt, FcvtltD, FcvtltS, FcvtntH, FcvtntS, Fcvtx, Fcvtxnt};
    // log2 of the bytes in the wide lane.
    let wide_size: u8 = match op {
        FcvtntH | FcvtltS | Bfcvt | Bfcvtnt => 2,
        FcvtntS | FcvtltD | Fcvtx | Fcvtxnt => 3,
    };
    let wide = 8u32 << wide_size;
    let narrow = wide / 2;
    let mut out = d;
    for e in (0..128 / wide).filter(|&e| lane_active(mask, e, wide_size)) {
        // Narrowing into the top half, or reading it, uses half lane `2e + 1`; a plain narrowing fills lane `e`.
        let top = e * wide + narrow;
        let wide_in = lane(n, wide, e);
        let (at, bits, value) = match op {
            FcvtntH | FcvtntS => (
                top,
                narrow,
                cvt_lane(CvtKind::Fcvt, wide_size - 1, wide_size, fpcr, wide_in),
            ),
            FcvtltS | FcvtltD => {
                let half = lane(n, narrow, 2 * e + 1);
                (
                    e * wide,
                    wide,
                    cvt_lane(CvtKind::Fcvt, wide_size, wide_size - 1, fpcr, half),
                )
            }
            Fcvtx => (e * wide, wide, simd::fcvtxn_f32(wide_in, fpcr)),
            Fcvtxnt => (top, narrow, simd::fcvtxn_f32(wide_in, fpcr)),
            Bfcvt | Bfcvtnt => {
                let value = softfp::convert(F32, softfp::BF16, Env::from_fpcr(fpcr), wide_in);
                if op == Bfcvt {
                    (e * wide, wide, value)
                } else {
                    (top, narrow, value)
                }
            }
        };
        let field = u128::from(lane_mask(bits)) << at;
        out = (out & !field) | (u128::from(value & lane_mask(bits)) << at);
    }
    out
}

/// `FADDA`: the active elements of `Zm` added to the scalar one at a time, lowest first, across the whole vector.
pub(super) fn fadda(cpu: &mut Cpu, vdn: u8, pg: u8, zm: u8, esize: u8) {
    let _ = softfp::take_flags();
    let bits = 8u32 << esize;
    let (f, env) = (Fmt::from_esize(bits), fp_env(bits, cpu.regs.fpcr));
    let (source, mask) = (cpu.regs.read_z(zm), cpu.regs.read_p(pg));
    let start = cpu.regs.read_q(vdn) as u64 & lane_mask(bits);
    let sum = (0..(cpu.regs.vl_bytes() as u32) >> esize)
        .filter(|&e| lane_active(mask, e, esize))
        .fold(start, |sum, e| {
            softfp::binop(f, env, BinOp::Add, sum, z_lane(source, e, bits))
        });
    let mut out = [0; 2];
    put_lane(&mut out, 0, bits, sum);
    cpu.regs.write_z(vdn, out);
    cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
}
