//! The SVE and SVE2 integer multiplies outside the auto-vectorisation subset (#648): by-element forms, complex
//! multiply-add, dot products and the 8-bit matrix multiplies. Every form works on each 128-bit segment alone.
//! None of them sets FPSR.QC: SVE saturation does not.

use super::{SveOp, lane_mask, sign_extend_u64};
use crate::cpu::interpreter::Cpu;

/// A multiply whose result lanes are as wide as its source lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameMulOp {
    Mla,
    Mls,
    Mul,
    Sqdmulh,
    Sqrdmulh,
    Sqrdmlah,
    Sqrdmlsh,
}

/// A multiply of the even (`B`) or odd (`T`) narrow lanes into lanes twice as wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LongMulOp {
    Smlal,
    Umlal,
    Smlsl,
    Umlsl,
    Smull,
    Umull,
    Sqdmlal,
    Sqdmlsl,
    Sqdmull,
}

/// A multiply of complex numbers held as (real, imaginary) lane pairs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComplexIntOp {
    Cmla,
    Sqrdcmlah,
    Cdot,
}

/// The element index and `Zm` of a by-element form whose lanes are `1 << elem` bytes.
fn indexed_operand(raw: u32, elem: u8) -> (u8, u8) {
    match elem {
        // `i3h:i3l` with a three-bit `Zm`
        1 => (
            ((((raw >> 22) & 1) << 2) | ((raw >> 19) & 3)) as u8,
            ((raw >> 16) & 7) as u8,
        ),
        2 => (((raw >> 19) & 3) as u8, ((raw >> 16) & 7) as u8),
        _ => (((raw >> 20) & 1) as u8, ((raw >> 16) & 15) as u8),
    }
}

pub(super) fn decode(raw: u32) -> Option<SveOp> {
    match raw >> 24 {
        0x44 if raw & (1 << 21) != 0 => decode_indexed(raw),
        0x44 => decode_vectors(raw),
        // `SMMLA` (00), `USMMLA` (10) and `UMMLA` (11).
        0x45 if raw & 0x0020_FC00 == 0x9800 => {
            let (n_signed, m_signed) = match (raw >> 22) & 3 {
                0 => (true, true),
                2 => (false, true),
                3 => (false, false),
                _ => return None,
            };
            Some(SveOp::MatMul {
                zda: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                n_signed,
                m_signed,
            })
        }
        _ => None,
    }
}

