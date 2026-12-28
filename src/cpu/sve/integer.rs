//! The SVE and SVE2 integer, predicate, permute and crypto instructions outside the auto-vectorisation subset
//! (#648) that are neither loads, stores nor multiplies. The ones that see the whole vector (`INSR`, `SPLICE`,
//! constructive `EXT` and the predicate breaks) are written in terms of the vector length, so they run at 128 and
//! 256 bits from here; the others work on each 128-bit segment alone.

use super::{ShiftKind, SveOp, lane_active, lane_mask, pred_test, pred_test_all_mask, put_lane, shift_by_amount};
use super::{sign_extend_u64, z_lane};
use crate::cpu::instructions::Sm3Op;
use crate::cpu::interpreter::Cpu;
use crate::cpu::{simd, simd_crypto};

/// `BEXT`, `BDEP` and `BGRP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitPermOp {
    Bext,
    Bdep,
    Bgrp,
}

/// The SVE forms of the AES and SM4 instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SveCryptoOp {
    Aese,
    Aesd,
    Aesmc,
    Aesimc,
    Sm4e,
    Sm4ekey,
}

pub(super) fn decode(raw: u32) -> Option<SveOp> {
    match raw >> 24 {
        0x04 => decode_04(raw),
        0x05 => decode_05(raw),
        0x25 => decode_25(raw),
        0x44 => decode_44(raw),
        0x45 => decode_45(raw),
        _ => None,
    }
}

fn reg(raw: u32, at: u32) -> u8 {
    ((raw >> at) & 31) as u8
}

fn pred(raw: u32, at: u32) -> u8 {
    ((raw >> at) & 15) as u8
}

fn decode_04(raw: u32) -> Option<SveOp> {
    let (zd, zn, zm) = (reg(raw, 0), reg(raw, 5), reg(raw, 16));
    let size = ((raw >> 22) & 3) as u8;
    // Unpredicated shifts by the 64-bit element of `Zm` that overlaps each lane.
    if raw & 0xFF20_F000 == 0x0420_8000 && size != 3 {
        let kind = match (raw >> 10) & 3 {
            0 => ShiftKind::Asr,
            1 => ShiftKind::Lsr,
            3 => ShiftKind::Lsl,
            _ => return None,
        };
        return Some(SveOp::ShiftWide {
            zd,
            zn,
            zm,
            esize: size,
            kind,
        });
    }
    if raw & 0xFFE0_FC00 == 0x0420_6400 {
        return Some(SveOp::PmulVec { zd, zn, zm });
    }
    // `XAR`: the element size and the rotation share the seven bits `tszh:tszl:imm3`.
    if raw & 0xFF20_FC00 == 0x0420_3400 {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 19) & 3);
        if tsz == 0 {
            return None;
        }
        let esize = (31 - tsz.leading_zeros()) as u8;
        let amount = (16u32 << esize) - ((tsz << 3) | ((raw >> 16) & 7));
        return Some(SveOp::Xar {
            zdn: zd,
            zm: zn,
            esize,
            shift: amount as u8,
        });
    }
    None
}

fn decode_05(raw: u32) -> Option<SveOp> {
    let (zd, zn) = (reg(raw, 0), reg(raw, 5));
    let esize = ((raw >> 22) & 3) as u8;
    // `EXT` (constructive): the two sources are consecutive registers.
    if raw & 0xFFE0_E000 == 0x0560_0000 {
        return Some(SveOp::ExtPair {
            zd,
            zn,
            imm: ((((raw >> 16) & 31) << 3) | ((raw >> 10) & 7)) as u8,
        });
    }
    // `SPLICE`: destructive (second source `Zm`) and constructive (two consecutive registers).
    if raw & 0xFF3F_E000 == 0x052C_8000 {
        return Some(SveOp::Splice {
            zd,
            zn: zd,
            zm: zn,
            pv: ((raw >> 10) & 7) as u8,
            esize,
            pair: false,
        });
    }
    if raw & 0xFF3F_E000 == 0x052D_8000 {
        return Some(SveOp::Splice {
            zd,
            zn,
            zm: (zn + 1) % 32,
            pv: ((raw >> 10) & 7) as u8,
            esize,
            pair: true,
        });
    }
    // `INSR` from a general register (bit 20 clear) or a SIMD and floating-point one.
    if raw & 0xFF2F_FC00 == 0x0524_3800 {
        return Some(SveOp::Insert {
            zdn: zd,
            rm: zn,
            esize,
            from_simd: raw & (1 << 20) != 0,
        });
    }
    None
}

