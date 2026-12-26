//! The floating-point forms and `PFIRST` that Arm's SVE maths library uses beyond the auto-vectorisation subset
//! (#648): indexed multiplies, the remaining predicated operations, absolute and unordered compares, rounding to an
//! integral value, the reciprocal estimates and steps, and the trigonometric and exponential helpers.

use super::{FpExtraOp, FpRoundMode, SveOp, lane_active, lane_mask, pred_test, sign_extend_u64};
use crate::cpu::instructions::SimdFpOp2;
use crate::cpu::interpreter::Cpu;
use crate::cpu::registers::FPSR_MASK;
use crate::cpu::simd::{self, Rm, fp_env};
use crate::cpu::softfp::{self, BinOp, Env, Fmt};

/// `FEXPA` fraction fields: 2^(i/32) for half, 2^(i/64) for single and double, rounded to nearest.
#[rustfmt::skip]
const FEXPA_H: [u64; 32] = [
    0x000, 0x016, 0x02D, 0x045, 0x05D, 0x075, 0x08E, 0x0A8,
    0x0C2, 0x0DC, 0x0F8, 0x114, 0x130, 0x14D, 0x16B, 0x189,
    0x1A8, 0x1C8, 0x1E8, 0x209, 0x22B, 0x24E, 0x271, 0x295,
    0x2BA, 0x2E0, 0x306, 0x32E, 0x356, 0x37F, 0x3A9, 0x3D4,
];
#[rustfmt::skip]
const FEXPA_S: [u64; 64] = [
    0x000000, 0x0164D2, 0x02CD87, 0x043A29, 0x05AAC3, 0x071F62, 0x08980F, 0x0A14D5,
    0x0B95C2, 0x0D1ADF, 0x0EA43A, 0x1031DC, 0x11C3D3, 0x135A2B, 0x14F4F0, 0x16942D,
    0x1837F0, 0x19E046, 0x1B8D3A, 0x1D3EDA, 0x1EF532, 0x20B051, 0x227043, 0x243516,
    0x25FED7, 0x27CD94, 0x29A15B, 0x2B7A3A, 0x2D583F, 0x2F3B79, 0x3123F6, 0x3311C4,
    0x3504F3, 0x36FD92, 0x38FBAF, 0x3AFF5B, 0x3D08A4, 0x3F179A, 0x412C4D, 0x4346CD,
    0x45672A, 0x478D75, 0x49B9BE, 0x4BEC15, 0x4E248C, 0x506334, 0x52A81E, 0x54F35B,
    0x5744FD, 0x599D16, 0x5BFBB8, 0x5E60F5, 0x60CCDF, 0x633F89, 0x65B907, 0x68396A,
    0x6AC0C7, 0x6D4F30, 0x6FE4BA, 0x728177, 0x75257D, 0x77D0DF, 0x7A83B3, 0x7D3E0C,
];
#[rustfmt::skip]
const FEXPA_D: [u64; 64] = [
    0x0000000000000, 0x02C9A3E778061, 0x059B0D3158574, 0x0874518759BC8,
    0x0B5586CF9890F, 0x0E3EC32D3D1A2, 0x11301D0125B51, 0x1429AAEA92DE0,
    0x172B83C7D517B, 0x1A35BEB6FCB75, 0x1D4873168B9AA, 0x2063B88628CD6,
    0x2387A6E756238, 0x26B4565E27CDD, 0x29E9DF51FDEE1, 0x2D285A6E4030B,
    0x306FE0A31B715, 0x33C08B26416FF, 0x371A7373AA9CB, 0x3A7DB34E59FF7,
    0x3DEA64C123422, 0x4160A21F72E2A, 0x44E086061892D, 0x486A2B5C13CD0,
    0x4BFDAD5362A27, 0x4F9B2769D2CA7, 0x5342B569D4F82, 0x56F4736B527DA,
    0x5AB07DD485429, 0x5E76F15AD2148, 0x6247EB03A5585, 0x6623882552225,
    0x6A09E667F3BCD, 0x6DFB23C651A2F, 0x71F75E8EC5F74, 0x75FEB564267C9,
    0x7A11473EB0187, 0x7E2F336CF4E62, 0x82589994CCE13, 0x868D99B4492ED,
    0x8ACE5422AA0DB, 0x8F1AE99157736, 0x93737B0CDC5E5, 0x97D829FDE4E50,
    0x9C49182A3F090, 0xA0C667B5DE565, 0xA5503B23E255D, 0xA9E6B5579FDBF,
    0xAE89F995AD3AD, 0xB33A2B84F15FB, 0xB7F76F2FB5E47, 0xBCC1E904BC1D2,
    0xC199BDD85529C, 0xC67F12E57D14B, 0xCB720DCEF9069, 0xD072D4A07897C,
    0xD5818DCFBA487, 0xDA9E603DB3285, 0xDFC97337B9B5F, 0xE502EE78B3FF6,
    0xEA4AFA2A490DA, 0xEFA1BEE615A27, 0xF50765B6E4540, 0xFA7C1819E90D8,
];

