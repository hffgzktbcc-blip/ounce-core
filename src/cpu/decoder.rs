use super::instructions::{
    AtomicOp, BranchRegOp, Condition, DataProc1Op, FpOp2, Instruction, LogicalOp, MoveWideOp, PacKey, PacModifier,
    PauthOp, ShiftType, SimdAcrossOp, SimdElemOp, SimdFpElementOp, SimdFpOp2, SimdFpOp3, SimdImmOp, SimdLongOp,
    SimdNarrowOp, SimdOp2, SimdOp3, SimdPermuteOp, SimdSatLongOp, SimdShiftExtOp, SimdShiftOp,
};

/// Decodes a 32-bit little-endian ARMv8.2-A AArch64 opcode.
pub fn decode(raw: u32) -> Instruction {
    // FEAT_SHA3 has a separate encoding space from ordinary AdvSIMD.
    use super::instructions::{Sha3Op, Sm3Op};
    let sha3 = match raw & 0xFFE0_8000 {
        0xCE00_0000 => Some(Sha3Op::Eor3),
        0xCE20_0000 => Some(Sha3Op::Bcax),
        _ if raw & 0xFFE0_FC00 == 0xCE60_8C00 => Some(Sha3Op::Rax1),
        _ if raw & 0xFFE0_0000 == 0xCE80_0000 => Some(Sha3Op::Xar(((raw >> 10) & 63) as u8)),
        _ => None,
    };
    if let Some(op) = sha3 {
        return Instruction::Sha3 {
            rd: (raw & 31) as u8,
            rn: ((raw >> 5) & 31) as u8,
            rm: ((raw >> 16) & 31) as u8,
            ra: ((raw >> 10) & 31) as u8,
            op,
        };
    }
    if let Some(op) = super::simd_crypto::decode_sm3(raw) {
        return Instruction::Sm3 {
            rd: (raw & 31) as u8,
            rn: ((raw >> 5) & 31) as u8,
            rm: ((raw >> 16) & 31) as u8,
            ra: if op == Sm3Op::Ss1 { ((raw >> 10) & 31) as u8 } else { 0 },
            op,
        };
    }
    if let Some((op, rd, rn, rm)) = super::simd_crypto::decode(raw) {
        return Instruction::Crypto { rd, rn, rm, op };
    }
    if let Some(op) = super::sve::decode(raw) {
        return Instruction::Sve(op);
    }
    if super::sve::is_prefetch(raw) {
        return Instruction::Nop;
    }
    // 1. NOP / HINT / Barrier / Cache Maintenance check:
    //    0xD503201F (NOP), 0xD503245F (BTI c, checked by `Cpu::step` from the raw word), DSB/DMB/ISB (0xD5033xxx), DC/IC (0xD5087xxx / 0xD50B7xxx)
    // DC ZVA, Xt zeroes a cache-line-sized block, so it is not a no-op like the other cache operations.
    if (raw & 0xFFFF_FFE0) == 0xD50B_7420 {
        return Instruction::DcZva { rt: (raw & 0x1F) as u8 };
    }
    if let Some(inst) = decode_pauth(raw) {
        return inst;
    }
    // CLREX #imm4 clears the local exclusive monitor, so it is not a barrier no-op.
    if (raw & 0xFFFF_F0FF) == 0xD503_305F {
        return Instruction::Clrex;
    }
    // FEAT_FlagM / FEAT_FlagM2: CFINV (0xD500401F), XAFLAG (0xD500403F), AXFLAG (0xD500405F).
    match raw {
        0xD500_401F => return Instruction::Cfinv,
        0xD500_403F => return Instruction::Xaflag,
        0xD500_405F => return Instruction::Axflag,
        _ => {}
    }
    // DSB / DMB / ISB and the other barrier-space words have Rt fixed at 11111; any other Rt is unallocated.
    if (raw & 0xFFFF_F000) == 0xD503_3000 && (raw & 0x1F) != 0x1F {
        return Instruction::Undefined { raw };
    }
    // SYS with op1 = 0 (IC IALLU/IALLUIS, DC IVAC/ISW/CSW/CISW, ...) is EL1-privileged: SIGILL at EL0.
    // Only the op1 = 3 cache ops (0xD50B7xxx) are EL0 cache maintenance.
    if (raw & 0xFFFF_F000) == 0xD508_7000 {
        return Instruction::Undefined { raw };
    }
    // Narrow NOP catch-all to HINTs (0xD5032xxx) and barriers (0xD5033xxx)
    // so unimplemented PSTATE immediates stop as unimplemented rather than silent NOPs.
    if (raw & 0xFFFF_F01F) == 0xD503_201F {
        return Instruction::Nop;
    }
    // The rest of the barrier space (`CLREX` is above): `DSB`, `DMB`, `ISB`, `SB` and `DSB nXS` are allocated.
    // Every other word there is unallocated, `TCOMMIT` included: this CPU has no TME.
    if (raw & 0xFFFF_F000) == 0xD503_3000 {
        return match ((raw >> 5) & 7, (raw >> 8) & 0xF) {
            (4..=6, _) | (7, 0) | (1, 2 | 6 | 10 | 14) => Instruction::Nop,
            _ => Instruction::Undefined { raw },
        };
    }
    // SYS op1 = 3, CRn = 7 (0xD50B7xxx): the allocated EL0 DC/IC operations that
    // this CPU implements are silent NOPs here (cache maintenance does not change
    // the memory image). Every other (CRm, op2) in this space is an unallocated
    // SYS operation and traps at EL0; it must not sail through as a NOP.
    //
    // Ten of the allocated operations require FEAT_MTE: DC GVA, GZVA, CGVAC,
    // CGDVAC, CGVAP, CGDVAP, CGVADP, CGDVADP, CIGVAC and CIGDVAC. This CPU does
    // not implement MTE (HWCAP2_MTE is not set in AT_HWCAP2 and ID_AA64PFR1_EL1
    // reads 0), so in the Arm ARM they are UNDEFINED here and raise SIGILL at EL0.
    // DC GZVA is why that matters: as a NOP it would be silently wrong, because
    // on MTE hardware it also zeroes memory. DC ZVA (4, 1) is handled above and
    // still zeroes; the non-MTE operations stay NOPs.
    // Allocated set per the ARM DC/IC encodings, cross-checked against
    // Capstone/LLVM and exarmo.
    if (raw & 0xFFFF_F000) == 0xD50B_7000 {
        let crm = (raw >> 8) & 0xF;
        let op2 = (raw >> 5) & 0x7;
        if matches!(
            (crm, op2),
            (5, 1) // IC IVAU
                | (10, 1) // DC CVAC
                | (11, 1) // DC CVAU
                | (12, 1) // DC CVAP
                | (13, 1) // DC CVADP (FEAT_DPB2)
                | (14, 1) // DC CIVAC
        ) {
            return Instruction::Nop;
        }
        return Instruction::Undefined { raw };
    }
    // FEAT_FlagM: SETF8 Wn (0x3A00_080D) / SETF16 Wn (0x3A00_480D)
    if (raw & 0xFFFF_BC1F) == 0x3A00_080D {
        return Instruction::Setf {
            rn: ((raw >> 5) & 0x1F) as u8,
            is_16: (raw & (1 << 14)) != 0,
        };
    }
    // FEAT_FlagM: RMIF Xn, #imm6, #mask (0xBA00_0400)
    if (raw & 0xFFE0_7C10) == 0xBA00_0400 {
        return Instruction::Rmif {
            rn: ((raw >> 5) & 0x1F) as u8,
            shift: ((raw >> 15) & 0x3F) as u8,
            mask: (raw & 0xF) as u8,
        };
    }

    // 2. Supervisor Call: SVC #imm16
    // Pattern: 1101 0100 000 imm16 00001
    if (raw & 0xFFE0001F) == 0xD4000001 {
        let imm = ((raw >> 5) & 0xFFFF) as u16;
        return Instruction::Svc { imm };
    }

    // 3. PC-Relative: ADR and ADRP
    // Pattern: [31] 00 10000 [23:5] [4:0]
    if (raw & 0x1F000000) == 0x10000000 {
        let is_page = (raw & (1 << 31)) != 0;
        let immlo = ((raw >> 29) & 0x3) as u64;
        let immhi = ((raw >> 5) & 0x7FFFF) as u64;
        let raw_imm = (immhi << 2) | immlo;
        let signed_imm = sign_extend(raw_imm, 21);
        let rd = (raw & 0x1F) as u8;

        let imm = if is_page { signed_imm << 12 } else { signed_imm };

        return Instruction::Adr { rd, imm, is_page };
    }

    // 4. Move Wide (Immediate): MOVZ, MOVN, MOVK
    // Pattern: sf 10 100101 hw imm16 Rd
    if (raw & 0x1F800000) == 0x12800000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let opc = (raw >> 29) & 0x3;
        let hw = ((raw >> 21) & 0x3) as u8;
        let imm16 = ((raw >> 5) & 0xFFFF) as u16;
        let rd = (raw & 0x1F) as u8;
        let shift = hw * 16;
        if !is_64 && hw >= 2 {
            return Instruction::Undefined { raw };
        }

        let op = match opc {
            0b00 => MoveWideOp::Movn,
            0b10 => MoveWideOp::Movz,
            0b11 => MoveWideOp::Movk,
            _ => return Instruction::Unimplemented { raw },
        };

        return Instruction::MoveWide {
            rd,
            imm: imm16,
            shift,
            op,
            is_64,
        };
    }

    // 5. Add / Subtract (Immediate): ADD, ADDS, SUB, SUBS
    // Pattern: sf op S 100010 shift imm12 Rn Rd
    if (raw & 0x1F000000) == 0x11000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let is_sub = (raw & (1 << 30)) != 0;
        let set_flags = (raw & (1 << 29)) != 0;
        let shift = (raw >> 22) & 0x3;
        let imm12 = ((raw >> 10) & 0xFFF) as u64;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;

        let imm = match shift {
            0 => imm12,
            1 => imm12 << 12,
            _ => return Instruction::Unimplemented { raw },
        };

        return Instruction::AddSubImm {
            rd,
            rn,
            imm,
            is_sub,
            set_flags,
            is_64,
        };
    }

    // 6. Add / Subtract (Shifted or Extended Register)
    // Pattern: sf op S 01011 shift/opt is_ext Rm imm6/opt+imm3 Rn Rd
    if (raw & 0x1F000000) == 0x0B000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let is_sub = (raw & (1 << 30)) != 0;
        let set_flags = (raw & (1 << 29)) != 0;
        let is_extended = (raw & (1 << 21)) != 0;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;

        let (shift_type, shift_amount, extend_option) = if is_extended {
            let opt = ((raw >> 13) & 0x7) as u8;
            let imm3 = ((raw >> 10) & 0x7) as u8;
            // Extended register: bits 23:22 (opt) must be 00 and the left shift is at most 4.
            if (raw >> 22) & 0x3 != 0 || imm3 > 4 {
                return Instruction::Undefined { raw };
            }
            (ShiftType::Lsl, imm3, opt)
        } else {
            let sh_type = match (raw >> 22) & 0x3 {
                0 => ShiftType::Lsl,
                1 => ShiftType::Lsr,
                2 => ShiftType::Asr,
                // Shift type 11 is reserved for add/subtract.
                _ => return Instruction::Undefined { raw },
            };
            let imm6 = ((raw >> 10) & 0x3F) as u8;
            if !is_64 && imm6 >= 32 {
                return Instruction::Undefined { raw };
            }
            (sh_type, imm6, 0)
        };

        return Instruction::AddSubReg {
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
        };
    }

    // 7. Logical (Shifted Register): AND, BIC, ORR, ORN, EOR, EON, ANDS, BICS
    // Pattern: sf opc 01010 shift N Rm imm6 Rn Rd
    if (raw & 0x1F000000) == 0x0A000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let opc = (raw >> 29) & 0x3;
        let shift_bits = (raw >> 22) & 0x3;
        let invert_rm = (raw & (1 << 21)) != 0;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let shift_amount = ((raw >> 10) & 0x3F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        if !is_64 && shift_amount >= 32 {
            return Instruction::Undefined { raw };
        }

        let shift_type = match shift_bits {
            0b00 => ShiftType::Lsl,
            0b01 => ShiftType::Lsr,
            0b10 => ShiftType::Asr,
            _ => ShiftType::Ror,
        };

        let (op, set_flags) = match opc {
            0b00 => (LogicalOp::And, false),
            0b01 => (LogicalOp::Orr, false),
            0b10 => (LogicalOp::Eor, false),
            0b11 => (LogicalOp::Ands, true),
            _ => unreachable!(),
        };

        return Instruction::LogicalReg {
            rd,
            rn,
            rm,
            shift_type,
            shift_amount,
            invert_rm,
            op,
            set_flags,
            is_64,
        };
    }

    // 7b. Logical (Immediate): AND, ORR, EOR, ANDS Xd, Xn, #bitmask_imm
    // Pattern: sf opc 100100 N immr imms Rn Rd
    if (raw & 0x1F800000) == 0x12000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let opc = (raw >> 29) & 0x3;
        let n = ((raw >> 22) & 1) as u8;
        let immr = ((raw >> 16) & 0x3F) as u8;
        let imms = ((raw >> 10) & 0x3F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;

        if let Some(imm) = decode_bit_mask(is_64, n, imms, immr) {
            let (op, set_flags) = match opc {
                0b00 => (LogicalOp::And, false),
                0b01 => (LogicalOp::Orr, false),
                0b10 => (LogicalOp::Eor, false),
                0b11 => (LogicalOp::Ands, true),
                _ => unreachable!(),
            };
            return Instruction::LogicalImm {
                rd,
                rn,
                imm,
                op,
                set_flags,
                is_64,
            };
        }
        // Every bitmask that DecodeBitMasks rejects is a reserved encoding.
        return Instruction::Undefined { raw };
    }

    // 7c. Bitfield: SBFM (00), BFM (01), UBFM (10)
    // Pattern: sf opc 100110 N immr imms Rn Rd
    if (raw & 0x1F800000) == 0x13000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let opc = ((raw >> 29) & 0x3) as u8;
        let immr = ((raw >> 16) & 0x3F) as u8;
        let imms = ((raw >> 10) & 0x3F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        let n = (raw >> 22) & 1 != 0;
        if opc <= 2 && (n != is_64 || (!is_64 && (immr | imms) & 0x20 != 0)) {
            return Instruction::Undefined { raw };
        }
        if opc <= 2 {
            return Instruction::Bitfield {
                rd,
                rn,
                immr,
                imms,
                opc,
                is_64,
            };
        }
    }

    // 7d. Extract: EXTR Xd, Xn, Xm, #lsb
    // Pattern: sf 00 100111 N 0 Rm imms Rn Rd
    if (raw & 0x1FA00000) == 0x13800000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let lsb = ((raw >> 10) & 0x3F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        // op21 (bits 30:29) must be 00, N must equal sf, and a W-form lsb is below 32.
        if (raw >> 29) & 0x3 != 0 || ((raw >> 22) & 1 != 0) != is_64 || (!is_64 && lsb >= 32) {
            return Instruction::Undefined { raw };
        }
        return Instruction::Extract { rd, rn, rm, lsb, is_64 };
    }

    // 7e. Conditional Select: CSEL, CSINC, CSINV, CSNEG
    // Pattern: sf op 0 11010100 Rm cond 0 o2 Rn Rd
    if (raw & 0x1FE00000) == 0x1A800000 {
        // S (bit 29) set or op2 (bits 11:10) >= 2 is unallocated.
        if raw & (1 << 29) != 0 || raw & (1 << 11) != 0 {
            return Instruction::Undefined { raw };
        }
        let is_64 = (raw & (1 << 31)) != 0;
        let op_hi = ((raw >> 30) & 1) as u8;
        let op_lo = ((raw >> 10) & 1) as u8;
        let op = (op_hi << 1) | op_lo;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let cond = Condition::from_u8(((raw >> 12) & 0xF) as u8);
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        return Instruction::CondSelect {
            rd,
            rn,
            rm,
            cond,
            op,
            is_64,
        };
    }

    // 7f. Conditional Compare: CCMP / CCMN (Register or Immediate)
    // Pattern: sf op 1 11010010 Rm_or_imm5 cond is_imm 0 Rn 0 nzcv
    if (raw & 0x1FE00410) == 0x1A400000 {
        // Conditional compare needs S = 1.
        if raw & (1 << 29) == 0 {
            return Instruction::Undefined { raw };
        }
        let is_64 = (raw & (1 << 31)) != 0;
        let is_sub = (raw & (1 << 30)) != 0;
        let rm_or_imm = ((raw >> 16) & 0x1F) as u8;
        let cond = Condition::from_u8(((raw >> 12) & 0xF) as u8);
        let is_imm = (raw & (1 << 11)) != 0;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let nzcv = (raw & 0xF) as u8;
        return Instruction::CondCompare {
            rn,
            rm_or_imm,
            nzcv,
            cond,
            is_imm,
            is_sub,
            is_64,
        };
    }

    // 10b. Test and Branch (TBZ / TBNZ)
    // Pattern: b5 011011 op b40 imm14 Rt
    if (raw & 0x7E000000) == 0x36000000 {
        let b5 = ((raw >> 31) & 1) as u8;
        let b40 = ((raw >> 19) & 0x1F) as u8;
        let bit = (b5 << 5) | b40;
        let is_tbnz = (raw & (1 << 24)) != 0;
        let imm14 = ((raw >> 5) & 0x3FFF) as u64;
        let offset = sign_extend(imm14, 14) * 4;
        let rt = (raw & 0x1F) as u8;
        return Instruction::TestBranch {
            rt,
            bit,
            offset,
            is_tbnz,
        };
    }

    // 8. Unconditional Branch (Immediate): B / BL
    // Pattern: op 00101 imm26
    if (raw & 0x7C000000) == 0x14000000 {
        let link = (raw & (1 << 31)) != 0;
        let imm26 = (raw & 0x03FFFFFF) as u64;
        let signed_offset = sign_extend(imm26, 26) * 4;
        return Instruction::BranchImm {
            offset: signed_offset,
            link,
        };
    }

    // 9. Conditional Branch (B.cond)
    // Pattern: 0101010 0 imm19 0 cond
    if (raw & 0xFF000010) == 0x54000000 {
        let imm19 = ((raw >> 5) & 0x7FFFF) as u64;
        let signed_offset = sign_extend(imm19, 19) * 4;
        let cond_val = (raw & 0xF) as u8;
        return Instruction::BranchCond {
            offset: signed_offset,
            cond: Condition::from_u8(cond_val),
        };
    }

    // 10. Compare and Branch (CBZ / CBNZ)
    // Pattern: sf 011010 op imm19 Rt
    if (raw & 0x7E000000) == 0x34000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let is_cbnz = (raw & (1 << 24)) != 0;
        let imm19 = ((raw >> 5) & 0x7FFFF) as u64;
        let offset = sign_extend(imm19, 19) * 4;
        let rt = (raw & 0x1F) as u8;
        return Instruction::CompareBranch {
            rt,
            offset,
            is_cbnz,
            is_64,
        };
    }

    // 11. Branch to Register: BR, BLR, RET
    // Pattern: 1101011 00 opc(2) 11111 000000 Rn 00000
    if (raw & 0xFF9FFC1F) == 0xD61F0000 {
        let opc = (raw >> 21) & 0x3;
        let rn = ((raw >> 5) & 0x1F) as u8;

        let op = match opc {
            0 => BranchRegOp::Br,
            1 => BranchRegOp::Blr,
            2 => BranchRegOp::Ret,
            _ => return Instruction::Undefined { raw },
        };

        return Instruction::BranchReg { rn, op };
    }

    // 12. Load / Store Pair (LDP / STP)
    // Pattern: opc 101 V 0 mode L imm7 Rt2 Rn Rt1
    if (raw & 0x3A000000) == 0x28000000 {
        let opc = (raw >> 30) & 0x3;
        let is_load = (raw & (1 << 22)) != 0;
        let is_64 = opc == 2;
        let scale = if is_64 { 8 } else { 4 };
        let imm7 = ((raw >> 15) & 0x7F) as u64;
        let offset = sign_extend(imm7, 7) * scale;
        let rt2 = ((raw >> 10) & 0x1F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rt1 = (raw & 0x1F) as u8;

        let mode = (raw >> 23) & 0x3;
        let (writeback, post_index) = match mode {
            0b00 => (false, false), // Non-temporal (LDNP/STNP): same access as signed offset
            0b01 => (true, true),   // Post-index
            0b10 => (false, false), // Signed offset
            _ => (true, false),     // Pre-index
        };

        // A load pair into one register twice, and a general-register writeback over a data register, are
        // CONSTRAINED UNPREDICTABLE; the Apple M3 raises SIGILL for both (overlap_chip.txt).
        let general = raw & (1 << 26) == 0;
        if (is_load && rt1 == rt2) || (general && writeback && rn != 31 && (rn == rt1 || rn == rt2)) {
            return Instruction::Undefined { raw };
        }

        // V == 1: SIMD&FP register pair (S, D or Q), not general registers.
        if (raw & (1 << 26)) != 0 {
            if opc == 3 {
                return Instruction::Unimplemented { raw };
            }
            let size_bytes = 4u8 << opc;
            return Instruction::SimdLoadStorePair {
                rt1,
                rt2,
                rn,
                offset: sign_extend(imm7, 7) * size_bytes as i64,
                size_bytes,
                is_load,
                writeback,
                post_index,
            };
        }

        // opc 01 with mode 00 (a non-temporal pair) has no LDNPSW/STNPSW form: unallocated.
        if opc == 1 && mode == 0 {
            return Instruction::Undefined { raw };
        }
        // opc 01 with L=1 is LDPSW; opc 01 with L=0 (STGP, FEAT_MTE) and opc 11 are not implemented.
        if opc == 3 || (opc == 1 && !is_load) {
            return Instruction::Unimplemented { raw };
        }
        return Instruction::LoadStorePair {
            rt1,
            rt2,
            rn,
            offset,
            is_load,
            is_64,
            signed_word: opc == 1,
            writeback,
            post_index,
        };
    }

    // 12z. PRFM (literal): prefetch hint, no architectural effect (must not be decoded as a load of Rt)
    if (raw & 0xFF00_0000) == 0xD800_0000 {
        return Instruction::Nop;
    }

    // 12y. LDR / LDRSW (literal): opc 011 V 00 imm19 Rt
    if (raw & 0x3B00_0000) == 0x1800_0000 {
        let opc = raw >> 30;
        let simd = raw & (1 << 26) != 0;
        let (size_bytes, is_signed) = match (simd, opc) {
            (false, 0) => (4, false),
            (false, 1) => (8, false),
            (false, 2) => (4, true),
            (true, 0..=2) => (4 << opc, false),
            // V = 1 with opc 11 is unallocated (V = 0 with opc 11 is PRFM, decoded above)
            _ => return Instruction::Undefined { raw },
        };
        return Instruction::LoadLiteral {
            rt: (raw & 0x1F) as u8,
            offset: sign_extend(u64::from((raw >> 5) & 0x7FFFF), 19) << 2,
            size_bytes,
            is_signed,
            simd,
        };
    }

    // 13. Load / Store Single Register (Immediate unsigned offset, V == 0)
    if (raw & 0x3F000000) == 0x39000000 {
        if (raw >> 30) == 3 && ((raw >> 22) & 0x3) == 2 {
            return Instruction::Nop; // PRFM (immediate)
        }
        let size = ((raw >> 30) & 0x3) as u8;
        let opc = ((raw >> 22) & 0x3) as u8;
        // opc 11 is LDRSB/LDRSH into a W register; there is no 32- or 64-bit form.
        if opc == 3 && size >= 2 {
            return Instruction::Undefined { raw };
        }
        let is_load = opc != 0;
        let is_signed = opc == 2 || opc == 3;
        let imm12 = ((raw >> 10) & 0xFFF) as u64;
        let scale = 1 << size;
        let offset = (imm12 * scale) as i64;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rt = (raw & 0x1F) as u8;

        return Instruction::LoadStoreImm {
            rt,
            rn,
            offset,
            size_bytes: scale as u8,
            is_load,
            is_signed,
            is_64_target: size == 3 || opc == 2,
            writeback: false,
            post_index: false,
        };
    }

    // 13b. Load / Store Single Register (Unscaled Immediate LDUR/STUR, Post-Index, Pre-Index, & Register Offset, V == 0)
    if (raw & 0x3F000000) == 0x38000000 {
        let size = ((raw >> 30) & 0x3) as u8;
        let opc = ((raw >> 22) & 0x3) as u8;
        if size == 3 && opc == 2 {
            let (bit21, mode) = ((raw >> 21) & 1, (raw >> 10) & 3);
            match (bit21, mode) {
                (0, 0) => return Instruction::Nop, // PRFUM: prefetch hint
                // PRFM (register): option<1> must be set, as for any register-offset access.
                (1, 2) if (raw >> 14) & 1 == 1 => return Instruction::Nop,
                (1, 0) => {} // FEAT_LSE atomics with A=1, R=0 (decoded below)
                _ => return Instruction::Undefined { raw },
            }
        }

        // FEAT_LSE atomics: size 111 0 00 A R 1 Rs o3 opc 00 Rn Rt (bit 21 set, bits 11:10 clear).
        if (raw & (1 << 21)) != 0 && ((raw >> 10) & 0x3) == 0b00 {
            let rs = ((raw >> 16) & 0x1F) as u8;
            let rn = ((raw >> 5) & 0x1F) as u8;
            let rt = (raw & 0x1F) as u8;
            let size_bytes = 1u8 << size;
            let opc3 = (raw >> 12) & 0x7;
            if (raw & (1 << 15)) == 0 {
                let op = [
                    AtomicOp::Add,
                    AtomicOp::Clr,
                    AtomicOp::Eor,
                    AtomicOp::Set,
                    AtomicOp::Smax,
                    AtomicOp::Smin,
                    AtomicOp::Umax,
                    AtomicOp::Umin,
                ][opc3 as usize];
                return Instruction::AtomicRmw {
                    rs,
                    rt,
                    rn,
                    size_bytes,
                    op,
                };
            }
            if opc3 == 0 {
                return Instruction::AtomicRmw {
                    rs,
                    rt,
                    rn,
                    size_bytes,
                    op: AtomicOp::Swp,
                };
            }
            if opc3 == 4 && rs == 31 && (raw >> 22) & 3 == 2 {
                // FEAT_LRCPC LDAPR{B,H,}: a plain load on this single-core emulator, aligned like LDAR.
                return Instruction::LoadStoreRcpc {
                    rt,
                    rn,
                    offset: 0,
                    size_bytes,
                    is_load: true,
                    is_signed: false,
                    is_64_target: size == 3,
                };
            }
            return Instruction::Unimplemented { raw };
        }
        // opc 11 is LDRSB/LDRSH into a W register; sizes 10 and 11 have no such form (atomics returned above).
        if opc == 3 && size >= 2 {
            return Instruction::Undefined { raw };
        }
        let is_load = opc != 0;
        let is_signed = opc == 2 || opc == 3;
        let scale = 1u8 << size;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rt = (raw & 0x1F) as u8;

        // Bit 21 set with bits 11:10 = 01 or 11 is the pointer-authenticated class (LDRAA/LDRAB, decoded earlier
        // for size 11); every other size is unallocated. Register offset needs option<1> set.
        if (raw & (1 << 21)) != 0 && ((raw >> 10) & 0x1) == 1 && ((raw >> 10) & 0x3) != 0b10 {
            return Instruction::Undefined { raw };
        }
        if (raw & (1 << 21)) != 0 && ((raw >> 10) & 0x3) == 0b10 && (raw >> 14) & 1 == 0 {
            return Instruction::Undefined { raw };
        }
        if (raw & (1 << 21)) != 0 && ((raw >> 10) & 0x3) == 0b10 {
            // Register offset: LDR/STR Rt, [Xn, Xm, option #shift]
            let rm = ((raw >> 16) & 0x1F) as u8;
            let option = ((raw >> 13) & 0x7) as u8;
            let s = ((raw >> 12) & 1) as u8;
            let shift = if s != 0 { size } else { 0 };
            let is_64_target = size == 3 || opc == 2;
            return Instruction::LoadStoreReg {
                rt,
                rn,
                rm,
                option,
                shift,
                size_bytes: scale,
                is_load,
                is_signed,
                is_64_target,
            };
        } else {
            let mode = (raw >> 10) & 0x3;
            let imm9 = ((raw >> 12) & 0x1FF) as u64;
            let offset = sign_extend(imm9, 9);
            let (writeback, post_index) = match mode {
                0b00 => (false, false), // Unscaled LDUR / STUR
                // LDTR*/STTR*: at EL0 the unprivileged access is the LDUR/STUR access.
                0b10 if !(size == 2 && opc == 3 || size == 3 && opc >= 2) => (false, false),
                0b01 => (true, true),  // Post-index [Xn], #imm9
                0b11 => (true, false), // Pre-index [Xn, #imm9]!
                _ => return Instruction::Unimplemented { raw },
            };
            // Writeback over the data register: SIGILL on the Apple M3 (overlap_chip.txt).
            if writeback && rn == rt && rn != 31 {
                return Instruction::Undefined { raw };
            }
            return Instruction::LoadStoreImm {
                rt,
                rn,
                offset,
                size_bytes: scale,
                is_load,
                is_signed,
                is_64_target: size == 3 || opc == 2,
                writeback,
                post_index,
            };
        }
    }

    // FEAT_LRCPC2: STLUR/LDAPUR, with an unscaled signed imm9 and no writeback.
    // Ordinary memory operations with LDAR/STLR's alignment check, in this single-core emulator.
    if (raw & 0x3F200C00) == 0x19000000 {
        let size = ((raw >> 30) & 0x3) as u8;
        let opc = ((raw >> 22) & 0x3) as u8;
        if (size == 2 && opc == 3) || (size == 3 && opc >= 2) {
            return Instruction::Unimplemented { raw };
        }
        return Instruction::LoadStoreRcpc {
            rt: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            offset: sign_extend(((raw >> 12) & 0x1FF) as u64, 9),
            size_bytes: 1u8 << size,
            is_load: opc != 0,
            is_signed: opc == 2 || opc == 3,
            is_64_target: size == 3 || opc == 2,
        };
    }

    // 13c. Load/Store Exclusive & Load-Acquire/Store-Release (LDXR, LDAXR, LDAR, STXR, STLXR, STLR)
    // Pattern: size 001000 o2 L o1 Rs o0 Rt2 Rn Rt
    if (raw & 0x3F000000) == 0x08000000 {
        let size = ((raw >> 30) & 0x3) as u8;
        if (raw & (1 << 21)) != 0 {
            // o1 = 1: FEAT_LSE CAS (o2 = 1) / CASP (o2 = 0, size 0x) / LDXP, STXP, LDAXP, STLXP (o2 = 0, size 1x).
            if size >= 2 && (raw & (1 << 23)) == 0 {
                // LDXP/LDAXP with Rt == Rt2 (including XZR, XZR) raise SIGILL on the Apple M3.
                if (raw & (1 << 22)) != 0 && (raw & 0x1F) == (raw >> 10) & 0x1F {
                    return Instruction::Undefined { raw };
                }
                return Instruction::LoadStoreExclusivePair {
                    rt: (raw & 0x1F) as u8,
                    rt2: ((raw >> 10) & 0x1F) as u8,
                    rn: ((raw >> 5) & 0x1F) as u8,
                    rs: ((raw >> 16) & 0x1F) as u8,
                    is_64: size == 3,
                    is_load: (raw & (1 << 22)) != 0,
                };
            }
            let (rs, rn, rt) = (
                ((raw >> 16) & 0x1F) as u8,
                ((raw >> 5) & 0x1F) as u8,
                (raw & 0x1F) as u8,
            );
            if (raw >> 10) & 0x1F != 0x1F {
                return Instruction::Unimplemented { raw };
            }
            if (raw & (1 << 23)) != 0 {
                return Instruction::Cas {
                    rs,
                    rt,
                    rn,
                    size_bytes: 1u8 << size,
                };
            }
            if size < 2 && rs % 2 == 0 && rt % 2 == 0 {
                return Instruction::Casp {
                    rs,
                    rt,
                    rn,
                    is_64: size == 1,
                };
            }
            return Instruction::Unimplemented { raw };
        }
        let is_exclusive = (raw & (1 << 23)) == 0;
        let is_load = (raw & (1 << 22)) != 0;
        let rs = ((raw >> 16) & 0x1F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rt = (raw & 0x1F) as u8;
        return Instruction::LoadStoreExclusive {
            rt,
            rn,
            rs,
            size_bytes: 1u8 << size,
            is_load,
            is_exclusive,
        };
    }

    // 14. Floating-Point 2-Source Arithmetic: FADD, FSUB, FMUL, FDIV, FMAX, FMIN
    // Pattern: 0 0 0 11110 ftype 1 Rm opcode 00 Rn Rd
    if (raw & 0xFF200C00) == 0x1E200800 {
        let ftype = (raw >> 22) & 0x3;
        if ftype == 3 && (4..=7).contains(&((raw >> 12) & 0xF)) {
            // FMAX/FMIN/FMAXNM/FMINNM Hd, Hn, Hm (FEAT_FP16)
            let op = [FpOp2::Fmax, FpOp2::Fmin, FpOp2::Fmaxnm, FpOp2::Fminnm][(((raw >> 12) & 0xF) - 4) as usize];
            return Instruction::FpHalfMinMax {
                rd: (raw & 0x1F) as u8,
                rn: ((raw >> 5) & 0x1F) as u8,
                rm: ((raw >> 16) & 0x1F) as u8,
                op,
            };
        }
        let esize = match ftype {
            0 => Some(32),
            1 => Some(64),
            3 => Some(16),
            _ => None,
        };
        if let Some(esize) = esize {
            let rm = ((raw >> 16) & 0x1F) as u8;
            let opcode = (raw >> 12) & 0xF;
            let rn = ((raw >> 5) & 0x1F) as u8;
            let rd = (raw & 0x1F) as u8;

            let op = match opcode {
                0b0000 => FpOp2::Fmul,
                0b0001 => FpOp2::Fdiv,
                0b0010 => FpOp2::Fadd,
                0b0011 => FpOp2::Fsub,
                0b0100 => FpOp2::Fmax,
                0b0101 => FpOp2::Fmin,
                0b0110 => FpOp2::Fmaxnm,
                0b0111 => FpOp2::Fminnm,
                0b1000 => FpOp2::Fnmul,
                _ => return Instruction::Unimplemented { raw },
            };

            return Instruction::FpData2 { rd, rn, rm, op, esize };
        }
    }

    // 14a1. Floating-Point 3-Source: 0 0 0 11111 ftype o1 Rm o0 Ra Rn Rd (ftype: 0=S, 1=D, 3=H)
    if (raw & 0xFF00_0000) == 0x1F00_0000 {
        let esize = match (raw >> 22) & 0x3 {
            0 => Some(32),
            1 => Some(64),
            3 => Some(16),
            _ => None,
        };
        if let Some(esize) = esize {
            return Instruction::FpData3 {
                rd: (raw & 0x1F) as u8,
                rn: ((raw >> 5) & 0x1F) as u8,
                rm: ((raw >> 16) & 0x1F) as u8,
                ra: ((raw >> 10) & 0x1F) as u8,
                o1: raw & (1 << 21) != 0,
                o0: raw & (1 << 15) != 0,
                esize,
            };
        }
    }

    // 14a2. Floating-Point round to integral: FRINTx
    if (raw & 0xFF3C7C00) == 0x1E244000 && ((raw >> 15) & 0x7) != 5 && (raw >> 22) & 0x3 <= 1 {
        return Instruction::FpRound {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            op: ((raw >> 15) & 0x7) as u8,
            is_double: (raw >> 22) & 0x3 == 1,
        };
    }

    // 14a2b. BFCVT Hd, Sn (FEAT_BF16): 0001 1110 0110 0011 0100 00 Rn Rd
    if (raw & 0xFFFF_FC00) == 0x1E63_4000 {
        return Instruction::Bfcvt {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
        };
    }

    // 14a2h. FRINT{N,P,M,Z,A,X,I} Hd, Hn (FEAT_FP16): the ftype 3 twin of the block above
    if (raw & 0xFF3C7C00) == 0x1E244000 && ((raw >> 15) & 0x7) != 5 && (raw >> 22) & 0x3 == 3 {
        return Instruction::FpRoundHalf {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            op: ((raw >> 15) & 0x7) as u8,
        };
    }

    // 14a3. FRINT32Z/FRINT32X/FRINT64Z/FRINT64X (scalar): 0 0 0 11110 ftype 1 0100 op2 10000 Rn Rd (FEAT_FRINTTS)
    if (raw & 0xFF3E_7C00) == 0x1E28_4000 && (raw >> 22) & 0x3 <= 1 {
        let op = match (raw >> 15) & 0x3 {
            0 => SimdFpOp2::Frint32z,
            1 => SimdFpOp2::Frint32x,
            2 => SimdFpOp2::Frint64z,
            _ => SimdFpOp2::Frint64x,
        };
        return Instruction::FpScalarTwoMisc {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            op,
            esize: if (raw >> 22) & 0x3 == 1 { 64 } else { 32 },
        };
    }

    // 14a4. Float <-> fixed-point conversion: FCVTZS/FCVTZU (rmode 11, opcode 0/1), SCVTF/UCVTF (rmode 00,
    // opcode 2/3). Pattern: sf 0 0 11110 ftype 0 rmode opcode scale Rn Rd, fbits = 64 - scale
    if (raw & 0x7F200000) == 0x1E000000 && (raw >> 22) & 0x3 <= 1 {
        let rmode = ((raw >> 19) & 0x3) as u8;
        let opcode = ((raw >> 16) & 0x7) as u8;
        let scale = (raw >> 10) & 0x3F;
        let is_64 = raw & (1 << 31) != 0;
        let valid = matches!((rmode, opcode), (3, 0) | (3, 1) | (0, 2) | (0, 3)) && (is_64 || scale >= 32);
        if valid {
            return Instruction::FpFixedConv {
                rd: (raw & 0x1F) as u8,
                rn: ((raw >> 5) & 0x1F) as u8,
                opcode,
                fbits: (64 - scale) as u8,
                is_64,
                is_double: (raw >> 22) & 0x3 == 1,
            };
        }
    }

    // 14a4h. The ftype 3 (half) twin of the fixed-point block above
    if (raw & 0x7F200000) == 0x1E000000 && (raw >> 22) & 0x3 == 3 {
        let rmode = ((raw >> 19) & 0x3) as u8;
        let opcode = ((raw >> 16) & 0x7) as u8;
        let scale = (raw >> 10) & 0x3F;
        let is_64 = raw & (1 << 31) != 0;
        let valid = matches!((rmode, opcode), (3, 0) | (3, 1) | (0, 2) | (0, 3)) && (is_64 || scale >= 32);
        if valid {
            return Instruction::FpFixedConvHalf {
                rd: (raw & 0x1F) as u8,
                rn: ((raw >> 5) & 0x1F) as u8,
                opcode,
                fbits: (64 - scale) as u8,
                is_64,
            };
        }
    }

    // 14a3h. The ftype 3 (half) twin of the float <-> integer conversion block below
    if (raw & 0x7F20FC00) == 0x1E200000
        && ((raw >> 16) & 0x7) <= 5
        && ((raw >> 16) & 0x7 <= 1 || (raw >> 19) & 0x3 == 0)
        && (raw >> 22) & 0x3 == 3
    {
        return Instruction::FpIntConvHalf {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            opcode: ((raw >> 16) & 0x7) as u8,
            rmode: ((raw >> 19) & 0x3) as u8,
            is_64: raw & (1 << 31) != 0,
        };
    }

    // 14a3. Float <-> integer conversion (FCVTxS/U, SCVTF, UCVTF, FCVTAS/AU); FMOV (opcodes 6, 7) is elsewhere
    // Pattern: sf 0 0 11110 ftype 1 rmode opcode 000000 Rn Rd
    // SCVTF/UCVTF/FCVTAS/FCVTAU (opcodes 2 to 5) exist only with rmode 00; sf = 1 is allowed for both types
    if (raw & 0x7F20FC00) == 0x1E200000
        && ((raw >> 16) & 0x7) <= 5
        && ((raw >> 16) & 0x7 <= 1 || (raw >> 19) & 0x3 == 0)
        && (raw >> 22) & 0x3 <= 1
    {
        return Instruction::FpIntConv {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            opcode: ((raw >> 16) & 0x7) as u8,
            rmode: ((raw >> 19) & 0x3) as u8,
            is_64: raw & (1 << 31) != 0,
            is_double: (raw >> 22) & 0x3 == 1,
        };
    }

    // 14a. Floating-Point 1-Source: FMOV, FABS, FNEG, FSQRT (opcode 0000xx), FCVT between H/S/D
    // (opcode 0001 opc, opc = destination type: 100 to single, 101 to double, 111 to half)
    // Pattern: 0 0 0 11110 ftype 1 opcode(6) 10000 Rn Rd
    let fp1_op = (raw >> 15) & 0x3F;
    let fp1_ftype = (raw >> 22) & 0x3;
    let fp1_valid = matches!(
        (fp1_op, fp1_ftype),
        (0..=3, 0 | 1 | 3) | (4, 1 | 3) | (5, 0 | 3) | (7, 0 | 1)
    );
    if (raw & 0xFF207C00) == 0x1E204000 && fp1_valid {
        let esize = match fp1_ftype {
            0 => 32,
            1 => 64,
            _ => 16,
        };
        return Instruction::FpData1 {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            op: fp1_op as u8,
            esize,
        };
    }

    // 14b. Floating-Point Conditional Select: FCSEL (ftype: 0=S, 1=D, 3=H)
    // Pattern: 0 0 0 11110 ftype 1 Rm cond 11 Rn Rd
    if (raw & 0xFF200C00) == 0x1E200C00 {
        let esize = match (raw >> 22) & 0x3 {
            0 => Some(32),
            1 => Some(64),
            3 => Some(16),
            _ => None,
        };
        if let Some(esize) = esize {
            return Instruction::FpCondSelect {
                rd: (raw & 0x1F) as u8,
                rn: ((raw >> 5) & 0x1F) as u8,
                rm: ((raw >> 16) & 0x1F) as u8,
                cond: Condition::from_u8(((raw >> 12) & 0xF) as u8),
                esize,
            };
        }
    }

    // 15. Floating-Point Compare: FCMP / FCMPE (ftype: 0=S, 1=D, 3=H)
    // FCMP/FCMPE (bit 4 = signalling) with a register (bit 3 = 0) or #0.0 (bit 3 = 1) operand
    if (raw & 0xFF20FC07) == 0x1E202000 {
        let esize = match (raw >> 22) & 0x3 {
            0 => Some(32),
            1 => Some(64),
            3 => Some(16),
            _ => None,
        };
        if let Some(esize) = esize {
            let rm = ((raw >> 16) & 0x1F) as u8;
            let rn = ((raw >> 5) & 0x1F) as u8;
            return Instruction::FpCompare {
                rn,
                rm,
                is_zero: raw & 0x8 != 0,
                esize,
                signalling: raw & 0x10 != 0,
            };
        }
    }

    // 16. System Register Read/Write: MRS Xt, <sysreg> / MSR <sysreg>, Xt
    // MRS: 1101 0101 0011 op1 CRn CRm op2 Rt (0xD5300000)
    // MSR: 1101 0101 0001 op1 CRn CRm op2 Rt (0xD5100000)
    if (raw & 0xFFF00000) == 0xD5300000 || (raw & 0xFFF00000) == 0xD5100000 {
        let is_read = (raw & (1 << 21)) != 0;
        let sysreg = ((raw >> 5) & 0x7FFF) as u16;
        let rt = (raw & 0x1F) as u8;
        return Instruction::SystemReg { rt, sysreg, is_read };
    }

    // 17. Integer Multiply-Add / Multiply-Subtract: MADD, MSUB, MUL
    // Pattern: sf 00 11011 000 Rm o0 Ra Rn Rd
    if (raw & 0x7FE00000) == 0x1B000000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let is_sub = (raw & (1 << 15)) != 0;
        let ra = ((raw >> 10) & 0x1F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        return Instruction::MultiplyAddSub {
            rd,
            rn,
            rm,
            ra,
            is_sub,
            is_64,
        };
    }

    // 18. Data-Processing (2-Source): UDIV, SDIV, LSLV, LSRV, ASRV, RORV
    // Pattern: sf 00 11010110 Rm opcode Rn Rd
    if (raw & 0x7FE00000) == 0x1AC00000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let rm = ((raw >> 16) & 0x1F) as u8;
        let opcode = (raw >> 10) & 0x3F;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;

        match opcode {
            0b000010 | 0b000011 => {
                return Instruction::Divide {
                    rd,
                    rn,
                    rm,
                    is_signed: opcode == 0b000011,
                    is_64,
                };
            }
            0b001000..=0b001011 => {
                let shift_type = match opcode & 0x3 {
                    0 => ShiftType::Lsl,
                    1 => ShiftType::Lsr,
                    2 => ShiftType::Asr,
                    _ => ShiftType::Ror,
                };
                return Instruction::ShiftReg {
                    rd,
                    rn,
                    rm,
                    shift_type,
                    is_64,
                };
            }
            // CRC32{B,H,W,X} / CRC32C{B,H,W,X}: opcode 010 C sz, sf must equal (sz == 3)
            0b010000..=0b010111 => {
                let size = (opcode & 0x3) as u8;
                if is_64 == (size == 3) {
                    return Instruction::Crc32 {
                        rd,
                        rn,
                        rm,
                        size,
                        castagnoli: (opcode & 0x4) != 0,
                    };
                }
            }
            _ => {}
        }
    }

    // 19. Floating-Point / General Register Transfer: FMOV Dd, Xn / FMOV Xd, Dn / FMOV Sd, Wn / FMOV Wd, Sn
    // 32-bit forms are type 00 (S), 64-bit forms type 01 (D)
    if (raw & 0x7FBEFC00) == 0x1E260000 && (raw >> 22) & 1 == raw >> 31 {
        let is_64 = (raw & (1 << 31)) != 0;
        let to_fp = ((raw >> 16) & 1) != 0;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        return Instruction::FpMovGen { rd, rn, to_fp, is_64 };
    }

    // 19t. FMOV Xd, Vn.D[1] (0x9EAE0000) / FMOV Vd.D[1], Xn (0x9EAF0000)
    if (raw & 0xFFFF_FC00) == 0x9EAE_0000 || (raw & 0xFFFF_FC00) == 0x9EAF_0000 {
        return Instruction::FpMovTopHalf {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            to_fp: (raw >> 16) & 1 != 0,
        };
    }

    // 19h. FMOV Hd, Wn/Xn and FMOV Wd/Xd, Hn (FEAT_FP16): sf 0 0 11110 11 1 00 11x 000000 Rn Rd (ftype 3, rmode 0)
    if (raw & 0x7FFE_FC00) == 0x1EE6_0000 {
        return Instruction::FpMovGenHalf {
            rd: (raw & 0x1F) as u8,
            rn: ((raw >> 5) & 0x1F) as u8,
            to_fp: ((raw >> 16) & 1) != 0,
            is_64: (raw & (1 << 31)) != 0,
        };
    }

    // 20. Floating-Point Scalar & 128-bit NEON Q Load / Store (Immediate unsigned offset):
    //     LDR/STR St/Dt/Qt, [Xn, #offset]
    if (raw & 0x3F000000) == 0x3D000000 {
        let size = ((raw >> 30) & 0x3) as u8;
        let opc = ((raw >> 22) & 0x3) as u8;
        let imm12 = ((raw >> 10) & 0xFFF) as u64;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rt = (raw & 0x1F) as u8;

        // 128-bit Q register load/store: size == 0b00 && (opc == 0b10 [STR Q] || opc == 0b11 [LDR Q])
        if size == 0 && (opc == 0b10 || opc == 0b11) {
            let is_load = opc == 0b11;
            let offset = (imm12 * 16) as i64;
            return Instruction::SimdLoadStoreQ {
                rt,
                rn,
                offset,
                is_load,
            };
        }

        // B / H registers
        if size < 2 && opc < 2 {
            return Instruction::SimdLoadStore {
                rt,
                rn,
                offset: (imm12 << size) as i64,
                size_bytes: 1 << size,
                is_load: opc == 0b01,
                writeback: false,
                post_index: false,
            };
        }

        if (size == 2 || size == 3) && (opc == 0b00 || opc == 0b01) {
            let is_load = opc == 0b01;
            let is_double = size == 3;
            let scale = 1u64 << size;
            let offset = (imm12 * scale) as i64;
            return Instruction::FpLoadStoreImm {
                rt,
                rn,
                offset,
                is_load,
                is_double,
            };
        }
    }

    // 21. 128-bit NEON Vector 4xFloat32 SIMD:
    //     FADD Vd.4S, Vn.4S, Vm.4S (0x4E20D400)
    //     FSUB Vd.4S, Vn.4S, Vm.4S (0x4EA0D400)
    //     FMUL Vd.4S, Vn.4S, Vm.4S (0x6E20DC00)
    //     FDIV Vd.4S, Vn.4S, Vm.4S (0x6E20FC00)
    if (raw & 0xFF20FC00) == 0x4E20D400 || (raw & 0xFFE0FC00) == 0x6E20DC00 || (raw & 0xFFE0FC00) == 0x6E20FC00 {
        let rm = ((raw >> 16) & 0x1F) as u8;
        let rn = ((raw >> 5) & 0x1F) as u8;
        let rd = (raw & 0x1F) as u8;
        let op = if (raw & 0xFFE0FC00) == 0x6E20DC00 {
            FpOp2::Fmul
        } else if (raw & 0xFFE0FC00) == 0x6E20FC00 {
            FpOp2::Fdiv
        } else if (raw & (1 << 23)) != 0 {
            FpOp2::Fsub
        } else {
            FpOp2::Fadd
        };
        return if raw & (1 << 22) != 0 {
            Instruction::SimdVec2D { rd, rn, rm, op }
        } else {
            Instruction::SimdVec4S { rd, rn, rm, op }
        };
    }

    decode_extra(raw).or_else(|| decode_intvec(raw)).unwrap_or_else(|| {
        if is_unallocated(raw) {
            Instruction::Undefined { raw }
        } else {
            Instruction::Unimplemented { raw }
        }
    })
}