/// `0x44 | size | 1 | index:Zm | opc[15:10] | Zn | Zd`.
fn decode_indexed(raw: u32) -> Option<SveOp> {
    let (zd, zn) = ((raw & 31) as u8, ((raw >> 5) & 31) as u8);
    let size = ((raw >> 22) & 3) as u8;
    let opc = (raw >> 10) & 0x3F;
    // Same-width forms: sizes 0x are `.H` (bit 22 belongs to the index), 10 `.S`, 11 `.D`.
    let esize = if size < 2 { 1 } else { size };
    let same = |op| {
        let (index, zm) = indexed_operand(raw, esize);
        Some(SveOp::MulSame {
            zda: zd,
            zn,
            zm,
            esize,
            index: Some(index),
            op,
        })
    };
    match opc {
        0b000010 => return same(SameMulOp::Mla),
        0b000011 => return same(SameMulOp::Mls),
        0b000100 => return same(SameMulOp::Sqrdmlah),
        0b000101 => return same(SameMulOp::Sqrdmlsh),
        0b111100 => return same(SameMulOp::Sqdmulh),
        0b111101 => return same(SameMulOp::Sqrdmulh),
        0b111110 => return same(SameMulOp::Mul),
        _ => {}
    }
    // The remaining forms have no size 0x.
    if size < 2 {
        return None;
    }
    // Dot products and `CDOT`: `.S` from `.B` (size 10) or `.D` from `.H` (size 11).
    let dot = |n_signed, m_signed| {
        let (index, zm) = indexed_operand(raw, size);
        Some(SveOp::IntDot {
            zda: zd,
            zn,
            zm,
            esize: size,
            index: Some(index),
            n_signed,
            m_signed,
        })
    };
    let complex = |esize, op| {
        let (index, zm) = indexed_operand(raw, size);
        Some(SveOp::ComplexInt {
            zda: zd,
            zn,
            zm,
            esize,
            index: Some(index),
            rot: (opc & 3) as u8,
            op,
        })
    };
    match opc {
        0b000000 => return dot(true, true),
        0b000001 => return dot(false, false),
        // `USDOT` and `SUDOT` have `.S` results only.
        0b000110 if size == 2 => return dot(false, true),
        0b000111 if size == 2 => return dot(true, false),
        0b010000..=0b010011 => return complex(size, ComplexIntOp::Cdot),
        // `CMLA` and `SQRDCMLAH` by element are `.H` (size 10) or `.S` (size 11).
        0b011000..=0b011011 => return complex(size - 1, ComplexIntOp::Cmla),
        0b011100..=0b011111 => return complex(size - 1, ComplexIntOp::Sqrdcmlah),
        _ => {}
    }
    // Long forms, opc = group[15:12] : index_low[11] : T[10].
    let op = match opc >> 2 {
        0b0010 => LongMulOp::Sqdmlal,
        0b0011 => LongMulOp::Sqdmlsl,
        0b1000 => LongMulOp::Smlal,
        0b1001 => LongMulOp::Umlal,
        0b1010 => LongMulOp::Smlsl,
        0b1011 => LongMulOp::Umlsl,
        0b1100 => LongMulOp::Smull,
        0b1101 => LongMulOp::Umull,
        0b1110 => LongMulOp::Sqdmull,
        _ => return None,
    };
    // `.S` from `.H`: index is bits 20:19 then 11, `Zm` three bits. `.D` from `.S`: bit 20 then 11, `Zm` four.
    let low = (raw >> 11) & 1;
    let (index, zm) = if size == 2 {
        ((((raw >> 19) & 3) << 1) | low, (raw >> 16) & 7)
    } else {
        ((((raw >> 20) & 1) << 1) | low, (raw >> 16) & 15)
    };
    Some(SveOp::MulLongElem {
        zda: zd,
        zn,
        zm: zm as u8,
        esize: size,
        index: index as u8,
        top: opc & 1 != 0,
        op,
    })
}

/// `0x44 | size | 0 | Zm | opc[15:10] | Zn | Zda`.
fn decode_vectors(raw: u32) -> Option<SveOp> {
    let (zda, zn, zm) = ((raw & 31) as u8, ((raw >> 5) & 31) as u8, ((raw >> 16) & 31) as u8);
    let esize = ((raw >> 22) & 3) as u8;
    let opc = (raw >> 10) & 0x3F;
    let complex = |op| {
        Some(SveOp::ComplexInt {
            zda,
            zn,
            zm,
            esize,
            index: None,
            rot: (opc & 3) as u8,
            op,
        })
    };
    let dot = |n_signed, m_signed| {
        Some(SveOp::IntDot {
            zda,
            zn,
            zm,
            esize,
            index: None,
            n_signed,
            m_signed,
        })
    };
    match opc {
        0b000000 if esize >= 2 => dot(true, true),
        0b000001 if esize >= 2 => dot(false, false),
        0b000100..=0b000111 if esize >= 2 => complex(ComplexIntOp::Cdot),
        0b001000..=0b001011 => complex(ComplexIntOp::Cmla),
        0b001100..=0b001111 => complex(ComplexIntOp::Sqrdcmlah),
        0b011100 | 0b011101 => Some(SveOp::MulSame {
            zda,
            zn,
            zm,
            esize,
            index: None,
            op: if opc & 1 == 0 {
                SameMulOp::Sqrdmlah
            } else {
                SameMulOp::Sqrdmlsh
            },
        }),
        0b011110 if esize == 2 => dot(false, true),
        _ => None,
    }
}