/// `FTMAD` coefficients: entries 0 to 7 for a `Zm` element with a clear sign bit, 8 to 15 for a set one.
#[rustfmt::skip]
const FTMAD_H: [u64; 16] = [
    0x3C00, 0xB155, 0x2030, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x3C00, 0xB800, 0x293A, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
];
#[rustfmt::skip]
const FTMAD_S: [u64; 16] = [
    0x3F800000, 0xBE2AAAAB, 0x3C088886, 0xB95008B9, 0x36369D6D, 0x00000000, 0x00000000, 0x00000000,
    0x3F800000, 0xBF000000, 0x3D2AAAA6, 0xBAB60705, 0x37CD37CC, 0x00000000, 0x00000000, 0x00000000,
];
#[rustfmt::skip]
const FTMAD_D: [u64; 16] = [
    0x3FF0000000000000, 0xBFC5555555555543, 0x3F8111111110F30C, 0xBF2A01A019B92FC6,
    0x3EC71DE351F3D22B, 0xBE5AE5E2B60F7B91, 0x3DE5D8408868552F, 0x0000000000000000,
    0x3FF0000000000000, 0xBFE0000000000000, 0x3FA5555555555536, 0xBF56C16C16C13A0B,
    0x3EFA01A019B1E8D8, 0xBE927E4F7282F468, 0x3E21EE96D2641B13, 0xBDA8F76380FBB401,
];