/// Words no decoder above knows that sit in an unallocated part of the A64 map, so they are guest faults
/// (`SIGILL`) rather than gaps in ounce-core. Only the groups below are listed; checked against LLVM
/// with all extensions enabled and sampled on an Apple M3.
fn is_unallocated(raw: u32) -> bool {
    // Data-processing (3 source): sf op54 11011 op31 Rm o0 Ra Rn Rd. op31 = 011 with sf = 1 is FEAT_CPA.
    if raw & 0x1F00_0000 == 0x1B00_0000 {
        let sf = raw >> 31 != 0;
        let op54 = (raw >> 29) & 3;
        let (op31, o0) = ((raw >> 21) & 7, (raw >> 15) & 1);
        let allocated = op31 == 0 || (sf && matches!((op31, o0), (1 | 3 | 5, _) | (2 | 6, 0)));
        return op54 != 0 || !allocated;
    }
    // Branch (register), 1101011 opc(4): at EL0 only BR/BLR/RET (0000-0010) and BRAA/BLRAA (1000, 1001)
    // execute. ERET and DRPS are UNDEFINED at EL0 and the other opc values are unallocated.
    if raw & 0xFE00_0000 == 0xD600_0000 {
        return !matches!((raw >> 21) & 0xF, 0b0000..=0b0010 | 0b1000 | 0b1001);
    }
    // SIMD&FP single-register load/store: size 111 1 0x opc.
    if raw & 0x3E00_0000 == 0x3C00_0000 {
        let unsigned_offset = raw & (1 << 24) != 0;
        let bit21 = raw & (1 << 21) != 0;
        let idx = (raw >> 10) & 3;
        // Bit 21 set with bits 11:10 = 00 is the FEAT_LSFE atomic space, a real extension.
        if !unsigned_offset && bit21 && idx == 0b00 {
            return false;
        }
        // opc 1x is the 128-bit form, which exists only for size 00.
        let bad_size = raw >> 30 != 0 && raw & (1 << 23) != 0;
        // With bit 21 set, only the register offset form (bits 11:10 = 10) remains.
        let bad_index = !unsigned_offset && bit21 && idx != 0b10;
        return bad_size || bad_index;
    }
    // Advanced SIMD extract, 0 Q 101110 op2 0 Rm 0 imm4 0 Rn Rd: only EXT is allocated, with op2 = 00 and,
    // when Q = 0, imm4 < 8. Checked on all words of the class against LLVM.
    if raw & 0xBF20_8400 == 0x2E00_0000 {
        let q = raw & (1 << 30) != 0;
        return raw & 0x00C0_0000 != 0 || (!q && raw & (1 << 14) != 0);
    }
    // The Advanced SIMD structure load/store space needs bit 31 clear.
    raw & 0xBE00_0000 == 0x8C00_0000
        // Branch space, bits 30:25 = 111011 (FEAT_CMPBR uses only 111010).
        || raw & 0x7E00_0000 == 0x7600_0000
        // bits 29:24 = 001001 hold the FEAT_LSUI forms, all of which have bit 21 clear.
        || raw & 0x3F20_0000 == 0x0920_0000
}