/// Lane `i` of `bits` bits, sign- or zero-extended.
fn lane(v: u128, bits: u32, i: u32, signed: bool) -> i128 {
    let raw = ((v >> (i * bits)) as u64) & lane_mask(bits);
    if signed {
        i128::from(sign_extend_u64(raw, bits))
    } else {
        i128::from(raw)
    }
}

fn with_lane(out: u128, bits: u32, i: u32, value: i128) -> u128 {
    out | (u128::from(value as u64 & lane_mask(bits)) << (i * bits))
}

/// `value` held to the signed range of `bits` bits.
fn saturate(value: i128, bits: u32) -> i128 {
    let max = (1i128 << (bits - 1)) - 1;
    value.clamp(-max - 1, max)
}

/// `(2 * product + round) >> bits`, where `round` is half of `1 << bits` when asked for. Written with the factor of
/// two taken out, because `2 * product` does not fit `i128` for two most negative 64-bit lanes.
pub(super) fn doubled_high(product: i128, bits: u32, round: bool) -> i128 {
    let half = if round { 1i128 << (bits - 2) } else { 0 };
    (product + half) >> (bits - 1)
}

fn same_lane(op: SameMulOp, d: i128, a: i128, b: i128, bits: u32) -> i128 {
    match op {
        SameMulOp::Mla => d.wrapping_add(a.wrapping_mul(b)),
        SameMulOp::Mls => d.wrapping_sub(a.wrapping_mul(b)),
        SameMulOp::Mul => a.wrapping_mul(b),
        SameMulOp::Sqdmulh => saturate(doubled_high(a * b, bits, false), bits),
        SameMulOp::Sqrdmulh => saturate(doubled_high(a * b, bits, true), bits),
        SameMulOp::Sqrdmlah => saturate(d + doubled_high(a * b, bits, true), bits),
        SameMulOp::Sqrdmlsh => saturate(d + doubled_high(-(a * b), bits, true), bits),
    }
}