pub(super) fn decode(raw: u32) -> Option<SveOp> {
    let zd = (raw & 31) as u8;
    let zn = ((raw >> 5) & 31) as u8;
    let zm = ((raw >> 16) & 31) as u8;
    let pg = ((raw >> 10) & 7) as u8;
    let esize = ((raw >> 22) & 3) as u8;
    // PFIRST <Pdn>.B, <Pg>, <Pdn>.B
    if raw & 0xFFFF_FE10 == 0x2558_C000 {
        return Some(SveOp::Pfirst {
            pg: ((raw >> 5) & 15) as u8,
            pdn: (raw & 15) as u8,
        });
    }
    // FMLA, FMLS and FMUL (indexed). Half precision takes its top index bit from bit 22.
    if raw & 0xFF20_F800 == 0x6420_0000 || raw & 0xFF20_FC00 == 0x6420_2000 {
        let (esize, zm, index) = match esize {
            0 | 1 => (1, (raw >> 16) & 7, ((raw >> 19) & 3) | ((raw >> 20) & 4)),
            2 => (2, (raw >> 16) & 7, (raw >> 19) & 3),
            _ => (3, (raw >> 16) & 15, (raw >> 20) & 1),
        };
        let (zm, index) = (zm as u8, index as u8);
        return Some(if raw & 0x2000 == 0 {
            SveOp::FmlaIndexed {
                zda: zd,
                zn,
                zm,
                index,
                esize,
                sub: raw & 0x400 != 0,
            }
        } else {
            SveOp::FmulIndexed {
                zd,
                zn,
                zm,
                index,
                esize,
            }
        });
    }
    // Element size 0 is BFloat16 or unallocated in everything below.
    if esize == 0 {
        return None;
    }
    if raw & 0xFF3F_FC00 == 0x0420_B800 {
        return Some(SveOp::Fexpa { zd, zn, esize });
    }
    if raw & 0xFF20_FC00 == 0x0420_B000 {
        return Some(SveOp::Ftssel { zd, zn, zm, esize });
    }
    if raw & 0xFF20_0000 != 0x6500_0000 {
        return None;
    }
    if raw & 0x0030_E000 == 0x0000_8000 {
        // the predicated forms have their second source where the others have `Zn`
        let (zdn, zm) = (zd, zn);
        let extra = |op| Some(SveOp::PredFpExtra { zdn, pg, zm, esize, op });
        let plain = |op| Some(SveOp::PredFp { zdn, pg, zm, esize, op });
        return match (raw >> 16) & 15 {
            3 => extra(FpExtraOp::Subr),
            8 => extra(FpExtraOp::Abd),
            9 => extra(FpExtraOp::Scale),
            10 => plain(BinOp::Mulx),
            12 => extra(FpExtraOp::Divr),
            13 => plain(BinOp::Div),
            _ => None,
        };
    }
    if raw & 0x0038_E000 == 0x0000_A000 {
        let mode = match (raw >> 16) & 7 {
            0 => FpRoundMode::Nearest,
            1 => FpRoundMode::Up,
            2 => FpRoundMode::Down,
            3 => FpRoundMode::Zero,
            4 => FpRoundMode::Away,
            6 => FpRoundMode::Exact,
            7 => FpRoundMode::Current,
            _ => return None,
        };
        return Some(SveOp::FpRound {
            zd,
            pg,
            zn,
            esize,
            mode,
        });
    }
    if raw & 0x003E_FC00 == 0x000E_3000 {
        let rsqrt = raw & 0x1_0000 != 0;
        return Some(SveOp::FpEstimate { zd, zn, esize, rsqrt });
    }
    if raw & 0x0000_F800 == 0x0000_1800 {
        let rsqrt = raw & 0x400 != 0;
        return Some(SveOp::FpStep {
            zd,
            zn,
            zm,
            esize,
            rsqrt,
        });
    }
    if raw & 0x0000_FC00 == 0x0000_0C00 {
        return Some(SveOp::Ftsmul { zd, zn, zm, esize });
    }
    if raw & 0x0038_FC00 == 0x0010_8000 {
        return Some(SveOp::Ftmad {
            zdn: zd,
            zm: zn,
            esize,
            imm: ((raw >> 16) & 7) as u8,
        });
    }
    None
}

/// Lane `i` of a 128-bit segment.
fn get(v: u128, bits: u32, i: u32) -> u64 {
    (v >> (i * bits)) as u64 & lane_mask(bits)
}

/// Writes `lane(i)` for every lane of the segment to `zd` and adds the exceptions raised on the way to `FPSR`.
fn write_lanes(cpu: &mut Cpu, zd: u8, bits: u32, lane: impl Fn(u32) -> u64) {
    let _ = softfp::take_flags();
    let mut out = 0u128;
    for i in 0..128 / bits {
        out |= u128::from(lane(i) & lane_mask(bits)) << (i * bits);
    }
    cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
    cpu.regs.write_q(zd, out);
}

