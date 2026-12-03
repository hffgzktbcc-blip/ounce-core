//! SVE auto-vectorisation subset (fixed 128-bit VL = 16 bytes, `Z0..Z31` aliasing `V0..V31`).
//!
//! Implements the unpredicated SVE instructions from #648:
//! - `RDVL`, `CNTB`/`CNTH`/`CNTW`/`CNTD`
//! - `LDR Zt, [Xn|SP, #simm9, MUL VL]`, `STR Zt, [Xn|SP, #simm9, MUL VL]`
//! - Unpredicated `ADD`/`SUB Zd.<T>, Zn.<T>, Zm.<T>`
//! - Unpredicated `FADD`/`FSUB`/`FMUL Zd.<T>, Zn.<T>, Zm.<T>`

use crate::mmu::Memory;

use super::interpreter::{Cpu, CpuError};
use super::registers::FPSR_MASK;
use super::softfp::{self, BinOp, Env, Fmt};

/// Fixed SVE vector length in bytes for this implementation (`VL = 128 bits = 16 bytes`).
const VL_BYTES: u64 = 16;

/// Decoded SVE instruction in the PR-1 auto-vectorisation subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SveOp {
    Rdvl { rd: u8, imm6: i8 },
    Cnt { rd: u8, esize: u8, pattern: u8, mul: u8 },
    LdrZ { zt: u8, rn: u8, simm9: i16 },
    StrZ { zt: u8, rn: u8, simm9: i16 },
    Add { zd: u8, zn: u8, zm: u8, esize: u8 },
    Sub { zd: u8, zn: u8, zm: u8, esize: u8 },
    Fadd { zd: u8, zn: u8, zm: u8, esize: u8 },
    Fsub { zd: u8, zn: u8, zm: u8, esize: u8 },
    Fmul { zd: u8, zn: u8, zm: u8, esize: u8 },
}

fn sign_extend(val: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((val << shift) as i32) >> shift
}