/// FEAT_PAuth: the HINT-space forms, the data-processing (1-source) forms, `PACGA`, the
/// authenticated branches and `LDRAA`/`LDRAB`. Unallocated encodings in these groups return `None`.
fn decode_pauth(raw: u32) -> Option<Instruction> {
    use PacKey::*;
    use PacModifier::{Reg, Zero};
    use PauthOp::*;
    let rd = (raw & 0x1F) as u8;
    let rn = ((raw >> 5) & 0x1F) as u8;
    let pauth = |rd, op, key, modifier| Some(Instruction::Pauth { rd, op, key, modifier });

    // HINT #imm: 1101 0101 0000 0011 0010 CRm op2 11111
    if (raw & 0xFFFF_F01F) == 0xD503_201F {
        return match (raw >> 5) & 0x7F {
            7 => pauth(30, Strip, IA, Zero),   // XPACLRI
            8 => pauth(17, Sign, IA, Reg(16)), // PACIA1716
            10 => pauth(17, Sign, IB, Reg(16)),
            12 => pauth(17, Auth, IA, Reg(16)), // AUTIA1716
            14 => pauth(17, Auth, IB, Reg(16)),
            24 => pauth(30, Sign, IA, Zero),    // PACIAZ
            25 => pauth(30, Sign, IA, Reg(31)), // PACIASP
            26 => pauth(30, Sign, IB, Zero),
            27 => pauth(30, Sign, IB, Reg(31)),
            28 => pauth(30, Auth, IA, Zero),    // AUTIAZ
            29 => pauth(30, Auth, IA, Reg(31)), // AUTIASP
            30 => pauth(30, Auth, IB, Zero),
            31 => pauth(30, Auth, IB, Reg(31)),
            _ => None,
        };
    }

    // Data-processing (1 source), opcode2 = 00001: 1 1 0 11010110 00001 opcode Rn Rd
    if (raw & 0xFFFF_8000) == 0xDAC1_0000 {
        let opcode = (raw >> 10) & 0x3F;
        let key = [IA, IB, DA, DB][(opcode & 3) as usize];
        return match opcode {
            0..=7 => pauth(rd, if opcode < 4 { Sign } else { Auth }, key, Reg(rn)),
            8..=15 if rn == 31 => pauth(rd, if opcode < 12 { Sign } else { Auth }, key, Zero),
            16 | 17 if rn == 31 => pauth(rd, Strip, if opcode == 16 { IA } else { DA }, Zero),
            _ => None,
        };
    }

    // PACGA: 1 0 0 11010110 Rm 001100 Rn Rd
    if (raw & 0xFFE0_FC00) == 0x9AC0_3000 {
        return Some(Instruction::Pacga {
            rd,
            rn,
            rm: ((raw >> 16) & 0x1F) as u8,
        });
    }

    // Branch (register) with pointer authentication: 1101011 Z 0 op(2) 11111 00001 M Rn Rm
    if (raw & 0xFE9F_F800) == 0xD61F_0800 {
        let z = (raw >> 24) & 1;
        let opc = (raw >> 21) & 3;
        let key = if (raw >> 10) & 1 == 0 { IA } else { IB };
        let rm = rd;
        let op = match opc {
            0 => BranchRegOp::Br,
            1 => BranchRegOp::Blr,
            2 => BranchRegOp::Ret,
            _ => return None,
        };
        let modifier = match (z, op) {
            (0, BranchRegOp::Ret) if rn == 31 && rm == 31 => {
                return Some(Instruction::BranchRegAuth {
                    rn: 30,
                    op,
                    key,
                    modifier: Reg(31),
                });
            }
            (0, BranchRegOp::Br | BranchRegOp::Blr) if rm == 31 => Zero,
            (1, BranchRegOp::Br | BranchRegOp::Blr) => Reg(rm),
            _ => return None,
        };
        return Some(Instruction::BranchRegAuth { rn, op, key, modifier });
    }

    // LDRAA/LDRAB: 11 111 0 00 M S 1 imm9 W 1 Rn Rt
    if (raw & 0xFF20_0400) == 0xF820_0400 {
        let simm = (((raw >> 22) & 1) << 9 | (raw >> 12) & 0x1FF) as u64;
        // The writeback form over its own data register is SIGILL on the Apple M3, like other loads.
        if (raw >> 11) & 1 != 0 && rn == rd && rn != 31 {
            return Some(Instruction::Undefined { raw });
        }
        return Some(Instruction::LoadAuth {
            rt: rd,
            rn,
            offset: sign_extend(simm, 10) << 3,
            key: if (raw >> 23) & 1 == 0 { DA } else { DB },
            writeback: (raw >> 11) & 1 != 0,
        });
    }
    None
}