pub(super) fn exec(cpu: &mut Cpu, op: SveOp) {
    match op {
        SveOp::MulSame {
            zda,
            zn,
            zm,
            esize,
            index,
            op,
        } => {
            let bits = 8u32 << esize;
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            // Every lane is read as signed: the wrapping forms keep only the low bits, which do not depend on it.
            let out = (0..128 / bits).fold(0, |out, e| {
                let b = lane(m, bits, index.map_or(e, u32::from), true);
                let value = same_lane(op, lane(d, bits, e, true), lane(n, bits, e, true), b, bits);
                with_lane(out, bits, e, value)
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::MulLongElem {
            zda,
            zn,
            zm,
            esize,
            index,
            top,
            op,
        } => {
            use LongMulOp::{Smlal, Smlsl, Smull, Sqdmlal, Sqdmlsl, Sqdmull, Umlal, Umlsl, Umull};
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let signed = !matches!(op, Umlal | Umlsl | Umull);
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let b = lane(m, narrow, u32::from(index), signed);
            let out = (0..128 / wide).fold(0, |out, e| {
                let a = lane(n, narrow, 2 * e + u32::from(top), signed);
                let acc = lane(d, wide, e, true);
                // Two 32-bit unsigned lanes give a product below 2^64, so nothing here leaves `i128`.
                let product = a * b;
                let doubled = saturate(2 * product, wide);
                let value = match op {
                    Smlal | Umlal => acc + product,
                    Smlsl | Umlsl => acc - product,
                    Smull | Umull => product,
                    Sqdmull => doubled,
                    Sqdmlal => saturate(acc + doubled, wide),
                    Sqdmlsl => saturate(acc - doubled, wide),
                };
                with_lane(out, wide, e, value)
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::IntDot {
            zda,
            zn,
            zm,
            esize,
            index,
            n_signed,
            m_signed,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 4;
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = (0..128 / wide).fold(0, |out, e| {
                let group = index.map_or(e, u32::from);
                let sum = (0..4).fold(lane(d, wide, e, true), |sum, i| {
                    sum + lane(n, narrow, 4 * e + i, n_signed) * lane(m, narrow, 4 * group + i, m_signed)
                });
                with_lane(out, wide, e, sum)
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::ComplexInt {
            zda,
            zn,
            zm,
            esize,
            index,
            rot,
            op,
        } => {
            let bits = 8u32 << esize;
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = if op == ComplexIntOp::Cdot {
                cdot(d, n, m, bits, index, rot)
            } else {
                complex_mla(d, n, m, bits, index, rot, op)
            };
            cpu.regs.write_q(zda, out);
        }
        SveOp::MatMul {
            zda,
            zn,
            zm,
            n_signed,
            m_signed,
        } => {
            let (d, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0;
            // `d[i][j] += sum over k of n[i][k] * m[j][k]`, with 2x8 byte sources and a 2x2 result.
            for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let sum = (0..8).fold(lane(d, 32, 2 * i + j, true), |sum, k| {
                    sum + lane(n, 8, 8 * i + k, n_signed) * lane(m, 8, 8 * j + k, m_signed)
                });
                out = with_lane(out, 32, 2 * i + j, sum);
            }
            cpu.regs.write_q(zda, out);
        }
        _ => unreachable!("not an SVE multiply: {op:?}"),
    }
}

/// `CMLA` and `SQRDCMLAH`: each complex pair of `zda` gains one part of the product of two complex numbers, the
/// part and the signs chosen by the rotation. With an index, every pair uses that pair of `Zm` in the segment.
fn complex_mla(d: u128, n: u128, m: u128, bits: u32, index: Option<u8>, rot: u8, op: ComplexIntOp) -> u128 {
    let sel_a = u32::from(rot & 1);
    // Which of the two added products is subtracted: rotation 90 and 180 the real one, 180 and 270 the imaginary.
    let (sub_re, sub_im) = (rot == 1 || rot == 2, rot >= 2);
    let mut out = 0;
    for p in 0..64 / bits {
        let pair = index.map_or(p, u32::from);
        let a = lane(n, bits, 2 * p + sel_a, true);
        let b = [
            lane(m, bits, 2 * pair + sel_a, true),
            lane(m, bits, 2 * pair + (1 - sel_a), true),
        ];
        for (part, sub) in [(0, sub_re), (1, sub_im)] {
            let acc = lane(d, bits, 2 * p + part, true);
            let product = a * b[part as usize];
            let product = if sub { -product } else { product };
            let value = if op == ComplexIntOp::Sqrdcmlah {
                saturate(acc + doubled_high(product, bits, true), bits)
            } else {
                acc.wrapping_add(product)
            };
            out = with_lane(out, bits, 2 * p + part, value);
        }
    }
    out
}

/// `CDOT`: each wide lane gains the real or imaginary part of two complex products of lanes a quarter as wide.
fn cdot(d: u128, n: u128, m: u128, wide: u32, index: Option<u8>, rot: u8) -> u128 {
    let narrow = wide / 4;
    let sel_a = u32::from(rot & 1);
    let subtract = (rot == 0) || (rot == 3);
    (0..128 / wide).fold(0, |out, e| {
        let group = index.map_or(e, u32::from);
        let sum = (0..2).fold(lane(d, wide, e, true), |sum, i| {
            let re = lane(n, narrow, 4 * e + 2 * i, true) * lane(m, narrow, 4 * group + 2 * i + sel_a, true);
            let im = lane(n, narrow, 4 * e + 2 * i + 1, true) * lane(m, narrow, 4 * group + 2 * i + (1 - sel_a), true);
            if subtract { sum + re - im } else { sum + re + im }
        });
        with_lane(out, wide, e, sum)
    })
}