/// Decode a 32-bit instruction word into an [`SveOp`] if it belongs to the implemented subset.
pub fn decode(raw: u32) -> Option<SveOp> {
    if (raw & 0xFFFF_F800) == 0x04BF_5000 {
        let imm6 = sign_extend((raw >> 5) & 0x3F, 6) as i8;
        return Some(SveOp::Rdvl {
            rd: (raw & 31) as u8,
            imm6,
        });
    }
    if (raw & 0xFF30_FC00) == 0x0420_E000 {
        return Some(SveOp::Cnt {
            rd: (raw & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            pattern: ((raw >> 5) & 31) as u8,
            mul: (((raw >> 16) & 15) + 1) as u8,
        });
    }
    if (raw & 0xFFC0_E000) == 0x8580_4000 || (raw & 0xFFC0_E000) == 0xE580_4000 {
        let imm6h = (raw >> 16) & 0x3F;
        let imm3l = (raw >> 10) & 7;
        let simm9 = sign_extend((imm6h << 3) | imm3l, 9) as i16;
        let rn = ((raw >> 5) & 31) as u8;
        let zt = (raw & 31) as u8;
        return Some(if (raw >> 30) & 1 == 0 {
            SveOp::LdrZ { zt, rn, simm9 }
        } else {
            SveOp::StrZ { zt, rn, simm9 }
        });
    }
    if (raw & 0xFF20_FC00) == 0x0420_0000 || (raw & 0xFF20_FC00) == 0x0420_0400 {
        let esize = ((raw >> 22) & 3) as u8;
        let zm = ((raw >> 16) & 31) as u8;
        let zn = ((raw >> 5) & 31) as u8;
        let zd = (raw & 31) as u8;
        return Some(if (raw >> 10) & 1 == 0 {
            SveOp::Add { zd, zn, zm, esize }
        } else {
            SveOp::Sub { zd, zn, zm, esize }
        });
    }
    if (raw & 0xFF20_F000) == 0x6500_0000 {
        let esize = ((raw >> 22) & 3) as u8;
        let opc = (raw >> 10) & 3;
        if (1..=3).contains(&esize) && opc < 3 {
            let zm = ((raw >> 16) & 31) as u8;
            let zn = ((raw >> 5) & 31) as u8;
            let zd = (raw & 31) as u8;
            return Some(match opc {
                0 => SveOp::Fadd { zd, zn, zm, esize },
                1 => SveOp::Fsub { zd, zn, zm, esize },
                _ => SveOp::Fmul { zd, zn, zm, esize },
            });
        }
    }
    None
}

/// Arm `DecodePredCount` for a 128-bit vector length (`elements` in `{16, 8, 4, 2}`).
pub fn decode_pred_count(pattern: u8, elements: u64) -> u64 {
    match pattern {
        0 => 1u64 << (63 - elements.leading_zeros()), // POW2
        1..=8 => {
            let k = u64::from(pattern);
            if elements >= k { k } else { 0 }
        }
        9 => {
            if elements >= 16 {
                16
            } else {
                0
            }
        }
        10..=13 => 0, // VL32..VL256 exceed 128-bit VL
        29 => elements - (elements % 4),
        30 => elements - (elements % 3),
        31 => elements,
        _ => 0,
    }
}

fn lane_int_op(n: u128, m: u128, esize: u8, sub: bool) -> u128 {
    let bits = 8u32 << esize;
    let lanes = 128 / bits;
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let mut out = 0u128;
    for i in 0..lanes {
        let shift = i * bits;
        let a = ((n >> shift) as u64) & mask;
        let b = ((m >> shift) as u64) & mask;
        let r = if sub { a.wrapping_sub(b) } else { a.wrapping_add(b) } & mask;
        out |= u128::from(r) << shift;
    }
    out
}

fn lane_fp_op(cpu: &mut Cpu, zd: u8, zn: u8, zm: u8, esize: u8, op: BinOp) {
    let bits = 8u32 << esize;
    let f = Fmt::from_esize(bits);
    let env = if esize == 1 {
        Env::from_fpcr_f16(cpu.regs.fpcr)
    } else {
        Env::from_fpcr(cpu.regs.fpcr)
    };
    let lanes = 128 / bits;
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
    let _ = softfp::take_flags();
    let mut out = 0u128;
    for i in 0..lanes {
        let shift = i * bits;
        let a = ((n >> shift) as u64) & mask;
        let b = ((m >> shift) as u64) & mask;
        let r = softfp::binop(f, env, op, a, b) & mask;
        out |= u128::from(r) << shift;
    }
    cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
    cpu.regs.write_q(zd, out);
}

/// Execute a decoded [`SveOp`] on `cpu` and `mem`.
pub fn exec(cpu: &mut Cpu, mem: &mut Memory, op: SveOp) -> Result<(), CpuError> {
    match op {
        SveOp::Rdvl { rd, imm6 } => {
            if rd != 31 {
                cpu.regs.write_x(rd, (i64::from(imm6) * VL_BYTES as i64) as u64);
            }
        }
        SveOp::Cnt {
            rd,
            esize,
            pattern,
            mul,
        } => {
            if rd != 31 {
                let elements = VL_BYTES >> esize;
                let count = decode_pred_count(pattern, elements) * u64::from(mul);
                cpu.regs.write_x(rd, count);
            }
        }
        SveOp::LdrZ { zt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * VL_BYTES as i64) as u64);
            let lo = u128::from(mem.read_u64(addr)?);
            let hi = u128::from(mem.read_u64(addr.wrapping_add(8))?);
            cpu.regs.write_q(zt, lo | (hi << 64));
        }
        SveOp::StrZ { zt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * VL_BYTES as i64) as u64);
            let q = cpu.regs.read_q(zt);
            mem.write_u64(addr, q as u64)?;
            mem.write_u64(addr.wrapping_add(8), (q >> 64) as u64)?;
        }
        SveOp::Add { zd, zn, zm, esize } => {
            let r = lane_int_op(cpu.regs.read_q(zn), cpu.regs.read_q(zm), esize, false);
            cpu.regs.write_q(zd, r);
        }
        SveOp::Sub { zd, zn, zm, esize } => {
            let r = lane_int_op(cpu.regs.read_q(zn), cpu.regs.read_q(zm), esize, true);
            cpu.regs.write_q(zd, r);
        }
        SveOp::Fadd { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Add),
        SveOp::Fsub { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Sub),
        SveOp::Fmul { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Mul),
    }
    Ok(())
}
