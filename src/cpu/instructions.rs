pub use super::pauth::{PacKey, PacModifier};

/// AArch64 Condition Codes for conditional branching (`B.cond`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Eq = 0x0, // Equal (Z == 1)
    Ne = 0x1, // Not Equal (Z == 0)
    Cs = 0x2, // Carry Set / Unsigned Higher or Same (C == 1)
    Cc = 0x3, // Carry Clear / Unsigned Lower (C == 0)
    Mi = 0x4, // Minus / Negative (N == 1)
    Pl = 0x5, // Plus / Positive or Zero (N == 0)
    Vs = 0x6, // Overflow (V == 1)
    Vc = 0x7, // No Overflow (V == 0)
    Hi = 0x8, // Unsigned Higher (C == 1 && Z == 0)
    Ls = 0x9, // Unsigned Lower or Same (C == 0 || Z == 1)
    Ge = 0xA, // Signed Greater Than or Equal (N == V)
    Lt = 0xB, // Signed Less Than (N != V)
    Gt = 0xC, // Signed Greater Than (Z == 0 && N == V)
    Le = 0xD, // Signed Less Than or Equal (Z == 1 || N != V)
    Al = 0xE, // Always
    Nv = 0xF, // Always (never tested in practice)
}

impl Condition {
    pub fn from_u8(val: u8) -> Self {
        match val & 0xF {
            0x0 => Condition::Eq,
            0x1 => Condition::Ne,
            0x2 => Condition::Cs,
            0x3 => Condition::Cc,
            0x4 => Condition::Mi,
            0x5 => Condition::Pl,
            0x6 => Condition::Vs,
            0x7 => Condition::Vc,
            0x8 => Condition::Hi,
            0x9 => Condition::Ls,
            0xA => Condition::Ge,
            0xB => Condition::Lt,
            0xC => Condition::Gt,
            0xD => Condition::Le,
            0xE => Condition::Al,
            _ => Condition::Nv,
        }
    }
}

/// `"Variant.Op"` as a `&'static str`, with an exhaustive match so a new op cannot go unnamed.
#[cfg(feature = "native-jit")]
macro_rules! keyed_by_op {
    ($variant:literal, $op:expr, $ty:ident: $($name:ident)*) => {
        match $op {
            $($ty::$name => concat!($variant, ".", stringify!($name)),)*
        }
    };
}