/// `FPRoundInt` of one lane.
fn round_int(bits: u32, a: u64, mode: FpRoundMode, fpcr: u32) -> u64 {
    let rm = match mode {
        FpRoundMode::Nearest => Rm::Ne,
        FpRoundMode::Up => Rm::Up,
        FpRoundMode::Down => Rm::Down,
        FpRoundMode::Zero => Rm::Zero,
        FpRoundMode::Away => Rm::Away,
        FpRoundMode::Exact | FpRoundMode::Current => simd::fpcr_rm(fpcr),
    };
    let exact = mode == FpRoundMode::Exact;
    if bits == 16 {
        return simd::fp16_round_int(a, rm, exact, fpcr);
    }
    let (f, env) = (Fmt::from_esize(bits), Env::from_fpcr(fpcr));
    let a = softfp::flush_input(f, env, a);
    if f.is_nan(a) {
        softfp::raise_round_int(f, a, 0.0, 0.0, false);
        let quiet = 1u64 << if bits == 32 { 22 } else { 51 };
        return if env.dn { f.default_nan() } else { a | quiet };
    }
    let value = if bits == 32 {
        f64::from(f32::from_bits(a as u32))
    } else {
        f64::from_bits(a)
    };
    let rounded = simd::round_f64(value, rm);
    softfp::raise_round_int(f, a, value, rounded, exact);
    if bits == 32 {
        u64::from((rounded as f32).to_bits())
    } else {
        rounded.to_bits()
    }
}

/// `FPExpA`: the low bits of the element pick a fraction from the table, the bits above them are the exponent.
fn exp_accelerator(bits: u32, a: u64) -> u64 {
    let (index_bits, mbits, ebits, table): (u32, u32, u32, &[u64]) = match bits {
        16 => (5, 10, 5, &FEXPA_H),
        32 => (6, 23, 8, &FEXPA_S),
        _ => (6, 52, 11, &FEXPA_D),
    };
    let exponent = (a >> index_bits) & ((1 << ebits) - 1);
    exponent << mbits | table[(a & ((1 << index_bits) - 1)) as usize]
}