/// Scalar and AdvSIMD encodings added for libnx-built homebrew (`memset`, `strlen`, `strcmp`,
/// `__nx_dynamic`). Field layouts follow the Arm A64 encoding tables.
fn decode_extra(raw: u32) -> Option<Instruction> {
    let rd = (raw & 0x1F) as u8;
    let rn = ((raw >> 5) & 0x1F) as u8;
    let rm = ((raw >> 16) & 0x1F) as u8;
    let q = (raw & (1 << 30)) != 0;
    let u = (raw & (1 << 29)) != 0;
    let size = (raw >> 22) & 0x3;

    // 21a. FJCVTZS Wd, Dn (FEAT_JSCVT): 0 0 0 11110 01 1 11 110 000000 Rn Rd (sf = 0, ftype = double, rmode = 11, opcode = 110)
    if (raw & 0xFFFF_FC00) == 0x1E7E_0000 {
        return Some(Instruction::Fjcvtzs { rd, rn });
    }

    // 21b. FMOV (scalar, immediate): 0 0 0 11110 ftype 1 imm8 100 00000 Rd. Writes the low 32/64 bits of
    //      Vd and zeroes the rest, which is SimdModImm without replication.
    if (raw & 0xFF20_1FE0) == 0x1E20_1000 {
        let imm8 = ((raw >> 13) & 0xFF) as u64;
        let (a, b, cd, efgh) = (imm8 >> 7, (imm8 >> 6) & 1, (imm8 >> 4) & 3, imm8 & 0xF);
        let imm = match (raw >> 22) & 0x3 {
            0 => a << 31 | (b ^ 1) << 30 | (if b != 0 { 0x1F } else { 0 }) << 25 | cd << 23 | efgh << 19,
            1 => a << 63 | (b ^ 1) << 62 | (if b != 0 { 0xFF } else { 0 }) << 54 | cd << 52 | efgh << 48,
            // VFPExpandImm(N = 16): sign, NOT(b) : b : b : cd as the 5-bit exponent, efgh : 000000 as the fraction
            3 => a << 15 | ((b ^ 1) << 4 | (if b != 0 { 3 } else { 0 }) << 2 | cd) << 10 | efgh << 6,
            _ => return None,
        };
        return Some(Instruction::SimdModImm {
            rd,
            imm,
            op: SimdImmOp::Mov,
            q: false,
        });
    }

    // 22. Data-Processing (1-Source): sf 1 0 11010110 00000 opcode Rn Rd
    if (raw & 0x7FFF_E000) == 0x5AC0_0000 {
        let is_64 = (raw & (1 << 31)) != 0;
        let op = match ((raw >> 10) & 0x7, is_64) {
            (0, _) => DataProc1Op::Rbit,
            (1, _) => DataProc1Op::Rev16,
            (2, _) => DataProc1Op::Rev32,
            (3, true) => DataProc1Op::Rev64,
            (4, _) => DataProc1Op::Clz,
            (5, _) => DataProc1Op::Cls,
            _ => return None,
        };
        return Some(Instruction::DataProc1 { rd, rn, op, is_64 });
    }

    // 23. Multiply High: 1 00 11011 U 10 Rm 0 (Ra) Rn Rd
    // Bits 14:10 are 11111 in the Arm manual, but both the Apple M3 and the Neoverse-N2 run the word
    // whatever they hold (20,000 SMULH + 20,000 UMULH random words each: 0 refused), so they are ignored.
    if (raw & 0xFF60_8000) == 0x9B40_0000 {
        let is_signed = (raw & (1 << 23)) == 0;
        return Some(Instruction::MultiplyHigh { rd, rn, rm, is_signed });
    }

    // 24. Multiply Long: 1 00 11011 U 01 Rm o0 Ra Rn Rd
    if (raw & 0xFF60_0000) == 0x9B20_0000 {
        let is_signed = (raw & (1 << 23)) == 0;
        let is_sub = (raw & (1 << 15)) != 0;
        let ra = ((raw >> 10) & 0x1F) as u8;
        return Some(Instruction::MultiplyLong {
            rd,
            rn,
            rm,
            ra,
            is_signed,
            is_sub,
        });
    }

    // 25. SIMD&FP Load/Store (unscaled / post-index / pre-index): size 111 1 00 opc 0 imm9 idx Rn Rt
    if (raw & 0x3F20_0000) == 0x3C00_0000 {
        let opc = (raw >> 22) & 0x3;
        let idx = (raw >> 10) & 0x3;
        let sz = (raw >> 30) & 0x3;
        let size_bytes = match (sz, opc & 0b10) {
            (0, 0b10) => 16,
            (s, 0) => 1u8 << s,
            _ => return None,
        };
        if idx == 0b10 {
            return None;
        }
        let offset = sign_extend(((raw >> 12) & 0x1FF) as u64, 9);
        return Some(Instruction::SimdLoadStore {
            rt: rd,
            rn,
            offset,
            size_bytes,
            is_load: (opc & 1) != 0,
            writeback: idx != 0,
            post_index: idx == 0b01,
        });
    }

    // 25b. SIMD&FP Load/Store (register offset): size 111 1 00 opc 1 Rm option S 10 Rn Rt
    if (raw & 0x3F20_0C00) == 0x3C20_0800 {
        let opc = (raw >> 22) & 0x3;
        let sz = (raw >> 30) & 0x3;
        let (size_bytes, log2) = match (sz, opc & 0b10) {
            (0, 0b10) => (16u8, 4u8),
            (s, 0) => (1u8 << s, s as u8),
            _ => return None,
        };
        let option = ((raw >> 13) & 0x7) as u8;
        if option & 0b010 == 0 {
            return None;
        }
        let shift = if (raw & (1 << 12)) != 0 { log2 } else { 0 };
        return Some(Instruction::SimdLoadStoreReg {
            rt: rd,
            rn,
            rm,
            option,
            shift,
            size_bytes,
            is_load: (opc & 1) != 0,
        });
    }

    // 26. LD1/ST1 (multiple structures): 0 Q 0011000 L 000000 opcode size Rn Rt
    //     post-index:                    0 Q 0011001 L 0 Rm    opcode size Rn Rt
    let no_offset = (raw & 0xBFBF_0000) == 0x0C00_0000;
    let post = (raw & 0xBFA0_0000) == 0x0C80_0000;
    if no_offset || post {
        let size_field = (raw >> 10) & 0x3;
        let regs = match (raw >> 12) & 0xF {
            0b0111 => 1,
            0b1010 => 2,
            0b0110 => 3,
            0b0010 => 4,
            0b1000 | 0b0100 | 0b0000 => {
                // LD2/LD3/LD4, ST2/ST3/ST4: interleaved elements; 64-bit elements need Q
                if size_field == 3 && !q {
                    return None;
                }
                return Some(Instruction::SimdLoadStoreStruct {
                    rt: rd,
                    rn,
                    rm: if post { rm } else { 31 },
                    selem: [4, 3, 2][((raw >> 14) & 0x3) as usize],
                    esize: 8 << size_field,
                    q,
                    is_load: (raw & (1 << 22)) != 0,
                    post_index: post,
                });
            }
            _ => return None,
        };
        return Some(Instruction::SimdLoadStoreMulti {
            rt: rd,
            rn,
            rm: if post { rm } else { 31 },
            regs,
            q,
            is_load: (raw & (1 << 22)) != 0,
            post_index: post,
        });
    }

    // 27a. AdvSIMD scalar copy: 01 op=0 11110000 imm5 0 0000 1 Rn Rd (DUP scalar from element)
    if (raw & 0xFFE0_FC00) == 0x5E00_0400 {
        let imm5 = (raw >> 16) & 0x1F;
        if imm5 & 0xF == 0 {
            return None;
        }
        let low = imm5.trailing_zeros();
        return Some(Instruction::SimdDupScalar {
            rd,
            rn,
            esize: 8u8 << low,
            index: (imm5 >> (low + 1)) as u8,
        });
    }

    // 27. AdvSIMD copy: 0 Q op 01110000 imm5 0 imm4 1 Rn Rd
    //     DUP (element) imm4 0000, DUP (general) 0001, INS (general) 0011, UMOV 0111; op = 1: INS (element)
    if (raw & 0x9FE0_8400) == 0x0E00_0400 {
        let imm5 = (raw >> 16) & 0x1F;
        if imm5 & 0xF == 0 {
            return None;
        }
        let low = imm5.trailing_zeros();
        let esize = 8u8 << low;
        let index = (imm5 >> (low + 1)) as u8;
        if u {
            if !q {
                return None;
            }
            let src_index = (((raw >> 11) & 0xF) >> low) as u8;
            return Some(Instruction::SimdInsElement {
                rd,
                rn,
                esize,
                dst_index: index,
                src_index,
            });
        }
        match (raw >> 11) & 0xF {
            0b0000 if !(esize == 64 && !q) => {
                return Some(Instruction::SimdDupElement {
                    rd,
                    rn,
                    esize,
                    index,
                    q,
                });
            }
            0b0011 if q => {
                return Some(Instruction::SimdInsGeneral { rd, rn, esize, index });
            }
            0b0001 if !(esize == 64 && !q) => {
                return Some(Instruction::SimdDupGeneral { rd, rn, esize, q });
            }
            0b0111 if (esize == 64) == q => {
                let index = (imm5 >> (low + 1)) as u8;
                return Some(Instruction::SimdMovToGeneral { rd, rn, esize, index });
            }
            0b0101 if esize <= 32 && (q || esize <= 16) => {
                return Some(Instruction::SimdSmov {
                    rd,
                    rn,
                    esize,
                    index,
                    x: q,
                });
            }
            _ => return None,
        }
    }

    // 26b. LD1-LD4/ST1-ST4 (single structure) and LD1R-LD4R: 0 Q 0011010 L R 00000 opcode S size Rn Rt,
    //      post-index 0 Q 0011011 L R Rm opcode S size Rn Rt. The register count is ((opcode<0> << 1) | R) + 1.
    let single = (raw & 0xBF9F_0000) == 0x0D00_0000;
    let single_post = (raw & 0xBF80_0000) == 0x0D80_0000;
    if single || single_post {
        let is_load = (raw & (1 << 22)) != 0;
        let opcode = (raw >> 13) & 0x7;
        let s_bit = (raw >> 12) & 1;
        let sz = (raw >> 10) & 0x3;
        let qb = (raw >> 30) & 1;
        let nregs = ((((opcode & 1) << 1) | ((raw >> 21) & 1)) + 1) as u8;
        let (esize, index, replicate) = match opcode >> 1 {
            0b00 => (8u8, (qb << 3 | s_bit << 2 | sz) as u8, false),
            0b01 if sz & 1 == 0 => (16, (qb << 2 | s_bit << 1 | sz >> 1) as u8, false),
            0b10 if sz == 0 => (32, (qb << 1 | s_bit) as u8, false),
            0b10 if sz == 1 && s_bit == 0 => (64, qb as u8, false),
            0b11 if is_load && s_bit == 0 => (8u8 << sz, 0, true),
            _ => return None,
        };
        return Some(Instruction::SimdLoadStoreSingle {
            rt: rd,
            rn,
            rm: if single_post { rm } else { 31 },
            esize,
            index,
            replicate,
            q,
            is_load,
            post_index: single_post,
            nregs,
        });
    }

    // 21b'. Add/subtract with carry: sf op S 11010000 Rm 000000 Rn Rd
    if (raw & 0x1FE0_FC00) == 0x1A00_0000 {
        return Some(Instruction::AddSubCarry {
            rd,
            rn,
            rm,
            is_sub: raw & (1 << 30) != 0,
            set_flags: raw & (1 << 29) != 0,
            is_64: raw & (1 << 31) != 0,
        });
    }

    // 21c. FCCMP/FCCMPE: 0 0 0 11110 ftype 1 Rm cond 01 Rn op nzcv (ftype 0 = single, 1 = double, 3 = half)
    if (raw & 0xFF20_0C00) == 0x1E20_0400 {
        let esize = match size {
            0 => Some(32),
            1 => Some(64),
            3 => Some(16),
            _ => None,
        };
        if let Some(esize) = esize {
            return Some(Instruction::FpCondCompare {
                rn,
                rm,
                nzcv: (raw & 0xF) as u8,
                cond: Condition::from_u8(((raw >> 12) & 0xF) as u8),
                esize,
                signalling: raw & 0x10 != 0,
            });
        }
    }

    // 26a0d. SUDOT (size 00) / USDOT (size 10) by element (FEAT_I8MM): 0 Q 0 01111 size L M Rm 1111 H 0 Rn Rd,
    //        group index H:L, Rm is M:Rm
    if (raw & 0xBF40_F400) == 0x0F00_F000 {
        let usdot = size == 2;
        return Some(Instruction::SimdByElement {
            rd,
            rn,
            rm: ((raw >> 16) & 0x1F) as u8,
            index: (((raw >> 10) & 2) | ((raw >> 21) & 1)) as u8,
            op: SimdElemOp::Dot {
                n_signed: !usdot,
                m_signed: usdot,
            },
            esize: 32,
            q,
            scalar: false,
        });
    }

    // 26a0c. BFDOT (FEAT_BF16, by element): 0 Q 0 01111 01 L M Rm 1111 H 0 Rn Rd, pair index H:L, Rm is M:Rm
    if (raw & 0xBFC0_F400) == 0x0F40_F000 {
        let index = ((raw >> 10) & 2) | ((raw >> 21) & 1);
        return Some(Instruction::Bfdot {
            rd,
            rn,
            rm: ((raw >> 16) & 0x1F) as u8,
            q,
            index: Some(index as u8),
        });
    }

    // 26a0b. BFMLALB/BFMLALT (FEAT_BF16, by element): 0 Q 0 01111 11 L M Rm 1111 H 0 Rn Rd, Q selects T,
    //        index H:L:M, Rm is V0-V15
    if (raw & 0xBFC0_F400) == 0x0FC0_F000 {
        let index = ((raw >> 9) & 4) | ((raw >> 20) & 3);
        return Some(Instruction::Bfmlal {
            rd,
            rn,
            rm: ((raw >> 16) & 0xF) as u8,
            top: q,
            index: Some(index as u8),
        });
    }

    // 26a'. AdvSIMD vector x indexed element, floating point: 0 Q U 01111 size L M Rm opcode H 0 Rn Rd
    //       (FMLA 0001, FMLS 0101, FMUL 1001, FMULX U=1 1001; size 00 half, 10 single, 11 double) and FEAT_FHM
    //       FMLAL 0000, FMLSL 0100, FMLAL2 U=1 1000, FMLSL2 U=1 1100 (size 10, vector only); other opcodes
    //       (SDOT, integer, ...) fall through. Scalar form: 01 U 11111 size L M Rm opcode H 0 Rn Rd.
    //       Half elements index with H:L:M and Rm is V0-V15; single with H:L, double with H (L must be 0).
    for (mask, want, scalar) in [
        (0x9F00_0400u32, 0x0F00_0000u32, false),
        (0xDF00_0400, 0x5F00_0000, true),
    ] {
        if (raw & mask) != want || size == 1 {
            continue;
        }
        let op = match ((raw >> 12) & 0xF, u, size) {
            (0b0001, false, _) => Some(SimdFpElementOp::Fmla),
            (0b0101, false, _) => Some(SimdFpElementOp::Fmls),
            (0b1001, false, _) => Some(SimdFpElementOp::Fmul),
            (0b1001, true, _) => Some(SimdFpElementOp::Fmulx),
            (0b0000, false, 2) if !scalar => Some(SimdFpElementOp::Fmlal),
            (0b0100, false, 2) if !scalar => Some(SimdFpElementOp::Fmlsl),
            (0b1000, true, 2) if !scalar => Some(SimdFpElementOp::Fmlal2),
            (0b1100, true, 2) if !scalar => Some(SimdFpElementOp::Fmlsl2),
            _ => None,
        };
        if let Some(op) = op {
            let (h, l, m) = ((raw >> 11) & 1, (raw >> 21) & 1, (raw >> 20) & 1);
            let widening = matches!(
                op,
                SimdFpElementOp::Fmlal | SimdFpElementOp::Fmlsl | SimdFpElementOp::Fmlal2 | SimdFpElementOp::Fmlsl2
            );
            let half_index = size == 0 || widening;
            let (rm, index) = if half_index {
                (((raw >> 16) & 0xF) as u8, ((h << 2) | (l << 1) | m) as u8)
            } else {
                (
                    ((m << 4) | ((raw >> 16) & 0xF)) as u8,
                    if size == 3 { h } else { (h << 1) | l } as u8,
                )
            };
            if size == 3 && (l == 1 || (!q && !scalar)) {
                return None;
            }
            let esize = if size == 0 { 16 } else { 8 << size };
            return Some(Instruction::SimdFpByElement {
                rd,
                rn,
                rm,
                index,
                op,
                esize,
                q: q || scalar && size == 3,
                scalar,
            });
        }
    }

    // 26a0. FCMLA (by element): 0 Q 1 01111 size L M Rm 0 rot 1 H 0 Rn Rd. size 01: .4H/.8H with pair index H:L
    //       (.4H only has pairs 0 and 1); size 10: .4S with pair index H (L = 0, Q = 1). Rm is M:Rm.
    if (raw & 0xBF00_9400) == 0x2F00_1000 {
        let (h, l) = ((raw >> 11) & 1, (raw >> 21) & 1);
        let index = match size {
            1 if q || h == 0 => (h << 1) | l,
            2 if q && l == 0 => h,
            _ => return None,
        };
        return Some(Instruction::Fcmla {
            rd,
            rn,
            rm: ((raw >> 16) & 0x1F) as u8,
            esize: 8u8 << size,
            q,
            rot: ((raw >> 13) & 3) as u8,
            index: Some(index as u8),
        });
    }

    // 26a''. AdvSIMD indexed element, integer: 0 Q U 01111 size L M Rm opcode H 0 Rn Rd
    //        MUL/MLA/MLS/SQDMULH/SQRDMULH, S/UMULL/MLAL/MLSL, SQDMULL/SQDMLAL/SQDMLSL (size 1 or 2), SDOT/UDOT (size 2)
    if (raw & 0x9F00_0400) == 0x0F00_0000 && (size == 1 || size == 2) {
        let opcode = (raw >> 12) & 0xF;
        let (h, l, m) = ((raw >> 11) & 1, (raw >> 21) & 1, (raw >> 20) & 1);
        // halfword elements: Rm is 4 bits and M extends the index; word elements: M extends Rm
        let (rm, index) = if size == 1 {
            (((raw >> 16) & 0xF) as u8, ((h << 2) | (l << 1) | m) as u8)
        } else {
            ((((m << 4) | ((raw >> 16) & 0xF)) as u8), ((h << 1) | l) as u8)
        };
        let esize = 8u8 << size;
        let op = match (opcode, u) {
            (0b1000, false) => SimdElemOp::Op3(SimdOp3::Mul),
            (0b0000, true) => SimdElemOp::Op3(SimdOp3::Mla),
            (0b0100, true) => SimdElemOp::Op3(SimdOp3::Mls),
            (0b1100, false) => SimdElemOp::Op3(SimdOp3::Sqdmulh),
            (0b1101, false) => SimdElemOp::Op3(SimdOp3::Sqrdmulh),
            (0b1101, true) => SimdElemOp::Op3(SimdOp3::Sqrdmlah),
            (0b1111, true) => SimdElemOp::Op3(SimdOp3::Sqrdmlsh),
            (0b1010, _) => SimdElemOp::Long(SimdLongOp::Mull, !u),
            (0b0010, _) => SimdElemOp::Long(SimdLongOp::Mlal, !u),
            (0b0110, _) => SimdElemOp::Long(SimdLongOp::Mlsl, !u),
            (0b1011, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmull),
            (0b0011, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmlal),
            (0b0111, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmlsl),
            (0b1110, _) if size == 2 => {
                return Some(Instruction::SimdByElement {
                    rd,
                    rn,
                    rm,
                    index: ((h << 1) | l) as u8,
                    op: SimdElemOp::Dot {
                        n_signed: !u,
                        m_signed: !u,
                    },
                    esize: 32,
                    q,
                    scalar: false,
                });
            }
            _ => return None,
        };
        return Some(Instruction::SimdByElement {
            rd,
            rn,
            rm,
            index,
            op,
            esize,
            q,
            scalar: false,
        });
    }

    // 26a'''. AdvSIMD scalar x indexed element, integer: 01 U 11111 size L M Rm opcode H 0 Rn Rd
    //         SQDMULH, SQRDMULH, SQDMULL, SQDMLAL, SQDMLSL (size 1 or 2); U = 1: SQRDMLAH 1101, SQRDMLSH 1111
    let rdm = matches!((raw >> 12) & 0xF, 0b1101 | 0b1111);
    if (raw & 0xDF00_0400) == 0x5F00_0000 && (!u || rdm) && (size == 1 || size == 2) {
        let (h, l, m) = ((raw >> 11) & 1, (raw >> 21) & 1, (raw >> 20) & 1);
        let (rm, index) = if size == 1 {
            (((raw >> 16) & 0xF) as u8, ((h << 2) | (l << 1) | m) as u8)
        } else {
            ((((m << 4) | ((raw >> 16) & 0xF)) as u8), ((h << 1) | l) as u8)
        };
        let op = match ((raw >> 12) & 0xF, u) {
            (0b1101, true) => SimdElemOp::Op3(SimdOp3::Sqrdmlah),
            (0b1111, true) => SimdElemOp::Op3(SimdOp3::Sqrdmlsh),
            (0b1100, false) => SimdElemOp::Op3(SimdOp3::Sqdmulh),
            (0b1101, false) => SimdElemOp::Op3(SimdOp3::Sqrdmulh),
            (0b1011, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmull),
            (0b0011, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmlal),
            (0b0111, false) => SimdElemOp::SatLong(SimdSatLongOp::Sqdmlsl),
            _ => return None,
        };
        return Some(Instruction::SimdByElement {
            rd,
            rn,
            rm,
            index,
            op,
            esize: 8u8 << size,
            q: false,
            scalar: true,
        });
    }

    // 26a4f. BFMMLA (FEAT_BF16): 0110 1110 010 Rm 111011 Rn Rd
    if (raw & 0xFFE0_FC00) == 0x6E40_EC00 {
        return Some(Instruction::Bfmmla { rd, rn, rm });
    }

    // 26a4e. BFDOT (FEAT_BF16, vector): 0 Q 1 01110 01 0 Rm 1111 1 1 Rn Rd
    if (raw & 0xBFE0_FC00) == 0x2E40_FC00 {
        return Some(Instruction::Bfdot {
            rd,
            rn,
            rm,
            q,
            index: None,
        });
    }

    // 26a4d. BFMLALB/BFMLALT (FEAT_BF16, vector): 0 Q 1 01110 11 0 Rm 11111 1 Rn Rd, Q selects T
    if (raw & 0xBFE0_FC00) == 0x2EC0_FC00 {
        return Some(Instruction::Bfmlal {
            rd,
            rn,
            rm,
            top: q,
            index: None,
        });
    }

    // 26a4c. FCADD: 0 Q 1 01110 size 0 Rm 1 11 rot 0 1 Rn Rd. size 01 = .4H/.8H, 10 = .2S/.4S, 11 = .2D (needs Q).
    //        FCMLA: 0 Q 1 01110 size 0 Rm 1 10 rot 1 Rn Rd, the same sizes.
    if (raw & 0xBF20_E400) == 0x2E00_C400 && size != 0 && (size != 3 || q) {
        return Some(Instruction::Fcmla {
            rd,
            rn,
            rm,
            esize: 8u8 << size,
            q,
            rot: ((raw >> 11) & 3) as u8,
            index: None,
        });
    }
    if (raw & 0xBF20_EC00) == 0x2E00_E400 {
        let double = size == 3;
        if size == 0 || (double && !q) {
            return None;
        }
        return Some(Instruction::Fcadd {
            rd,
            rn,
            rm,
            esize: 8u8 << size,
            q: q || double,
            rot90: (raw >> 12) & 1 == 0,
        });
    }

    // 26a4b. SQRDMLAH/SQRDMLSH (vector, three-same): 0 Q 1 01110 size 0 Rm 1 000x 1 Rn Rd.
    //        size 01 (half) or 10 (word). Bit 11 selects SH. Other sizes and opcodes stay undecoded.
    //        Scalar form: 01 1 11110 size 0 Rm 1 000x 1 Rn Rd (Hd/Sd), the rest of Vd zeroed.
    if (raw & 0xFF20_F400) == 0x7E00_8400 && (size == 1 || size == 2) {
        let op = if (raw >> 11) & 1 == 1 {
            SimdOp3::Sqrdmlsh
        } else {
            SimdOp3::Sqrdmlah
        };
        return Some(Instruction::SimdScalarThreeSame {
            rd,
            rn,
            rm,
            op,
            esize: 8u8 << size,
        });
    }
    if (raw & 0xBF20_8400) == 0x2E00_8400 && (size == 1 || size == 2) {
        let op = match (raw >> 11) & 0xF {
            0b0000 => Some(SimdOp3::Sqrdmlah),
            0b0001 => Some(SimdOp3::Sqrdmlsh),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::SimdThreeSame {
                rd,
                rn,
                rm,
                op,
                esize: 8u8 << size,
                q,
            });
        }
    }

    // 26a4m. SMMLA (U0 B0), UMMLA (U1 B0), USMMLA (U0 B1) (FEAT_I8MM): 0 1 U 01110 10 0 Rm 1010 B 1 Rn Rd
    if (raw & 0xDFE0_F400) == 0x4E80_A400 {
        let (n_signed, m_signed) = match (u, (raw >> 11) & 1) {
            (false, 0) => (true, true),
            (true, 0) => (false, false),
            (false, _) => (false, true),
            _ => return None,
        };
        return Some(Instruction::SimdMmla {
            rd,
            rn,
            rm,
            n_signed,
            m_signed,
        });
    }

    // 26a4u. USDOT (FEAT_I8MM, vector): 0 Q 0 01110 10 0 Rm 10011 1 Rn Rd (unsigned Vn, signed Vm bytes)
    if (raw & 0xBFE0_FC00) == 0x0E80_9C00 {
        return Some(Instruction::SimdByElement {
            rd,
            rn,
            rm,
            index: 0xFF,
            op: SimdElemOp::Dot {
                n_signed: false,
                m_signed: true,
            },
            esize: 32,
            q,
            scalar: false,
        });
    }

    // 26a4. AdvSIMD vector SDOT/UDOT: 0 Q U 01110 10 0 Rm 10010 1 Rn Rd
    if (raw & 0x9FE0_FC00) == 0x0E80_9400 {
        return Some(Instruction::SimdByElement {
            rd,
            rn,
            rm,
            index: 0xFF,
            op: SimdElemOp::Dot {
                n_signed: !u,
                m_signed: !u,
            },
            esize: 32,
            q,
            scalar: false,
        });
    }

    // 26b'. AdvSIMD extract: 0 Q 101110 00 0 Rm 0 imm4 0 Rn Rd (EXT)
    if (raw & 0xBFE0_8400) == 0x2E00_0000 {
        let index = ((raw >> 11) & 0xF) as u8;
        if !q && index >= 8 {
            return None;
        }
        return Some(Instruction::SimdExt { rd, rn, rm, index, q });
    }

    // 26b2. AdvSIMD table lookup: 0 Q 001110 00 0 Rm 0 len op 00 Rn Rd (TBL/TBX)
    if (raw & 0xBFE0_8C00) == 0x0E00_0000 {
        let regs = (((raw >> 13) & 0x3) + 1) as u8;
        return Some(Instruction::SimdTbl {
            rd,
            rn,
            rm,
            regs,
            is_tbx: (raw & (1 << 12)) != 0,
            q,
        });
    }

    // 26c. AdvSIMD permute: 0 Q 001110 size 0 Rm 0 opc 10 Rn Rd (UZP1/TRN1/ZIP1/UZP2/TRN2/ZIP2)
    if (raw & 0xBF20_8C00) == 0x0E00_0800 {
        let op = match (raw >> 12) & 0x7 {
            0b001 => SimdPermuteOp::Uzp1,
            0b010 => SimdPermuteOp::Trn1,
            0b011 => SimdPermuteOp::Zip1,
            0b101 => SimdPermuteOp::Uzp2,
            0b110 => SimdPermuteOp::Trn2,
            0b111 => SimdPermuteOp::Zip2,
            _ => return None,
        };
        if size == 3 && !q {
            return None;
        }
        return Some(Instruction::SimdPermute {
            rd,
            rn,
            rm,
            op,
            esize: 8u8 << size,
            q,
        });
    }

    // 27b. AdvSIMD three different (widening multiply): 0 Q U 01110 size 1 Rm opcode 00 Rn Rd
    if (raw & 0x9F20_0C00) == 0x0E20_0000 {
        let opcode = (raw >> 12) & 0xF;
        if matches!(opcode, 0b0100 | 0b0110) && size < 3 {
            let op = match (opcode, u) {
                (0b0100, false) => SimdNarrowOp::Addhn,
                (0b0100, true) => SimdNarrowOp::Raddhn,
                (0b0110, false) => SimdNarrowOp::Subhn,
                _ => SimdNarrowOp::Rsubhn,
            };
            return Some(Instruction::SimdNarrow {
                rd,
                rn,
                rm,
                op,
                esize: 8u8 << size,
                q,
            });
        }
        if matches!(opcode, 0b1001 | 0b1011 | 0b1101) && !u && (size == 1 || size == 2) {
            let op = match opcode {
                0b1001 => SimdSatLongOp::Sqdmlal,
                0b1011 => SimdSatLongOp::Sqdmlsl,
                _ => SimdSatLongOp::Sqdmull,
            };
            return Some(Instruction::SimdSatLong {
                rd,
                rn,
                rm,
                op,
                esize: 8u8 << size,
                q,
                scalar: false,
            });
        }
        // PMULL / PMULL2: opcode 1110, U == 0, size 0 (8H from 8B) or size 3 (1Q from 1D).
        if (raw >> 12) & 0xF == 0b1110 {
            if u || (size != 0 && size != 3) {
                return None;
            }
            return Some(Instruction::Pmull {
                rd,
                rn,
                rm,
                wide: size == 3,
                q,
            });
        }
        let op = match (raw >> 12) & 0xF {
            0b0000 => SimdLongOp::Addl,
            0b0001 => SimdLongOp::Addw,
            0b0010 => SimdLongOp::Subl,
            0b0011 => SimdLongOp::Subw,
            0b0101 => SimdLongOp::Abal,
            0b0111 => SimdLongOp::Abdl,
            0b1000 => SimdLongOp::Mlal,
            0b1010 => SimdLongOp::Mlsl,
            0b1100 => SimdLongOp::Mull,
            _ => return None,
        };
        if size == 3 {
            return None; // PMULL / reserved
        }
        return Some(Instruction::SimdLong {
            rd,
            rn,
            rm,
            op,
            signed: !u,
            esize: 8u8 << size,
            q,
        });
    }

    // 27b2. FABD (scalar): 01 1 11110 1 sz 1 Rm 11010 1 Rn Rd (bit 23 set, sz = bit 22)
    if (raw & 0xFFA0_FC00) == 0x7EA0_D400 {
        return Some(Instruction::FpAbd {
            rd,
            rn,
            rm,
            esize: if (raw >> 22) & 1 == 1 { 64 } else { 32 },
        });
    }

    // FMULX (scalar): 01 0 11110 0 sz 1 Rm 11011 1 Rn Rd.
    // Opcode 11011 is outside the scalar integer three-same decode below (opcode < 11000).
    if (raw & 0xFFA0_FC00) == 0x5E20_DC00 {
        return Some(Instruction::FpMulx {
            rd,
            rn,
            rm,
            is_double: (raw >> 22) & 1 == 1,
        });
    }

    // AdvSIMD scalar three different: SQDMLAL 1001, SQDMLSL 1011, SQDMULL 1101: 01 0 11110 size 1 Rm opcode 00 Rn Rd
    //   (size 01: Sd, Hn, Hm; 10: Dd, Sn, Sm)
    if (raw & 0xFF20_0C00) == 0x5E20_0000 && (size == 1 || size == 2) {
        let op = match (raw >> 12) & 0xF {
            0b1001 => Some(SimdSatLongOp::Sqdmlal),
            0b1011 => Some(SimdSatLongOp::Sqdmlsl),
            0b1101 => Some(SimdSatLongOp::Sqdmull),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::SimdSatLong {
                rd,
                rn,
                rm,
                op,
                esize: 8u8 << size,
                q: false,
                scalar: true,
            });
        }
    }

    // FCMEQ/FCMGE/FCMGT/FACGE/FACGT (scalar, register): 01 U 11110 a sz 1 Rm 1110 x 1 Rn Rd
    //   (x = 0: FCMEQ U0 a0, FCMGE U1 a0, FCMGT U1 a1; x = 1: FACGE U1 a0, FACGT U1 a1)
    if (raw & 0xDF20_F400) == 0x5E20_E400 {
        let op = match ((raw >> 11) & 1, u, (raw >> 23) & 1) {
            (0, false, 0) => Some(SimdFpOp3::Fcmeq),
            (0, true, 0) => Some(SimdFpOp3::Fcmge),
            (0, true, 1) => Some(SimdFpOp3::Fcmgt),
            (1, true, 0) => Some(SimdFpOp3::Facge),
            (1, true, 1) => Some(SimdFpOp3::Facgt),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::FpScalarThreeSame {
                rd,
                rn,
                rm,
                op,
                esize: if (raw >> 22) & 1 == 1 { 64 } else { 32 },
            });
        }
    }

    // FRECPS / FRSQRTS (scalar): 01 0 11110 a sz 1 Rm 11111 1 Rn Rd (a = 0 FRECPS, a = 1 FRSQRTS)
    if (raw & 0xFF20_FC00) == 0x5E20_FC00 {
        let op = if (raw >> 23) & 1 == 1 {
            SimdFpOp3::Frsqrts
        } else {
            SimdFpOp3::Frecps
        };
        return Some(Instruction::FpScalarThreeSame {
            rd,
            rn,
            rm,
            op,
            esize: if (raw >> 22) & 1 == 1 { 64 } else { 32 },
        });
    }

    // AdvSIMD scalar three same FP16: 0 1 U 11110 a 1 0 Rm opcode 1 Rn Rd (sz = 1 0)
    if (raw & 0xDF60_0400) == 0x5E40_0400 {
        let a = (raw >> 23) & 1 == 1;
        let op = match ((raw >> 11) & 0x1F, u, a) {
            (0b00011, false, false) => Some(SimdFpOp3::Fmulx),
            (0b00111, false, false) => Some(SimdFpOp3::Frecps),
            (0b00111, false, true) => Some(SimdFpOp3::Frsqrts),
            (0b00010, true, true) => Some(SimdFpOp3::Fabd),
            (0b00100, false, false) => Some(SimdFpOp3::Fcmeq),
            (0b00100, true, false) => Some(SimdFpOp3::Fcmge),
            (0b00100, true, true) => Some(SimdFpOp3::Fcmgt),
            (0b00101, true, false) => Some(SimdFpOp3::Facge),
            (0b00101, true, true) => Some(SimdFpOp3::Facgt),
            _ => None,
        };
        if let Some(op) = op {
            if op == SimdFpOp3::Fabd {
                return Some(Instruction::FpAbd { rd, rn, rm, esize: 16 });
            } else {
                return Some(Instruction::FpScalarThreeSame {
                    rd,
                    rn,
                    rm,
                    op,
                    esize: 16,
                });
            }
        }
    }

    // FRECPE / FRSQRTE / FRECPX / compare-to-zero (scalar): 01 U 11110 1 sz 10000 opcode 10 Rn Rd
    if (raw & 0xDFBE_0C00) == 0x5EA0_0800 {
        let op = match ((raw >> 12) & 0x1F, u) {
            (0b11111, false) => Some(SimdFpOp2::Frecpx),
            (0b11101, false) => Some(SimdFpOp2::Frecpe),
            (0b11101, true) => Some(SimdFpOp2::Frsqrte),
            (0b01101, false) => Some(SimdFpOp2::Fcmeq0),
            (0b01101, true) => Some(SimdFpOp2::Fcmle0),
            (0b01110, false) => Some(SimdFpOp2::Fcmlt0),
            (0b01100, true) => Some(SimdFpOp2::Fcmge0),
            (0b01100, false) => Some(SimdFpOp2::Fcmgt0),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::FpScalarTwoMisc {
                rd,
                rn,
                op,
                esize: if (raw >> 22) & 1 == 1 { 64 } else { 32 },
            });
        }
    }

    // AdvSIMD scalar two-register miscellaneous FP16: 0 1 U 11110 a 1111 00 opcode 10 Rn Rd
    if (raw & 0xDF7E_0C00) == 0x5E78_0800 {
        let a = (raw >> 23) & 1 == 1;
        let fp = match ((raw >> 12) & 0x1F, u, a) {
            (0b11101, false, true) => Some(SimdFpOp2::Frecpe),
            (0b11111, false, true) => Some(SimdFpOp2::Frecpx),
            (0b11101, true, true) => Some(SimdFpOp2::Frsqrte),
            (0b01101, false, true) => Some(SimdFpOp2::Fcmeq0),
            (0b01101, true, true) => Some(SimdFpOp2::Fcmle0),
            (0b01110, false, true) => Some(SimdFpOp2::Fcmlt0),
            (0b01100, true, true) => Some(SimdFpOp2::Fcmge0),
            (0b01100, false, true) => Some(SimdFpOp2::Fcmgt0),
            _ => None,
        };
        if let Some(op) = fp {
            return Some(Instruction::FpScalarTwoMisc { rd, rn, op, esize: 16 });
        }
        let op = match ((raw >> 12) & 0x1F, u, a) {
            (0b11010, false, false) => SimdOp2::Fcvtns,
            (0b11011, false, false) => SimdOp2::Fcvtms,
            (0b11100, false, false) => SimdOp2::Fcvtas,
            (0b11101, false, false) => SimdOp2::Scvtf,
            (0b11010, false, true) => SimdOp2::Fcvtps,
            (0b11011, false, true) => SimdOp2::Fcvtzs,
            (0b11010, true, false) => SimdOp2::Fcvtnu,
            (0b11011, true, false) => SimdOp2::Fcvtmu,
            (0b11100, true, false) => SimdOp2::Fcvtau,
            (0b11101, true, false) => SimdOp2::Ucvtf,
            (0b11010, true, true) => SimdOp2::Fcvtpu,
            (0b11011, true, true) => SimdOp2::Fcvtzu,
            _ => return None,
        };
        return Some(Instruction::SimdScalarTwoMisc { rd, rn, op, esize: 16 });
    }

    // 27c. AdvSIMD scalar three same: 01 U 11110 size 1 Rm opcode 1 Rn Rd.
    //      A one-lane op writes lane 0 and zeroes the rest, exactly the scalar semantics.
    if (raw & 0xDF20_0400) == 0x5E20_0400 && (raw >> 11) & 0x1F < 0b11000 {
        let op = match ((raw >> 11) & 0x1F, u) {
            (0b00001, false) => SimdOp3::Sqadd,
            (0b00001, true) => SimdOp3::Uqadd,
            (0b00101, false) => SimdOp3::Sqsub,
            (0b00101, true) => SimdOp3::Uqsub,
            (0b00110, false) => SimdOp3::Cmgt,
            (0b00110, true) => SimdOp3::Cmhi,
            (0b00111, false) => SimdOp3::Cmge,
            (0b00111, true) => SimdOp3::Cmhs,
            (0b01000, false) => SimdOp3::Sshl,
            (0b01000, true) => SimdOp3::Ushl,
            (0b01001, false) => SimdOp3::Sqshl,
            (0b01001, true) => SimdOp3::Uqshl,
            (0b01010, false) => SimdOp3::Srshl,
            (0b01010, true) => SimdOp3::Urshl,
            (0b01011, false) => SimdOp3::Sqrshl,
            (0b01011, true) => SimdOp3::Uqrshl,
            (0b10000, false) => SimdOp3::Add,
            (0b10000, true) => SimdOp3::Sub,
            (0b10001, false) => SimdOp3::Cmtst,
            (0b10001, true) => SimdOp3::Cmeq,
            (0b10110, false) => SimdOp3::Sqdmulh,
            (0b10110, true) => SimdOp3::Sqrdmulh,
            _ => return None,
        };
        // Only the saturating add/sub/shift forms have byte, half and word scalar sizes; SQDMULH has half and word.
        let sized = matches!(
            op,
            SimdOp3::Sqadd
                | SimdOp3::Uqadd
                | SimdOp3::Sqsub
                | SimdOp3::Uqsub
                | SimdOp3::Sqshl
                | SimdOp3::Uqshl
                | SimdOp3::Sqrshl
                | SimdOp3::Uqrshl
        );
        let ok = if sized {
            true
        } else if matches!(op, SimdOp3::Sqdmulh | SimdOp3::Sqrdmulh) {
            size == 1 || size == 2
        } else {
            size == 3
        };
        if !ok {
            return None;
        }
        return Some(Instruction::SimdScalarThreeSame {
            rd,
            rn,
            rm,
            op,
            esize: 8u8 << size,
        });
    }

    // 27c2. AdvSIMD three same, half precision (FEAT_FP16): 0 Q U 01110 a 10 Rm 00 opcode 1 Rn Rd.
    if (raw & 0x9F60_C400) == 0x0E40_0400 {
        let a = (raw >> 23) & 1 == 1;
        let op = match ((raw >> 11) & 7, u, a) {
            (0b000, false, false) => SimdFpOp3::Fmaxnm,
            (0b001, false, false) => SimdFpOp3::Fmla,
            (0b010, false, false) => SimdFpOp3::Fadd,
            (0b011, false, false) => SimdFpOp3::Fmulx,
            (0b100, false, false) => SimdFpOp3::Fcmeq,
            (0b110, false, false) => SimdFpOp3::Fmax,
            (0b111, false, false) => SimdFpOp3::Frecps,
            (0b000, false, true) => SimdFpOp3::Fminnm,
            (0b001, false, true) => SimdFpOp3::Fmls,
            (0b010, false, true) => SimdFpOp3::Fsub,
            (0b110, false, true) => SimdFpOp3::Fmin,
            (0b111, false, true) => SimdFpOp3::Frsqrts,
            (0b000, true, false) => SimdFpOp3::Fmaxnmp,
            (0b010, true, false) => SimdFpOp3::Faddp,
            (0b011, true, false) => SimdFpOp3::Fmul,
            (0b100, true, false) => SimdFpOp3::Fcmge,
            (0b101, true, false) => SimdFpOp3::Facge,
            (0b110, true, false) => SimdFpOp3::Fmaxp,
            (0b111, true, false) => SimdFpOp3::Fdiv,
            (0b000, true, true) => SimdFpOp3::Fminnmp,
            (0b010, true, true) => SimdFpOp3::Fabd,
            (0b100, true, true) => SimdFpOp3::Fcmgt,
            (0b101, true, true) => SimdFpOp3::Facgt,
            (0b110, true, true) => SimdFpOp3::Fminp,
            _ => return None,
        };
        return Some(Instruction::SimdFpThreeSameHalf { rd, rn, rm, op, q });
    }

    // 27d. AdvSIMD three same, floating point (opcode >= 11000): 0 Q U 01110 a sz 1 Rm opcode 1 Rn Rd.
    //      Includes FEAT_FHM FMLAL/FMLSL/FMLAL2/FMLSL2 (sz=0).
    if (raw & 0x9F20_0400) == 0x0E20_0400 && (raw >> 11) & 0x1F >= 0b11000 {
        let a = (raw >> 23) & 1 == 1;
        let double = (raw >> 22) & 1 == 1;
        let op = match ((raw >> 11) & 0x1F, u, a) {
            (0b11000, false, false) => SimdFpOp3::Fmaxnm,
            (0b11000, false, true) => SimdFpOp3::Fminnm,
            (0b11001, false, false) => SimdFpOp3::Fmla,
            (0b11001, false, true) => SimdFpOp3::Fmls,
            (0b11001, true, false) if !double => SimdFpOp3::Fmlal2,
            (0b11001, true, true) if !double => SimdFpOp3::Fmlsl2,
            (0b11010, false, false) => SimdFpOp3::Fadd,
            (0b11010, false, true) => SimdFpOp3::Fsub,
            (0b11000, true, false) => SimdFpOp3::Fmaxnmp,
            (0b11000, true, true) => SimdFpOp3::Fminnmp,
            (0b11110, true, false) => SimdFpOp3::Fmaxp,
            (0b11110, true, true) => SimdFpOp3::Fminp,
            (0b11010, true, false) => SimdFpOp3::Faddp,
            (0b11010, true, true) => SimdFpOp3::Fabd,
            (0b11011, true, false) => SimdFpOp3::Fmul,
            (0b11011, false, false) => SimdFpOp3::Fmulx,
            (0b11111, false, false) => SimdFpOp3::Frecps,
            (0b11111, false, true) => SimdFpOp3::Frsqrts,
            (0b11100, false, false) => SimdFpOp3::Fcmeq,
            (0b11100, true, false) => SimdFpOp3::Fcmge,
            (0b11100, true, true) => SimdFpOp3::Fcmgt,
            (0b11101, false, false) if !double => SimdFpOp3::Fmlal,
            (0b11101, false, true) if !double => SimdFpOp3::Fmlsl,
            (0b11101, true, false) => SimdFpOp3::Facge,
            (0b11101, true, true) => SimdFpOp3::Facgt,
            (0b11110, false, false) => SimdFpOp3::Fmax,
            (0b11110, false, true) => SimdFpOp3::Fmin,
            (0b11111, true, false) => SimdFpOp3::Fdiv,
            _ => return None,
        };
        if double && !q {
            return None;
        }
        return Some(Instruction::SimdFpThreeSame {
            rd,
            rn,
            rm,
            op,
            double,
            q,
        });
    }

    // 28. AdvSIMD three same: 0 Q U 01110 size 1 Rm opcode 1 Rn Rd
    if (raw & 0x9F20_0400) == 0x0E20_0400 {
        let opcode = (raw >> 11) & 0x1F;
        let op = match (opcode, u) {
            (0b00011, false) => [SimdOp3::And, SimdOp3::Bic, SimdOp3::Orr, SimdOp3::Orn][size as usize],
            (0b00011, true) => [SimdOp3::Eor, SimdOp3::Bsl, SimdOp3::Bit, SimdOp3::Bif][size as usize],
            (0b10000, false) => SimdOp3::Add,
            (0b10000, true) => SimdOp3::Sub,
            (0b10001, false) => SimdOp3::Cmtst,
            (0b10001, true) => SimdOp3::Cmeq,
            (0b00110, false) => SimdOp3::Cmgt,
            (0b00110, true) => SimdOp3::Cmhi,
            (0b00111, false) => SimdOp3::Cmge,
            (0b00111, true) => SimdOp3::Cmhs,
            (0b01100, false) => SimdOp3::Smax,
            (0b01100, true) => SimdOp3::Umax,
            (0b01101, false) => SimdOp3::Smin,
            (0b01101, true) => SimdOp3::Umin,
            (0b10100, false) => SimdOp3::Smaxp,
            (0b10100, true) => SimdOp3::Umaxp,
            (0b10101, false) => SimdOp3::Sminp,
            (0b10101, true) => SimdOp3::Uminp,
            (0b10111, false) => SimdOp3::Addp,
            (0b10011, false) => SimdOp3::Mul,
            (0b10011, true) if size == 0 => SimdOp3::Pmul,
            (0b01000, false) => SimdOp3::Sshl,
            (0b01000, true) => SimdOp3::Ushl,
            (0b00000, false) => SimdOp3::Shadd,
            (0b00000, true) => SimdOp3::Uhadd,
            (0b00001, false) => SimdOp3::Sqadd,
            (0b00001, true) => SimdOp3::Uqadd,
            (0b00010, false) => SimdOp3::Srhadd,
            (0b00010, true) => SimdOp3::Urhadd,
            (0b00100, false) => SimdOp3::Shsub,
            (0b00100, true) => SimdOp3::Uhsub,
            (0b00101, false) => SimdOp3::Sqsub,
            (0b00101, true) => SimdOp3::Uqsub,
            (0b01001, false) => SimdOp3::Sqshl,
            (0b01001, true) => SimdOp3::Uqshl,
            (0b01010, false) => SimdOp3::Srshl,
            (0b01010, true) => SimdOp3::Urshl,
            (0b01011, false) => SimdOp3::Sqrshl,
            (0b01011, true) => SimdOp3::Uqrshl,
            (0b01110, false) => SimdOp3::Sabd,
            (0b01110, true) => SimdOp3::Uabd,
            (0b01111, false) => SimdOp3::Saba,
            (0b01111, true) => SimdOp3::Uaba,
            (0b10010, false) => SimdOp3::Mla,
            (0b10010, true) => SimdOp3::Mls,
            (0b10110, false) if size == 1 || size == 2 => SimdOp3::Sqdmulh,
            (0b10110, true) if size == 1 || size == 2 => SimdOp3::Sqrdmulh,
            _ => return None,
        };
        let bitwise = opcode == 0b00011;
        // 64-bit lanes need Q. Only the saturating add/sub and the shifts have a 64-bit lane form.
        let has64 = matches!(
            op,
            SimdOp3::Add
                | SimdOp3::Addp
                | SimdOp3::Sub
                | SimdOp3::Cmeq
                | SimdOp3::Cmtst
                | SimdOp3::Cmhi
                | SimdOp3::Cmhs
                | SimdOp3::Cmgt
                | SimdOp3::Cmge
                | SimdOp3::Sshl
                | SimdOp3::Ushl
                | SimdOp3::Sqadd
                | SimdOp3::Uqadd
                | SimdOp3::Sqsub
                | SimdOp3::Uqsub
                | SimdOp3::Sqshl
                | SimdOp3::Uqshl
                | SimdOp3::Srshl
                | SimdOp3::Urshl
                | SimdOp3::Sqrshl
                | SimdOp3::Uqrshl
        );
        if !bitwise && size == 3 && (!q || !has64) {
            return None;
        }
        let esize = if bitwise { 8 } else { 8u8 << size };
        return Some(Instruction::SimdThreeSame {
            rd,
            rn,
            rm,
            op,
            esize,
            q,
        });
    }

    // 28a. FMAXNMV/FMINNMV/FMAXV/FMINV: 0 Q U 01110 o1 sz 11000 opcode 10 Rn Rd, opcode 01100 / 01111.
    //      U = 1: Sd, Vn.4S (Q = 1, sz = 0). U = 0: half precision, Hd, Vn.4H/8H (sz = 0).
    // 28a2. Scalar pairwise FMAXNMP/FMINNMP/FMAXP/FMINP: 01 U 11110 o1 sz 11000 opcode 10 Rn Rd
    //      U = 1: Sd, Vn.2S / Dd, Vn.2D. U = 0: Hd, Vn.2H.
    for (mask, want, scalar) in [
        (0x9F7E_0C00u32, 0x0E30_0800u32, false),
        (0xDF3E_0C00, 0x5E30_0800, true),
    ] {
        let opcode = (raw >> 12) & 0x1F;
        // Scalar FADDP Sd/Dd, Vn.2S/2D (opcode 01101, U = 1, bit 23 = 0): sum of the two lanes; U = 0 (sz = 0) is
        // FADDP Hd, Vn.2H.
        if scalar && (raw & mask) == want && opcode == 0b01101 && (raw >> 23) & 1 == 0 && (u || (raw >> 22) & 1 == 0) {
            let esize = if !u {
                16
            } else if (raw >> 22) & 1 == 1 {
                64
            } else {
                32
            };
            return Some(Instruction::SimdFpReduce {
                rd,
                rn,
                op: SimdFpOp3::Faddp,
                esize,
                lanes: 2,
            });
        }
        if (raw & mask) == want && matches!(opcode, 0b01100 | 0b01111) {
            let min = (raw >> 23) & 1 == 1;
            let op = match (opcode, min) {
                (0b01100, false) => SimdFpOp3::Fmaxnm,
                (0b01100, true) => SimdFpOp3::Fminnm,
                (_, false) => SimdFpOp3::Fmax,
                (_, true) => SimdFpOp3::Fmin,
            };
            let sz = (raw >> 22) & 1 == 1;
            let (esize, lanes) = match (scalar, u) {
                (false, false) => (16u8, if q { 8u8 } else { 4 }),
                (false, true) if q && !sz => (32, 4),
                (true, false) if !sz => (16, 2),
                (true, true) => (if sz { 64 } else { 32 }, 2),
                _ => return None,
            };
            return Some(Instruction::SimdFpReduce {
                rd,
                rn,
                op,
                esize,
                lanes,
            });
        }
    }

    // 28b. AdvSIMD across lanes: 0 Q U 01110 size 11000 opcode 10 Rn Rd
    if (raw & 0x9F3E_0C00) == 0x0E30_0800 {
        let op = match ((raw >> 12) & 0x1F, u) {
            (0b11011, false) => SimdAcrossOp::Addv,
            (0b00011, false) => SimdAcrossOp::Saddlv,
            (0b00011, true) => SimdAcrossOp::Uaddlv,
            (0b01010, false) => SimdAcrossOp::Smaxv,
            (0b01010, true) => SimdAcrossOp::Umaxv,
            (0b11010, false) => SimdAcrossOp::Sminv,
            (0b11010, true) => SimdAcrossOp::Uminv,
            _ => return None,
        };
        // 64-bit lanes do not exist for these, and a 2S reduction needs Q.
        if size == 3 || (size == 2 && !q) {
            return None;
        }
        return Some(Instruction::SimdAcross {
            rd,
            rn,
            op,
            esize: 8u8 << size,
            q,
        });
    }

    // 29a2. AdvSIMD scalar two-register miscellaneous, saturating forms: SUQADD/USQADD/SQABS/SQNEG (all sizes)
    if (raw & 0xDF3E_0C00) == 0x5E20_0800 {
        let op = match ((raw >> 12) & 0x1F, u) {
            (0b00011, false) => Some(SimdOp2::Suqadd),
            (0b00011, true) => Some(SimdOp2::Usqadd),
            (0b00111, false) => Some(SimdOp2::Sqabs),
            (0b00111, true) => Some(SimdOp2::Sqneg),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::SimdScalarTwoMisc {
                rd,
                rn,
                op,
                esize: 8u8 << size,
            });
        }
    }

    // 29a1. AdvSIMD scalar two-register miscellaneous, integer D forms (size 11): CMGT/CMGE/CMEQ/CMLE/CMLT #0, ABS, NEG
    if (raw & 0xDF3E_0C00) == 0x5E20_0800 && size == 3 {
        let op = match ((raw >> 12) & 0x1F, u) {
            (0b01000, false) => Some(SimdOp2::Cmgt0),
            (0b01000, true) => Some(SimdOp2::Cmge0),
            (0b01001, false) => Some(SimdOp2::Cmeq0),
            (0b01001, true) => Some(SimdOp2::Cmle0),
            (0b01010, false) => Some(SimdOp2::Cmlt0),
            (0b01011, false) => Some(SimdOp2::Abs),
            (0b01011, true) => Some(SimdOp2::Neg),
            _ => None,
        };
        if let Some(op) = op {
            return Some(Instruction::SimdScalarTwoMisc { rd, rn, op, esize: 64 });
        }
    }

    // 29a. AdvSIMD scalar two-register miscellaneous: 01 U 11110 size 10000 opcode 10 Rn Rd (conversions only)
    if (raw & 0xDF3E_0C00) == 0x5E20_0800 {
        // FCVTXN Sd, Dn: size = 01, U = 1, opcode = 10110. One single, rest of Vd zero.
        if (raw >> 12) & 0x1F == 0b10110 && u && size == 1 {
            return Some(Instruction::SimdFpTwoMisc {
                rd,
                rn,
                op: SimdFpOp2::Fcvtxn,
                double: true,
                q: false,
                scalar: true,
            });
        }
        let op = match ((raw >> 12) & 0x1F, u, size >> 1) {
            (0b11101, false, 0) => SimdOp2::Scvtf,
            (0b11101, true, 0) => SimdOp2::Ucvtf,
            (0b11011, false, 1) => SimdOp2::Fcvtzs,
            (0b11011, true, 1) => SimdOp2::Fcvtzu,
            (0b11010, false, 0) => SimdOp2::Fcvtns,
            (0b11011, false, 0) => SimdOp2::Fcvtms,
            (0b11100, false, 0) => SimdOp2::Fcvtas,
            (0b11010, false, 1) => SimdOp2::Fcvtps,
            (0b11010, true, 0) => SimdOp2::Fcvtnu,
            (0b11011, true, 0) => SimdOp2::Fcvtmu,
            (0b11100, true, 0) => SimdOp2::Fcvtau,
            (0b11010, true, 1) => SimdOp2::Fcvtpu,
            _ => return None,
        };
        return Some(Instruction::SimdScalarTwoMisc {
            rd,
            rn,
            op,
            esize: 32u8 << (size & 1),
        });
    }

    // 29b1. BFCVTN/BFCVTN2 (FEAT_BF16): 0 Q 0 01110 10 10000 10110 10 Rn Rd
    if (raw & 0xBFFF_FC00) == 0x0EA1_6800 {
        return Some(Instruction::Bfcvtn { rd, rn, q });
    }

    // 29b0. AdvSIMD two-register miscellaneous, half precision (FEAT_FP16): 0 Q U 01110 a 1111 00 opcode 10 Rn Rd.
    //       Floating-point results are SimdFpTwoMiscHalf; FCVT*/SCVTF/UCVTF are SimdTwoMisc with 16-bit lanes.
    if (raw & 0x9F7E_0C00) == 0x0E78_0800 {
        let a = (raw >> 23) & 1 == 1;
        let fp = match ((raw >> 12) & 0x1F, u, a) {
            (0b11000, false, false) => Some(SimdFpOp2::Frintn),
            (0b11001, false, false) => Some(SimdFpOp2::Frintm),
            (0b01100, false, true) => Some(SimdFpOp2::Fcmgt0),
            (0b01101, false, true) => Some(SimdFpOp2::Fcmeq0),
            (0b01110, false, true) => Some(SimdFpOp2::Fcmlt0),
            (0b01111, false, true) => Some(SimdFpOp2::Fabs),
            (0b11000, false, true) => Some(SimdFpOp2::Frintp),
            (0b11001, false, true) => Some(SimdFpOp2::Frintz),
            (0b11101, false, true) => Some(SimdFpOp2::Frecpe),
            (0b11000, true, false) => Some(SimdFpOp2::Frinta),
            (0b11001, true, false) => Some(SimdFpOp2::Frintx),
            (0b01100, true, true) => Some(SimdFpOp2::Fcmge0),
            (0b01101, true, true) => Some(SimdFpOp2::Fcmle0),
            (0b01111, true, true) => Some(SimdFpOp2::Fneg),
            (0b11001, true, true) => Some(SimdFpOp2::Frinti),
            (0b11101, true, true) => Some(SimdFpOp2::Frsqrte),
            (0b11111, true, true) => Some(SimdFpOp2::Fsqrt),
            _ => None,
        };
        if let Some(op) = fp {
            return Some(Instruction::SimdFpTwoMiscHalf { rd, rn, op, q });
        }
        let op = match ((raw >> 12) & 0x1F, u, a) {
            (0b11010, false, false) => SimdOp2::Fcvtns,
            (0b11011, false, false) => SimdOp2::Fcvtms,
            (0b11100, false, false) => SimdOp2::Fcvtas,
            (0b11101, false, false) => SimdOp2::Scvtf,
            (0b11010, false, true) => SimdOp2::Fcvtps,
            (0b11011, false, true) => SimdOp2::Fcvtzs,
            (0b11010, true, false) => SimdOp2::Fcvtnu,
            (0b11011, true, false) => SimdOp2::Fcvtmu,
            (0b11100, true, false) => SimdOp2::Fcvtau,
            (0b11101, true, false) => SimdOp2::Ucvtf,
            (0b11010, true, true) => SimdOp2::Fcvtpu,
            (0b11011, true, true) => SimdOp2::Fcvtzu,
            _ => return None,
        };
        return Some(Instruction::SimdTwoMisc {
            rd,
            rn,
            op,
            esize: 16,
            q,
        });
    }

    // 29b. AdvSIMD two-register miscellaneous, floating point: 0 Q U 01110 a sz 10000 opcode 10 Rn Rd
    //      (half precision not decoded; FCVTN/FCVTL only in the double/single form)
    if (raw & 0x9F3E_0C00) == 0x0E20_0800 {
        let a = (raw >> 23) & 1 == 1;
        let double = (raw >> 22) & 1 == 1;
        let fp = match ((raw >> 12) & 0x1F, u, a) {
            (0b01100, false, true) => Some(SimdFpOp2::Fcmgt0),
            (0b01100, true, true) => Some(SimdFpOp2::Fcmge0),
            (0b01101, false, true) => Some(SimdFpOp2::Fcmeq0),
            (0b01101, true, true) => Some(SimdFpOp2::Fcmle0),
            (0b01110, false, true) => Some(SimdFpOp2::Fcmlt0),
            (0b01111, false, true) => Some(SimdFpOp2::Fabs),
            (0b01111, true, true) => Some(SimdFpOp2::Fneg),
            (0b11111, true, true) => Some(SimdFpOp2::Fsqrt),
            (0b11000, false, false) => Some(SimdFpOp2::Frintn),
            (0b11000, false, true) => Some(SimdFpOp2::Frintp),
            (0b11000, true, false) => Some(SimdFpOp2::Frinta),
            (0b11001, false, false) => Some(SimdFpOp2::Frintm),
            (0b11001, false, true) => Some(SimdFpOp2::Frintz),
            (0b11001, true, false) => Some(SimdFpOp2::Frintx),
            (0b11001, true, true) => Some(SimdFpOp2::Frinti),
            (0b11100, false, false) => None,
            (0b11101, false, true) => Some(SimdFpOp2::Frecpe),
            (0b11101, true, true) => Some(SimdFpOp2::Frsqrte),
            (0b11110, false, false) => Some(SimdFpOp2::Frint32z),
            (0b11110, true, false) => Some(SimdFpOp2::Frint32x),
            (0b11111, false, false) => Some(SimdFpOp2::Frint64z),
            (0b11111, true, false) => Some(SimdFpOp2::Frint64x),
            (0b10110, false, false) => Some(SimdFpOp2::Fcvtn),
            (0b10110, true, false) if double => Some(SimdFpOp2::Fcvtxn),
            (0b10111, false, false) => Some(SimdFpOp2::Fcvtl),
            _ => None,
        };
        if let Some(op) = fp {
            // FCVTN/FCVTL use Q to pick the half of the wide/narrow register, not the lane count
            let wide_q = matches!(op, SimdFpOp2::Fcvtn | SimdFpOp2::Fcvtl | SimdFpOp2::Fcvtxn);
            if double && !q && !wide_q {
                return None;
            }
            return Some(Instruction::SimdFpTwoMisc {
                rd,
                rn,
                op,
                double,
                q,
                scalar: false,
            });
        }
        // FCVT{N,M,A,P}{S,U} and URECPE/URSQRTE: integer results
        let int_op = match ((raw >> 12) & 0x1F, u, a) {
            (0b11010, false, false) => Some(SimdOp2::Fcvtns),
            (0b11010, true, false) => Some(SimdOp2::Fcvtnu),
            (0b11010, false, true) => Some(SimdOp2::Fcvtps),
            (0b11010, true, true) => Some(SimdOp2::Fcvtpu),
            (0b11011, false, false) => Some(SimdOp2::Fcvtms),
            (0b11011, true, false) => Some(SimdOp2::Fcvtmu),
            (0b11100, false, false) => Some(SimdOp2::Fcvtas),
            (0b11100, true, false) => Some(SimdOp2::Fcvtau),
            (0b11100, false, true) if !double => Some(SimdOp2::Urecpe),
            (0b11100, true, true) if !double => Some(SimdOp2::Ursqrte),
            _ => None,
        };
        if let Some(op) = int_op {
            if double && !q {
                return None;
            }
            let esize = if double { 64 } else { 32 };
            return Some(Instruction::SimdTwoMisc { rd, rn, op, esize, q });
        }
        // FCVTZS/FCVTZU vector, integer result: a == 1, opcode 11011
        if (raw >> 12) & 0x1F == 0b11011 && a {
            if double && !q {
                return None;
            }
            let op = if u { SimdOp2::Fcvtzu } else { SimdOp2::Fcvtzs };
            return Some(Instruction::SimdTwoMisc {
                rd,
                rn,
                op,
                esize: if double { 64 } else { 32 },
                q,
            });
        }
    }

    // 29. AdvSIMD two-register miscellaneous: 0 Q U 01110 size 10000 opcode 10 Rn Rd
    if (raw & 0x9F3E_0C00) == 0x0E20_0800 {
        // XTN/XTN2 is SHRN/SHRN2 with a zero shift
        if (raw >> 12) & 0x1F == 0b10010 && !u && size < 3 {
            return Some(Instruction::SimdShiftImm {
                rd,
                rn,
                op: SimdShiftOp::Shrn,
                esize: 8 << size,
                shift: 0,
                q,
            });
        }
        // SHLL/SHLL2: USHLL by the source lane size
        if (raw >> 12) & 0x1F == 0b10011 && u && size < 3 {
            return Some(Instruction::SimdShiftImm {
                rd,
                rn,
                op: SimdShiftOp::Ushll,
                esize: 8 << size,
                shift: 8 << size,
                q,
            });
        }
        let op = match ((raw >> 12) & 0x1F, u) {
            (0b01000, false) => SimdOp2::Cmgt0,
            (0b01000, true) => SimdOp2::Cmge0,
            (0b01001, false) => SimdOp2::Cmeq0,
            (0b01001, true) => SimdOp2::Cmle0,
            (0b01010, false) => SimdOp2::Cmlt0,
            (0b00000, false) if size < 3 => SimdOp2::Rev64,
            (0b00000, true) if size < 2 => SimdOp2::Rev32,
            (0b00001, false) if size == 0 => SimdOp2::Rev16,
            (0b00101, false) if size == 0 => SimdOp2::Cnt,
            (0b00101, true) if size == 0 => SimdOp2::Not,
            (0b01011, false) => SimdOp2::Abs,
            (0b01011, true) => SimdOp2::Neg,
            (0b00011, false) => SimdOp2::Suqadd,
            (0b00011, true) => SimdOp2::Usqadd,
            (0b00100, false) if size < 3 => SimdOp2::Cls,
            (0b00100, true) if size < 3 => SimdOp2::Clz,
            (0b00101, true) if size == 1 => SimdOp2::Rbit,
            (0b00111, false) => SimdOp2::Sqabs,
            (0b00111, true) => SimdOp2::Sqneg,
            (0b11101, false) if size < 2 => SimdOp2::Scvtf,
            (0b11101, true) if size < 2 => SimdOp2::Ucvtf,
            _ => return None,
        };
        // The float forms use bit 22 (sz) alone: 32-bit lanes, or 64-bit lanes with Q. RBIT works on bytes.
        let esize = if matches!(op, SimdOp2::Scvtf | SimdOp2::Ucvtf) {
            32u8 << size
        } else if op == SimdOp2::Rbit {
            8
        } else {
            8u8 << size
        };
        if esize == 64 && !q {
            return None;
        }
        return Some(Instruction::SimdTwoMisc { rd, rn, op, esize, q });
    }

    // 31a. FMOV (vector, immediate) half precision: 0 Q 0 0111100000 abc 1111 1 1 defgh Rd.
    //      cmode = 1111, op = 0, o2 = 1. VFPExpandImm (N = 16) replicated across four 16-bit
    //      lanes. op = 1 with o2 = 1, and every other o2 = 1 cmode, stay undecoded.
    if (raw & 0xBFF8_FC00) == 0x0F00_FC00 {
        let imm8 = (((raw >> 16) & 0x7) << 5 | ((raw >> 5) & 0x1F)) as u64;
        let (a, b, cd, efgh) = (imm8 >> 7, (imm8 >> 6) & 1, (imm8 >> 4) & 3, imm8 & 0xF);
        let half = a << 15 | (b ^ 1) << 14 | (if b != 0 { 0x3 } else { 0 }) << 12 | cd << 10 | efgh << 6;
        let imm = half | half << 16 | half << 32 | half << 48;
        return Some(Instruction::SimdModImm {
            rd,
            imm,
            op: SimdImmOp::Mov,
            q,
        });
    }

    // 31. AdvSIMD modified immediate: 0 Q op 0111100000 abc cmode o2 1 defgh Rd
    if (raw & 0x9FF8_0C00) == 0x0F00_0400 {
        let imm8 = (((raw >> 16) & 0x7) << 5 | ((raw >> 5) & 0x1F)) as u64;
        let cmode = (raw >> 12) & 0xF;
        let rep32 = |v: u64| v | v << 32;
        let rep16 = |v: u64| rep32(v | v << 16);
        let imm = match cmode >> 1 {
            0..=3 => rep32(imm8 << (8 * (cmode >> 1))),
            4 | 5 => rep16(imm8 << (8 * ((cmode >> 1) & 1))),
            6 if cmode & 1 == 0 => rep32(imm8 << 8 | 0xFF),
            6 => rep32(imm8 << 16 | 0xFFFF),
            _ => match (cmode & 1, u) {
                (0, false) => rep16(imm8 | imm8 << 8),
                (0, true) => (0..8).fold(0u64, |acc, i| {
                    acc | if imm8 >> i & 1 != 0 { 0xFF << (8 * i) } else { 0 }
                }),
                (_, false) => {
                    // FMOV Vd.<2S|4S>, #imm
                    let (a, b, cd, efgh) = (imm8 >> 7, (imm8 >> 6) & 1, (imm8 >> 4) & 3, imm8 & 0xF);
                    rep32(a << 31 | (b ^ 1) << 30 | (if b != 0 { 0x1F } else { 0 }) << 25 | cd << 23 | efgh << 19)
                }
                (_, true) => {
                    if !q {
                        return None;
                    }
                    // FMOV Vd.2D, #imm
                    let (a, b, cd, efgh) = (imm8 >> 7, (imm8 >> 6) & 1, (imm8 >> 4) & 3, imm8 & 0xF);
                    a << 63 | (b ^ 1) << 62 | (if b != 0 { 0xFF } else { 0 }) << 54 | cd << 52 | efgh << 48
                }
            },
        };
        // cmode 0xx1 / 10x1 are ORR (op 0) / BIC (op 1); the rest move, MVNI being op 1 below cmode 1110.
        let op = if cmode & 1 == 1 && cmode < 12 {
            if u { SimdImmOp::Bic } else { SimdImmOp::Orr }
        } else {
            SimdImmOp::Mov
        };
        let imm = if op == SimdImmOp::Mov && u && cmode < 14 {
            !imm
        } else {
            imm
        };
        return Some(Instruction::SimdModImm { rd, imm, op, q });
    }

    // 30b. AdvSIMD shift by immediate, float <-> fixed-point (vector): 0 Q U 011110 immh immb opcode 1 Rn Rd, opcode 11100 is
    //      SCVTF (U = 0) / UCVTF (U = 1), 11111 is FCVTZS (U = 0) / FCVTZU (U = 1). immh = 01xx is 32-bit lanes and
    //      1xxx is 64-bit lanes (Q required), 001x is half precision, fbits = 2 * esize - immh:immb. immh = 0001 is
    //      reserved.
    if (raw & 0x9F80_0400) == 0x0F00_0400 && matches!((raw >> 11) & 0x1F, 0b11100 | 0b11111) {
        let immh = (raw >> 19) & 0xF;
        let imm = (raw >> 16) & 0x7F; // immh:immb
        let esize = match immh {
            0b0010..=0b0011 => 16u32,
            0b0100..=0b0111 => 32,
            0b1000..=0b1111 if q => 64,
            _ => return None,
        };
        let op = match ((raw >> 11) & 0x1F, u) {
            (0b11100, false) => SimdOp2::Scvtf,
            (0b11100, true) => SimdOp2::Ucvtf,
            (_, false) => SimdOp2::Fcvtzs,
            (_, true) => SimdOp2::Fcvtzu,
        };
        return Some(Instruction::SimdFixedConv {
            rd,
            rn,
            op,
            esize: esize as u8,
            fbits: (2 * esize - imm) as u8,
            q,
        });
    }

    // 30c. AdvSIMD scalar shift by immediate, float <-> fixed-point: 01 U 111110 immh immb opcode 1 Rn Rd, opcode 11100 is
    //      SCVTF (U = 0) / UCVTF (U = 1), 11111 is FCVTZS (U = 0) / FCVTZU (U = 1). immh = 01xx is a single (Sd, Sn) and
    //      1xxx a double (Dd, Dn), 001x a half (Hd, Hn), fbits = 2 * esize - immh:immb. immh = 0001 is reserved.
    if (raw & 0xDF80_0400) == 0x5F00_0400 && matches!((raw >> 11) & 0x1F, 0b11100 | 0b11111) {
        let immh = (raw >> 19) & 0xF;
        let imm = (raw >> 16) & 0x7F; // immh:immb
        let esize = match immh {
            0b0010..=0b0011 => 16u32,
            0b0100..=0b0111 => 32,
            0b1000..=0b1111 => 64,
            _ => return None,
        };
        let op = match ((raw >> 11) & 0x1F, u) {
            (0b11100, false) => SimdOp2::Scvtf,
            (0b11100, true) => SimdOp2::Ucvtf,
            (_, false) => SimdOp2::Fcvtzs,
            (_, true) => SimdOp2::Fcvtzu,
        };
        return Some(Instruction::ScalarFixedConv {
            rd,
            rn,
            op,
            esize: esize as u8,
            fbits: (2 * esize - imm) as u8,
        });
    }

    // 30a. AdvSIMD scalar shift by immediate (D registers only): 01 U 111110 1xxx immb opcode 1 Rn Rd
    //      (SSHR/USHR/SHL Dd, Dn, #shift). One 64-bit lane, the rest of Vd zeroed.
    if (raw & 0xDF80_0400) == 0x5F00_0400 && (raw >> 19) & 0xF >= 8 {
        let imm = (raw >> 16) & 0x7F;
        let (op, shift) = match ((raw >> 11) & 0x1F, u) {
            (0b00000, false) => (SimdShiftOp::Sshr, 128 - imm),
            (0b00000, true) => (SimdShiftOp::Ushr, 128 - imm),
            (0b01010, false) => (SimdShiftOp::Shl, imm - 64),
            _ => return None,
        };
        return Some(Instruction::SimdShiftImm {
            rd,
            rn,
            op,
            esize: 64,
            shift: shift as u8,
            q: false,
        });
    }

    // 30. AdvSIMD shift by immediate: 0 Q U 011110 immh immb opcode 1 Rn Rd (immh != 0)
    if (raw & 0x9F80_0400) == 0x0F00_0400 {
        let immh = (raw >> 19) & 0xF;
        if immh == 0 {
            return None;
        }
        let imm = (raw >> 16) & 0x7F; // immh:immb
        let esize = 8u32 << (31 - immh.leading_zeros());
        let (op, esize, shift) = match ((raw >> 11) & 0x1F, u) {
            (0b00000, false) => (SimdShiftOp::Sshr, esize, 2 * esize - imm),
            (0b00000, true) => (SimdShiftOp::Ushr, esize, 2 * esize - imm),
            (0b01010, false) => (SimdShiftOp::Shl, esize, imm - esize),
            (0b10000, false) if esize < 64 => (SimdShiftOp::Shrn, esize, 2 * esize - imm),
            (0b10100, false) if esize < 64 => (SimdShiftOp::Sshll, esize, imm - esize),
            (0b10100, true) if esize < 64 => (SimdShiftOp::Ushll, esize, imm - esize),
            _ => return None,
        };
        if esize == 64 && !q && op != SimdShiftOp::Shrn {
            return None;
        }
        return Some(Instruction::SimdShiftImm {
            rd,
            rn,
            op,
            esize: esize as u8,
            shift: shift as u8,
            q,
        });
    }

    None
}