/// Decoded AArch64 Instructions supported by the Phase 1 core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instruction {
    /// PC-relative address calculation: `ADR Xd, imm` or `ADRP Xd, imm`
    Adr {
        rd: u8,
        imm: i64,
        is_page: bool, // true if ADRP
    },

    /// `LDR`/`LDRSW` (literal): load from `PC + offset` into `Wt`/`Xt`, or `St`/`Dt`/`Qt` when `simd`.
    LoadLiteral {
        rt: u8,
        offset: i64,
        size_bytes: u8, // 4, 8 or 16
        is_signed: bool,
        simd: bool,
    },

    /// Add / Subtract (Immediate): `ADD/SUB{S} Xd|Wd, Xn|Wn|SP, #imm{, LSL #12}`
    AddSubImm {
        rd: u8,
        rn: u8,
        imm: u64,
        is_sub: bool,
        set_flags: bool,
        is_64: bool,
    },

    /// Add / Subtract (Shifted or Extended Register): `ADD/SUB{S} Xd, Xn, Xm{, shift/extend}`
    AddSubReg {
        rd: u8,
        rn: u8,
        rm: u8,
        shift_type: ShiftType,
        shift_amount: u8,
        is_extended: bool,
        extend_option: u8,
        is_sub: bool,
        set_flags: bool,
        is_64: bool,
    },

    /// Logical (Shifted Register): `AND/BIC/ORR/ORN/EOR/EON/ANDS/BICS Xd, Xn, Xm{, shift #imm}`
    LogicalReg {
        rd: u8,
        rn: u8,
        rm: u8,
        shift_type: ShiftType,
        shift_amount: u8,
        invert_rm: bool,
        op: LogicalOp,
        set_flags: bool,
        is_64: bool,
    },

    /// Logical (Immediate): `AND/ORR/EOR/ANDS Xd, Xn, #bitmask_imm`
    LogicalImm {
        rd: u8,
        rn: u8,
        imm: u64,
        op: LogicalOp,
        set_flags: bool,
        is_64: bool,
    },

    /// Bitfield Move: `SBFM/BFM/UBFM Xd, Xn, #immr, #imms` (includes `LSL/LSR/ASR/UXTB/UXTH/SXTW/UBFX/BFI`)
    Bitfield {
        rd: u8,
        rn: u8,
        immr: u8,
        imms: u8,
        opc: u8,
        is_64: bool,
    },

    /// Extract Register: `EXTR/ROR Xd, Xn, Xm, #lsb`
    Extract {
        rd: u8,
        rn: u8,
        rm: u8,
        lsb: u8,
        is_64: bool,
    },

    /// Conditional Select: `CSEL/CSINC/CSINV/CSNEG Xd, Xn, Xm, cond`
    CondSelect {
        rd: u8,
        rn: u8,
        rm: u8,
        cond: Condition,
        op: u8, // 0=CSEL, 1=CSINC, 2=CSINV, 3=CSNEG
        is_64: bool,
    },

    /// Conditional Compare: `CCMP/CCMN Xn, Xm|#imm, #nzcv, cond`
    CondCompare {
        rn: u8,
        rm_or_imm: u8,
        nzcv: u8,
        cond: Condition,
        is_imm: bool,
        is_sub: bool,
        is_64: bool,
    },

    /// Test Bit and Branch: `TBZ/TBNZ Rt, #bit, label`
    TestBranch {
        rt: u8,
        bit: u8,
        offset: i64,
        is_tbnz: bool,
    },

    /// Single Load / Store (Register Offset): `LDR/STR Rt, [Xn, Xm, LSL/SXTW #shift]`
    LoadStoreReg {
        rt: u8,
        rn: u8,
        rm: u8,
        option: u8,
        shift: u8,
        size_bytes: u8,
        is_load: bool,
        is_signed: bool,
        is_64_target: bool,
    },

    /// Move Wide: `MOVZ/MOVN/MOVK Xd, #imm{, LSL #shift}`
    MoveWide {
        rd: u8,
        imm: u16,
        shift: u8,
        op: MoveWideOp,
        is_64: bool,
    },

    /// Unconditional Branch (Immediate): `B label` or `BL label`
    BranchImm {
        offset: i64,
        link: bool, // true if BL (saves return address in X30)
    },

    /// Conditional Branch: `B.cond label`
    BranchCond { offset: i64, cond: Condition },

    /// Branch to Register: `BR/BLR/RET Xn`
    BranchReg { rn: u8, op: BranchRegOp },

    /// Authenticated branch to register: `BRAA/BRAB/BLRAA/BLRAB Xn, Xm|SP`, the `*Z` forms
    /// (modifier 0) and `RETAA/RETAB` (`rn` = 30, modifier SP).
    BranchRegAuth {
        rn: u8,
        op: BranchRegOp,
        key: PacKey,
        modifier: PacModifier,
    },

    /// Pointer authentication on `rd`: `PAC*`/`AUT*`/`XPAC*`, including the HINT forms
    /// (`PACIASP`, `AUTIA1716`, `XPACLRI`, ...). `key` is IA/DA for `XPACI`/`XPACD`.
    Pauth {
        rd: u8,
        op: PauthOp,
        key: PacKey,
        modifier: PacModifier,
    },

    /// `PACGA Xd, Xn, Xm|SP`
    Pacga { rd: u8, rn: u8, rm: u8 },

    /// `LDRAA/LDRAB Xt, [Xn|SP, #simm]{!}`: authenticates `Xn` with the DA/DB key and modifier 0.
    LoadAuth {
        rt: u8,
        rn: u8,
        offset: i64,
        key: PacKey,
        writeback: bool,
    },

    /// Compare and Branch: `CBZ/CBNZ Xn|Wn, label`
    CompareBranch {
        rt: u8,
        offset: i64,
        is_cbnz: bool,
        is_64: bool,
    },

    /// Single Load / Store (Immediate / Unscaled / Pre/Post Index): `LDR/STR Rt, [Xn, #offset]`
    LoadStoreImm {
        rt: u8,
        rn: u8,
        offset: i64,
        size_bytes: u8, // 1 (byte), 2 (half), 4 (word), 8 (double)
        is_load: bool,
        is_signed: bool,
        is_64_target: bool,
        writeback: bool,
        post_index: bool,
    },

    /// Load / Store Pair: `LDP/STP Rt1, Rt2, [Xn, #offset]`
    LoadStorePair {
        rt1: u8,
        rt2: u8,
        rn: u8,
        offset: i64,
        is_load: bool,
        is_64: bool,
        /// `LDPSW`: two 32-bit loads, each sign-extended into a 64-bit register (`is_64` is false).
        signed_word: bool,
        writeback: bool,
        post_index: bool,
    },

    /// System Call / Supervisor Call: `SVC #imm16`
    Svc { imm: u16 },

    /// System Register Read / Write: `MRS/MSR`
    SystemReg { rt: u8, sysreg: u16, is_read: bool },

    /// No Operation / Hint
    Nop,

    /// Floating-Point 2-Source Arithmetic: `FADD/FSUB/FMUL/FDIV Dd/Sd/Hd, Dn/Sn/Hn, Dm/Sm/Hm`
    /// (`esize` is 16, 32, or 64).
    FpData2 {
        rd: u8,
        rn: u8,
        rm: u8,
        op: FpOp2,
        esize: u8,
    },

    /// Floating-Point 1-Source: `FMOV`/`FABS`/`FNEG`/`FSQRT Hd/Dd/Sd, Hn/Dn/Sn` (op 0..3) and
    /// `FCVT` (op = bits 17..15: 4 to single, 5 to double, 7 to half; `esize` is source width 16/32/64).
    FpData1 { rd: u8, rn: u8, op: u8, esize: u8 },

    /// Floating-Point 3-Source: `FMADD` (o1 0, o0 0), `FMSUB` (0, 1), `FNMADD` (1, 0), `FNMSUB` (1, 1),
    /// fused (one rounding): `Dd = (o1 ? -Da : Da) + (o0 ? -Dn : Dn) * Dm` (`esize` is 16, 32, or 64).
    FpData3 {
        rd: u8,
        rn: u8,
        rm: u8,
        ra: u8,
        o1: bool,
        o0: bool,
        esize: u8,
    },

    /// Floating-Point round to integral: `FRINT{N,P,M,Z,A,X,I}` (op = bits 17..15 of the encoding)
    FpRound { rd: u8, rn: u8, op: u8, is_double: bool },

    /// Float <-> integer register conversion: `FCVT{N,P,M,Z,A}{S,U}` (to integer), `SCVTF`, `UCVTF`.
    /// `opcode` is bits 18..16 (0 S, 1 U, 2 SCVTF, 3 UCVTF, 4 FCVTAS, 5 FCVTAU), `rmode` bits 20..19.
    FpIntConv {
        rd: u8,
        rn: u8,
        opcode: u8,
        rmode: u8,
        is_64: bool,
        is_double: bool,
    },

    /// Float <-> fixed-point general register conversion: `FCVTZS`/`FCVTZU` (opcode 0/1, to integer) and
    /// `SCVTF`/`UCVTF` (opcode 2/3, to float), scaled by 2^`fbits`.
    FpFixedConv {
        rd: u8,
        rn: u8,
        opcode: u8,
        fbits: u8,
        is_64: bool,
        is_double: bool,
    },

    /// `FJCVTZS Wd, Dn` (FEAT_JSCVT): double to signed 32-bit integer as JavaScript `ToInt32` does it (truncate
    /// toward zero, wrap modulo 2^32). Writes `NZCV` = `0 Z 0 0`: Z is set only when the conversion was exact.
    Fjcvtzs { rd: u8, rn: u8 },

    /// Floating-Point Conditional Select: `FCSEL Dd/Sd/Hd, Dn/Sn/Hn, Dm/Sm/Hm, cond` (`esize` is 16, 32, or 64)
    FpCondSelect {
        rd: u8,
        rn: u8,
        rm: u8,
        cond: Condition,
        esize: u8,
    },

    /// Floating-Point Compare: `FCMP Dn/Sn/Hn, Dm/Sm/Hm` or `FCMP Dn/Sn/Hn, #0.0` (`esize` is 16, 32, or 64)
    FpCompare {
        rn: u8,
        rm: u8,
        is_zero: bool,
        esize: u8,
        /// `FCMPE`: a quiet NaN also raises `FPSR.IOC`.
        signalling: bool,
    },

    /// Floating-Point / GP Register Transfer: `FMOV Dd, Xn`, `FMOV Xd, Dn`, etc.
    FpMovGen { rd: u8, rn: u8, to_fp: bool, is_64: bool },

    /// `FMOV Xd, Vn.D[1]` (`to_fp` false) and `FMOV Vd.D[1], Xn` (`to_fp` true): move the top 64 bits of a vector
    /// register; the write form keeps the low 64 bits of `Vd`.
    FpMovTopHalf { rd: u8, rn: u8, to_fp: bool },

    /// `FMOV Hd, Wn/Xn` and `FMOV Wd/Xd, Hn` (FEAT_FP16): the low 16 bits move as a bit pattern; the rest of the
    /// destination is zero.
    FpMovGenHalf { rd: u8, rn: u8, to_fp: bool, is_64: bool },

    /// `BFCVT Hd, Sn` (FEAT_BF16): a single rounded to BFloat16 under FPCR, the rest of `Vd` zeroed.
    Bfcvt { rd: u8, rn: u8 },
    /// `BFCVTN Vd.4H, Vn.4S` / `BFCVTN2 Vd.8H, Vn.4S` (`q`): four singles rounded to BFloat16 into the lower half
    /// (upper zeroed) or the upper half (lower kept) of `Vd`.
    Bfcvtn { rd: u8, rn: u8, q: bool },
    /// `BFMLALB`/`BFMLALT Vd.4S, Vn.8H, Vm.8H` (or `Vm.H[index]`): the even (`top` false) or odd BFloat16 lanes,
    /// widened to single, multiplied and fused into the four single accumulators under FPCR.
    Bfmlal {
        rd: u8,
        rn: u8,
        rm: u8,
        top: bool,
        index: Option<u8>,
    },

    /// `BFDOT Vd.2S/4S, Vn.4H/8H, Vm.4H/8H` (or `Vm.2H[index]`, one pair of `Vm` for every lane): each single
    /// accumulator plus the dot product of a BFloat16 pair, with Arm's `BFDotAdd` rounding.
    Bfdot {
        rd: u8,
        rn: u8,
        rm: u8,
        q: bool,
        index: Option<u8>,
    },

    /// `BFMMLA Vd.4S, Vn.8H, Vm.8H`: the 2x2 single matrix in `Vd` plus the 2x4 BFloat16 matrix in `Vn` times the
    /// transpose of the one in `Vm`, each element two `BFDotAdd` steps.
    Bfmmla { rd: u8, rn: u8, rm: u8 },

    /// `SMMLA`/`UMMLA`/`USMMLA Vd.4S, Vn.16B, Vm.16B` (FEAT_I8MM): the 2x2 32-bit matrix in `Vd` plus the 2x8 byte
    /// matrix in `Vn` times the transpose of the one in `Vm`, wrapping; the flags say which bytes are signed.
    SimdMmla {
        rd: u8,
        rn: u8,
        rm: u8,
        n_signed: bool,
        m_signed: bool,
    },

    /// `FRINT{N,P,M,Z,A,X,I} Hd, Hn` (FEAT_FP16); `op` is bits 17..15 of the encoding as for `FpRound`.
    FpRoundHalf { rd: u8, rn: u8, op: u8 },

    /// Half-precision <-> integer register conversion: `FCVT{N,P,M,Z,A}{S,U} Wd/Xd, Hn`, `SCVTF`/`UCVTF Hd, Wn/Xn`.
    /// `opcode` and `rmode` as for `FpIntConv`.
    FpIntConvHalf {
        rd: u8,
        rn: u8,
        opcode: u8,
        rmode: u8,
        is_64: bool,
    },

    /// Half-precision <-> fixed-point register conversion: `FCVTZS`/`FCVTZU Wd/Xd, Hn, #fbits` and
    /// `SCVTF`/`UCVTF Hd, Wn/Xn, #fbits`; `opcode` and `fbits` as for `FpFixedConv`.
    FpFixedConvHalf {
        rd: u8,
        rn: u8,
        opcode: u8,
        fbits: u8,
        is_64: bool,
    },

    /// Floating-Point Single Load / Store (Immediate unsigned offset): `LDR/STR St/Dt, [Xn, #offset]`
    FpLoadStoreImm {
        rt: u8,
        rn: u8,
        offset: i64,
        is_load: bool,
        is_double: bool,
    },

    /// Integer Multiply-Add / Multiply-Subtract (`MADD`, `MSUB`, `MUL`): `Rd = Ra +/- Rn * Rm`
    MultiplyAddSub {
        rd: u8,
        rn: u8,
        rm: u8,
        ra: u8,
        is_sub: bool,
        is_64: bool,
    },

    /// Integer Divide (`UDIV` / `SDIV`)
    Divide {
        rd: u8,
        rn: u8,
        rm: u8,
        is_signed: bool,
        is_64: bool,
    },

    /// Variable Shift (`LSLV`, `LSRV`, `ASRV`, `RORV`)
    ShiftReg {
        rd: u8,
        rn: u8,
        rm: u8,
        shift_type: ShiftType,
        is_64: bool,
    },

    /// 128-bit NEON Vector Load / Store (`LDR Qt, [Xn, #offset]` / `STR Qt, [Xn, #offset]`)
    SimdLoadStoreQ { rt: u8, rn: u8, offset: i64, is_load: bool },

    /// Two double-precision lanes; never interpreted as four single-precision values.
    SimdVec2D { rd: u8, rn: u8, rm: u8, op: FpOp2 },

    /// 128-bit NEON vector arithmetic on four single-precision lanes.
    SimdVec4S { rd: u8, rn: u8, rm: u8, op: FpOp2 },

    /// FEAT_LRCPC `LDAPR` (offset 0) and FEAT_LRCPC2 `LDAPUR*` / `STLUR*`: a plain load/store at `[Xn, #offset]`
    /// that, like `LDAR`/`STLR`, may be misaligned but faults (SIGBUS) if it crosses a 16-byte block.
    LoadStoreRcpc {
        rt: u8,
        rn: u8,
        offset: i64,
        size_bytes: u8,
        is_load: bool,
        is_signed: bool,
        is_64_target: bool,
    },

    /// Exclusive & Acquire/Release Load / Store (`LDXR`, `LDAXR`, `LDAR`, `STXR`, `STLXR`, `STLR`)
    LoadStoreExclusive {
        rt: u8,
        rn: u8,
        rs: u8,
        size_bytes: u8,
        is_load: bool,
        is_exclusive: bool,
    },

    /// Exclusive pair load / store (`LDXP`, `LDAXP`, `STXP`, `STLXP`; W or X pairs). `Rt` is the lower address.
    LoadStoreExclusivePair {
        rt: u8,
        rt2: u8,
        rn: u8,
        rs: u8,
        is_64: bool,
        is_load: bool,
    },

    /// FEAT_LSE `LD<op>[A][L]` / `ST<op>` / `SWP[A][L]` (B/H/W/X): atomically `[Xn] = op([Xn], Rs)`, old value to Rt
    /// (zero-extended; Rt = ZR discards it). Acquire/release bits do not matter on this single-core emulator.
    AtomicRmw {
        rs: u8,
        rt: u8,
        rn: u8,
        size_bytes: u8,
        op: AtomicOp,
    },

    /// FEAT_LSE `CAS[A][L][B|H]`: if `[Xn] == Rs` store Rt; Rs always receives the old value.
    Cas { rs: u8, rt: u8, rn: u8, size_bytes: u8 },

    /// FEAT_LSE `CASP[A][L]`: compare-and-swap of the even/odd register pair Rs,Rs+1 with Rt,Rt+1 (W or X pairs).
    Casp { rs: u8, rt: u8, rn: u8, is_64: bool },

    /// SIMD&FP Load / Store Pair: `LDP/STP St/Dt/Qt, St2/Dt2/Qt2, [Xn, #offset]` (also `LDNP/STNP`)
    SimdLoadStorePair {
        rt1: u8,
        rt2: u8,
        rn: u8,
        offset: i64,
        size_bytes: u8, // 4, 8 or 16
        is_load: bool,
        writeback: bool,
        post_index: bool,
    },

    /// `DC ZVA, Xt`: zero the `DCZID_EL0`-sized block containing `Xt`
    DcZva { rt: u8 },

    /// Data-Processing (1-Source): `RBIT`, `REV16`, `REV32`, `REV`, `CLZ`, `CLS`
    DataProc1 {
        rd: u8,
        rn: u8,
        op: DataProc1Op,
        is_64: bool,
    },

    /// Data-Processing (2-source) CRC: `CRC32B/H/W/X` and `CRC32CB/CH/CW/CX Wd, Wn, Wm|Xm`.
    /// `size` is log2 of the data bytes (0..=3); no input or output inversion is applied.
    Crc32 {
        rd: u8,
        rn: u8,
        rm: u8,
        size: u8,
        castagnoli: bool,
    },

    /// Multiply High: `UMULH` / `SMULH Xd, Xn, Xm` (upper 64 bits of the 128-bit product)
    MultiplyHigh { rd: u8, rn: u8, rm: u8, is_signed: bool },

    /// Multiply Long: `UMADDL`/`SMADDL`/`UMSUBL`/`SMSUBL Xd, Wn, Wm, Xa`
    MultiplyLong {
        rd: u8,
        rn: u8,
        rm: u8,
        ra: u8,
        is_signed: bool,
        is_sub: bool,
    },

    /// SIMD&FP Load / Store (Unscaled, Pre/Post-Index): `LDUR/STUR Bt/Ht/St/Dt/Qt, [Xn, #imm9]`
    SimdLoadStore {
        rt: u8,
        rn: u8,
        offset: i64,
        size_bytes: u8, // 1, 2, 4, 8 or 16
        is_load: bool,
        writeback: bool,
        post_index: bool,
    },

    /// SIMD&FP Load / Store (Register Offset): `LDR/STR Bt..Qt, [Xn, Xm, LSL/UXTW/SXTW/SXTX #shift]`
    SimdLoadStoreReg {
        rt: u8,
        rn: u8,
        rm: u8,
        option: u8,
        shift: u8,
        size_bytes: u8,
        is_load: bool,
    },

    /// `LD1`/`ST1` (multiple structures, 1 to 4 consecutive registers), optionally post-indexed
    SimdLoadStoreMulti {
        rt: u8,
        rn: u8,
        /// Post-index register; 31 means "advance by the bytes transferred".
        rm: u8,
        regs: u8,
        q: bool,
        is_load: bool,
        post_index: bool,
    },

    /// `LD2`-`LD4`/`ST2`-`ST4` (multiple structures): `selem` registers, `esize`-bit elements interleaved
    /// in memory, optionally post-indexed
    SimdLoadStoreStruct {
        rt: u8,
        rn: u8,
        /// Post-index register; 31 means "advance by the bytes transferred".
        rm: u8,
        selem: u8,
        esize: u8,
        q: bool,
        is_load: bool,
        post_index: bool,
    },

    /// AdvSIMD vector x indexed element, integer: `MUL`/`MLA`/`MLS`/`SQDMULH`/`SQRDMULH`, the long multiplies
    /// (`S/UMULL`, `SQDMULL`, ...) and `SDOT`/`UDOT`. `esize` is the element size (for `Dot`, 32). `index` selects the
    /// element of `Vm`; for the vector (non-indexed) `SDOT`/`UDOT` it is `0xFF`. `scalar` is the scalar form (lane 0 only).
    SimdByElement {
        rd: u8,
        rn: u8,
        rm: u8,
        index: u8,
        op: SimdElemOp,
        esize: u8,
        q: bool,
        scalar: bool,
    },

    /// AdvSIMD scalar two-register miscellaneous (`SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU Sd/Dd, Sn/Dn`): lane 0 only,
    /// the rest of `Vd` is zeroed
    SimdScalarTwoMisc { rd: u8, rn: u8, op: SimdOp2, esize: u8 },

    /// AdvSIMD shift-by-immediate float <-> fixed-point conversion, vector form: `SCVTF`/`UCVTF Vd.<T>, Vn.<T>, #fbits`
    /// (`op` Scvtf/Ucvtf: lanes are fixed-point integers divided by 2^`fbits`) and `FCVTZS`/`FCVTZU` (`op` Fcvtzs/Fcvtzu:
    /// lanes are floats multiplied by 2^`fbits`, truncated toward zero with saturation). `esize` is 32 or 64.
    SimdFixedConv {
        rd: u8,
        rn: u8,
        op: SimdOp2,
        esize: u8,
        fbits: u8,
        q: bool,
    },

    /// AdvSIMD scalar shift-by-immediate float <-> fixed-point conversion: `SCVTF`/`UCVTF Sd/Dd, Sn/Dn, #fbits` and
    /// `FCVTZS`/`FCVTZU Sd/Dd, Sn/Dn, #fbits`, one lane of `esize` (32 or 64) bits, the rest of Vd zeroed. The arithmetic
    /// is that of `SimdFixedConv`.
    ScalarFixedConv {
        rd: u8,
        rn: u8,
        op: SimdOp2,
        esize: u8,
        fbits: u8,
    },

    /// AdvSIMD scalar three same `FABD Sd/Dd/Hd, Sn/Dn/Hn, Sm/Dm/Hm`: `|n - m|` (NaN propagates), upper bits zeroed
    FpAbd { rd: u8, rn: u8, rm: u8, esize: u8 },

    /// AdvSIMD scalar three same `FMULX Sd/Dd, Sn/Dn, Sm/Dm`. `0 × ∞` is ±2.0 rather than a NaN.
    /// Lane 0 is written and the rest of `Vd` is zeroed.
    FpMulx { rd: u8, rn: u8, rm: u8, is_double: bool },

    /// Scalar `FRECPS` / `FRSQRTS Sd/Dd/Hd, Sn/Dn/Hn, Sm/Dm/Hm` (AdvSIMD scalar three same). Lane 0 is written, the rest zeroed.
    FpScalarThreeSame {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdFpOp3,
        esize: u8,
    },

    /// Scalar `FRECPE` / `FRSQRTE Sd/Dd/Hd, Sn/Dn/Hn` (AdvSIMD scalar two-register misc) and the scalar
    /// `FRINT32Z/32X/64Z/64X` (FP data processing, one source). Lane 0 is written, the rest zeroed.
    FpScalarTwoMisc { rd: u8, rn: u8, op: SimdFpOp2, esize: u8 },

    /// `DUP Vd.<T>, Wn/Xn`
    SimdDupGeneral {
        rd: u8,
        rn: u8,
        esize: u8, // element bits
        q: bool,
    },

    /// `UMOV Wd/Xd, Vn.<T>[index]` (`MOV` alias for 32/64-bit lanes)
    SimdMovToGeneral { rd: u8, rn: u8, esize: u8, index: u8 },

    /// `SMOV Wd/Xd, Vn.<T>[index]`: sign-extended lane to a 32-bit (`x` false) or 64-bit register
    SimdSmov {
        rd: u8,
        rn: u8,
        esize: u8,
        index: u8,
        x: bool,
    },

    /// `ADDHN{2}`/`SUBHN{2}`/`RADDHN{2}`/`RSUBHN{2}`: `esize` is the narrow (result) lane size; `q` writes the high half
    SimdNarrow {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdNarrowOp,
        esize: u8,
        q: bool,
    },

    /// `SQDMULL{2}`/`SQDMLAL{2}`/`SQDMLSL{2}`: `esize` is the source lane size (16 or 32). `scalar`: the
    /// `Sd, Hn, Hm` / `Dd, Sn, Sm` form, one widened lane with the rest of `Vd` zeroed.
    SimdSatLong {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdSatLongOp,
        esize: u8,
        q: bool,
        scalar: bool,
    },

    /// AdvSIMD three registers of different type: widening multiply (`S/UMULL`, `S/UMLAL`, `S/UMLSL`
    /// and their `2` forms). `esize` is the source lane size; `q` selects the high source half.
    SimdLong {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdLongOp,
        signed: bool,
        esize: u8,
        q: bool,
    },

    /// `PMULL` / `PMULL2`: polynomial (carry-less) multiply long. `wide` selects the 64-bit form
    /// (`Vd.1Q` from `Vn.1D`, `Vm.1D`), otherwise 8-bit lanes widen to 16 bits (`Vd.8H` from `Vn.8B`).
    /// `q` selects the high source half.
    Pmull {
        rd: u8,
        rn: u8,
        rm: u8,
        wide: bool,
        q: bool,
    },

    /// FEAT_SHA3 bitwise operations; `ra` is used only by EOR3/BCAX.
    Sha3 { rd: u8, rn: u8, rm: u8, ra: u8, op: Sha3Op },

    /// SVE auto-vectorisation subset (fixed 128-bit VL).
    Sve(super::sve::SveOp),

    /// FEAT_AES, FEAT_SHA1, FEAT_SHA2 and FEAT_SHA512 vector instructions; `rm` is used only by the three-register forms.
    Crypto { rd: u8, rn: u8, rm: u8, op: CryptoOp },

    /// FEAT_SM3 and FEAT_SM4 vector instructions; `ra` is used only by SM3SS1 and `rm` not by SM4E.
    Sm3 { rd: u8, rn: u8, rm: u8, ra: u8, op: Sm3Op },

    /// AdvSIMD three registers of the same type (integer and bitwise)
    SimdThreeSame {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdOp3,
        esize: u8,
        q: bool,
    },

    /// AdvSIMD scalar three same (`SQADD`, `SQDMULH`, `SRSHL`, ...): lane 0 only, the rest of `Vd` zeroed.
    SimdScalarThreeSame {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdOp3,
        esize: u8,
    },

    /// AdvSIMD two-register miscellaneous (compare against zero, `CNT`, `NOT`, `ABS`, `NEG`)
    /// AdvSIMD across lanes: reduces every lane of `Vn` into scalar `Vd`.
    /// `FMAXV`/`FMINV`/`FMAXNMV`/`FMINNMV` (`Sd, Vn.4S`; `op` is the lane op: Fmax/Fmin/Fmaxnm/Fminnm) and the
    /// scalar pairwise `FMAXP`/`FMINP`/`FMAXNMP`/`FMINNMP` (`Sd, Vn.2S` / `Dd, Vn.2D`), which reduce two lanes.
    SimdFpReduce {
        rd: u8,
        rn: u8,
        op: SimdFpOp3,
        /// element size in bits: 16 (half), 32 or 64
        esize: u8,
        /// number of lanes reduced (2, 4 or 8)
        lanes: u8,
    },
    /// FEAT_FP16 three-same on `.4H`/`.8H`: arithmetic, `FMLA`/`FMLS`, compares, `FRECPS`/`FRSQRTS`, min/max and pairwise.
    SimdFpThreeSameHalf {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdFpOp3,
        q: bool,
    },
    /// Scalar half-precision `FMAX/FMIN/FMAXNM/FMINNM Hd, Hn, Hm`.
    FpHalfMinMax { rd: u8, rn: u8, rm: u8, op: FpOp2 },
    /// FEAT_FP16 two-register misc on `.4H`/`.8H` with a floating-point result: `FABS`/`FNEG` (sign bit only, no
    /// flags), `FRINT*`, `FSQRT`, `FRECPE`, `FRSQRTE` and the compares with zero.
    SimdFpTwoMiscHalf { rd: u8, rn: u8, op: SimdFpOp2, q: bool },
    SimdAcross {
        rd: u8,
        rn: u8,
        op: SimdAcrossOp,
        esize: u8,
        q: bool,
    },

    /// `FCADD`: complex add of pairs. `rot90` is rotation `#90` (else `#270`). `esize` is 32 or 64.
    /// `FCMLA Vd.<T>, Vn.<T>, Vm.<T>, #rot` (FEAT_FCMA) on .4H/.8H/.2S/.4S/.2D, or by element (`index`: the
    /// complex pair of `Vm` used for every pair). `rot` is 0..=3 for 0, 90, 180 and 270 degrees.
    Fcmla {
        rd: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        q: bool,
        rot: u8,
        index: Option<u8>,
    },
    Fcadd {
        rd: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        q: bool,
        rot90: bool,
    },

    /// FP vector three-same (`FADD`, `FMLA`, `FCMEQ`, ...): `double` selects 64-bit lanes, else 32-bit.
    SimdFpThreeSame {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdFpOp3,
        double: bool,
        q: bool,
    },

    /// FP vector two-register misc (`FABS`, `FCMGT #0.0`, `FCVTN`, `FCVTXN`, ...): `double` as above.
    /// `scalar` is `FCVTXN Sd, Dn`: one single in lane 0, the rest of `Vd` zero.
    SimdFpTwoMisc {
        rd: u8,
        rn: u8,
        op: SimdFpOp2,
        double: bool,
        q: bool,
        scalar: bool,
    },

    SimdTwoMisc {
        rd: u8,
        rn: u8,
        op: SimdOp2,
        esize: u8,
        q: bool,
    },

    /// AdvSIMD shift by immediate: `SSHR`, `USHR`, `SHL`, `SHRN`/`SHRN2`.
    /// `esize` is the element size of the result (for `SHRN`, half the source element).
    SimdShiftImm {
        rd: u8,
        rn: u8,
        op: SimdShiftOp,
        esize: u8,
        shift: u8,
        q: bool,
    },

    /// `BRK #imm16`: software breakpoint; stops the guest with a clear message.
    Brk { imm: u16 },

    /// AdvSIMD shift by immediate beyond `SshrUshrShlShrn`: accumulate, rounding, saturating and insert forms
    /// plus the saturating/rounding narrowing shifts. `esize` is the result lane size; `scalar` writes lane 0
    /// of a scalar register (the rest of Vd is zeroed).
    SimdShiftExt {
        rd: u8,
        rn: u8,
        op: SimdShiftExtOp,
        esize: u8,
        shift: u8,
        q: bool,
        scalar: bool,
    },

    /// `SADDLP`/`UADDLP`/`SADALP`/`UADALP`: add adjacent lane pairs into double-width lanes
    /// (`acc`: accumulate into `Vd`). `esize` is the source lane size.
    SimdPairwiseLong {
        rd: u8,
        rn: u8,
        signed: bool,
        acc: bool,
        esize: u8,
        q: bool,
    },

    /// `SQXTN`/`UQXTN`/`SQXTUN` (+2, and scalar): saturating narrow, `esize` is the result lane size.
    SimdQNarrow {
        rd: u8,
        rn: u8,
        op: SimdShiftExtOp,
        esize: u8,
        q: bool,
        scalar: bool,
    },

    /// AdvSIMD modified immediate: `MOVI`/`MVNI`/`FMOV` (vector) and `ORR`/`BIC` (vector, immediate).
    /// `imm` is the expanded 64-bit pattern (already inverted for `MVNI`), repeated in both halves when `q`.
    SimdModImm { rd: u8, imm: u64, op: SimdImmOp, q: bool },

    /// `DUP Bd/Hd/Sd/Dd, Vn.<Ts>[index]` (scalar; `MOV Sd, Vn.S[i]` alias): lane `index` into lane 0, rest zero
    SimdDupScalar { rd: u8, rn: u8, esize: u8, index: u8 },

    /// `DUP Vd.<T>, Vn.<Ts>[index]`
    SimdDupElement {
        rd: u8,
        rn: u8,
        esize: u8,
        index: u8,
        q: bool,
    },

    /// `INS Vd.<Ts>[index], Rn` (`MOV` alias)
    SimdInsGeneral { rd: u8, rn: u8, esize: u8, index: u8 },

    /// `INS Vd.<Ts>[dst], Vn.<Ts>[src]` (`MOV` alias)
    SimdInsElement {
        rd: u8,
        rn: u8,
        esize: u8,
        dst_index: u8,
        src_index: u8,
    },

    /// `LD1`-`LD4`/`ST1`-`ST4` single structure (one lane of `nregs` consecutive registers) and `LD1R`-`LD4R`
    /// (load one element into every lane of each register)
    SimdLoadStoreSingle {
        rt: u8,
        rn: u8,
        /// Post-index register; 31 means "advance by the element size".
        rm: u8,
        esize: u8,
        index: u8,
        replicate: bool,
        q: bool,
        is_load: bool,
        post_index: bool,
        /// Number of registers in the structure, 1 to 4. The immediate post-index is `nregs * esize / 8`.
        nregs: u8,
    },

    /// `UZP1/UZP2/TRN1/TRN2/ZIP1/ZIP2`
    SimdPermute {
        rd: u8,
        rn: u8,
        rm: u8,
        op: SimdPermuteOp,
        esize: u8,
        q: bool,
    },

    /// `FMUL/FMLA/FMLS/FMULX Vd.<T>, Vn.<T>, Vm.<Ts>[index]` with 16-, 32- or 64-bit lanes (`esize`), and
    /// `FMLAL/FMLSL(2) Vd.<2S|4S>, Vn.<2H|4H>, Vm.H[index]` (FEAT_FHM, `esize` 32: the accumulator lanes)
    SimdFpByElement {
        rd: u8,
        rn: u8,
        rm: u8,
        index: u8,
        op: SimdFpElementOp,
        esize: u8,
        q: bool,
        /// scalar form `FMUL Hd/Sd/Dd, Hn/Sn/Dn, Vm.<Ts>[index]` (also FMLA/FMLS/FMULX): only lane 0 is written
        scalar: bool,
    },

    /// `FCCMP/FCCMPE Hn/Sn/Dn, Hm/Sm/Dm, #nzcv, cond`: compare when `cond` holds, else set the flags to `nzcv`
    FpCondCompare {
        rn: u8,
        rm: u8,
        nzcv: u8,
        cond: Condition,
        esize: u8,
        /// `FCCMPE`: a quiet NaN also raises `FPSR.IOC`.
        signalling: bool,
    },

    /// `ADC/ADCS/SBC/SBCS Rd, Rn, Rm`
    AddSubCarry {
        rd: u8,
        rn: u8,
        rm: u8,
        is_sub: bool,
        set_flags: bool,
        is_64: bool,
    },

    /// `EXT Vd.<T>, Vn.<T>, Vm.<T>, #index`: bytes `index..` of `Vm:Vn`
    SimdExt { rd: u8, rn: u8, rm: u8, index: u8, q: bool },

    /// `TBL`/`TBX Vd.<T>, {Vn.16B ..}, Vm.<T>`: byte table lookup over `regs` (1..=4) consecutive registers.
    /// Out-of-range indices give 0 (`TBL`) or leave the destination byte unchanged (`TBX`).
    SimdTbl {
        rd: u8,
        rn: u8,
        rm: u8,
        regs: u8,
        is_tbx: bool,
        q: bool,
    },

    /// Unimplemented or Unknown instruction (preserves raw 32-bit opcode for debugging)
    Unimplemented { raw: u32 },
    /// A word in an allocated class whose fields make it architecturally UNDEFINED (for example a
    /// reserved shift type or a W-form shift of 32 or more). Raised as `SIGILL` like `UDF`.
    Undefined { raw: u32 },
    /// `CLREX`: clears the local exclusive monitor.
    Clrex,
    /// `CFINV`: inverts `PSTATE.C`.
    Cfinv,
    /// `XAFLAG`: converts external floating-point condition flags in `{Z,C,V}` to Arm `PSTATE.{N,Z,C,V}`.
    Xaflag,
    /// `AXFLAG`: converts Arm `PSTATE.{N,Z,C,V}` to external floating-point condition flags in `{N,Z,C,V}`.
    Axflag,
    /// `SETF8` / `SETF16`: sets N, Z, V flags from the low 8 or 16 bits of `Wn`, leaving C unchanged.
    Setf { rn: u8, is_16: bool },
    /// `RMIF`: rotates `Xn` right by `shift` and inserts bits `[3:0]` into `PSTATE.{N,Z,C,V}` per `mask`.
    Rmif { rn: u8, shift: u8, mask: u8 },
}