fn decode_25(raw: u32) -> Option<SveOp> {
    // `BRKPA`/`BRKPB`, with `S` in bit 22 and B in bit 4.
    if raw & 0xFFB0_C200 == 0x2500_C000 {
        return Some(SveOp::BrkPair {
            pd: pred(raw, 0),
            pg: pred(raw, 10),
            pn: pred(raw, 5),
            pm: pred(raw, 16),
            before: raw & (1 << 4) != 0,
            set_flags: raw & (1 << 22) != 0,
        });
    }
    // `BRKN`/`BRKNS`.
    if raw & 0xFFBF_C210 == 0x2518_4000 {
        return Some(SveOp::BrkNext {
            pdm: pred(raw, 0),
            pg: pred(raw, 10),
            pn: pred(raw, 5),
            set_flags: raw & (1 << 22) != 0,
        });
    }
    if raw & 0xFF3F_FE10 == 0x2519_C400 {
        return Some(SveOp::Pnext {
            pdn: pred(raw, 0),
            pg: pred(raw, 5),
            esize: ((raw >> 22) & 3) as u8,
        });
    }
    // `CTERMEQ`/`CTERMNE`.
    if raw & 0xFFA0_FC0F == 0x25A0_2000 {
        return Some(SveOp::Cterm {
            rn: reg(raw, 5),
            rm: reg(raw, 16),
            sf: raw & (1 << 22) != 0,
            ne: raw & (1 << 4) != 0,
        });
    }
    None
}

fn decode_44(raw: u32) -> Option<SveOp> {
    let (zd, zn) = (reg(raw, 0), reg(raw, 5));
    let size = ((raw >> 22) & 3) as u8;
    let pg = ((raw >> 10) & 7) as u8;
    // `SADALP`/`UADALP`.
    if raw & 0xFF3E_E000 == 0x4404_A000 && size != 0 {
        return Some(SveOp::PairAccumLong {
            zda: zd,
            pg,
            zn,
            esize: size,
            signed: raw & (1 << 16) == 0,
        });
    }
    // `URECPE`/`URSQRTE`, `.S` only.
    if raw & 0xFFFE_E000 == 0x4480_A000 {
        return Some(SveOp::UnsignedEstimate {
            zd,
            pg,
            zn,
            rsqrt: raw & (1 << 16) != 0,
        });
    }
    None
}

fn decode_45(raw: u32) -> Option<SveOp> {
    let (zd, zn, zm) = (reg(raw, 0), reg(raw, 5), reg(raw, 16));
    let size = ((raw >> 22) & 3) as u8;
    let crypto = |op, zd, zn, zm| Some(SveOp::Crypto { zd, zn, zm, op });
    match raw & 0xFFFF_FC00 {
        0x4520_E000 if zn == 0 => return crypto(SveCryptoOp::Aesmc, zd, zd, 0),
        0x4520_E400 if zn == 0 => return crypto(SveCryptoOp::Aesimc, zd, zd, 0),
        0x4522_E000 => return crypto(SveCryptoOp::Aese, zd, zd, zn),
        0x4522_E400 => return crypto(SveCryptoOp::Aesd, zd, zd, zn),
        0x4523_E000 => return crypto(SveCryptoOp::Sm4e, zd, zd, zn),
        _ => {}
    }
    if raw & 0xFFE0_FC00 == 0x4520_F000 {
        return crypto(SveCryptoOp::Sm4ekey, zd, zn, zm);
    }
    if raw & 0xFFE0_FC00 == 0x4520_F400 {
        return Some(SveOp::Rax1 { zd, zn, zm });
    }
    // `ADCLB`/`T` and `SBCLB`/`T`: bit 23 subtracts, bit 22 picks `.D` over `.S`.
    if raw & 0xFF20_F800 == 0x4500_D000 {
        return Some(SveOp::AddCarryLong {
            zda: zd,
            zn,
            zm,
            esize: 2 + (size & 1),
            top: raw & (1 << 10) != 0,
            sub: size & 2 != 0,
        });
    }
    // `EORBT` (bit 10 clear) and `EORTB`.
    if raw & 0xFF20_F800 == 0x4500_9000 {
        return Some(SveOp::EorInterleaved {
            zd,
            zn,
            zm,
            esize: size,
            tb: raw & (1 << 10) != 0,
        });
    }
    if raw & 0xFF20_F000 == 0x4500_B000 {
        let op = match (raw >> 10) & 3 {
            0 => BitPermOp::Bext,
            1 => BitPermOp::Bdep,
            2 => BitPermOp::Bgrp,
            _ => return None,
        };
        return Some(SveOp::BitPerm {
            zd,
            zn,
            zm,
            esize: size,
            op,
        });
    }
    // `PMULLB`/`PMULLT` with a 128-bit result; the `.H` and `.D` forms are decoded with the other long multiplies.
    if raw & 0xFFE0_F800 == 0x4500_6800 {
        return Some(SveOp::PmullQuad {
            zd,
            zn,
            zm,
            top: raw & (1 << 10) != 0,
        });
    }
    // `CADD` (bit 16 clear) and `SQCADD`.
    if raw & 0xFF3E_F800 == 0x4500_D800 {
        return Some(SveOp::ComplexAdd {
            zdn: zd,
            zm: zn,
            esize: size,
            rot90: raw & (1 << 10) == 0,
            saturating: raw & (1 << 16) != 0,
        });
    }
    None
}