/// Sign-extends an `n`-bit unsigned integer to a 64-bit signed integer.
#[inline(always)]
fn sign_extend(val: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((val << shift) as i64) >> shift
}

/// Decodes an ARMv8 bitmask immediate (`N:imms:immr`) for `AND`, `ORR`, `EOR`, and `ANDS`.
pub(super) fn decode_bit_mask(is_64: bool, n: u8, imms: u8, immr: u8) -> Option<u64> {
    if !is_64 && n != 0 {
        return None;
    }
    let combined = ((n as u32) << 6) | ((!imms as u32) & 0x3F);
    if combined == 0 {
        return None;
    }
    let len = 31 - combined.leading_zeros();
    if len < 1 {
        return None;
    }
    let esize = 1u32 << len;
    let levels = esize - 1;
    let s = (imms as u32) & levels;
    let r = (immr as u32) & levels;
    if s == levels {
        return None;
    }
    let welem: u64 = if s + 1 == 64 { u64::MAX } else { (1u64 << (s + 1)) - 1 };
    let rotated = if r == 0 {
        welem
    } else if esize == 64 {
        welem.rotate_right(r)
    } else {
        let mask = (1u64 << esize) - 1;
        let elem = welem & mask;
        ((elem >> r) | (elem << (esize - r))) & mask
    };
    let mut result = 0u64;
    let mut shift = 0u32;
    while shift < 64 {
        result |= rotated << shift;
        shift += esize;
    }
    if !is_64 {
        result &= 0xFFFF_FFFF;
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_undefined(raw: u32) -> bool {
        matches!(decode(raw), Instruction::Undefined { .. })
    }

    /// SMULH/UMULH with bits 14:10 (`Ra`) other than 31: the Apple M3 and Neoverse-N2 run them
    /// (20,000 random words each, 0 refused), so they decode as MultiplyHigh. Bit 15 set is not a
    /// multiply-high word and must stay out of this class.
    #[test]
    fn multiply_high_ignores_the_unused_ra_field() {
        for ra in 0..32u32 {
            let smulh = 0x9B40_0000 | (ra << 10) | (4 << 16) | (3 << 5) | 2;
            let umulh = 0x9BC0_0000 | (ra << 10) | (4 << 16) | (3 << 5) | 2;
            assert!(
                matches!(
                    decode(smulh),
                    Instruction::MultiplyHigh {
                        rd: 2,
                        rn: 3,
                        rm: 4,
                        is_signed: true
                    }
                ),
                "smulh Ra={ra}"
            );
            assert!(
                matches!(
                    decode(umulh),
                    Instruction::MultiplyHigh {
                        rd: 2,
                        rn: 3,
                        rm: 4,
                        is_signed: false
                    }
                ),
                "umulh Ra={ra}"
            );
        }
        assert!(
            !matches!(decode(0x9B44_FC62), Instruction::MultiplyHigh { .. }),
            "bit 15 set is not SMULH"
        );
    }

    /// Test 7 mutated binaries: the Apple M3 raises SIGILL on each of these words.
    #[test]
    fn unallocated_branch_register_words_are_undefined() {
        for raw in [
            0xD6DF_0140u32, // opc 0110: was run as BR x10
            0xD67F_0140,    // opc 0011
            0xD6FF_0140,    // opc 0111
            0xD79F_01C0,    // opc 1100
            0xD75F_094B,    // opc 1010 with the authenticated-branch op3
            0xD69F_03E0,    // ERET, UNDEFINED at EL0
            0xD6BF_03E0,    // DRPS, UNDEFINED at EL0
            0xD69F_0BFF,    // ERETAA
            0xD69F_0FFF,    // ERETAB
            0xD680_0140,    // opc 0100 with other fields
        ] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        for (raw, rn, op) in [
            (0xD61F_0140u32, 10u8, BranchRegOp::Br),
            (0xD63F_0140, 10, BranchRegOp::Blr),
            (0xD65F_03C0, 30, BranchRegOp::Ret),
        ] {
            assert_eq!(decode(raw), Instruction::BranchReg { rn, op }, "{raw:#010x}");
        }
        // RETAA, RETAB, BRAAZ, BLRAAZ, BRAA, BRAB, BLRAA
        for raw in [
            0xD65F_0BFFu32,
            0xD65F_0FFF,
            0xD61F_095F,
            0xD63F_095F,
            0xD71F_094B,
            0xD71F_0D4B,
            0xD73F_094B,
        ] {
            assert!(matches!(decode(raw), Instruction::BranchRegAuth { .. }), "{raw:#010x}");
        }
    }

    #[test]
    fn reserved_logical_immediates_are_undefined() {
        // eor w1, w16 with sf = 0 and N = 1; and w0 with N = 1; all-ones element (W and X).
        for raw in [0x527A_0201u32, 0x1240_0000, 0x1200_FC00, 0x9240_FC00] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        for raw in [0x1200_0000u32, 0x5200_0000, 0x9240_0000, 0xD240_0000] {
            assert!(matches!(decode(raw), Instruction::LogicalImm { .. }), "{raw:#010x}");
        }
    }

    #[test]
    fn unallocated_simd_load_store_words_are_undefined() {
        for raw in [
            0xFCBB_0FE8u32, // bit 21 set with bits 11:10 = 11
            0xFC20_0400,    // bit 21 set with bits 11:10 = 01
            0x3C20_0400,
            0x7C20_0C00,
            0xFC80_0000, // unscaled, size 11 opc 10
            0x7C80_0000, // unscaled, size 01 opc 10
            0xFCC0_0400, // post-index, size 11 opc 11
            0xFCA0_6800, // register offset, size 11 opc 10
            0x7D80_0000, // unsigned offset, size 01 opc 10
            0xFDA0_0000, // unsigned offset, size 11 opc 10
        ] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        // STUR/LDUR Q, B, H, S, D
        for raw in [
            0x3C80_0000u32,
            0x3CC0_0000,
            0x3C40_0000,
            0x7C40_0000,
            0xBC40_0000,
            0xFC40_0000,
        ] {
            assert!(matches!(decode(raw), Instruction::SimdLoadStore { .. }), "{raw:#010x}");
        }
        // STR/LDR Q, B, H, S, D (register offset)
        for raw in [
            0x3CA0_6800u32,
            0x3CE0_6800,
            0x3C60_6800,
            0x7C60_6800,
            0xBC60_6800,
            0xFC60_6800,
        ] {
            assert!(
                matches!(decode(raw), Instruction::SimdLoadStoreReg { .. }),
                "{raw:#010x}"
            );
        }
        // LDR Q, B, H, S, D (unsigned offset) are neither undefined nor unimplemented.
        for raw in [
            0x3D80_0000u32,
            0x3DC0_0000,
            0x3D40_0000,
            0x7D40_0000,
            0xBD40_0000,
            0xFD40_0000,
        ] {
            let inst = decode(raw);
            assert!(
                !matches!(inst, Instruction::Undefined { .. } | Instruction::Unimplemented { .. }),
                "{raw:#010x}: {inst:?}"
            );
        }
        // FEAT_MTE GMI is a real extension the M3 lacks, so it stays unimplemented.
        assert!(matches!(decode(0x9AC2_1420), Instruction::Unimplemented { .. }));
    }

    /// Unallocated integer load/store encodings found by `tools/decode-oracle` (seed 20261206) must be undefined.
    #[test]
    fn unallocated_single_register_load_store_is_undefined() {
        // opc 11 with size 10 or 11 has no form (LDRSB/LDRSH W exist only for sizes 00 and 01).
        for raw in [
            0xB9C0_0000u32, // unsigned offset, size 10
            0xF9C0_0000,    // unsigned offset, size 11
            0xB8C0_0000,    // unscaled, size 10
            0xB8C0_0C00,    // pre-index, size 10
            0xF8C0_0400,    // post-index, size 11
        ] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        // Bit 21 set with bits 11:10 = 01 or 11 is the pointer-authentication class, only for size 11.
        for raw in [0x3820_0400u32, 0x7820_0C00, 0xB820_0400, 0xB820_0C00] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        // Register offset needs option<1> set.
        for raw in [0xB820_0800u32, 0x3820_2800, 0xB820_A800] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        assert!(matches!(decode(0xB860_6800), Instruction::LoadStoreReg { .. })); // ldr w0, [x0, x0]
    }

    #[test]
    fn unallocated_prefetch_words_are_undefined_not_nop() {
        // Only PRFUM (bit 21 = 0, bits 11:10 = 00) and PRFM (register) with option<1> set are prefetches.
        for raw in [0xF880_0400u32, 0xF880_0800, 0xF880_0C00, 0xF8A0_0800, 0xF8A0_A800] {
            assert!(is_undefined(raw), "{raw:#010x}");
        }
        assert_eq!(decode(0xF880_0160), Instruction::Nop); // prfum
        assert_eq!(decode(0xF8A0_6960), Instruction::Nop); // prfm (register)
        assert!(matches!(decode(0xF8E0_0000), Instruction::AtomicRmw { .. })); // ldaddal x0, x0, [x0]
        assert!(matches!(decode(0xB8E0_0000), Instruction::AtomicRmw { .. })); // ldaddal w0, w0, [x0]
        assert!(matches!(decode(0x38C0_0000), Instruction::LoadStoreImm { .. })); // ldursb w0, [x0]
    }

    /// Every register-overlap form of the load/store pairs and writeback loads/stores, as answered by the
    /// Apple M3 (Linux in Docker, `tools/decode-oracle/chip_probe.c`): refused there means `SIGILL` here.
    #[test]
    fn overlapping_load_store_registers_match_the_apple_m3() {
        let wrong: Vec<&str> = include_str!("overlap_chip.txt")
            .lines()
            .filter(|line| {
                let (word, verdict) = line.split_once(' ').unwrap();
                let raw = u32::from_str_radix(word, 16).unwrap();
                match decode(raw) {
                    Instruction::Undefined { .. } => verdict != "refused",
                    Instruction::Unimplemented { .. } => false, // stops the run either way
                    _ => verdict != "ran",
                }
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{} differ, first: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(12)]
        );
    }

    #[test]
    fn unallocated_load_store_pair_is_undefined() {
        // opc 01 with mode 00 (non-temporal) has no LDNPSW / STNPSW.
        assert!(is_undefined(0x6840_0000));
        assert!(is_undefined(0x6800_0000));
        let ldpsw = decode(0x6940_0400); // ldpsw x0, x1, [x0] (signed offset)
        assert!(matches!(ldpsw, Instruction::LoadStorePair { signed_word: true, .. }));
    }

    #[test]
    fn el1_sys_cache_ops_are_undefined_at_el0() {
        assert!(is_undefined(0xD508_7DC1)); // sys #0, c7, c13, #6, x1
        assert!(is_undefined(0xD508_751F)); // ic iallu (op1 = 0, EL1)
        assert!(is_undefined(0xD508_7620)); // dc ivac, x0 (op1 = 0, EL1)
        assert_eq!(decode(0xD50B_7520), Instruction::Nop); // ic ivau, x0 (op1 = 3, EL0)
    }

    #[test]
    fn el0_sys_dc_space_only_allocated_ops_are_nop() {
        // Allocated EL0 DC/IC operations (SYS op1 = 3, CRn = 7) that do not need
        // FEAT_MTE are NOPs here: cache maintenance does not change the memory
        // image. DC ZVA is the exception: it zeroes a block, so it keeps its own
        // decode above.
        assert_eq!(decode(0xD50B_7420), Instruction::DcZva { rt: 0 });
        for raw in [
            0xD50B_7520,
            0xD50B_7A20,
            0xD50B_7B20,
            0xD50B_7C20,
            0xD50B_7D20, // DC CVADP (FEAT_DPB2)
            0xD50B_7E20,
            0xD50B_7A3F,
        ] {
            assert_eq!(decode(raw), Instruction::Nop, "{raw:#010x}");
        }
        // sys #3, c7, c12, #2, x6 is not an allocated DC operation (DC CVAP is
        // C12, #1): it traps instead of sailing through as a silent NOP.
        assert!(is_undefined(0xD50B_7C46));
        // Enumerated space: every other (CRm, op2) combination traps too, so
        // widening the NOP catch-all again fails here instead of in a sweep.
        // The ten FEAT_MTE operations (DC GVA/GZVA/CGVAC/CGDVAC/CGVAP/CGDVAP/
        // CGVADP/CGDVADP/CIGVAC/CIGDVAC) are UNDEFINED because this CPU has no
        // MTE, so they belong in the trapping branch with the unallocated words.
        for crm in 0..16u32 {
            for op2 in 0..8u32 {
                let raw = 0xD50B_7000 | (crm << 8) | (op2 << 5);
                if (crm, op2) == (4, 1) {
                    assert_eq!(decode(raw), Instruction::DcZva { rt: 0 }, "{raw:#010x}");
                } else if matches!((crm, op2), (5, 1) | (10, 1) | (11, 1) | (12, 1) | (13, 1) | (14, 1)) {
                    assert_eq!(decode(raw), Instruction::Nop, "{raw:#010x}");
                } else {
                    assert!(is_undefined(raw), "{raw:#010x}");
                }
            }
        }
    }

    #[test]
    fn el0_mte_dc_ops_are_undefined_without_feat_mte() {
        // (CRm, op2, name) for the ten EL0 DC operations the Arm ARM makes
        // UNDEFINED without FEAT_MTE. This CPU does not implement MTE.
        let mte = [
            (4, 3, "dc gva"),
            (4, 4, "dc gzva"),
            (10, 3, "dc cgvac"),
            (10, 5, "dc cgdvac"),
            (12, 3, "dc cgvap"),
            (12, 5, "dc cgdvap"),
            (13, 3, "dc cgvadp"),
            (13, 5, "dc cgdvadp"),
            (14, 3, "dc cigvac"),
            (14, 5, "dc cigdvac"),
        ];
        for (crm, op2, name) in mte {
            for rt in [0u32, 5, 31] {
                let raw = 0xD50B_7000 | (crm << 8) | (op2 << 5) | rt;
                assert!(
                    matches!(decode(raw), Instruction::Undefined { raw: r } if r == raw),
                    "{name} {raw:#010x}"
                );
            }
        }
        // The six non-MTE EL0 cache operations stay NOPs (DC ZVA is elsewhere).
        for (crm, op2, name) in [
            (5, 1, "ic ivau"),
            (10, 1, "dc cvac"),
            (11, 1, "dc cvau"),
            (12, 1, "dc cvap"),
            (13, 1, "dc cvadp"),
            (14, 1, "dc civac"),
        ] {
            let raw = 0xD50B_7000 | (crm << 8) | (op2 << 5) | 5;
            assert_eq!(decode(raw), Instruction::Nop, "{name} {raw:#010x}");
        }
    }

    #[test]
    fn barrier_space_requires_rt_31() {
        assert!(is_undefined(0xD503_31B3)); // dmb with Rt = 19
        assert!(is_undefined(0xD503_3CAE)); // dmb with Rt = 14
        assert_eq!(decode(0xD503_31BF), Instruction::Nop); // dmb ishld
        assert_eq!(decode(0xD503_3FDF), Instruction::Nop); // isb
        for allocated in [0xD503_30FF, 0xD503_309F, 0xD503_323F, 0xD503_3BBF] {
            assert_eq!(decode(allocated), Instruction::Nop, "{allocated:#010x}"); // sb, dsb, dsb oshnxs, dmb ish
        }
        for unallocated in [
            0xD503_301F,
            0xD503_303F,
            0xD503_307F,
            0xD503_31FF,
            0xD503_341F,
            0xD503_343F,
        ] {
            assert!(is_undefined(unallocated), "{unallocated:#010x}");
        }
    }

    #[test]
    fn sve_flag_setting_brk_is_zeroing_only() {
        for raw in [0x25D0_4494u32, 0x2550_695E, 0x25D0_60B7] {
            assert!(!matches!(decode(raw), Instruction::Sve(_)), "{raw:#010x}"); // BRKAS/BRKBS with M = 1
        }
        assert!(matches!(decode(0x2550_4000), Instruction::Sve(_))); // brkas p0.b, p0/z, p0.b
        assert!(matches!(decode(0x2510_4010), Instruction::Sve(_))); // brka p0.b, p0/m, p0.b
    }

    #[test]
    fn sve_predicated_shift_immediate_requires_zero_bits_20_19() {
        for raw in [0x04C8_9915u32, 0x040B_9113, 0x0408_96C8] {
            assert!(!matches!(decode(raw), Instruction::Sve(_)), "{raw:#010x}");
        }
        assert!(matches!(decode(0x0440_80E0), Instruction::Sve(_))); // asr z0.s, p0/m, z0.s, #25
    }

    #[test]
    fn test_decode_nop() {
        assert_eq!(decode(0xD503201F), Instruction::Nop);
        // PRFM / PRFUM / PRFM (register) are prefetch hints, not loads into Rt (Rt is the prefetch operation, often 0)
        assert_eq!(decode(0xF980C160), Instruction::Nop); // prfm pldl1keep, [x11, #384]
        assert_eq!(decode(0xF8A06960), Instruction::Nop); // prfm pldl1keep, [x11, x0]
        assert_eq!(decode(0xF8800160), Instruction::Nop); // prfum pldl1keep, [x11]
        assert_eq!(decode(0xD8000000), Instruction::Nop); // prfm pldl1keep, <literal>
        assert!(matches!(
            decode(0x4E201BFF),
            Instruction::SimdTwoMisc {
                op: SimdOp2::Rev16,
                esize: 8,
                q: true,
                ..
            }
        )); // rev16 v31.16b, v31.16b
        assert!(matches!(
            decode(0x6EB3479C),
            Instruction::SimdThreeSame {
                op: SimdOp3::Ushl,
                esize: 32,
                q: true,
                ..
            }
        )); // ushl v28.4s, v28.4s, v19.4s
        assert!(matches!(
            decode(0x4EB34780),
            Instruction::SimdThreeSame {
                op: SimdOp3::Sshl,
                esize: 32,
                q: true,
                ..
            }
        )); // sshl v0.4s, v28.4s, v19.4s
        assert!(matches!(
            decode(0x5EFE87FF),
            Instruction::SimdScalarThreeSame {
                op: SimdOp3::Add,
                esize: 64,
                ..
            }
        )); // add d31, d31, d30
        assert!(matches!(
            decode(0x7EE18420),
            Instruction::SimdScalarThreeSame {
                op: SimdOp3::Sub,
                esize: 64,
                ..
            }
        )); // sub d0, d1, d1
        assert!(matches!(
            decode(0x5E1C07EE),
            Instruction::SimdDupScalar {
                esize: 32,
                index: 3,
                ..
            }
        )); // mov s14, v31.s[3]
        assert!(matches!(
            decode(0x0E224020),
            Instruction::SimdNarrow {
                op: SimdNarrowOp::Addhn,
                esize: 8,
                q: false,
                ..
            }
        )); // addhn v0.8b, v1.8h, v2.8h
        assert!(matches!(
            decode(0x4E226020),
            Instruction::SimdNarrow {
                op: SimdNarrowOp::Subhn,
                esize: 8,
                q: true,
                ..
            }
        )); // subhn2 v0.16b, v1.8h, v2.8h
        assert!(matches!(
            decode(0x2E624020),
            Instruction::SimdNarrow {
                op: SimdNarrowOp::Raddhn,
                esize: 16,
                q: false,
                ..
            }
        )); // raddhn v0.4h, v1.4s, v2.4s
        assert!(matches!(
            decode(0x7E7F2FDF),
            Instruction::SimdScalarThreeSame {
                op: SimdOp3::Uqsub,
                esize: 16,
                ..
            }
        )); // uqsub h31, h30, h31
        assert!(matches!(
            decode(0x4E220C20),
            Instruction::SimdThreeSame {
                op: SimdOp3::Sqadd,
                esize: 8,
                q: true,
                ..
            }
        )); // sqadd v0.16b, v1.16b, v2.16b
        assert!(matches!(
            decode(0x4E012FE3),
            Instruction::SimdSmov {
                esize: 8,
                index: 0,
                x: true,
                ..
            }
        )); // smov x3, v31.b[0]
        assert!(matches!(
            decode(0x0E62D020),
            Instruction::SimdSatLong {
                op: SimdSatLongOp::Sqdmull,
                esize: 16,
                q: false,
                ..
            }
        )); // sqdmull v0.4s, v1.4h, v2.4h
        assert!(matches!(
            decode(0x4EA29020),
            Instruction::SimdSatLong {
                op: SimdSatLongOp::Sqdmlal,
                esize: 32,
                q: true,
                ..
            }
        )); // sqdmlal2 v0.2d, v1.4s, v2.4s
        // UMLAL/UMULL/SMLAL family (three different)
        assert!(matches!(
            decode(0x2EBF837D),
            Instruction::SimdLong {
                op: SimdLongOp::Mlal,
                signed: false,
                esize: 32,
                q: false,
                ..
            }
        )); // umlal v29.2d, v27.2s, v31.2s
        assert!(matches!(
            decode(0x6EBF837E),
            Instruction::SimdLong {
                op: SimdLongOp::Mlal,
                signed: false,
                esize: 32,
                q: true,
                ..
            }
        )); // umlal2 v30.2d, v27.4s, v31.4s
    }

    #[test]
    fn test_decode_fcsel() {
        // fcsel s0, s0, s3, eq (seen in libdeko3d)
        assert_eq!(
            decode(0x1E230C00),
            Instruction::FpCondSelect {
                rd: 0,
                rn: 0,
                rm: 3,
                cond: Condition::from_u8(0),
                esize: 32
            }
        );
    }

    #[test]
    fn decode_fp_pairwise_and_across_minmax() {
        use SimdFpOp3::*;
        // vector pairwise (three-same)
        for (raw, want, double, q) in [
            (0x6E22_F420u32, Fmaxp, false, true), // fmaxp v0.4s, v1.4s, v2.4s
            (0x6EA2_F420, Fminp, false, true),    // fminp v0.4s, v1.4s, v2.4s
            (0x6E22_C420, Fmaxnmp, false, true),  // fmaxnmp v0.4s, v1.4s, v2.4s
            (0x6EA2_C420, Fminnmp, false, true),  // fminnmp v0.4s, v1.4s, v2.4s
            (0x6E62_F420, Fmaxp, true, true),     // fmaxp v0.2d, v1.2d, v2.2d
            (0x2E22_F420, Fmaxp, false, false),   // fmaxp v0.2s, v1.2s, v2.2s
            (0x4E62_F420, Fmax, true, true),      // fmax v0.2d, v1.2d, v2.2d
        ] {
            match decode(raw) {
                Instruction::SimdFpThreeSame {
                    op, double: d, q: qq, ..
                } => assert_eq!((op, d, qq), (want, double, q), "{raw:#010x}"),
                other => panic!("{raw:#010x}: {other:?}"),
            }
        }
        // across lanes: fmaxnmv/fminnmv/fmaxv/fminv s0, v1.4s and scalar pairwise Sd/Dd
        for (raw, want, double, lanes) in [
            (0x6E30_C820u32, Fmaxnm, false, 4u8),
            (0x6EB0_C820, Fminnm, false, 4),
            (0x6E30_F820, Fmax, false, 4),
            (0x6EB0_F820, Fmin, false, 4),
            (0x7E30_F820, Fmax, false, 2),  // fmaxp s0, v1.2s
            (0x7E70_F820, Fmax, true, 2),   // fmaxp d0, v1.2d
            (0x7EF0_C820, Fminnm, true, 2), // fminnmp d0, v1.2d
            (0x7E30_D820, Faddp, false, 2), // faddp s0, v1.2s
            (0x7E70_D820, Faddp, true, 2),  // faddp d0, v1.2d
        ] {
            match decode(raw) {
                Instruction::SimdFpReduce {
                    op,
                    esize,
                    lanes: l,
                    rd: 0,
                    rn: 1,
                } => assert_eq!((op, esize == 64, l), (want, double, lanes), "{raw:#010x}"),
                other => panic!("{raw:#010x}: {other:?}"),
            }
        }
        // reserved: .2D across lanes (sz = 1); scalar half pairwise with sz = 1; FP16 three-same unallocated opcodes
        // (U = 0, a = 1, opcode 011 and U = 1, a = 0, opcode 001: invalid in llvm-mc 18)
        for raw in [0x6E70_F820u32, 0x5E70_F820, 0x4EC2_1C20, 0x6E42_0C20] {
            assert!(
                !matches!(
                    decode(raw),
                    Instruction::SimdFpReduce { .. }
                        | Instruction::SimdFpThreeSame { .. }
                        | Instruction::SimdFpThreeSameHalf { .. }
                ),
                "{raw:#010x}"
            );
        }
        // half precision three-same, across lanes, scalar pairwise and scalar min/max
        for (raw, want, q) in [
            (0x4E42_3420u32, Fmax, true), // fmax v0.8h, v1.8h, v2.8h
            (0x4EC2_3420, Fmin, true),    // fmin v0.8h, v1.8h, v2.8h
            (0x4E42_0420, Fmaxnm, true),  // fmaxnm v0.8h, v1.8h, v2.8h
            (0x4EC2_0420, Fminnm, true),  // fminnm v0.8h, v1.8h, v2.8h
            (0x6E42_3420, Fmaxp, true),   // fmaxp v0.8h, v1.8h, v2.8h
            (0x6EC2_3420, Fminp, true),   // fminp v0.8h, v1.8h, v2.8h
            (0x6E42_0420, Fmaxnmp, true), // fmaxnmp v0.8h, v1.8h, v2.8h
            (0x6EC2_0420, Fminnmp, true), // fminnmp v0.8h, v1.8h, v2.8h
            (0x0E42_3420, Fmax, false),   // fmax v0.4h, v1.4h, v2.4h
        ] {
            match decode(raw) {
                Instruction::SimdFpThreeSameHalf {
                    op,
                    q: qq,
                    rd: 0,
                    rn: 1,
                    rm: 2,
                } => assert_eq!((op, qq), (want, q), "{raw:#010x}"),
                other => panic!("{raw:#010x}: {other:?}"),
            }
        }
        for (raw, want, lanes) in [
            (0x4E30_C820u32, Fmaxnm, 8u8), // fmaxnmv h0, v1.8h
            (0x0EB0_C820, Fminnm, 4),      // fminnmv h0, v1.4h
            (0x4E30_F820, Fmax, 8),        // fmaxv h0, v1.8h
            (0x0EB0_F820, Fmin, 4),        // fminv h0, v1.4h
            (0x5E30_F820, Fmax, 2),        // fmaxp h0, v1.2h
            (0x5EB0_C820, Fminnm, 2),      // fminnmp h0, v1.2h
        ] {
            match decode(raw) {
                Instruction::SimdFpReduce {
                    op,
                    esize: 16,
                    lanes: l,
                    rd: 0,
                    rn: 1,
                } => assert_eq!((op, l), (want, lanes), "{raw:#010x}"),
                other => panic!("{raw:#010x}: {other:?}"),
            }
        }
        for (raw, want) in [
            (0x1EE2_4820u32, FpOp2::Fmax),
            (0x1EE2_5820, FpOp2::Fmin),
            (0x1EE2_6820, FpOp2::Fmaxnm),
            (0x1EE2_7820, FpOp2::Fminnm),
        ] {
            match decode(raw) {
                Instruction::FpHalfMinMax {
                    op,
                    rd: 0,
                    rn: 1,
                    rm: 2,
                } => assert_eq!(op, want, "{raw:#010x}"),
                other => panic!("{raw:#010x}: {other:?}"),
            }
        }
    }

    #[test]
    fn test_decode_fp_scalar_forms_from_deko3d() {
        assert!(matches!(
            decode(0x1E204050),
            Instruction::FpData1 {
                rd: 16,
                rn: 2,
                op: 0,
                esize: 32
            }
        )); // fmov s16, s2
        assert!(matches!(
            decode(0x1E3100A7),
            Instruction::FpIntConv {
                rd: 7,
                rn: 5,
                opcode: 1,
                rmode: 2,
                is_64: false,
                ..
            }
        )); // fcvtmu w7, s5
        assert!(matches!(
            decode(0x1E24C021),
            Instruction::FpRound {
                rd: 1,
                rn: 1,
                op: 1,
                is_double: false
            }
        )); // frintp s1, s1
        assert!(matches!(
            decode(0x1E2020F8),
            Instruction::FpCompare {
                rn: 7,
                is_zero: true,
                ..
            }
        )); // fcmpe s7, #0.0
        assert!(matches!(
            decode(0x0E31B800),
            Instruction::SimdAcross {
                op: SimdAcrossOp::Addv,
                esize: 8,
                q: false,
                ..
            }
        )); // addv b0, v0.8b
    }

    #[test]
    fn test_decode_fabd_scalar() {
        assert_eq!(
            decode(0x7EFCD7DE),
            Instruction::FpAbd {
                rd: 30,
                rn: 30,
                rm: 28,
                esize: 64,
            }
        ); // fabd d30, d30, d28 (from cJSON_Compare)
        assert_eq!(
            decode(0x7EA2D420),
            Instruction::FpAbd {
                rd: 0,
                rn: 1,
                rm: 2,
                esize: 32,
            }
        ); // fabd s0, s1, s2
        assert_eq!(
            decode(0x7EC21420),
            Instruction::FpAbd {
                rd: 0,
                rn: 1,
                rm: 2,
                esize: 16,
            }
        ); // fabd h0, h1, h2 (#469)
    }

    #[test]
    fn test_decode_scalar_recip_and_frint3264() {
        use SimdFpOp2::*;
        use SimdFpOp3::*;
        let three = |w| match decode(w) {
            Instruction::FpScalarThreeSame { op, esize, .. } => Some((op, esize)),
            _ => None,
        };
        assert_eq!(three(0x5E21_FC02), Some((Frecps, 32)));
        assert_eq!(three(0x5E61_FC02), Some((Frecps, 64)));
        assert_eq!(three(0x5EA1_FC02), Some((Frsqrts, 32)));
        assert_eq!(three(0x5EE1_FC02), Some((Frsqrts, 64)));
        assert_eq!(three(0x5E42_3C20), Some((Frecps, 16)));
        assert_eq!(three(0x5EC2_3C20), Some((Frsqrts, 16)));
        assert_eq!(three(0x5E42_2420), Some((Fcmeq, 16)));
        let two = |w| match decode(w) {
            Instruction::FpScalarTwoMisc { op, esize, .. } => Some((op, esize)),
            _ => None,
        };
        assert_eq!(two(0x5EA1_D802), Some((Frecpe, 32)));
        assert_eq!(two(0x5EE1_D802), Some((Frecpe, 64)));
        assert_eq!(two(0x7EA1_D802), Some((Frsqrte, 32)));
        assert_eq!(two(0x7EE1_D802), Some((Frsqrte, 64)));
        assert_eq!(two(0x5EF9_D820), Some((Frecpe, 16)));
        assert_eq!(two(0x7EF9_D820), Some((Frsqrte, 16)));
        assert_eq!(two(0x5EF8_D820), Some((Fcmeq0, 16)));
        assert_eq!(two(0x1E28_4002), Some((Frint32z, 32)));
        assert_eq!(two(0x1E68_4002), Some((Frint32z, 64)));
        assert_eq!(two(0x1E28_C002), Some((Frint32x, 32)));
        assert_eq!(two(0x1E69_4002), Some((Frint64z, 64)));
        assert_eq!(two(0x1E69_C002), Some((Frint64x, 64)));
        // neighbours stay what they were: FMULX scalar, scalar FRINTP, vector FRECPE
        assert!(matches!(decode(0x5E21_DC03), Instruction::FpMulx { .. }));
        assert!(matches!(decode(0x1E24_C021), Instruction::FpRound { .. }));
        assert!(matches!(
            decode(0x4EA1_D800),
            Instruction::SimdFpTwoMisc { op: Frecpe, .. }
        ));
    }

    #[test]
    fn test_decode_fmulx_scalar() {
        assert_eq!(
            decode(0x5E21DC03),
            Instruction::FpMulx {
                rd: 3,
                rn: 0,
                rm: 1,
                is_double: false
            }
        ); // fmulx s3, s0, s1
        assert_eq!(
            decode(0x5E61DC03),
            Instruction::FpMulx {
                rd: 3,
                rn: 0,
                rm: 1,
                is_double: true
            }
        ); // fmulx d3, d0, d1
    }

    #[test]
    fn test_decode_svc() {
        assert_eq!(decode(0xD40004E1), Instruction::Svc { imm: 0x27 });
    }

    #[test]
    fn test_decode_ret() {
        assert_eq!(
            decode(0xD65F03C0),
            Instruction::BranchReg {
                rn: 30,
                op: BranchRegOp::Ret
            }
        );
    }

    #[test]
    fn test_decode_movz() {
        match decode(0xD2800540) {
            Instruction::MoveWide {
                rd,
                imm,
                shift,
                op,
                is_64,
            } => {
                assert_eq!(rd, 0);
                assert_eq!(imm, 42);
                assert_eq!(shift, 0);
                assert_eq!(op, MoveWideOp::Movz);
                assert!(is_64);
            }
            other => panic!("Unexpected decode: {:?}", other),
        }
    }

    #[test]
    fn test_decode_fadd() {
        assert_eq!(
            decode(0x1E622820),
            Instruction::FpData2 {
                rd: 0,
                rn: 1,
                rm: 2,
                op: FpOp2::Fadd,
                esize: 64,
            }
        );
    }

    #[test]
    fn test_decode_pmull() {
        assert_eq!(
            decode(0x0E22E020),
            Instruction::Pmull {
                rd: 0,
                rn: 1,
                rm: 2,
                wide: false,
                q: false
            }
        ); // pmull v0.8h, v1.8b, v2.8b
        assert_eq!(
            decode(0x4E22E020),
            Instruction::Pmull {
                rd: 0,
                rn: 1,
                rm: 2,
                wide: false,
                q: true
            }
        ); // pmull2 v0.8h, v1.16b, v2.16b
        assert_eq!(
            decode(0x0EE2E020),
            Instruction::Pmull {
                rd: 0,
                rn: 1,
                rm: 2,
                wide: true,
                q: false
            }
        ); // pmull v0.1q, v1.1d, v2.1d
        assert_eq!(
            decode(0x4EE2E020),
            Instruction::Pmull {
                rd: 0,
                rn: 1,
                rm: 2,
                wide: true,
                q: true
            }
        ); // pmull2 v0.1q, v1.2d, v2.2d
        assert!(!matches!(decode(0x0E62E020), Instruction::Pmull { .. })); // size 1 reserved
        assert!(!matches!(decode(0x2E22E020), Instruction::Pmull { .. })); // U=1 is not PMULL
    }

    #[test]
    fn decode_fmov_vector_half_immediate() {
        let lane = |imm8: u64| {
            let (a, b, cd, efgh) = (imm8 >> 7, (imm8 >> 6) & 1, (imm8 >> 4) & 3, imm8 & 0xF);
            let half = a << 15 | (b ^ 1) << 14 | (if b != 0 { 0x3 } else { 0 }) << 12 | cd << 10 | efgh << 6;
            half | half << 16 | half << 32 | half << 48
        };
        // fmov v29.8h, #-0.21093750 (imm8 = 0xCB -> 0xB2C0)
        assert_eq!(
            decode(0x4f06_fd7d),
            Instruction::SimdModImm {
                rd: 29,
                imm: lane(0xCB),
                op: SimdImmOp::Mov,
                q: true
            }
        );
        assert_eq!(lane(0xCB), 0xB2C0_B2C0_B2C0_B2C0);
        // fmov v17.4h, #11.0 (imm8 = 0x26 -> 0x4980); Q = 0 keeps the pattern in the low half
        assert_eq!(
            decode(0x0f01_fcd1),
            Instruction::SimdModImm {
                rd: 17,
                imm: lane(0x26),
                op: SimdImmOp::Mov,
                q: false
            }
        );
        assert_eq!(lane(0x26), 0x4980_4980_4980_4980);
        // imm8 = 0x70 is 1.0h (0x3C00) in every lane: fmov v0.8h, #1.0 / fmov v1.4h, #1.0
        assert_eq!(lane(0x70), 0x3C00_3C00_3C00_3C00);
        assert_eq!(
            decode(0x4f03_fe00),
            Instruction::SimdModImm {
                rd: 0,
                imm: lane(0x70),
                op: SimdImmOp::Mov,
                q: true
            }
        );
        assert_eq!(
            decode(0x0f03_fe01),
            Instruction::SimdModImm {
                rd: 1,
                imm: lane(0x70),
                op: SimdImmOp::Mov,
                q: false
            }
        );
        // single and double forms are unchanged (o2 = 0)
        assert!(matches!(
            decode(0x4f03_f607),
            Instruction::SimdModImm {
                q: true,
                op: SimdImmOp::Mov,
                ..
            }
        )); // fmov v7.4s, #1.0
        assert!(matches!(
            decode(0x6f04_f488),
            Instruction::SimdModImm {
                q: true,
                op: SimdImmOp::Mov,
                ..
            }
        )); // fmov v8.2d, #-2.5
        // o2 = 1 with op = 1, and o2 = 1 with cmode != 1111, stay undecoded
        for w in [0x2f03_fe00u32, 0x6f03_fe00, 0x0f00_0c00] {
            assert!(
                matches!(decode(w), Instruction::Unimplemented { .. }),
                "{w:#010x} {:?}",
                decode(w)
            );
        }
    }

    #[test]
    fn decode_fcadd() {
        assert_eq!(
            decode(0x2e93_e7c7),
            Instruction::Fcadd {
                rd: 7,
                rn: 30,
                rm: 19,
                esize: 32,
                q: false,
                rot90: true
            }
        ); // fcadd v7.2s, v30.2s, v19.2s, #90
        assert_eq!(
            decode(0x2e8e_f54c),
            Instruction::Fcadd {
                rd: 12,
                rn: 10,
                rm: 14,
                esize: 32,
                q: false,
                rot90: false
            }
        ); // fcadd v12.2s, v10.2s, v14.2s, #270
        assert!(matches!(
            decode(0x6e82_e420),
            Instruction::Fcadd {
                esize: 32,
                q: true,
                rot90: true,
                ..
            }
        ));
        assert!(matches!(
            decode(0x6ec2_f420),
            Instruction::Fcadd {
                esize: 64,
                q: true,
                rot90: false,
                ..
            }
        ));
        // fcadd v0.4h, v1.4h, v2.4h, #90 (#469); double without Q and size 00 stay undecoded
        assert!(matches!(
            decode(0x2e42_e420),
            Instruction::Fcadd {
                esize: 16,
                q: false,
                rot90: true,
                ..
            }
        ));
        for w in [0x2ec2_e420u32, 0x2e02_e420] {
            assert!(
                matches!(decode(w), Instruction::Unimplemented { .. }),
                "{w:#x} {:?}",
                decode(w)
            );
        }
    }

    #[test]
    fn decode_sqrdmlah() {
        assert_eq!(
            decode(0x2e87_8560),
            Instruction::SimdThreeSame {
                rd: 0,
                rn: 11,
                rm: 7,
                op: SimdOp3::Sqrdmlah,
                esize: 32,
                q: false
            }
        ); // sqrdmlah v0.2s, v11.2s, v7.2s
        assert!(matches!(
            decode(0x6e42_8420),
            Instruction::SimdThreeSame {
                op: SimdOp3::Sqrdmlah,
                esize: 16,
                q: true,
                ..
            }
        ));
        assert!(matches!(
            decode(0x2e42_8c20),
            Instruction::SimdThreeSame {
                op: SimdOp3::Sqrdmlsh,
                esize: 16,
                q: false,
                ..
            }
        ));
        assert!(matches!(
            decode(0x6e82_8c20),
            Instruction::SimdThreeSame {
                op: SimdOp3::Sqrdmlsh,
                esize: 32,
                q: true,
                ..
            }
        ));
        // size 00 and size 11 are not these instructions
        for w in [0x2e02_8420u32, 0x6ec2_8420] {
            assert!(
                !matches!(
                    decode(w),
                    Instruction::SimdThreeSame {
                        op: SimdOp3::Sqrdmlah | SimdOp3::Sqrdmlsh,
                        ..
                    }
                ),
                "{w:#x} {:?}",
                decode(w)
            );
        }
    }

    #[test]
    fn decode_fcvtxn() {
        assert_eq!(
            decode(0x2e61_6b86),
            Instruction::SimdFpTwoMisc {
                rd: 6,
                rn: 28,
                op: SimdFpOp2::Fcvtxn,
                double: true,
                q: false,
                scalar: false
            }
        ); // fcvtxn v6.2s, v28.2d
        assert_eq!(
            decode(0x6e61_6b10),
            Instruction::SimdFpTwoMisc {
                rd: 16,
                rn: 24,
                op: SimdFpOp2::Fcvtxn,
                double: true,
                q: true,
                scalar: false
            }
        ); // fcvtxn2 v16.4s, v24.2d
        assert_eq!(
            decode(0x7e61_6b19),
            Instruction::SimdFpTwoMisc {
                rd: 25,
                rn: 24,
                op: SimdFpOp2::Fcvtxn,
                double: true,
                q: false,
                scalar: true
            }
        ); // fcvtxn s25, d24
        // sz = 0 is not the double-to-single form; scalar size != 01 stays undecoded
        assert!(
            matches!(decode(0x2e21_6820), Instruction::Unimplemented { .. }),
            "{:?}",
            decode(0x2e21_6820)
        );
        assert!(
            matches!(decode(0x7e21_6820), Instruction::Unimplemented { .. }),
            "{:?}",
            decode(0x7e21_6820)
        );
        assert!(matches!(
            decode(0x0e61_6820),
            Instruction::SimdFpTwoMisc {
                op: SimdFpOp2::Fcvtn,
                ..
            }
        )); // fcvtn, U = 0
    }
}

/// Integer vector forms and BRK that the main decoder tables do not cover: `SQXTN`/`UQXTN`/`SQXTUN`,
/// `RSHRN`, `SSRA`/`USRA`, `SRSHR`/`URSHR`, `SRSRA`/`URSRA`, `SRI`/`SLI`, `SQSHL`/`UQSHL`/`SQSHLU` (immediate),
/// `SQSHRN` family. Called only after the main tables returned nothing, so it cannot shadow them.
fn decode_intvec(raw: u32) -> Option<Instruction> {
    let rd = (raw & 0x1F) as u8;
    let rn = ((raw >> 5) & 0x1F) as u8;
    let q = (raw & (1 << 30)) != 0;
    let u = (raw & (1 << 29)) != 0;

    // BRK #imm16: 1101 0100 001 imm16 00000
    if (raw & 0xFFE0_001F) == 0xD420_0000 {
        return Some(Instruction::Brk {
            imm: ((raw >> 5) & 0xFFFF) as u16,
        });
    }

    // ADDP Dd, Vn.2D (scalar pairwise add, what vaddvq_u64 compiles to): 01 0 11110 11 11000 11011 10 Rn Rd
    if (raw & 0xFFFF_FC00) == 0x5EF1_B800 {
        return Some(Instruction::SimdAcross {
            rd,
            rn,
            op: SimdAcrossOp::Addv,
            esize: 64,
            q: true,
        });
    }

    let size = (raw >> 22) & 3;
    // SADDLP/UADDLP/SADALP/UADALP: 0 Q U 01110 size 10000 00010/00110 10 Rn Rd (size < 3)
    if (raw & 0x9F3F_BC00) == 0x0E20_2800 && size < 3 {
        let acc = (raw >> 14) & 1 != 0;
        return Some(Instruction::SimdPairwiseLong {
            rd,
            rn,
            signed: !u,
            acc,
            esize: 8u8 << size,
            q,
        });
    }

    // Two-register misc narrowing: [0 Q | 01] U 01110 size 10000 opcode 10 Rn Rd (vector / scalar)
    for (mask, want, scalar) in [
        (0x9F3E_0C00u32, 0x0E20_0800u32, false),
        (0xDF3E_0C00, 0x5E20_0800, true),
    ] {
        if (raw & mask) == want {
            let size = (raw >> 22) & 3;
            let op = match ((raw >> 12) & 0x1F, u) {
                (0b10010, true) => SimdShiftExtOp::Sqshrun,
                (0b10100, false) => SimdShiftExtOp::Sqshrn,
                (0b10100, true) => SimdShiftExtOp::Uqshrn,
                _ => return None,
            };
            if size == 3 {
                return None;
            }
            return Some(Instruction::SimdQNarrow {
                rd,
                rn,
                op,
                esize: 8u8 << size,
                q: q && !scalar,
                scalar,
            });
        }
    }

    // Shift by immediate: [0 Q | 01] U 011110 / 111110 immh immb opcode 1 Rn Rd
    for (mask, want, scalar) in [
        (0x9F80_0400u32, 0x0F00_0400u32, false),
        (0xDF80_0400, 0x5F00_0400, true),
    ] {
        if (raw & mask) != want {
            continue;
        }
        let immh = (raw >> 19) & 0xF;
        if immh == 0 {
            return None;
        }
        let imm = (raw >> 16) & 0x7F;
        let src = 8u32 << (31 - immh.leading_zeros());
        let right = 2 * src - imm;
        let left = imm - src;
        let opc = (raw >> 11) & 0x1F;
        // narrowing shifts: immh gives the RESULT lane size, source lanes are twice as wide
        let narrow = |op| (op, src, right);
        let (op, esize, shift) = match (opc, u) {
            (0b00010, false) => (SimdShiftExtOp::Ssra, src, right),
            (0b00010, true) => (SimdShiftExtOp::Usra, src, right),
            (0b00100, false) => (SimdShiftExtOp::Srshr, src, right),
            (0b00100, true) => (SimdShiftExtOp::Urshr, src, right),
            (0b00110, false) => (SimdShiftExtOp::Srsra, src, right),
            (0b00110, true) => (SimdShiftExtOp::Ursra, src, right),
            (0b01000, true) => (SimdShiftExtOp::Sri, src, right),
            (0b01010, true) => (SimdShiftExtOp::Sli, src, left),
            (0b01100, true) => (SimdShiftExtOp::Sqshlu, src, left),
            (0b01110, false) => (SimdShiftExtOp::Sqshl, src, left),
            (0b01110, true) => (SimdShiftExtOp::Uqshl, src, left),
            (0b10000, true) | (0b10001, _) | (0b10010, _) | (0b10011, _) if src == 64 => return None,
            (0b10000, true) => narrow(SimdShiftExtOp::Sqshrun),
            (0b10001, false) => narrow(SimdShiftExtOp::Rshrn),
            (0b10001, true) => narrow(SimdShiftExtOp::Sqrshrun),
            (0b10010, false) => narrow(SimdShiftExtOp::Sqshrn),
            (0b10010, true) => narrow(SimdShiftExtOp::Uqshrn),
            (0b10011, false) => narrow(SimdShiftExtOp::Sqrshrn),
            (0b10011, true) => narrow(SimdShiftExtOp::Uqrshrn),
            _ => return None,
        };
        let is_narrow = matches!(
            op,
            SimdShiftExtOp::Rshrn
                | SimdShiftExtOp::Sqshrn
                | SimdShiftExtOp::Uqshrn
                | SimdShiftExtOp::Sqshrun
                | SimdShiftExtOp::Sqrshrn
                | SimdShiftExtOp::Uqrshrn
                | SimdShiftExtOp::Sqrshrun
        );
        // Scalar forms: only SQSHL/UQSHL/SQSHLU and the narrowing shifts take B/H/S lanes; the rest are D only.
        // RSHRN has no scalar form. Vector 1D (esize 64 without Q) does not exist.
        let any_size = is_narrow
            || matches!(
                op,
                SimdShiftExtOp::Sqshl | SimdShiftExtOp::Uqshl | SimdShiftExtOp::Sqshlu
            );
        if scalar && ((!any_size && esize != 64) || op == SimdShiftExtOp::Rshrn) {
            return None;
        }
        if !scalar && esize == 64 && !q && !is_narrow {
            return None;
        }
        return Some(Instruction::SimdShiftExt {
            rd,
            rn,
            op,
            esize: esize as u8,
            shift: shift as u8,
            q: q && !scalar,
            scalar,
        });
    }
    None
}

#[cfg(test)]
mod fuzz_half_precision {
    use super::*;

    /// Found by the instruction fuzzer: scalar FP words with ftype 3 (half precision) were decoded as
    /// single precision and gave wrong results (every such word ran fine on Apple Silicon). A half-precision
    /// word must decode as its half form or as Unimplemented, never as single, and the invalid same-type
    /// `FCVT` words below must stay Unimplemented.
    #[test]
    fn half_precision_scalar_words_are_not_decoded_as_single() {
        for w in [
            0x1e22_4020u32, // fcvt s0, s1 (same-type invalid)
            0x1e62_c020,    // fcvt d0, d1 (same-type invalid)
            0x1ee3_c020,    // fcvt h0, h1 (same-type invalid)
        ] {
            assert!(
                matches!(decode(w), Instruction::Unimplemented { .. }),
                "{w:#010x} {:?}",
                decode(w)
            );
        }
        // The fuzzer's three words are now decoded as half precision, never as single:
        assert!(matches!(
            decode(0x1ee2_03a6),
            Instruction::FpIntConvHalf { opcode: 2, .. }
        )); // scvtf h6, w29
        assert!(matches!(
            decode(0x9ee0_00b4),
            Instruction::FpIntConvHalf {
                opcode: 0,
                is_64: true,
                ..
            }
        )); // fcvtns x20, h5
        assert!(matches!(decode(0x1ee4_c16a), Instruction::FpRoundHalf { op: 1, .. })); // frintp h10, h11
        // Scalar FP16 1-source & 2-source + FCVT H/S/D (#469)
        assert!(matches!(
            decode(0x1ee0_4020),
            Instruction::FpData1 { op: 0, esize: 16, .. }
        )); // fmov h0, h1
        assert!(matches!(
            decode(0x1ee0_c020),
            Instruction::FpData1 { op: 1, esize: 16, .. }
        )); // fabs h0, h1
        assert!(matches!(
            decode(0x1ee1_4020),
            Instruction::FpData1 { op: 2, esize: 16, .. }
        )); // fneg h0, h1
        assert!(matches!(
            decode(0x1ee1_c020),
            Instruction::FpData1 { op: 3, esize: 16, .. }
        )); // fsqrt h0, h1
        assert!(matches!(
            decode(0x1ee2_43a6),
            Instruction::FpData1 {
                rd: 6,
                rn: 29,
                op: 4,
                esize: 16
            }
        )); // fcvt s6, h29
        assert!(matches!(
            decode(0x1ee2_c020),
            Instruction::FpData1 { op: 5, esize: 16, .. }
        )); // fcvt d0, h1
        assert!(matches!(
            decode(0x1e23_c020),
            Instruction::FpData1 { op: 7, esize: 32, .. }
        )); // fcvt h0, s1
        assert!(matches!(
            decode(0x1e63_c020),
            Instruction::FpData1 { op: 7, esize: 64, .. }
        )); // fcvt h0, d1
        assert!(matches!(
            decode(0x1ee2_2820),
            Instruction::FpData2 {
                op: FpOp2::Fadd,
                esize: 16,
                ..
            }
        )); // fadd h0, h1, h2
        assert!(matches!(
            decode(0x1ee2_3820),
            Instruction::FpData2 {
                op: FpOp2::Fsub,
                esize: 16,
                ..
            }
        )); // fsub h0, h1, h2
        assert!(matches!(
            decode(0x1ee2_0820),
            Instruction::FpData2 {
                op: FpOp2::Fmul,
                esize: 16,
                ..
            }
        )); // fmul h0, h1, h2
        assert!(matches!(
            decode(0x1ee2_1820),
            Instruction::FpData2 {
                op: FpOp2::Fdiv,
                esize: 16,
                ..
            }
        )); // fdiv h0, h1, h2
        assert!(matches!(
            decode(0x1ee2_8820),
            Instruction::FpData2 {
                op: FpOp2::Fnmul,
                esize: 16,
                ..
            }
        )); // fnmul h0, h1, h2
        // FCSEL H, FCMP H, FCCMP H now decode with esize == 16 (#469)
        assert!(matches!(
            decode(0x1ef1_4f22),
            Instruction::FpCondSelect { esize: 16, .. }
        )); // fcsel h2, h25, h17, vs
        assert!(matches!(decode(0x1efd_21e8), Instruction::FpCompare { esize: 16, .. })); // fcmp h15, h29
        assert!(matches!(
            decode(0x1eeb_1486),
            Instruction::FpCondCompare { esize: 16, .. }
        )); // fccmp h4, h11, #6, ne
        // single and double still decode
        assert!(matches!(
            decode(0x1e22_0c20),
            Instruction::FpCondSelect { esize: 32, .. }
        )); // fcsel s0, s1, s2, eq
        assert!(matches!(
            decode(0x1e62_0c20),
            Instruction::FpCondSelect { esize: 64, .. }
        )); // fcsel d0, d1, d2, eq
        assert!(matches!(decode(0x1e22_2020), Instruction::FpCompare { esize: 32, .. })); // fcmp s1, s2
        assert!(matches!(decode(0x1e21_c020), Instruction::FpData1 { esize: 32, .. })); // fsqrt s0, s1
        // half-precision 3-source (FMADD/FMSUB/FNMADD/FNMSUB H) now decodes with esize == 16 (#469)
        assert!(matches!(
            decode(0x1fc3_1041),
            Instruction::FpData3 {
                rd: 1,
                rn: 2,
                rm: 3,
                ra: 4,
                o1: false,
                o0: false,
                esize: 16
            }
        )); // fmadd h1, h2, h3, h4
        // vector FMLAL/FMLSL/FMLAL2/FMLSL2 and FCVTN/FCVTL (4H <-> 4S) decode (#469)
        assert!(matches!(
            decode(0x0ea7_edca),
            Instruction::SimdFpThreeSame {
                op: SimdFpOp3::Fmlsl,
                double: false,
                q: false,
                ..
            }
        ));
        assert!(matches!(
            decode(0x6e29_cea1),
            Instruction::SimdFpThreeSame {
                op: SimdFpOp3::Fmlal2,
                double: false,
                q: true,
                ..
            }
        ));
        assert!(matches!(
            decode(0x4e21_6a91),
            Instruction::SimdFpTwoMisc {
                op: SimdFpOp2::Fcvtn,
                double: false,
                q: true,
                ..
            }
        ));
        assert!(matches!(
            decode(0x0e21_799f),
            Instruction::SimdFpTwoMisc {
                op: SimdFpOp2::Fcvtl,
                double: false,
                q: false,
                ..
            }
        ));
    }
}

#[cfg(test)]
mod fuzz_fixed_bits {
    use super::*;

    /// Found by the instruction fuzzer: the host raises SIGILL for each of these words but the decoder
    /// accepted them because it ignored M/S (bits 31, 29), FCMP's op field (15:14), the rmode of
    /// SCVTF/UCVTF/FCVTA*, and the sf/type pairing of FMOV between general and FP registers.
    #[test]
    fn undefined_scalar_fp_encodings_are_rejected() {
        for w in [
            0x9e2c_4b32u32, // fmax with sf = 1
            0x9e7a_1870,    // fdiv d with sf = 1
            0x1e38_a300,    // fcmp-like with op bits 10
            0x9e62_a240,    // fcmp-like, sf = 1
            0x1e6b_0368,    // ucvtf-like with rmode 1
            0x1e3a_0164,    // scvtf-like with rmode 3
            0x9e26_0004,    // fmov x4, s0 (sf = 1 needs type 01)
            0x1e66_0004,    // fmov w4, d0 (type 01 needs sf = 1)
        ] {
            assert!(
                matches!(decode(w), Instruction::Unimplemented { .. }),
                "{w:#010x} {:?}",
                decode(w)
            );
        }
        assert!(matches!(
            decode(0x1e22_2820),
            Instruction::FpData2 { op: FpOp2::Fadd, .. }
        )); // fadd s0, s1, s2
        assert!(matches!(decode(0x1e22_2020), Instruction::FpCompare { .. })); // fcmp s1, s2
        assert!(matches!(
            decode(0x1e22_2028),
            Instruction::FpCompare { is_zero: true, .. }
        )); // fcmp s1, #0.0
        assert!(matches!(decode(0x9e62_0020), Instruction::FpIntConv { opcode: 2, .. })); // scvtf d0, x1
        assert!(matches!(decode(0x9e64_0020), Instruction::FpIntConv { opcode: 4, .. })); // fcvtas x0, d1
        assert!(matches!(decode(0x1e79_0020), Instruction::FpIntConv { rmode: 3, .. })); // fcvtzs w0, d1
        assert!(matches!(
            decode(0x9e66_0020),
            Instruction::FpMovGen {
                is_64: true,
                to_fp: false,
                ..
            }
        )); // fmov x0, d1
        assert!(matches!(
            decode(0x1e26_0020),
            Instruction::FpMovGen {
                is_64: false,
                to_fp: false,
                ..
            }
        )); // fmov w0, s1
        assert!(matches!(
            decode(0x9e67_0020),
            Instruction::FpMovGen {
                is_64: true,
                to_fp: true,
                ..
            }
        )); // fmov d0, x1
    }
}

#[cfg(test)]
mod undefined_integer_tests {
    use super::*;

    /// #737: words Apple M3 rejects with SIGILL (and LLVM shows as `<unknown>`).
    #[test]
    fn reserved_integer_encodings_are_undefined() {
        for raw in [
            0x1a540a45u32, // CCMP register, S=0
            0x5a417940,    // CCMN immediate, S=0
            0x0bd08764,    // ADD shifted, shift=11
            0x2b01d9d2,    // ADDS w, lsl #54
            0x0b0a996f,    // ADD w, imm6 >= 32
            0x0a21e9a9,    // logical w, imm6 >= 32
            0x6ae0cbc7,    // BICS w, imm6 >= 32
            0x53214ae5,    // UBFM w, immr bit 5
            0x136168a7,    // SBFM w, N=1
            0x13958580,    // EXTR w, imms >= 32
            0x12e168a7,    // MOVN w, hw=3
            0x72e08a91,    // MOVK w, hw=3
            0x0be71041,    // ADD extended, opt=11
            0x0baf3841,    // ADD extended, imm3=6
            0x7a80f5a9,    // CSEL-class with S=1
            0x7a969596,    // CSEL-class with S=1
            0x1a810820,    // CSEL-class with op2=10
            0x9a810c20,    // CSEL-class with op2=11
        ] {
            assert!(
                matches!(decode(raw), Instruction::Undefined { .. }),
                "{raw:#010x} decoded as {:?}",
                decode(raw)
            );
        }
    }

    #[test]
    fn valid_neighbours_still_decode() {
        for raw in [
            0xfa540a40u32, // ccmp x18, x20, #0, eq
            0x0b010020,    // add w0, w1, w1
            0x2b017c20,    // adds w0, w1, w1, lsl #31
            0x8b41fc20,    // add x0, x1, x1, lsr #63
            0x0a217c20,    // bic w0, w1, w1, lsl #31
            0x53001c20,    // uxtb w0, w1
            0xd340fc20,    // lsr x0, x1, #0
            0x13817c20,    // extr w0, w1, w1, #31
            0x72a00000,    // movk w0, #0, lsl #16
            0x8b2133e0,    // add x0, sp, w1, uxth #4
            0x1a810020,    // csel w0, w1, w1, eq
        ] {
            assert!(
                !matches!(
                    decode(raw),
                    Instruction::Undefined { .. } | Instruction::Unimplemented { .. }
                ),
                "{raw:#010x} decoded as {:?}",
                decode(raw)
            );
        }
    }
}

#[cfg(test)]
mod unallocated_group_tests {
    use super::*;

    fn assert_undefined(raw: u32) {
        assert!(
            matches!(decode(raw), Instruction::Undefined { .. }),
            "{raw:#010x} decoded as {:?}",
            decode(raw)
        );
    }

    /// Words an Apple M3 rejects with SIGILL that mutated binaries reached, one per group, plus neighbours.
    #[test]
    fn mutated_binary_findings_are_undefined() {
        for raw in [
            0xdb13_1908u32, // data-processing 3-source, op54 = 10
            0xcc88_0169,    // Advanced SIMD structure load/store space with bit 31 set
            0x778a_8261,    // branch space, bits 30:25 = 111011
            0x0920_58a5,    // bits 29:24 = 001001 with bit 21 set
            0x8c00_0000,
            0x8d40_0000,
            0xcdff_ffff,
            0x7600_0000,
            0xf6ff_ffff,
            0x4960_7c82,
            0xc9ff_ffff,
        ] {
            assert_undefined(raw);
        }
    }

    /// Every sf/op54/op31/o0 combination of the 3-source group. `op31` = 011 with `sf` = 1 is FEAT_CPA
    /// `MADDPT`/`MSUBPT`, which exists but is not implemented, so it must not become a guest fault.
    #[test]
    fn data_processing_3_source_allocation() {
        for bits in 0u32..128 {
            let (sf, op54, op31, o0) = (bits >> 6, (bits >> 4) & 3, (bits >> 1) & 7, bits & 1);
            let raw = sf << 31 | op54 << 29 | 0x1b00_0000 | op31 << 21 | 2 << 16 | o0 << 15 | 31 << 10 | 1 << 5;
            let got = decode(raw);
            let long_or_high = matches!((op31, o0), (1 | 5, _) | (2 | 6, 0));
            if op54 == 0 && (op31 == 0 || (sf == 1 && long_or_high)) {
                assert!(
                    !matches!(got, Instruction::Undefined { .. } | Instruction::Unimplemented { .. }),
                    "{raw:#010x} decoded as {got:?}"
                );
            } else if op54 == 0 && sf == 1 && op31 == 3 {
                assert!(
                    matches!(got, Instruction::Unimplemented { .. }),
                    "{raw:#010x} decoded as {got:?}"
                );
            } else {
                assert_undefined(raw);
            }
        }
    }

    /// The Advanced SIMD extract class, `0 Q 101110 op2 0 Rm 0 imm4 0 Rn Rd`: only `EXT` is allocated
    /// (`op2` = 00, and `imm4` < 8 when `Q` = 0). Every other word is unallocated.
    #[test]
    fn simd_extract_class_allocation() {
        assert_undefined(0x6e8a_2863); // mutated-binary finding: op2 = 10
        for bits in 0u32..4096 {
            let (q, op2, rm, imm4) = (bits >> 11, (bits >> 9) & 3, (bits >> 4) & 31, bits & 15);
            for (rn, rd) in [(0, 0), (3, 3), (31, 31)] {
                let raw = 0x2e00_0000 | q << 30 | op2 << 22 | rm << 16 | imm4 << 11 | rn << 5 | rd;
                if op2 == 0 && (q == 1 || imm4 < 8) {
                    assert!(
                        matches!(decode(raw), Instruction::SimdExt { .. }),
                        "{raw:#010x} decoded as {:?}",
                        decode(raw)
                    );
                } else {
                    assert_undefined(raw);
                }
            }
        }
    }

    /// Allocated words next to the groups above (assembled with clang) must not turn into SIGILL.
    #[test]
    fn allocated_neighbours_are_not_undefined() {
        for raw in [
            0x9b62_0c20u32, // maddpt x0, x1, x2, x3 (FEAT_CPA)
            0x9b62_8c20,    // msubpt x0, x1, x2, x3 (FEAT_CPA)
            0xc95f_7c20,    // ldtxr x0, [x1] (FEAT_LSUI)
            0xc982_7c83,    // cast x2, x3, [x4] (FEAT_LSUI)
            0x4980_7c82,    // caspt x0, x1, x2, x3, [x4] (FEAT_LSUI)
            0x7401_0040,    // cbgt w0, w1, #8 (FEAT_CMPBR)
            0xf500_8040,    // cbgt x0, #1, #8 (FEAT_CMPBR)
            0x4c40_7020,    // ld1 {v0.16b}, [x1]
            0x4820_7c82,    // casp x0, x1, x2, x3, [x4]
            0xb708_0040,    // tbnz x0, #33, #8
            0x6e0a_2863,    // ext v3.16b, v3.16b, v10.16b, #5
            0x4e8a_2863,    // trn1 v3.4s, v3.4s, v10.4s (bit 29 clear: permute)
            0x4e0a_0063,    // tbl v3.16b, {v3.16b}, v10.16b
            0x6eaa_2c63,    // uqsub v3.4s, v3.4s, v10.4s (bit 21 set: three same)
            0x6e8a_8463,    // sqrdmlah v3.4s, v3.4s, v10.4s (bit 15 set)
            0x6e0c_2543,    // mov v3.s[1], v10.s[1] (bit 10 set: copy)
        ] {
            let got = decode(raw);
            assert!(
                !matches!(got, Instruction::Undefined { .. }),
                "{raw:#010x} decoded as {got:?}"
            );
        }
    }

    /// Every FEAT_FHM encoding (`FMLAL`/`FMLSL`/`FMLAL2`/`FMLSL2`, vector and by element) decodes to its
    /// operation, so `HWCAP_ASIMDFHM` can be advertised: 8 vector forms (Q=0/1) and 64 by-element forms
    /// (8 indices x Q=0/1), each with two register choices.
    #[test]
    fn every_fhm_encoding_decodes_to_its_operation() {
        use crate::cpu::instructions::{SimdFpElementOp, SimdFpOp3};
        let mut checked = 0;
        // Vector three-same: 0 Q U 01110 a sz 1 Rm opcode 1 Rn Rd, sz = 0.
        for q in [0u32, 1] {
            for (opcode, u, a, op) in [
                (0b11101u32, 0u32, 0u32, SimdFpOp3::Fmlal),
                (0b11101, 0, 1, SimdFpOp3::Fmlsl),
                (0b11001, 1, 0, SimdFpOp3::Fmlal2),
                (0b11001, 1, 1, SimdFpOp3::Fmlsl2),
            ] {
                for (rm, rn, rd) in [(0u32, 1u32, 2u32), (31, 30, 29)] {
                    let raw =
                        (q << 30) | (u << 29) | 0x0E20_0400 | (a << 23) | (rm << 16) | (opcode << 11) | (rn << 5) | rd;
                    match decode(raw) {
                        Instruction::SimdFpThreeSame {
                            rd: got_rd,
                            rn: got_rn,
                            rm: got_rm,
                            op: got_op,
                            double,
                            q: got_q,
                        } => assert_eq!(
                            (got_op, double, got_q, got_rd, got_rn, got_rm),
                            (op, false, q == 1, rd as u8, rn as u8, rm as u8),
                            "{raw:#010x}"
                        ),
                        other => panic!("{raw:#010x} decoded as {other:?}"),
                    }
                    checked += 1;
                }
            }
        }
        // By element: 0 Q U 01111 10 L M Rm opcode H 0 Rn Rd (size 10, Rm is V0-V15).
        for q in [0u32, 1] {
            for (opcode, u, op) in [
                (0b0000u32, 0u32, SimdFpElementOp::Fmlal),
                (0b0100, 0, SimdFpElementOp::Fmlsl),
                (0b1000, 1, SimdFpElementOp::Fmlal2),
                (0b1100, 1, SimdFpElementOp::Fmlsl2),
            ] {
                for index in 0..8u32 {
                    let (h, l, m) = ((index >> 2) & 1, (index >> 1) & 1, index & 1);
                    for (rm, rn, rd) in [(0u32, 1u32, 2u32), (15, 30, 31)] {
                        let raw = (q << 30)
                            | (u << 29)
                            | 0x0F00_0000
                            | (0b10 << 22)
                            | (l << 21)
                            | (m << 20)
                            | (rm << 16)
                            | (opcode << 12)
                            | (h << 11)
                            | (rn << 5)
                            | rd;
                        match decode(raw) {
                            Instruction::SimdFpByElement {
                                rd: got_rd,
                                rn: got_rn,
                                rm: got_rm,
                                index: got_index,
                                op: got_op,
                                esize,
                                q: got_q,
                                scalar,
                            } => assert_eq!(
                                (got_op, got_index, esize, got_q, scalar, got_rd, got_rn, got_rm),
                                (op, index as u8, 32, q == 1, false, rd as u8, rn as u8, rm as u8),
                                "{raw:#010x}"
                            ),
                            other => panic!("{raw:#010x} decoded as {other:?}"),
                        }
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 144);
    }
}