#[cfg(feature = "native-jit")]
impl Instruction {
    /// Static variant name without allocation, used for Tier-4 fallback histograms.
    pub fn variant_name(&self) -> &'static str {
        match self {
            Instruction::Adr { .. } => "Adr",
            Instruction::LoadLiteral { .. } => "LoadLiteral",
            Instruction::AddSubImm { .. } => "AddSubImm",
            Instruction::AddSubReg { .. } => "AddSubReg",
            Instruction::LogicalReg { .. } => "LogicalReg",
            Instruction::LogicalImm { .. } => "LogicalImm",
            Instruction::Bitfield { .. } => "Bitfield",
            Instruction::Extract { .. } => "Extract",
            Instruction::CondSelect { .. } => "CondSelect",
            Instruction::CondCompare { .. } => "CondCompare",
            Instruction::TestBranch { .. } => "TestBranch",
            Instruction::LoadStoreReg { .. } => "LoadStoreReg",
            Instruction::MoveWide { .. } => "MoveWide",
            Instruction::BranchImm { .. } => "BranchImm",
            Instruction::BranchCond { .. } => "BranchCond",
            Instruction::BranchReg { .. } => "BranchReg",
            Instruction::BranchRegAuth { .. } => "BranchRegAuth",
            Instruction::Pauth { .. } => "Pauth",
            Instruction::Pacga { .. } => "Pacga",
            Instruction::LoadAuth { .. } => "LoadAuth",
            Instruction::CompareBranch { .. } => "CompareBranch",
            Instruction::LoadStoreImm { .. } => "LoadStoreImm",
            Instruction::LoadStorePair { .. } => "LoadStorePair",
            Instruction::Svc { .. } => "Svc",
            Instruction::SystemReg { .. } => "SystemReg",
            Instruction::Nop => "Nop",
            Instruction::FpData2 { .. } => "FpData2",
            Instruction::FpData1 { .. } => "FpData1",
            Instruction::FpData3 { .. } => "FpData3",
            Instruction::FpRound { .. } => "FpRound",
            Instruction::FpIntConv { .. } => "FpIntConv",
            Instruction::FpFixedConv { .. } => "FpFixedConv",
            Instruction::Fjcvtzs { .. } => "Fjcvtzs",
            Instruction::FpCondSelect { .. } => "FpCondSelect",
            Instruction::FpCompare { .. } => "FpCompare",
            Instruction::FpMovGen { .. } => "FpMovGen",
            Instruction::FpMovTopHalf { .. } => "FpMovTopHalf",
            Instruction::FpMovGenHalf { .. } => "FpMovGenHalf",
            Instruction::Bfcvt { .. } => "Bfcvt",
            Instruction::Bfcvtn { .. } => "Bfcvtn",
            Instruction::Bfmlal { .. } => "Bfmlal",
            Instruction::Bfdot { .. } => "Bfdot",
            Instruction::Bfmmla { .. } => "Bfmmla",
            Instruction::SimdMmla { .. } => "SimdMmla",
            Instruction::FpRoundHalf { .. } => "FpRoundHalf",
            Instruction::FpIntConvHalf { .. } => "FpIntConvHalf",
            Instruction::FpFixedConvHalf { .. } => "FpFixedConvHalf",
            Instruction::FpLoadStoreImm { .. } => "FpLoadStoreImm",
            Instruction::MultiplyAddSub { .. } => "MultiplyAddSub",
            Instruction::Divide { .. } => "Divide",
            Instruction::ShiftReg { .. } => "ShiftReg",
            Instruction::SimdLoadStoreQ { .. } => "SimdLoadStoreQ",
            Instruction::SimdVec2D { .. } => "SimdVec2D",
            Instruction::SimdVec4S { .. } => "SimdVec4S",
            Instruction::LoadStoreRcpc { .. } => "LoadStoreRcpc",
            Instruction::LoadStoreExclusive { .. } => "LoadStoreExclusive",
            Instruction::LoadStoreExclusivePair { .. } => "LoadStoreExclusivePair",
            Instruction::AtomicRmw { .. } => "AtomicRmw",
            Instruction::Cas { .. } => "Cas",
            Instruction::Casp { .. } => "Casp",
            Instruction::SimdLoadStorePair { .. } => "SimdLoadStorePair",
            Instruction::DcZva { .. } => "DcZva",
            Instruction::DataProc1 { op, .. } => {
                keyed_by_op!("DataProc1", op, DataProc1Op: Rbit Rev16 Rev32 Rev64 Clz Cls)
            }
            Instruction::Crc32 { .. } => "Crc32",
            Instruction::MultiplyHigh { .. } => "MultiplyHigh",
            Instruction::MultiplyLong { .. } => "MultiplyLong",
            Instruction::SimdLoadStore { .. } => "SimdLoadStore",
            Instruction::SimdLoadStoreReg { .. } => "SimdLoadStoreReg",
            Instruction::SimdLoadStoreMulti { .. } => "SimdLoadStoreMulti",
            Instruction::SimdLoadStoreStruct { .. } => "SimdLoadStoreStruct",
            Instruction::SimdByElement { .. } => "SimdByElement",
            Instruction::SimdScalarTwoMisc { .. } => "SimdScalarTwoMisc",
            Instruction::SimdFixedConv { .. } => "SimdFixedConv",
            Instruction::ScalarFixedConv { .. } => "ScalarFixedConv",
            Instruction::FpAbd { .. } => "FpAbd",
            Instruction::FpMulx { .. } => "FpMulx",
            Instruction::FpScalarThreeSame { .. } => "FpScalarThreeSame",
            Instruction::FpScalarTwoMisc { .. } => "FpScalarTwoMisc",
            Instruction::SimdDupGeneral { .. } => "SimdDupGeneral",
            Instruction::SimdMovToGeneral { .. } => "SimdMovToGeneral",
            Instruction::SimdSmov { .. } => "SimdSmov",
            Instruction::SimdNarrow { .. } => "SimdNarrow",
            Instruction::SimdSatLong { .. } => "SimdSatLong",
            Instruction::SimdLong { .. } => "SimdLong",
            Instruction::Pmull { .. } => "Pmull",
            Instruction::Sha3 { .. } => "Sha3",
            Instruction::Sve(_) => "Sve",
            Instruction::Crypto { .. } => "Crypto",
            Instruction::Sm3 { .. } => "Sm3",
            Instruction::SimdThreeSame { op, .. } => {
                keyed_by_op!("SimdThreeSame", op, SimdOp3: And Bic Orr Orn Eor Bsl Bit Bif Add Sub Cmeq Cmtst Cmhi Cmhs Cmgt Cmge Umax Umin Smax Smin Addp Umaxp Uminp Smaxp Sminp Mul Sshl Ushl Shadd Uhadd Srhadd Urhadd Shsub Uhsub Sqadd Uqadd Sqsub Uqsub Srshl Urshl Sqshl Uqshl Sqrshl Uqrshl Sabd Uabd Saba Uaba Mla Mls Pmul Sqdmulh Sqrdmulh Sqrdmlah Sqrdmlsh)
            }
            Instruction::SimdScalarThreeSame { .. } => "SimdScalarThreeSame",
            Instruction::SimdFpReduce { .. } => "SimdFpReduce",
            Instruction::SimdFpThreeSameHalf { .. } => "SimdFpThreeSameHalf",
            Instruction::FpHalfMinMax { .. } => "FpHalfMinMax",
            Instruction::SimdFpTwoMiscHalf { .. } => "SimdFpTwoMiscHalf",
            Instruction::SimdAcross { .. } => "SimdAcross",
            Instruction::Fcmla { .. } => "Fcmla",
            Instruction::Fcadd { .. } => "Fcadd",
            Instruction::SimdFpThreeSame { .. } => "SimdFpThreeSame",
            Instruction::SimdFpTwoMisc { .. } => "SimdFpTwoMisc",
            Instruction::SimdTwoMisc { op, .. } => {
                keyed_by_op!("SimdTwoMisc", op, SimdOp2: Cmeq0 Cmgt0 Cmge0 Cmle0 Cmlt0 Cnt Not Abs Neg Rev64 Rev32 Rev16 Scvtf Ucvtf Fcvtzs Fcvtzu Cls Clz Rbit Sqabs Sqneg Suqadd Usqadd Fcvtns Fcvtnu Fcvtms Fcvtmu Fcvtas Fcvtau Fcvtps Fcvtpu Urecpe Ursqrte)
            }
            Instruction::SimdShiftImm { op, .. } => {
                keyed_by_op!("SimdShiftImm", op, SimdShiftOp: Sshr Ushr Shl Shrn Sshll Ushll)
            }
            Instruction::Brk { .. } => "Brk",
            Instruction::SimdShiftExt { .. } => "SimdShiftExt",
            Instruction::SimdPairwiseLong { .. } => "SimdPairwiseLong",
            Instruction::SimdQNarrow { .. } => "SimdQNarrow",
            Instruction::SimdModImm { .. } => "SimdModImm",
            Instruction::SimdDupScalar { .. } => "SimdDupScalar",
            Instruction::SimdDupElement { .. } => "SimdDupElement",
            Instruction::SimdInsGeneral { .. } => "SimdInsGeneral",
            Instruction::SimdInsElement { .. } => "SimdInsElement",
            Instruction::SimdLoadStoreSingle { .. } => "SimdLoadStoreSingle",
            Instruction::SimdPermute { .. } => "SimdPermute",
            Instruction::SimdFpByElement { .. } => "SimdFpByElement",
            Instruction::FpCondCompare { .. } => "FpCondCompare",
            Instruction::AddSubCarry { .. } => "AddSubCarry",
            Instruction::SimdExt { .. } => "SimdExt",
            Instruction::SimdTbl { .. } => "SimdTbl",
            Instruction::Unimplemented { .. } => "Unimplemented",
            Instruction::Undefined { .. } => "Undefined",
            Instruction::Clrex => "Clrex",
            Instruction::Cfinv => "Cfinv",
            Instruction::Xaflag => "Xaflag",
            Instruction::Axflag => "Axflag",
            Instruction::Setf { .. } => "Setf",
            Instruction::Rmif { .. } => "Rmif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftType {
    Lsl = 0,
    Lsr = 1,
    Asr = 2,
    Ror = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Orr,
    Eor,
    Ands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveWideOp {
    Movn = 0b00,
    Movz = 0b10,
    Movk = 0b11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauthOp {
    Sign,
    Auth,
    Strip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchRegOp {
    Br,
    Blr,
    Ret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpOp2 {
    Fnmul,
    Fmul,
    Fdiv,
    Fadd,
    Fsub,
    Fmax,
    Fmin,
    /// `FMAXNM`/`FMINNM`: a quiet NaN operand yields the other operand
    Fmaxnm,
    Fminnm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataProc1Op {
    Rbit,
    Rev16,
    /// Reverse bytes in each 32-bit word (`REV` on W registers, `REV32` on X registers).
    Rev32,
    Rev64,
    Clz,
    Cls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdOp3 {
    And,
    Bic,
    Orr,
    Orn,
    Eor,
    Bsl,
    Bit,
    Bif,
    Add,
    Sub,
    Cmeq,
    Cmtst,
    Cmhi,
    Cmhs,
    Cmgt,
    Cmge,
    Umax,
    Umin,
    Smax,
    Smin,
    Addp,
    Umaxp,
    Uminp,
    Smaxp,
    Sminp,
    Mul,
    /// `SSHL`/`USHL` (register shift: the low signed byte of each `m` lane is the shift, negative shifts right)
    Sshl,
    Ushl,
    /// Halving add/sub (`SHADD`, `UHADD`, `SRHADD`, `URHADD`, `SHSUB`, `UHSUB`)
    Shadd,
    Uhadd,
    Srhadd,
    Urhadd,
    Shsub,
    Uhsub,
    /// Saturating add/sub (set `FPSR.QC`)
    Sqadd,
    Uqadd,
    Sqsub,
    Uqsub,
    /// Rounding and/or saturating register shifts
    Srshl,
    Urshl,
    Sqshl,
    Uqshl,
    Sqrshl,
    Uqrshl,
    /// Absolute difference, with and without accumulate
    Sabd,
    Uabd,
    Saba,
    Uaba,
    /// Multiply-accumulate / subtract, polynomial multiply
    Mla,
    Mls,
    Pmul,
    /// Saturating (rounding) doubling multiply returning the high half
    Sqdmulh,
    Sqrdmulh,
    /// `SQRDMLAH` / `SQRDMLSH`: saturating rounding doubling multiply-accumulate / subtract, high half
    Sqrdmlah,
    Sqrdmlsh,
}

/// Operation of an integer by-element (or vector dot-product) instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdElemOp {
    /// Same-size ops reusing the three-same arithmetic: `Mul`, `Mla`, `Mls`, `Sqdmulh`, `Sqrdmulh`
    Op3(SimdOp3),
    /// Widening multiply (`signed`): `Mull`, `Mlal`, `Mlsl`
    Long(SimdLongOp, bool),
    /// Saturating doubling widening multiply
    SatLong(SimdSatLongOp),
    /// `SDOT`/`UDOT`/`USDOT`/`SUDOT`: four byte products accumulated into each 32-bit lane; the flags say whether
    /// the `Vn` and the `Vm` bytes are signed
    Dot { n_signed: bool, m_signed: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdFpElementOp {
    Fmulx,
    Fmul,
    Fmla,
    Fmls,
    /// FEAT_FHM widening multiply-add/sub by a half-precision element (`2`: upper half of `Vn`)
    Fmlal,
    Fmlsl,
    Fmlal2,
    Fmlsl2,
}

/// AdvSIMD floating-point three-same operations (single or double lanes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdFpOp3 {
    Fadd,
    Fsub,
    Fmul,
    Fdiv,
    Fabd,
    Faddp,
    Fmla,
    Fmls,
    Fmax,
    Fmin,
    Fmaxnm,
    Fminnm,
    /// Pairwise forms `FMAXP`/`FMINP`/`FMAXNMP`/`FMINNMP`: lane arithmetic as the non-pairwise op.
    Fmaxp,
    Fminp,
    Fmaxnmp,
    Fminnmp,
    Fcmeq,
    Fcmge,
    Fcmgt,
    Facge,
    Facgt,
    /// `FMULX`: like `FMUL`, but `0 * inf` is `+-2.0`
    Fmulx,
    /// `FRECPS` (`2 - n*m`) and `FRSQRTS` (`(3 - n*m) / 2`), fused
    Frecps,
    Frsqrts,
    /// `FMLAL`/`FMLSL`/`FMLAL2`/`FMLSL2` (FEAT_FHM): FP16 -> FP32 widening fused multiply-add/sub.
    Fmlal,
    Fmlsl,
    Fmlal2,
    Fmlsl2,
}

/// AdvSIMD floating-point two-register operations: zero compares, `FABS`/`FNEG`/`FSQRT`, and the
/// double/single conversions `FCVTN`/`FCVTL` (the `.2D`/`.2S` forms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdFpOp2 {
    Fcmeq0,
    Fcmge0,
    Fcmgt0,
    Fcmle0,
    Fcmlt0,
    Fabs,
    Fneg,
    Fsqrt,
    Fcvtn,
    Fcvtl,
    /// `FCVTXN`/`FCVTXN2`: double to single, round to odd. `q` selects the half, as `FCVTN`.
    Fcvtxn,
    /// Round to integral in FP format: N = nearest even, P = +inf, M = -inf, Z = zero, A = nearest away,
    /// X/I = current FPCR rounding mode (X also signals inexact)
    Frintn,
    Frintp,
    Frintm,
    Frintz,
    Frinta,
    Frintx,
    Frinti,
    /// Round to an integral value that fits 32 (or 64) bits, else the most negative such integer
    Frint32z,
    Frint32x,
    Frint64z,
    Frint64x,
    /// Reciprocal / reciprocal square root estimate
    Frecpe,
    Frsqrte,
    /// `FRECPX` (scalar only): reciprocal exponent
    Frecpx,
}

/// Widening multiply flavours of AdvSIMD three-different.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdLongOp {
    Mull,
    Mlal,
    Mlsl,
    /// `S/UADDL`, `S/UADDW`, `S/USUBL`, `S/USUBW`, `S/UABDL`, `S/UABAL`
    Addl,
    Addw,
    Subl,
    Subw,
    Abdl,
    Abal,
}

/// `ADDHN`, `SUBHN`, `RADDHN`, `RSUBHN`: wide operands, narrow result (the high half of each sum or difference).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdNarrowOp {
    Addhn,
    Subhn,
    Raddhn,
    Rsubhn,
}

/// `SQDMULL`, `SQDMLAL`, `SQDMLSL`: saturating doubling multiply long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdSatLongOp {
    Sqdmull,
    Sqdmlal,
    Sqdmlsl,
}

/// AdvSIMD across-lanes reductions (`ADDV`, `S/UADDLV`, `S/UMAXV`, `S/UMINV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdAcrossOp {
    Addv,
    Saddlv,
    Uaddlv,
    Smaxv,
    Umaxv,
    Sminv,
    Uminv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdOp2 {
    Cmeq0,
    Cmgt0,
    Cmge0,
    Cmle0,
    Cmlt0,
    Cnt,
    Not,
    Abs,
    Neg,
    /// `REV64`/`REV32`/`REV16` (vector): reverse the `esize` elements within each 64/32/16-bit container
    Rev64,
    Rev32,
    Rev16,
    /// `SCVTF`/`UCVTF` (vector, integer): lanes are 32- or 64-bit floats
    Scvtf,
    Ucvtf,
    /// `FCVTZS`/`FCVTZU` (vector or scalar, integer): float lanes to integer, rounding toward zero
    Fcvtzs,
    Fcvtzu,
    /// Count leading sign bits / zero bits, reverse bits within bytes
    Cls,
    Clz,
    Rbit,
    /// Saturating abs/neg and accumulate-with-opposite-signedness (set `FPSR.QC`; the accumulate forms read `Vd`)
    Sqabs,
    Sqneg,
    Suqadd,
    Usqadd,
    /// FP to integer with the rounding mode in the name (N nearest even, M -inf, A nearest away, P +inf), signed/unsigned
    Fcvtns,
    Fcvtnu,
    Fcvtms,
    Fcvtmu,
    Fcvtas,
    Fcvtau,
    Fcvtps,
    Fcvtpu,
    /// Unsigned reciprocal / reciprocal square root estimate on 32-bit lanes
    Urecpe,
    Ursqrte,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdShiftOp {
    Sshr,
    Ushr,
    Shl,
    Shrn,
    /// `SSHLL`/`USHLL` (`SXTL`/`UXTL` with a zero shift): `esize` is the source lane size
    Sshll,
    Ushll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdImmOp {
    Mov,
    Orr,
    Bic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdPermuteOp {
    Uzp1,
    Uzp2,
    Trn1,
    Trn2,
    Zip1,
    Zip2,
}

/// Integer vector shift forms and saturating narrows (see `SimdShiftExt`/`SimdQNarrow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdShiftExtOp {
    Ssra,
    Usra,
    Srshr,
    Urshr,
    Srsra,
    Ursra,
    Sri,
    Sli,
    Sqshl,
    Uqshl,
    Sqshlu,
    /// Narrowing right shifts (result lane is half the source lane); a zero shift is the plain `QXTN`.
    Rshrn,
    Sqshrn,
    Uqshrn,
    Sqshrun,
    Sqrshrn,
    Uqrshrn,
    Sqrshrun,
}

/// The operation of a FEAT_AES / FEAT_SHA1 / FEAT_SHA2 / FEAT_SHA512 instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoOp {
    Aese,
    Aesd,
    Aesmc,
    Aesimc,
    Sha1c,
    Sha1p,
    Sha1m,
    Sha1h,
    Sha1su0,
    Sha1su1,
    Sha256h,
    Sha256h2,
    Sha256su0,
    Sha256su1,
    Sha512h,
    Sha512h2,
    Sha512su0,
    Sha512su1,
}

/// FEAT_SM3 and FEAT_SM4 operations. The `u8` of the `Tt*` forms is the `Vm.S[imm2]` lane index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sm3Op {
    Ss1,
    Tt1a(u8),
    Tt1b(u8),
    Tt2a(u8),
    Tt2b(u8),
    Partw1,
    Partw2,
    /// FEAT_SM4 `SM4E Vd.4S, Vn.4S`.
    Sm4e,
    /// FEAT_SM4 `SM4EKEY Vd.4S, Vn.4S, Vm.4S`.
    Sm4ekey,
}

/// FEAT_SHA3 operations on a full 128-bit vector or independent 64-bit lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sha3Op {
    Eor3,
    Bcax,
    Rax1,
    Xar(u8),
}

/// The operation of a FEAT_LSE read-modify-write atomic (`LDADD`, `LDCLR`, `LDEOR`, `LDSET`, `LD{S,U}{MAX,MIN}`, `SWP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicOp {
    Add,
    Clr,
    Eor,
    Set,
    Smax,
    Smin,
    Umax,
    Umin,
    Swp,
}