/// The number of `1 << esize`-byte elements in the vector.
fn lanes(cpu: &Cpu, esize: u8) -> u32 {
    (cpu.regs.vl_bytes() as u32) >> esize
}

/// Arm `LastActive`: the highest byte that `mask` governs is also set in `source`.
fn last_active(mask: u32, source: u32) -> bool {
    mask != 0 && source & (1 << (31 - mask.leading_zeros())) != 0
}

/// Applies `f` to every `bits`-wide lane of a 128-bit segment.
fn map_lanes(bits: u32, f: impl Fn(u32) -> u64) -> u128 {
    (0..128 / bits).fold(0, |out, e| out | (u128::from(f(e) & lane_mask(bits)) << (e * bits)))
}

fn lane(v: u128, bits: u32, e: u32) -> u64 {
    ((v >> (e * bits)) as u64) & lane_mask(bits)
}

fn bit_permute(op: BitPermOp, value: u64, mask: u64, bits: u32) -> u64 {
    // Gather the value bits selected by `mask`, or with `BGRP` also the others, above them.
    let extract = |mask: u64| {
        (0..bits)
            .filter(|&i| mask & (1 << i) != 0)
            .enumerate()
            .fold((0u64, 0u32), |(out, n), (at, i)| {
                (out | (((value >> i) & 1) << at), n + 1)
            })
    };
    match op {
        BitPermOp::Bext => extract(mask).0,
        BitPermOp::Bdep => (0..bits)
            .filter(|&i| mask & (1 << i) != 0)
            .enumerate()
            .fold(0, |out, (from, i)| out | (((value >> from) & 1) << i)),
        BitPermOp::Bgrp => {
            let (low, count) = extract(mask);
            let (high, _) = extract(!mask & lane_mask(bits));
            low | high.checked_shl(count).unwrap_or(0)
        }
    }
}