pub(super) fn exec(cpu: &mut Cpu, op: SveOp) {
    let fpcr = cpu.regs.fpcr;
    let format = |esize: u8| {
        let bits = 8u32 << esize;
        (bits, Fmt::from_esize(bits), fp_env(bits, fpcr), 1u64 << (bits - 1))
    };
    match op {
        SveOp::Pfirst { pg, pdn } => {
            let mask = cpu.regs.read_p(pg);
            let mut result = cpu.regs.read_p(pdn);
            if mask != 0 {
                result |= 1 << mask.trailing_zeros();
            }
            pred_test(cpu, mask, result, 0);
            cpu.regs.write_p(pdn, result);
        }
        SveOp::FmlaIndexed {
            zda,
            zn,
            zm,
            index,
            esize,
            sub,
        } => {
            let (bits, f, env, _) = format(esize);
            let (n, m, a) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm), cpu.regs.read_q(zda));
            let element = get(m, bits, u32::from(index));
            write_lanes(cpu, zda, bits, |i| {
                let x = get(n, bits, i);
                let x = if sub { f.neg(x) } else { x };
                softfp::fma(f, env, x, element, get(a, bits, i))
            });
        }
        SveOp::FmulIndexed {
            zd,
            zn,
            zm,
            index,
            esize,
        } => {
            let (bits, f, env, _) = format(esize);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let element = get(m, bits, u32::from(index));
            write_lanes(cpu, zd, bits, |i| {
                softfp::binop(f, env, BinOp::Mul, get(n, bits, i), element)
            });
        }
        SveOp::PredFpExtra { zdn, pg, zm, esize, op } => {
            let (bits, f, env, _) = format(esize);
            let (d, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let pred = cpu.regs.p[pg as usize];
            write_lanes(cpu, zdn, bits, |i| {
                let a = get(d, bits, i);
                if !lane_active(pred, i, esize) {
                    return a;
                }
                let b = get(m, bits, i);
                match op {
                    FpExtraOp::Subr => softfp::binop(f, env, BinOp::Sub, b, a),
                    FpExtraOp::Divr => softfp::binop(f, env, BinOp::Div, b, a),
                    FpExtraOp::Abd => f.abs(softfp::binop(f, env, BinOp::Sub, a, b)),
                    FpExtraOp::Scale => softfp::scale(f, env, a, sign_extend_u64(b, bits)),
                }
            });
        }
        SveOp::FpRound {
            zd,
            pg,
            zn,
            esize,
            mode,
        } => {
            let (bits, ..) = format(esize);
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let pred = cpu.regs.p[pg as usize];
            write_lanes(cpu, zd, bits, |i| {
                if lane_active(pred, i, esize) {
                    round_int(bits, get(n, bits, i), mode, fpcr)
                } else {
                    get(d, bits, i)
                }
            });
        }
        SveOp::FpEstimate { zd, zn, esize, rsqrt } => {
            let op = if rsqrt { SimdFpOp2::Frsqrte } else { SimdFpOp2::Frecpe };
            let n = cpu.regs.read_q(zn);
            // the Advanced SIMD estimates of the same lanes, which raise their flags themselves
            let _ = softfp::take_flags();
            let out = match esize {
                1 => simd::fp16_two_misc_fpcr(op, n, true, fpcr),
                _ => simd::fp_two_misc_fpcr(op, 0, n, esize == 3, true, fpcr),
            };
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zd, out);
        }
        SveOp::FpStep {
            zd,
            zn,
            zm,
            esize,
            rsqrt,
        } => {
            let (bits, f, env, _) = format(esize);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            write_lanes(cpu, zd, bits, |i| {
                let (a, b) = (get(n, bits, i), get(m, bits, i));
                if rsqrt {
                    softfp::rsqrt_step(f, env, a, b)
                } else {
                    softfp::recip_step(f, env, a, b)
                }
            });
        }
        // the square of `Zn`, with the low bit of `Zm` as its sign
        SveOp::Ftsmul { zd, zn, zm, esize } => {
            let (bits, f, env, sign) = format(esize);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            write_lanes(cpu, zd, bits, |i| {
                let a = get(n, bits, i);
                let square = softfp::binop(f, env, BinOp::Mul, a, a);
                if f.is_nan(square) {
                    square
                } else {
                    f.abs(square) | if get(m, bits, i) & 1 != 0 { sign } else { 0 }
                }
            });
        }
        // `Zn` or 1.0, as bit 0 of `Zm` says, negated if bit 1 is set
        SveOp::Ftssel { zd, zn, zm, esize } => {
            let (bits, _, _, sign) = format(esize);
            let one = match bits {
                16 => 0x3C00,
                32 => 0x3F80_0000,
                _ => 0x3FF0_0000_0000_0000,
            };
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            write_lanes(cpu, zd, bits, |i| {
                let select = get(m, bits, i);
                let value = if select & 1 != 0 { one } else { get(n, bits, i) };
                value ^ if select & 2 != 0 { sign } else { 0 }
            });
        }
        // coefficient + `Zdn` * |`Zm`|, fused; the sign of `Zm` picks the half of the table
        SveOp::Ftmad { zdn, zm, esize, imm } => {
            let (bits, f, env, sign) = format(esize);
            let table = match bits {
                16 => &FTMAD_H,
                32 => &FTMAD_S,
                _ => &FTMAD_D,
            };
            let (d, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            write_lanes(cpu, zdn, bits, |i| {
                let b = get(m, bits, i);
                let entry = usize::from(imm) + if b & sign != 0 { 8 } else { 0 };
                softfp::fma(f, env, get(d, bits, i), f.abs(b), table[entry])
            });
        }
        SveOp::Fexpa { zd, zn, esize } => {
            let (bits, ..) = format(esize);
            let n = cpu.regs.read_q(zn);
            write_lanes(cpu, zd, bits, |i| exp_accelerator(bits, get(n, bits, i)));
        }
        _ => unreachable!("decoded by another module: {op:?}"),
    }
}
