//! The 256-bit vector length (`run-elf --sve-vl=256`).
//!
//! An instruction whose result in one 128-bit segment depends on that segment alone runs the 128-bit code once per
//! segment. One that is already written in terms of the vector length (counts, predicate generators, loads and
//! stores) runs as it is. The rest, which see the whole vector, are written out here. Every `SveOp` is listed, so a
//! new one does not compile until someone decides which it is.

use super::{
    BitReduceKind, FpReduceKind, IntReduceKind, LastDest, SveOp, broadcast_u64, decode_pred_count, exec_vl,
    lane_active, lane_mask, permute_chunks, pred_test, put_lane, sat_add, sign_extend_u64, sve_fp_minmax, z_lane,
};
use crate::cpu::interpreter::{Cpu, CpuError};
use crate::cpu::registers::{FPSR_MASK, VL_BYTES_128, VL_BYTES_256};
use crate::cpu::simd::fp_env;
use crate::cpu::softfp::{self, BinOp};
use crate::mmu::Memory;

/// Vector length in bits.
const VL_BITS: u32 = 256;

pub(super) fn exec(cpu: &mut Cpu, mem: &mut Memory, op: SveOp) -> Result<(), CpuError> {
    match op {
        // written in terms of the vector length already
        SveOp::Rdvl { .. }
        | SveOp::Cnt { .. }
        | SveOp::Addvl { .. }
        | SveOp::IncDec { .. }
        | SveOp::CountSat { .. }
        | SveOp::Ptrue { .. }
        | SveOp::While { .. }
        | SveOp::SetFfr
        | SveOp::WrFfr { .. }
        | SveOp::RdFfr { .. }
        | SveOp::Ldff1Reg { .. }
        | SveOp::Ldnf1Imm { .. }
        | SveOp::PredCount { .. }
        | SveOp::WhileHazard { .. }
        | SveOp::LdrZ { .. }
        | SveOp::StrZ { .. }
        | SveOp::LdrP { .. }
        | SveOp::StrP { .. }
        | SveOp::Ld1Reg { .. }
        | SveOp::St1Reg { .. }
        | SveOp::Ld1Imm { .. }
        | SveOp::St1Imm { .. }
        | SveOp::LdStruct { .. }
        | SveOp::StStruct { .. }
        | SveOp::Ld1Broadcast { .. }
        | SveOp::Ld1Quadword { .. }
        | SveOp::Pfirst { .. }
        | SveOp::Gather { .. }
        | SveOp::Scatter { .. }
        | SveOp::ExtPair { .. }
        | SveOp::Splice { .. }
        | SveOp::Insert { .. }
        | SveOp::BrkPair { .. }
        | SveOp::BrkNext { .. }
        | SveOp::Pnext { .. }
        | SveOp::Cterm { .. }
        | SveOp::Fadda { .. } => exec_vl(cpu, mem, op),

        // each segment of the result depends on that segment of the operands
        SveOp::DupGpr { .. }
        | SveOp::Add { .. }
        | SveOp::Sub { .. }
        | SveOp::PredInt { .. }
        | SveOp::PredIntMla { .. }
        | SveOp::Fadd { .. }
        | SveOp::Fsub { .. }
        | SveOp::Fmul { .. }
        | SveOp::PredFp { .. }
        | SveOp::PredFma { .. }
        | SveOp::Sel { .. }
        | SveOp::Movprfx { .. }
        | SveOp::MovprfxPred { .. }
        | SveOp::BitwiseUnpred { .. }
        | SveOp::BitwisePred { .. }
        | SveOp::BitwiseTernary { .. }
        | SveOp::AbsDiffAccum { .. }
        | SveOp::HalvingPred { .. }
        | SveOp::SatPred { .. }
        | SveOp::ShiftPred { .. }
        | SveOp::SatShiftImm { .. }
        | SveOp::Pairwise { .. }
        | SveOp::SatUnary { .. }
        | SveOp::SatDoublingMulHigh { .. }
        | SveOp::WideningAdd { .. }
        | SveOp::WideningAddInterleaved { .. }
        | SveOp::WideningMul { .. }
        | SveOp::WideningPolyMul { .. }
        | SveOp::WideningAbsDiff { .. }
        | SveOp::WideningAbsDiffAccum { .. }
        | SveOp::WideningMulAccum { .. }
        | SveOp::WideningDblMulAccum { .. }
        | SveOp::WideningDblMulAccumInterleaved { .. }
        | SveOp::WideningDblMul { .. }
        | SveOp::SatExtractNarrow { .. }
        | SveOp::ShiftRightNarrow { .. }
        | SveOp::AddSubNarrowHigh { .. }
        | SveOp::ShiftLeftLong { .. }
        | SveOp::ShiftRightAccum { .. }
        | SveOp::ShiftInsert { .. }
        | SveOp::PredShiftImm { .. }
        | SveOp::Pfalse { .. }
        | SveOp::FpCmp { .. }
        | SveOp::FpCmpZero { .. }
        | SveOp::DupImm { .. }
        | SveOp::CpyImm { .. }
        | SveOp::PredIntUnary { .. }
        | SveOp::PredFpUnary { .. }
        | SveOp::HistSeg { .. }
        | SveOp::VecInt { .. }
        | SveOp::PredShiftVec { .. }
        | SveOp::PredUnary { .. }
        | SveOp::PredFpSqrt { .. }
        | SveOp::Cvt { .. }
        | SveOp::PredFpMinMax { .. }
        | SveOp::IntImm { .. }
        | SveOp::LogicalImm { .. }
        | SveOp::DupPattern { .. }
        | SveOp::FcpyImm { .. }
        | SveOp::ShiftImm { .. }
        | SveOp::Asrd { .. }
        | SveOp::PredFpImm { .. }
        | SveOp::FmlaIndexed { .. }
        | SveOp::FmulIndexed { .. }
        | SveOp::PredFpExtra { .. }
        | SveOp::FpRound { .. }
        | SveOp::FpEstimate { .. }
        | SveOp::FpStep { .. }
        | SveOp::Ftsmul { .. }
        | SveOp::Adr { .. }
        | SveOp::Ftssel { .. }
        | SveOp::Ftmad { .. }
        | SveOp::Fexpa { .. }
        | SveOp::MulSame { .. }
        | SveOp::MulLongElem { .. }
        | SveOp::IntDot { .. }
        | SveOp::ComplexInt { .. }
        | SveOp::MatMul { .. }
        | SveOp::ShiftWide { .. }
        | SveOp::PmulVec { .. }
        | SveOp::PmullQuad { .. }
        | SveOp::Xar { .. }
        | SveOp::Rax1 { .. }
        | SveOp::AddCarryLong { .. }
        | SveOp::EorInterleaved { .. }
        | SveOp::BitPerm { .. }
        | SveOp::ComplexAdd { .. }
        | SveOp::PairAccumLong { .. }
        | SveOp::UnsignedEstimate { .. }
        | SveOp::Crypto { .. }
        | SveOp::FpPairwise { .. }
        | SveOp::FpComplexAdd { .. }
        | SveOp::FpComplexMla { .. }
        | SveOp::FpComplexMlaElem { .. }
        | SveOp::FpMulLong { .. }
        | SveOp::BfDot { .. }
        | SveOp::BfMatMul { .. }
        | SveOp::FpPart { .. }
        | SveOp::Flogb { .. }
        | SveOp::Frecpx { .. } => segments(cpu, mem, op),

        // the lanes work by segment, the flags take in the whole predicate
        SveOp::IntCmpReg { pd, pg, esize, .. }
        | SveOp::IntCmpImm { pd, pg, esize, .. }
        | SveOp::Match { pd, pg, esize, .. } => {
            let mask = cpu.regs.read_p(pg);
            segments(cpu, mem, op)?;
            let result = cpu.regs.read_p(pd);
            pred_test(cpu, mask, result, esize);
            Ok(())
        }
        SveOp::PredLogic {
            pd,
            pg,
            pn,
            pm,
            op,
            set_flags,
        } => {
            let mask = cpu.regs.read_p(pg);
            let quiet = SveOp::PredLogic {
                pd,
                pg,
                pn,
                pm,
                op,
                set_flags: false,
            };
            segments(cpu, mem, quiet)?;
            if set_flags {
                let result = cpu.regs.read_p(pd);
                pred_test(cpu, mask, result, 0);
            }
            Ok(())
        }

        // reductions: one result per segment, then the two combined
        SveOp::Addv { vd, .. } => {
            let [low, high] = reduce_segments(cpu, mem, op, vd)?;
            cpu.regs.write_q(vd, u128::from(low.wrapping_add(high)));
            Ok(())
        }
        SveOp::BitReduce { vd, kind, .. } => {
            let [low, high] = reduce_segments(cpu, mem, op, vd)?;
            let result = match kind {
                BitReduceKind::Orv => low | high,
                BitReduceKind::Eorv => low ^ high,
                BitReduceKind::Andv => low & high,
            };
            cpu.regs.write_q(vd, u128::from(result));
            Ok(())
        }
        // a segment with no active lane gives the identity of the operation, so combining stays right
        SveOp::IntReduce { vd, esize, kind, .. } => {
            let [low, high] = reduce_segments(cpu, mem, op, vd)?;
            let bits = 8u32 << esize;
            let signed = |x: u64| sign_extend_u64(x, bits);
            let result = match kind {
                IntReduceKind::Smax => signed(low).max(signed(high)) as u64 & lane_mask(bits),
                IntReduceKind::Smin => signed(low).min(signed(high)) as u64 & lane_mask(bits),
                IntReduceKind::Umax => low.max(high),
                IntReduceKind::Umin => low.min(high),
            };
            cpu.regs.write_q(vd, u128::from(result));
            Ok(())
        }
        // Arm reduces a balanced tree, lower half first: the two segments are its two subtrees
        SveOp::FpReduce { vd, esize, kind, .. } => {
            let [low, high] = reduce_segments(cpu, mem, op, vd)?;
            let bits = 8u32 << esize;
            let f = match esize {
                1 => softfp::F16,
                2 => softfp::F32,
                _ => softfp::F64,
            };
            let env = fp_env(bits, cpu.regs.fpcr);
            let _ = softfp::take_flags();
            let result = match kind {
                FpReduceKind::Faddv => softfp::binop(f, env, BinOp::Add, low, high),
                FpReduceKind::Fmaxnmv => sve_fp_minmax(f, env, low, high, bits, false, true),
                FpReduceKind::Fminnmv => sve_fp_minmax(f, env, low, high, bits, true, true),
                FpReduceKind::Fmaxv => sve_fp_minmax(f, env, low, high, bits, false, false),
                FpReduceKind::Fminv => sve_fp_minmax(f, env, low, high, bits, true, false),
            } & lane_mask(bits);
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(vd, u128::from(result));
            Ok(())
        }

        // the whole vector
        SveOp::Ptest { pg, pn } => {
            let (mask, result) = (cpu.regs.read_p(pg), cpu.regs.read_p(pn));
            pred_test(cpu, mask, result, 0);
            Ok(())
        }
        SveOp::Cntp { rd, pg, pn, esize } => {
            let active = cpu.regs.read_p(pg) & cpu.regs.read_p(pn);
            let count = (0..lanes(esize)).filter(|&i| lane_active(active, i, esize)).count();
            cpu.regs.write_x(rd, count as u64);
            Ok(())
        }
        SveOp::Brk {
            pd,
            pg,
            pn,
            before,
            merging,
            set_flags,
        } => {
            let (mask, source) = (cpu.regs.read_p(pg), cpu.regs.read_p(pn));
            let old = if merging { cpu.regs.read_p(pd) } else { 0 };
            let mut result = 0u32;
            let mut broken = false;
            for byte in 0..VL_BITS / 8 {
                let bit = 1u32 << byte;
                if mask & bit == 0 {
                    result |= old & bit;
                    continue;
                }
                // `BRKB` stops before the first true element, `BRKA` after it
                if before {
                    broken |= source & bit != 0;
                }
                if !broken {
                    result |= bit;
                }
                if !before {
                    broken |= source & bit != 0;
                }
            }
            cpu.regs.write_p(pd, result);
            if set_flags {
                pred_test(cpu, mask, result, 0);
            }
            Ok(())
        }
        SveOp::PermPred {
            pd,
            pn,
            pm,
            esize,
            kind,
        } => {
            // each element owns a `1 << esize`-bit chunk of the predicate
            let bits = 1u32 << esize;
            let (n, m) = (
                pred_chunks(cpu.regs.read_p(pn), bits),
                pred_chunks(cpu.regs.read_p(pm), bits),
            );
            let out = permute_chunks(kind, &n, &m, (VL_BITS / 8 / bits) as usize);
            cpu.regs.write_p(pd, join_pred(&out, bits));
            Ok(())
        }
        SveOp::RevPred { pd, pn, esize } => {
            let bits = 1u32 << esize;
            let mut chunks = pred_chunks(cpu.regs.read_p(pn), bits);
            chunks[..(VL_BITS / 8 / bits) as usize].reverse();
            cpu.regs.write_p(pd, join_pred(&chunks, bits));
            Ok(())
        }
        SveOp::PredUnpack { pd, pn, hi } => {
            let halfwords = VL_BITS / 16;
            let first = if hi { halfwords } else { 0 };
            let source = cpu.regs.read_p(pn);
            let result = (0..halfwords).fold(0, |out, e| out | ((source >> (first + e)) & 1) << (2 * e));
            cpu.regs.write_p(pd, result);
            Ok(())
        }
        SveOp::Perm {
            zd,
            zn,
            zm,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let (n, m) = (
                vec_chunks(cpu.regs.read_z(zn), bits),
                vec_chunks(cpu.regs.read_z(zm), bits),
            );
            let out = permute_chunks(kind, &n, &m, lanes(esize) as usize);
            cpu.regs.write_z(zd, join_vec(&out, bits));
            Ok(())
        }
        SveOp::Rev { zd, zn, esize } => {
            let bits = 8u32 << esize;
            let mut chunks = vec_chunks(cpu.regs.read_z(zn), bits);
            chunks[..lanes(esize) as usize].reverse();
            cpu.regs.write_z(zd, join_vec(&chunks, bits));
            Ok(())
        }
        SveOp::Ext { zdn, zm, imm } => {
            // the vector's worth of bytes from `pos` in `Zm:Zdn`; a position past the vector reads as 0
            let bytes = VL_BITS / 8;
            let pos = if u32::from(imm) < bytes { u32::from(imm) } else { 0 };
            let (low, high) = (cpu.regs.read_z(zdn), cpu.regs.read_z(zm));
            let mut out = [0; 2];
            for i in 0..bytes {
                let at = i + pos;
                let byte = if at < bytes {
                    z_lane(low, at, 8)
                } else {
                    z_lane(high, at - bytes, 8)
                };
                put_lane(&mut out, i, 8, byte);
            }
            cpu.regs.write_z(zdn, out);
            Ok(())
        }
        SveOp::Tbl { zd, zn, zm, esize } => {
            let bits = 8u32 << esize;
            let (table, indices) = (cpu.regs.read_z(zn), cpu.regs.read_z(zm));
            let mut out = [0; 2];
            for i in 0..lanes(esize) {
                let index = z_lane(indices, i, bits);
                if index < u64::from(lanes(esize)) {
                    put_lane(&mut out, i, bits, z_lane(table, index as u32, bits));
                }
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::Tbl2 { zd, zn, zm, esize } | SveOp::Tbx { zd, zn, zm, esize } => {
            let extends = matches!(op, SveOp::Tbx { .. });
            let bits = 8u32 << esize;
            let count = lanes(esize);
            let tables = [cpu.regs.read_z(zn), cpu.regs.read_z((zn + 1) % 32)];
            // `TBX` indexes one register and keeps the lane of `Zd` past it; `TBL` indexes both and gives zero
            let entries = u64::from(if extends { count } else { 2 * count });
            let (old, indices) = (cpu.regs.read_z(zd), cpu.regs.read_z(zm));
            let mut out = [0; 2];
            for i in 0..count {
                let index = z_lane(indices, i, bits);
                let value = if index < entries {
                    let index = index as u32;
                    z_lane(tables[(index / count) as usize], index % count, bits)
                } else if extends {
                    z_lane(old, i, bits)
                } else {
                    0
                };
                put_lane(&mut out, i, bits, value);
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::Unpack {
            zd,
            zn,
            esize,
            unsigned,
            hi,
        } => {
            let bits = 8u32 << esize;
            let half = bits / 2;
            let first = if hi { lanes(esize) } else { 0 };
            let source = cpu.regs.read_z(zn);
            let mut out = [0; 2];
            for i in 0..lanes(esize) {
                let narrow = z_lane(source, first + i, half);
                let wide = if unsigned {
                    narrow
                } else {
                    sign_extend_u64(narrow, half) as u64
                };
                put_lane(&mut out, i, bits, wide);
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::Index {
            zd,
            esize,
            op1_reg,
            op2_reg,
            op1,
            op2,
        } => {
            let operand = |is_reg: bool, field: u8| {
                if is_reg {
                    cpu.regs.read_x(field)
                } else {
                    // a signed 5-bit immediate
                    sign_extend_u64(u64::from(field), 5) as u64
                }
            };
            let (start, step) = (operand(op1_reg, op1), operand(op2_reg, op2));
            let bits = 8u32 << esize;
            let mut out = [0; 2];
            for i in 0..lanes(esize) {
                put_lane(&mut out, i, bits, start.wrapping_add(step.wrapping_mul(u64::from(i))));
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::DupElem { zd, zn, esize, index } => {
            let source = cpu.regs.read_z(zn);
            let index = u32::from(index);
            // an index past the vector gives zero; `esize` 4 is a whole quadword
            let segment = if esize == 4 {
                source.get(index as usize).copied().unwrap_or(0)
            } else if index < lanes(esize) {
                broadcast_u64(z_lane(source, index, 8u32 << esize), esize)
            } else {
                0
            };
            cpu.regs.write_z(zd, [segment; 2]);
            Ok(())
        }
        SveOp::CountVec {
            zdn,
            esize,
            pattern,
            mul,
            dec,
            saturate,
        } => {
            let bits = 8u32 << esize;
            let count = i128::from(decode_pred_count(pattern, u64::from(lanes(esize))) * u64::from(mul));
            let delta = if dec { -count } else { count };
            let source = cpu.regs.read_z(zdn);
            let mut out = [0; 2];
            for i in 0..lanes(esize) {
                let lane = z_lane(source, i, bits);
                let value = match saturate {
                    None => lane.wrapping_add(delta as u64),
                    Some(unsigned) => sat_add(lane, delta, bits, unsigned),
                };
                put_lane(&mut out, i, bits, value);
            }
            cpu.regs.write_z(zdn, out);
            Ok(())
        }
        SveOp::HistCnt { zd, pg, zn, zm, esize } => {
            let bits = 8u32 << esize;
            let pred = cpu.regs.read_p(pg);
            let (n, m) = (cpu.regs.read_z(zn), cpu.regs.read_z(zm));
            let mut out = [0; 2];
            for e in (0..lanes(esize)).filter(|&e| lane_active(pred, e, esize)) {
                let x = z_lane(n, e, bits);
                let count = (0..=e)
                    .filter(|&i| lane_active(pred, i, esize) && z_lane(m, i, bits) == x)
                    .count();
                put_lane(&mut out, e, bits, count as u64);
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::CpyScalar {
            zd,
            pg,
            rn,
            esize,
            simd,
        } => {
            let bits = 8u32 << esize;
            let value = if simd {
                cpu.regs.read_q(rn) as u64
            } else {
                cpu.regs.read_x_or_sp(rn)
            };
            let pred = cpu.regs.read_p(pg);
            let old = cpu.regs.read_z(zd);
            let mut out = [0; 2];
            for i in 0..lanes(esize) {
                let lane = if lane_active(pred, i, esize) {
                    value
                } else {
                    z_lane(old, i, bits)
                };
                put_lane(&mut out, i, bits, lane);
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::Compact { zd, pg, zn, esize } => {
            let bits = 8u32 << esize;
            let pred = cpu.regs.read_p(pg);
            let source = cpu.regs.read_z(zn);
            let mut out = [0; 2];
            for (to, from) in (0..lanes(esize)).filter(|&i| lane_active(pred, i, esize)).enumerate() {
                put_lane(&mut out, to as u32, bits, z_lane(source, from, bits));
            }
            cpu.regs.write_z(zd, out);
            Ok(())
        }
        SveOp::Last {
            rdn,
            pg,
            zm,
            esize,
            after,
            conditional,
            dest,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let count = lanes(esize);
            let pred = cpu.regs.read_p(pg);
            let found = (0..count).rev().find(|&i| lane_active(pred, i, esize));
            // with nothing active, "after" means lane 0 and "at" the final lane; the conditional forms take neither
            let index = match found {
                Some(i) if after => (i + 1) % count,
                Some(i) => i,
                None if after => 0,
                None => count - 1,
            };
            let element = z_lane(cpu.regs.read_z(zm), index, bits);
            let keep = conditional && found.is_none();
            match dest {
                LastDest::Gpr => {
                    if rdn != 31 {
                        let value = if keep { cpu.regs.read_x(rdn) & mask } else { element };
                        cpu.regs.write_x(rdn, value);
                    }
                }
                LastDest::Fp => {
                    let value = if keep {
                        cpu.regs.read_q(rdn) as u64 & mask
                    } else {
                        element
                    };
                    cpu.regs.write_q(rdn, u128::from(value));
                }
                LastDest::Vector => {
                    if !keep {
                        cpu.regs.write_z(rdn, [broadcast_u64(element, esize); 2]);
                    }
                }
            }
            Ok(())
        }
    }
}

/// How many lanes of `esize` a vector holds.
fn lanes(esize: u8) -> u32 {
    (VL_BITS / 8) >> esize
}

/// Runs a segment-wise instruction on each 128-bit half. It touches no memory, so neither run can stop half way.
fn segments(cpu: &mut Cpu, mem: &mut Memory, op: SveOp) -> Result<(), CpuError> {
    let (high_v, high_p) = (cpu.regs.v_hi, cpu.regs.p_hi);
    cpu.regs.set_vl_bytes(VL_BYTES_128);
    let low = exec_vl(cpu, mem, op);
    let (low_v, low_p) = (cpu.regs.v, cpu.regs.p);
    (cpu.regs.v, cpu.regs.p) = (high_v, high_p);
    let high = exec_vl(cpu, mem, op);
    (cpu.regs.v_hi, cpu.regs.p_hi) = (cpu.regs.v, cpu.regs.p);
    (cpu.regs.v, cpu.regs.p) = (low_v, low_p);
    cpu.regs.set_vl_bytes(VL_BYTES_256);
    low.and(high)
}

/// The result of a reduction over each segment: the lower one, then the upper one.
fn reduce_segments(cpu: &mut Cpu, mem: &mut Memory, op: SveOp, vd: u8) -> Result<[u64; 2], CpuError> {
    segments(cpu, mem, op)?;
    Ok(cpu.regs.read_z(vd).map(|half| half as u64))
}

/// The elements of a whole vector, at most 32 of them.
fn vec_chunks(z: [u128; 2], bits: u32) -> [u64; 32] {
    std::array::from_fn(|i| {
        if (i as u32) < VL_BITS / bits {
            z_lane(z, i as u32, bits)
        } else {
            0
        }
    })
}

fn join_vec(chunks: &[u64; 32], bits: u32) -> [u128; 2] {
    let mut out = [0; 2];
    for (i, &chunk) in chunks.iter().enumerate().take((VL_BITS / bits) as usize) {
        put_lane(&mut out, i as u32, bits, chunk);
    }
    out
}

/// A predicate as chunks of `bits` bits, one per vector element.
fn pred_chunks(pred: u32, bits: u32) -> [u64; 32] {
    std::array::from_fn(|i| {
        if (i as u32) < VL_BITS / 8 / bits {
            u64::from(pred >> (i as u32 * bits)) & lane_mask(bits)
        } else {
            0
        }
    })
}

fn join_pred(chunks: &[u64; 32], bits: u32) -> u32 {
    (0..VL_BITS / 8 / bits).fold(0, |out, i| out | (chunks[i as usize] as u32) << (i * bits))
}