/// Instructions that work on one 128-bit segment at a time.
pub(super) fn exec(cpu: &mut Cpu, op: SveOp) {
    match op {
        SveOp::ShiftWide {
            zd,
            zn,
            zm,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = map_lanes(bits, |e| {
                shift_by_amount(kind, lane(n, bits, e), lane(m, 64, e * bits / 64), bits)
            });
            cpu.regs.write_q(zd, out);
        }
        SveOp::PmulVec { zd, zn, zm } => {
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = map_lanes(8, |e| carryless(lane(n, 8, e), lane(m, 8, e)) as u64);
            cpu.regs.write_q(zd, out);
        }
        SveOp::PmullQuad { zd, zn, zm, top } => {
            let e = u32::from(top);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            cpu.regs.write_q(zd, carryless(lane(n, 64, e), lane(m, 64, e)));
        }
        SveOp::Xar { zdn, zm, esize, shift } => {
            let bits = 8u32 << esize;
            let (n, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let out = map_lanes(bits, |e| {
                let x = lane(n, bits, e) ^ lane(m, bits, e);
                let by = u32::from(shift) % bits;
                if by == 0 { x } else { (x >> by) | (x << (bits - by)) }
            });
            cpu.regs.write_q(zdn, out);
        }
        SveOp::Rax1 { zd, zn, zm } => {
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = map_lanes(64, |e| lane(n, 64, e) ^ lane(m, 64, e).rotate_left(1));
            cpu.regs.write_q(zd, out);
        }
        SveOp::AddCarryLong {
            zda,
            zn,
            zm,
            esize,
            top,
            sub,
        } => {
            let bits = 8u32 << esize;
            let (acc, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for pair in 0..64 / bits {
                let mut addend = lane(n, bits, 2 * pair + u32::from(top));
                if sub {
                    addend = !addend & lane_mask(bits);
                }
                let carry = lane(m, bits, 2 * pair + 1) & 1;
                let sum = u128::from(lane(acc, bits, 2 * pair)) + u128::from(addend) + u128::from(carry);
                // The sum is at most `bits + 1` wide: the low lane is the result, the next one the carry out.
                out |= sum << (2 * pair * bits);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::EorInterleaved { zd, zn, zm, esize, tb } => {
            let bits = 8u32 << esize;
            let (d, n, m) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            // `BT` writes the even lanes from even `Zn` and odd `Zm`; `TB` the odd lanes the other way round.
            let written = u32::from(tb);
            let out = map_lanes(bits, |e| {
                if e % 2 == written {
                    lane(n, bits, e) ^ lane(m, bits, e ^ 1)
                } else {
                    lane(d, bits, e)
                }
            });
            cpu.regs.write_q(zd, out);
        }
        SveOp::BitPerm { zd, zn, zm, esize, op } => {
            let bits = 8u32 << esize;
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = map_lanes(bits, |e| bit_permute(op, lane(n, bits, e), lane(m, bits, e), bits));
            cpu.regs.write_q(zd, out);
        }
        SveOp::ComplexAdd {
            zdn,
            zm,
            esize,
            rot90,
            saturating,
        } => {
            let bits = 8u32 << esize;
            let (n, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let signed = |v, e| i128::from(sign_extend_u64(lane(v, bits, e), bits));
            let out = map_lanes(bits, |e| {
                // Adding `i * m` or `-i * m`: each part takes the other part of `m`, one of them negated.
                let other = signed(m, e ^ 1);
                let negate = (e % 2 == 0) == rot90;
                let sum = signed(n, e) + if negate { -other } else { other };
                let max = (1i128 << (bits - 1)) - 1;
                (if saturating { sum.clamp(-max - 1, max) } else { sum }) as u64
            });
            cpu.regs.write_q(zdn, out);
        }
        SveOp::PairAccumLong {
            zda,
            pg,
            zn,
            esize,
            signed,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (d, n, mask) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_p(pg));
            let extend = |e| {
                let x = lane(n, narrow, e);
                if signed { sign_extend_u64(x, narrow) as u64 } else { x }
            };
            let out = map_lanes(wide, |e| {
                let old = lane(d, wide, e);
                if lane_active(mask, e, esize) {
                    old.wrapping_add(extend(2 * e)).wrapping_add(extend(2 * e + 1))
                } else {
                    old
                }
            });
            cpu.regs.write_q(zda, out);
        }
        SveOp::UnsignedEstimate { zd, pg, zn, rsqrt } => {
            let (d, n, mask) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn), cpu.regs.read_p(pg));
            let out = map_lanes(32, |e| {
                if !lane_active(mask, e, 2) {
                    return lane(d, 32, e);
                }
                let x = lane(n, 32, e) as u32;
                u64::from(if rsqrt { simd::ursqrte(x) } else { simd::urecpe(x) })
            });
            cpu.regs.write_q(zd, out);
        }
        SveOp::Crypto { zd, zn, zm, op } => {
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let out = match op {
                SveCryptoOp::Aese => simd_crypto::aese(n, m),
                SveCryptoOp::Aesd => simd_crypto::aesd(n, m),
                SveCryptoOp::Aesmc => simd_crypto::aesmc(n),
                SveCryptoOp::Aesimc => simd_crypto::aesimc(n),
                SveCryptoOp::Sm4e => simd_crypto::sm3(Sm3Op::Sm4e, n, m, 0, 0),
                SveCryptoOp::Sm4ekey => simd_crypto::sm3(Sm3Op::Sm4ekey, 0, n, m, 0),
            };
            cpu.regs.write_q(zd, out);
        }
        _ => unreachable!("not a segment-wise SVE integer form: {op:?}"),
    }
}

/// Carry-less (polynomial) product.
fn carryless(a: u64, b: u64) -> u128 {
    (0..64)
        .filter(|&bit| (b >> bit) & 1 != 0)
        .fold(0, |out, bit| out ^ (u128::from(a) << bit))
}

/// Instructions that see the whole vector or the general registers.
pub(super) fn exec_whole(cpu: &mut Cpu, op: SveOp) {
    match op {
        SveOp::ExtPair { zd, zn, imm } => {
            let bytes = cpu.regs.vl_bytes() as u32;
            let pos = if u32::from(imm) < bytes { u32::from(imm) } else { 0 };
            let (low, high) = (cpu.regs.read_z(zn), cpu.regs.read_z((zn + 1) % 32));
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
            cpu.regs.write_z(zd, out);
        }
        SveOp::Splice {
            zd,
            zn,
            zm,
            pv,
            esize,
            pair: _,
        } => {
            let (bits, count) = (8u32 << esize, lanes(cpu, esize));
            let mask = cpu.regs.read_p(pv);
            let (first, second) = (cpu.regs.read_z(zn), cpu.regs.read_z(zm));
            let mut out = [0; 2];
            let mut at = 0;
            // The elements of the first source from the first active one to the last, then the second from its start.
            if let Some(last) = (0..count).rev().find(|&e| lane_active(mask, e, esize)) {
                let start = (0..=last).find(|&e| lane_active(mask, e, esize)).unwrap_or(last);
                for e in start..=last {
                    put_lane(&mut out, at, bits, z_lane(first, e, bits));
                    at += 1;
                }
            }
            for e in 0..count - at {
                put_lane(&mut out, at + e, bits, z_lane(second, e, bits));
            }
            cpu.regs.write_z(zd, out);
        }
        SveOp::Insert {
            zdn,
            rm,
            esize,
            from_simd,
        } => {
            let (bits, count) = (8u32 << esize, lanes(cpu, esize));
            let scalar = if from_simd {
                cpu.regs.read_q(rm) as u64
            } else {
                cpu.regs.read_x(rm)
            };
            let old = cpu.regs.read_z(zdn);
            let mut out = [0; 2];
            put_lane(&mut out, 0, bits, scalar & lane_mask(bits));
            for e in 1..count {
                put_lane(&mut out, e, bits, z_lane(old, e - 1, bits));
            }
            cpu.regs.write_z(zdn, out);
        }
        SveOp::BrkPair {
            pd,
            pg,
            pn,
            pm,
            before,
            set_flags,
        } => {
            let (mask, n, m) = (cpu.regs.read_p(pg), cpu.regs.read_p(pn), cpu.regs.read_p(pm));
            let mut alive = last_active(mask, n);
            let mut result = 0;
            for byte in (0..cpu.regs.vl_bytes() as u32).filter(|&byte| mask & (1 << byte) != 0) {
                let found = m & (1 << byte) != 0;
                if before {
                    alive &= !found;
                }
                if alive {
                    result |= 1 << byte;
                }
                if !before {
                    alive &= !found;
                }
            }
            cpu.regs.write_p(pd, result);
            if set_flags {
                pred_test(cpu, mask, result, 0);
            }
        }
        SveOp::BrkNext { pdm, pg, pn, set_flags } => {
            let (mask, n) = (cpu.regs.read_p(pg), cpu.regs.read_p(pn));
            let result = if last_active(mask, n) { cpu.regs.read_p(pdm) } else { 0 };
            cpu.regs.write_p(pdm, result);
            if set_flags {
                // `BRKNS` tests against every byte, not against `Pg`.
                pred_test_all_mask(cpu, result, 0);
            }
        }
        SveOp::Pnext { pdn, pg, esize } => {
            let (mask, current) = (cpu.regs.read_p(pg), cpu.regs.read_p(pdn));
            let count = lanes(cpu, esize);
            // The first element active in `Pg` after the last one set in `Pdn`.
            let start = (0..count)
                .rev()
                .find(|&e| lane_active(current, e, esize))
                .map_or(0, |e| e + 1);
            let result = (start..count)
                .find(|&e| lane_active(mask, e, esize))
                .map_or(0, |e| 1u32 << (e << esize));
            cpu.regs.write_p(pdn, result);
            pred_test(cpu, mask, result, esize);
        }
        SveOp::Cterm { rn, rm, sf, ne } => {
            let width = if sf { u64::MAX } else { u64::from(u32::MAX) };
            let equal = cpu.regs.read_x(rn) & width == cpu.regs.read_x(rm) & width;
            // N is set when the loop must end; V when it goes on but the last `WHILE` did not report the last lane.
            let term = equal != ne;
            let v = !term && !cpu.regs.pstate.c;
            cpu.regs.pstate.n = term;
            cpu.regs.pstate.v = v;
        }
        _ => unreachable!("not a whole-vector SVE integer form: {op:?}"),
    }
}
