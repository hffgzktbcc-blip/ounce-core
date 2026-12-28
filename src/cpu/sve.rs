//! SVE auto-vectorisation subset. The vector length is CPU state (`CpuRegisters::vl_bytes`): 16 bytes (128 bits) by
//! default, where `Z0..Z31` alias `V0..V31`, or 32 bytes under `run-elf --sve-vl=256` (see `sve/wide.rs`).
//!
//! Implements the PR 1–6 SVE instructions from #648:
//! - `RDVL`, `CNTB`/`CNTH`/`CNTW`/`CNTD`, `CNTP`, `INCB`/`INCH`/`INCW`/`INCD`, `DECB`/`DECH`/`DECW`/`DECD`, `ADDVL`, `ADDPL`
//! - `PTRUE`/`PTRUES`, `PFALSE`, `PTEST`, `BRKA`/`BRKB`/`BRKAS`/`BRKBS`, `AND`/`BIC`/`EOR`/`ORR`/`NAND`/`NOR`/`ORN` (`S`) on predicates, `WHILELT`/`WHILELO`/`WHILELE`/`WHILELS`, SVE2 `WHILEWR`/`WHILERW`
//! - `INDEX`, `SEL`, `COMPACT`, `MOVPRFX` (unpredicated and `/M`/`/Z`), `DUP` element/GPR/imm, `CPY` (`Pg/{M,Z}`, imm)
//! - `LDR`/`STR Zt`, `LDR`/`STR Pt`, `LD1{B,H,W,D}`/`ST1{B,H,W,D}` (`Pg/Z` and `Pg`), widening `LD1`/`LD1S` and narrowing `ST1`
//! - Unpredicated and predicated (`Pg/M`) `ADD`/`SUB`/`MUL`/`MLA`/`MLS`/`MAD`/`MSB`, `ABS`/`NEG`/`SMAX`/`UMAX`/`SMIN`/`UMIN`, `AND`/`ORR`/`EOR`/`BIC`, `LSL`/`LSR`/`ASR` `#imm`
//! - `CMP{EQ,NE,GT,GE,HI,HS}` (vector-vector and vector-imm), `CMP{LT,LE,LO,LS}` (vector-imm), `FCM{EQ,NE,GT,GE}`
//! - Unpredicated and predicated (`Pg/M`) `FADD`/`FSUB`/`FMUL`, `FABS`/`FNEG`/`FSQRT`, `FMAX`/`FMIN`/`FMAXNM`/`FMINNM`, and `FMLA`/`FMLS`/`FNMLA`/`FNMLS`/`FMAD`/`FMSB`/`FNMAD`/`FNMSB` via `softfp`
//! - Immediate operand: integer `ADD`/`SUB`/`SUBR` and saturating forms, `SMAX`/`SMIN`/`UMAX`/`UMIN`/`MUL`, `AND`/`ORR`/`EOR`/`DUPM`, `FDUP`/`FCPY`, unpredicated `LSL`/`LSR`/`ASR`, `ASRD`, predicated `FADD`/`FSUB`/`FSUBR`/`FMUL`/`FMAXNM`/`FMINNM`/`FMAX`/`FMIN`, `FCM<cc> #0.0`
//! - Element counts on vectors (`INC`/`DEC<H|W|D>`) and saturating `SQINC`/`UQINC`/`SQDEC`/`UQDEC` (vector and scalar)
//! - `ORV`, `EORV`, `ANDV`
//! - Gather loads and scatter stores, first-faulting loads included
//! - `SETFFR`, `RDFFR(S)`, `WRFFR`, `LDFF1*`, `LDNF1*`, `INCP`/`DECP` and saturating forms, SVE2 `WHILEGE`/`GT`/`HS`/`HI`
//! - `LASTA`, `LASTB`, `CLASTA`, `CLASTB`
//! - SVE2 `HISTSEG`, `HISTCNT`, `MATCH`, `NMATCH`
//! - `CPY` from a general or SIMD&FP register and predicate `SEL`
//! - Unpredicated `MUL`, `SMULH`, `UMULH`, `SQADD`, `UQADD`, `SQSUB`, `UQSUB`, two-register `TBL` and `TBX`
//! - `LD2`/`LD3`/`LD4` and `ST2`/`ST3`/`ST4` (B, H, W, D), immediate and register offsets
//! - `LD1RB` to `LD1RD` (load and broadcast, signed forms too) and `LD1RQB`/`H`/`W`/`D`
//! - Predicated `SUBR`, `SABD`, `UABD`, `SMULH`, `UMULH`, `SDIV`, `UDIV`, `SDIVR`, `UDIVR`
//! - Predicated `ASR`, `LSR`, `LSL` by vector, `ASRR`, `LSRR`, `LSLR`, and the forms with 64-bit shift amounts
//! - Predicated unary `SXTB` to `UXTW`, `CLS`, `CLZ`, `CNT`, `CNOT`, `NOT`, `REVB`, `REVH`, `REVW`, `RBIT`
//! - `UADDV` / `SADDV`, `SMAXV` / `UMAXV` / `SMINV` / `UMINV`, `FADDV` / `FMAXNMV` / `FMINNMV` / `FMAXV` / `FMINV`
//! - Permutes: vector and predicate `ZIP1`/`ZIP2`/`UZP1`/`UZP2`/`TRN1`/`TRN2`, `EXT` (destructive), one-register `TBL`, `REV` (vector and predicate), and `SUNPKLO`/`SUNPKHI`/`UUNPKLO`/`UUNPKHI`/`PUNPKLO`/`PUNPKHI`
//! - Predicated (`Pg/M`) conversions `SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU` (half, single and double, same-size and mixed-size) and `FCVT` between half, single and double (an `FCVTZS` result narrower than its container is sign-extended, as on hardware)

mod float;
mod integer;
mod maths;
mod mul;
mod wide;

pub use float::{FpPairOp, FpPartOp};
pub use integer::{BitPermOp, SveCryptoOp};
pub use mul::{ComplexIntOp, LongMulOp, SameMulOp};

use crate::mmu::Memory;

use super::decoder::decode_bit_mask;
use super::interpreter::{Cpu, CpuError};
use super::registers::FPSR_MASK;
use super::simd::fp_env;
use super::softfp::{self, BinOp, Env, Fmt};

/// Predicated integer binary operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredIntOp {
    Add,
    Sub,
    Mul,
    Smax,
    Umax,
    Smin,
    Umin,
    Subr,
    Sabd,
    Uabd,
    Smulh,
    Umulh,
    Sdiv,
    Udiv,
    Sdivr,
    Udivr,
}

/// Predicated integer horizontal min/max reduction kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntReduceKind {
    Smax,
    Umax,
    Smin,
    Umin,
}

/// Predicated floating-point min/max kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpMinMaxKind {
    Fmaxnm,
    Fminnm,
    Fmax,
    Fmin,
}

/// Vector bitwise operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitwiseOp {
    And,
    Orr,
    Eor,
    Bic,
}

/// Predicated integer unary operation: extend from a narrower width, count bits, invert or reverse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Sxtb,
    Uxtb,
    Sxth,
    Uxth,
    Sxtw,
    Uxtw,
    Cls,
    Clz,
    Cnt,
    Cnot,
    Not,
    Revb,
    Revh,
    Revw,
    Rbit,
}

/// Predicated floating-point operation that needs more than one of the shared binary operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpExtraOp {
    /// `Zm - Zdn`
    Subr,
    /// `Zm / Zdn`
    Divr,
    /// `|Zdn - Zm|`
    Abd,
    /// `Zdn * 2^Zm`, `Zm` being a signed integer.
    Scale,
}

/// How `FRINT*` rounds to an integral value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpRoundMode {
    /// `FRINTN`: to nearest, ties to even.
    Nearest,
    /// `FRINTP`
    Up,
    /// `FRINTM`
    Down,
    /// `FRINTZ`
    Zero,
    /// `FRINTA`: to nearest, ties away from zero.
    Away,
    /// `FRINTX`: by `FPCR.RMode`, raising Inexact when the value changes.
    Exact,
    /// `FRINTI`: by `FPCR.RMode`.
    Current,
}

/// Unpredicated integer operation on two vectors, beyond `ADD` and `SUB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VecIntOp {
    Mul,
    Smulh,
    Umulh,
    Sqadd,
    Uqadd,
    Sqsub,
    Uqsub,
}

/// How a gather or scatter forms the address of each lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorAddress {
    /// `[Xn|SP, Zm.<T>{, <extend>}{ #msz}]`: a base register plus an offset from each lane of `Zm`.
    Offsets {
        rn: u8,
        zm: u8,
        extend: OffsetExtend,
        scaled: bool,
    },
    /// `[Zn.<T>{, #imm}]`: each lane of `Zn` plus `imm` elements.
    Bases { zn: u8, imm: u8 },
    /// `[Zn.<T>{, Xm}]`: each lane of `Zn` plus `Xm` (31 is `XZR`). Only `LDNT1*` and `STNT1*` have it.
    BaseScalar { zn: u8, rm: u8 },
}

/// How a lane of `Zm` becomes an offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetExtend {
    /// The low 32 bits, zero-extended.
    Uxtw,
    /// The low 32 bits, sign-extended.
    Sxtw,
    /// The whole 64-bit lane.
    Lsl,
}

/// Bitwise horizontal reduction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitReduceKind {
    Orv,
    Eorv,
    Andv,
}

/// Where a `LASTA`/`LASTB`/`CLASTA`/`CLASTB` element goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastDest {
    Gpr,
    Fp,
    Vector,
}

/// The offset from the base register of an `LD1RQ*` or a multi-register load or store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarOffset {
    Imm(i8),
    Reg(u8),
}

/// SVE2 bitwise ternary operation kind (`Zdn = f(Zdn, Zm, Zk)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TernaryOp {
    Eor3,
    Bcax,
    Bsl,
    Bsl1n,
    Bsl2n,
    Nbsl,
}

/// Predicated immediate shift kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftKind {
    Lsl,
    Lsr,
    Asr,
}

/// Predicate bitwise operation kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PredLogicOp {
    And,
    Bic,
    Eor,
    Orr,
    Orn,
    Nor,
    Nand,
    /// Predicate `SEL`: the governing predicate chooses between `Pn` and `Pm`.
    Sel,
}

/// Floating-point horizontal reduction kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpReduceKind {
    Faddv,
    Fmaxnmv,
    Fminnmv,
    Fmaxv,
    Fminv,
}

/// Integer comparison condition for `CMP*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntCmpOp {
    Eq,
    Ne,
    Ge,
    Gt,
    Hs,
    Hi,
    Lt,
    Le,
    Lo,
    Ls,
}

/// Floating-point comparison condition for `FCM*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpCmpOp {
    Eq,
    Ne,
    Ge,
    Gt,
    /// `FCMUO`: either value is a NaN.
    Uo,
    /// `FACGE`: greater than or equal in absolute value.
    Age,
    /// `FACGT`: greater in absolute value.
    Agt,
}

/// Unpredicated interleave/de-interleave/transpose permute kind (`ZIP`, `UZP`, `TRN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermKind {
    Zip1,
    Zip2,
    Uzp1,
    Uzp2,
    Trn1,
    Trn2,
}

/// Predicated floating-point conversion kind (`SCVTF`, `UCVTF`, `FCVTZS`, `FCVTZU`, `FCVT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CvtKind {
    Scvtf,
    Ucvtf,
    Fcvtzs,
    Fcvtzu,
    Fcvt,
}

/// Integer operation of the immediate-operand group (`Zdn = Zdn op #imm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntImmOp {
    Add,
    Sub,
    Subr,
    Sqadd,
    Uqadd,
    Sqsub,
    Uqsub,
    Smax,
    Umax,
    Smin,
    Umin,
    Mul,
}

/// Predicated floating-point operation with a fixed immediate (`FADD`/`FSUB`/`FMUL`/`FSUBR`/`FMAXNM`/`FMINNM`/
/// `FMAX`/`FMIN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpImmOp {
    Add,
    Sub,
    Mul,
    Subr,
    Maxnm,
    Minnm,
    Max,
    Min,
}

/// Floating-point comparison with `#0.0` (`FCMGE`/`GT`/`LT`/`LE`/`EQ`/`NE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpZeroCmpOp {
    Ge,
    Gt,
    Lt,
    Le,
    Eq,
    Ne,
}

/// Decoded SVE instruction in the PR 1 + PR 2 + PR 3 auto-vectorisation subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SveOp {
    /// `FADDP`, `FMAXNMP`, `FMINNMP`, `FMAXP` and `FMINP`.
    FpPairwise {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        op: FpPairOp,
    },
    /// `FCADD`; rotation 90 or 270 degrees.
    FpComplexAdd {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        rot90: bool,
    },
    /// `FCMLA` on vectors; `rot` is the rotation in quarter turns.
    FpComplexMla {
        zda: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        rot: u8,
    },
    /// `FCMLA` by element.
    FpComplexMlaElem {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        index: u8,
        rot: u8,
    },
    /// `FMLALB`/`T`, `FMLSLB`/`T` and, with `bfloat`, `BFMLALB`/`T`.
    FpMulLong {
        zda: u8,
        zn: u8,
        zm: u8,
        index: Option<u8>,
        top: bool,
        sub: bool,
        bfloat: bool,
    },
    BfDot {
        zda: u8,
        zn: u8,
        zm: u8,
        index: Option<u8>,
    },
    BfMatMul {
        zda: u8,
        zn: u8,
        zm: u8,
    },
    /// The predicated conversions that use the top halves, round to odd or make BFloat16.
    FpPart {
        zd: u8,
        pg: u8,
        zn: u8,
        op: FpPartOp,
    },
    Flogb {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
    },
    Frecpx {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
    },
    /// The strictly ordered reduction `FADDA`.
    Fadda {
        vdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
    },
    /// `ASR`, `LSR` and `LSL` (unpredicated) by the 64-bit element of `Zm` that overlaps each lane.
    ShiftWide {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        kind: ShiftKind,
    },
    /// `PMUL` on byte vectors.
    PmulVec {
        zd: u8,
        zn: u8,
        zm: u8,
    },
    /// `PMULLB`/`PMULLT` with a 128-bit result.
    PmullQuad {
        zd: u8,
        zn: u8,
        zm: u8,
        top: bool,
    },
    /// `XAR`: exclusive OR, then rotate right.
    Xar {
        zdn: u8,
        zm: u8,
        esize: u8,
        shift: u8,
    },
    Rax1 {
        zd: u8,
        zn: u8,
        zm: u8,
    },
    /// `ADCLB`/`ADCLT` and `SBCLB`/`SBCLT`.
    AddCarryLong {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        top: bool,
        sub: bool,
    },
    /// `EORBT` and `EORTB` (`tb`).
    EorInterleaved {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        tb: bool,
    },
    BitPerm {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        op: BitPermOp,
    },
    /// `CADD` and `SQCADD`; rotation 90 or 270 degrees.
    ComplexAdd {
        zdn: u8,
        zm: u8,
        esize: u8,
        rot90: bool,
        saturating: bool,
    },
    /// `SADALP`/`UADALP`: adds each pair of narrow lanes into the wide accumulator lane.
    PairAccumLong {
        zda: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        signed: bool,
    },
    /// `URECPE` and `URSQRTE`.
    UnsignedEstimate {
        zd: u8,
        pg: u8,
        zn: u8,
        rsqrt: bool,
    },
    Crypto {
        zd: u8,
        zn: u8,
        zm: u8,
        op: SveCryptoOp,
    },
    /// Constructive `EXT` from `{Zn, Zn+1}`.
    ExtPair {
        zd: u8,
        zn: u8,
        imm: u8,
    },
    /// `SPLICE`; `pair` marks the constructive form, whose second source is `Zn+1`.
    Splice {
        zd: u8,
        zn: u8,
        zm: u8,
        pv: u8,
        esize: u8,
        pair: bool,
    },
    /// `INSR` from a general or a SIMD and floating-point register.
    Insert {
        zdn: u8,
        rm: u8,
        esize: u8,
        from_simd: bool,
    },
    /// `BRKPA` and `BRKPB` (`before`).
    BrkPair {
        pd: u8,
        pg: u8,
        pn: u8,
        pm: u8,
        before: bool,
        set_flags: bool,
    },
    /// `BRKN`/`BRKNS`.
    BrkNext {
        pdm: u8,
        pg: u8,
        pn: u8,
        set_flags: bool,
    },
    Pnext {
        pdn: u8,
        pg: u8,
        esize: u8,
    },
    /// `CTERMEQ`/`CTERMNE`.
    Cterm {
        rn: u8,
        rm: u8,
        sf: bool,
        ne: bool,
    },
    /// By-element `MLA`, `MLS`, `MUL`, `SQDMULH`, `SQRDMULH`, `SQRDMLAH` and `SQRDMLSH` (see [`mul`]); with no
    /// index, the vector `SQRDMLAH` and `SQRDMLSH`.
    MulSame {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        index: Option<u8>,
        op: SameMulOp,
    },
    /// By-element `SMLALB`/`T` and its family: narrow lanes into a `1 << esize`-byte accumulator or result.
    MulLongElem {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        index: u8,
        top: bool,
        op: LongMulOp,
    },
    /// `SDOT`, `UDOT`, `USDOT` and `SUDOT`: four products of lanes a quarter as wide into each lane.
    IntDot {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        index: Option<u8>,
        n_signed: bool,
        m_signed: bool,
    },
    /// `CMLA`, `SQRDCMLAH` and `CDOT`; `rot` counts quarter turns.
    ComplexInt {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        index: Option<u8>,
        rot: u8,
        op: ComplexIntOp,
    },
    /// `SMMLA`, `UMMLA` and `USMMLA`.
    MatMul {
        zda: u8,
        zn: u8,
        zm: u8,
        n_signed: bool,
        m_signed: bool,
    },
    /// `PFIRST`: makes the first active element of `Pdn` true.
    Pfirst {
        pg: u8,
        pdn: u8,
    },
    FmlaIndexed {
        zda: u8,
        zn: u8,
        zm: u8,
        index: u8,
        esize: u8,
        sub: bool,
    },
    FmulIndexed {
        zd: u8,
        zn: u8,
        zm: u8,
        index: u8,
        esize: u8,
    },
    PredFpExtra {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        op: FpExtraOp,
    },
    FpRound {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        mode: FpRoundMode,
    },
    /// `FRECPE` and `FRSQRTE`.
    FpEstimate {
        zd: u8,
        zn: u8,
        esize: u8,
        rsqrt: bool,
    },
    /// `FRECPS` and `FRSQRTS`.
    FpStep {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        rsqrt: bool,
    },
    /// `ADR Zd, [Zn, Zm{, mod #shift}]`: `Zn` plus `Zm` shifted left. `extend` takes only the low 32 bits of each
    /// `Zm` lane, sign-extended (`Some(true)`) or zero-extended.
    Adr {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        shift: u8,
        extend: Option<bool>,
    },
    Ftsmul {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Ftssel {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Ftmad {
        zdn: u8,
        zm: u8,
        esize: u8,
        imm: u8,
    },
    Fexpa {
        zd: u8,
        zn: u8,
        esize: u8,
    },
    Rdvl {
        rd: u8,
        imm6: i8,
    },
    Cnt {
        rd: u8,
        esize: u8,
        pattern: u8,
        mul: u8,
    },
    Addvl {
        rd: u8,
        rn: u8,
        imm6: i8,
        pl: bool,
    },
    Ptrue {
        pd: u8,
        esize: u8,
        pattern: u8,
        set_flags: bool,
    },
    While {
        pd: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        sf: bool,
        unsigned: bool,
        eq: bool,
        /// SVE2 `WHILEGE`/`GT`/`HS`/`HI`: counts down and fills from the top lane; `eq` then means strictly greater.
        down: bool,
    },
    /// `SETFFR`.
    SetFfr,
    /// `WRFFR <Pn>.B`.
    WrFfr {
        pn: u8,
    },
    /// `RDFFR`/`RDFFRS`, with `Pg/Z` when `pg` is given.
    RdFfr {
        pd: u8,
        pg: Option<u8>,
        set_flags: bool,
    },
    /// `LDFF1*` (scalar plus scalar).
    Ldff1Reg {
        zt: u8,
        pg: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        msz: u8,
        signed: bool,
    },
    /// `LDNF1*` (scalar plus immediate).
    Ldnf1Imm {
        zt: u8,
        pg: u8,
        rn: u8,
        simm4: i8,
        esize: u8,
        msz: u8,
        signed: bool,
    },
    /// `INCP`/`DECP` and `SQINCP`/`UQINCP`/`SQDECP`/`UQDECP`: the number of active elements of `Pm`, added to or
    /// subtracted from a general register or every element of `Zdn`.
    PredCount {
        rdn: u8,
        pm: u8,
        esize: u8,
        vector: bool,
        dec: bool,
        /// `None` wraps (`INCP`/`DECP`), `Some(unsigned)` saturates.
        saturate: Option<bool>,
        /// For a saturating general-register form: on `Xdn`, otherwise on `Wdn`.
        sf: bool,
    },
    /// SVE2 `WHILEWR`/`WHILERW`: a predicate of the leading elements that one vector step may take without the accesses
    /// through the two pointers overlapping.
    WhileHazard {
        pd: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        /// `WHILERW`: the distance counts in both directions.
        read_after_write: bool,
    },
    DupElem {
        zd: u8,
        zn: u8,
        esize: u8,
        index: u8,
    },
    DupGpr {
        zd: u8,
        rn: u8,
        esize: u8,
    },
    LdrZ {
        zt: u8,
        rn: u8,
        simm9: i16,
    },
    StrZ {
        zt: u8,
        rn: u8,
        simm9: i16,
    },
    Ld1Reg {
        zt: u8,
        pg: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        /// log2 of the bytes moved to or from memory per element.
        msz: u8,
        /// Sign-extend (rather than zero-extend) into the element.
        signed: bool,
    },
    St1Reg {
        zt: u8,
        pg: u8,
        rn: u8,
        rm: u8,
        esize: u8,
        /// log2 of the bytes moved to or from memory per element.
        msz: u8,
    },
    Ld1Imm {
        zt: u8,
        pg: u8,
        rn: u8,
        simm4: i8,
        esize: u8,
        /// log2 of the bytes moved to or from memory per element.
        msz: u8,
        /// Sign-extend (rather than zero-extend) into the element.
        signed: bool,
    },
    St1Imm {
        zt: u8,
        pg: u8,
        rn: u8,
        simm4: i8,
        esize: u8,
        /// log2 of the bytes moved to or from memory per element.
        msz: u8,
    },
    Add {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Sub {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    PredInt {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        op: PredIntOp,
    },
    PredIntMla {
        zda: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        mad: bool,
        sub: bool,
    },
    Addv {
        vd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        unsigned: bool,
    },
    Fadd {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Fsub {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Fmul {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    PredFp {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        op: BinOp,
    },
    PredFma {
        zda: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        mad: bool,
        neg: bool,
        sub: bool,
    },
    IncDec {
        rd: u8,
        esize: u8,
        pattern: u8,
        mul: u8,
        dec: bool,
    },
    /// `INC`/`DEC<H|W|D>` and `SQINC`/`UQINC`/`SQDEC`/`UQDEC<H|W|D>` (vector): the element count of the pattern, times
    /// `mul`, is added to or subtracted from every element of `Zdn`.
    CountVec {
        zdn: u8,
        esize: u8,
        pattern: u8,
        mul: u8,
        dec: bool,
        /// `None` wraps (`INC`/`DEC`), `Some(unsigned)` saturates (`SQ*`/`UQ*`).
        saturate: Option<bool>,
    },
    /// `SQINC`/`UQINC`/`SQDEC`/`UQDEC<B|H|W|D>` (scalar): the same count, saturating, into a general register.
    CountSat {
        rdn: u8,
        esize: u8,
        pattern: u8,
        mul: u8,
        dec: bool,
        unsigned: bool,
        /// A 64-bit operation on `Xdn`; otherwise a 32-bit one on `Wdn`, then sign- or zero-extended into `Xdn`.
        sf: bool,
    },
    Index {
        zd: u8,
        esize: u8,
        op1_reg: bool,
        op2_reg: bool,
        op1: u8,
        op2: u8,
    },
    Sel {
        zd: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Movprfx {
        zd: u8,
        zn: u8,
    },
    MovprfxPred {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        merging: bool,
    },
    BitwiseUnpred {
        zd: u8,
        zn: u8,
        zm: u8,
        op: BitwiseOp,
    },
    BitwisePred {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        op: BitwiseOp,
    },
    BitwiseTernary {
        zdn: u8,
        zm: u8,
        zk: u8,
        op: TernaryOp,
    },
    /// SVE2 `SABA`/`UABA`: `Zda += |Zn - Zm|` per lane (signed or unsigned compare), wrapping.
    AbsDiffAccum {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
    },
    /// SVE2 predicated halving add/subtract (`SHADD`, `UHADD`, `SHSUB`, `UHSUB`, `SRHADD`, `URHADD`, `SHSUBR`,
    /// `UHSUBR`): `Zdn = (Zdn op Zm) >> 1` on the exact (widened) result, inactive lanes keep `Zdn`.
    HalvingPred {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        /// 0 = add, 1 = subtract, 2 = rounding add (adds 1 before the shift), 3 = reversed subtract (`Zm - Zdn`).
        kind: u8,
    },
    /// SVE2 predicated saturating add/subtract (`SQADD`, `UQADD`, `SQSUB`, `UQSUB`, `SUQADD`, `USQADD`, `SQSUBR`,
    /// `UQSUBR`): `Zdn = saturate(Zdn op Zm)`, inactive lanes keep `Zdn`.
    SatPred {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        /// Bits 18:16 of the word: 0 SQADD, 1 UQADD, 2 SQSUB, 3 UQSUB, 4 SUQADD, 5 USQADD, 6 SQSUBR, 7 UQSUBR.
        code: u8,
    },
    /// SVE2 predicated saturating/rounding shift by a register (`SRSHL`, `URSHL`, `SQSHL`, `UQSHL`, `SQRSHL`,
    /// `UQRSHL` and the reversed `..R` forms): the whole signed lane of the amount register is the shift (negative
    /// shifts right). Inactive lanes keep `Zdn`.
    ShiftPred {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        /// Bits 19:16 of the word, `Q N R U`: saturate, reversed (`Zm` is the value), round, unsigned.
        code: u8,
    },
    /// SVE2 predicated saturating/rounding shift by a fixed amount (`SQSHL`, `UQSHL`, `SQSHLU`, `SRSHR`,
    /// `URSHR`). Inactive lanes keep `Zdn`.
    SatShiftImm {
        zdn: u8,
        pg: u8,
        esize: u8,
        shift: u8,
        /// Bits 19:16 of the word: 6 SQSHL, 7 UQSHL, 12 SRSHR, 13 URSHR, 15 SQSHLU.
        code: u8,
    },
    /// SVE2 predicated pairwise `ADDP`, `SMAXP`, `UMAXP`, `SMINP`, `UMINP`. Even lanes combine a neighbouring pair
    /// of `Zdn`, odd lanes the same pair of `Zm`; inactive lanes keep `Zdn`.
    Pairwise {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        /// Bits 18:16 of the word: 1 ADDP, 4 SMAXP, 5 UMAXP, 6 SMINP, 7 UMINP.
        code: u8,
    },
    /// SVE2 predicated saturating absolute value / negate (`SQABS`, `SQNEG`): `Zd = saturate(|Zn|)` or
    /// `saturate(-Zn)` per active lane; inactive lanes keep `Zd`.
    SatUnary {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        neg: bool,
    },
    /// SVE2 unpredicated saturating doubling multiply returning the high half (`SQDMULH`, `SQRDMULH` with
    /// rounding): per lane `saturate((2 * Zn * Zm [+ 2^(bits-1)]) >> bits)`, signed.
    SatDoublingMulHigh {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        round: bool,
    },
    /// SVE2 unpredicated widening add or subtract (`SADDLB`/`SADDLT`/`UADDLB`/`UADDLT`, and with `sub` the
    /// `SSUBLB`/`SSUBLT`/`USUBLB`/`USUBLT`): each wide lane of `Zd` is the sum (or difference `Zn - Zm`) of the
    /// even (`top` false) or odd (`top` true) narrow lane of `Zn` and the same lane of `Zm`, both sign- or
    /// zero-extended. `esize` is the wide (result) size, 1..=3. With `wide` it is the add/subtract wide group
    /// (`SADDWB`..`USUBWT`): `Zn` is read at the wide size and only `Zm` is narrow.
    WideningAdd {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        top: bool,
        sub: bool,
        wide: bool,
    },
    /// SVE2 interleaved widening add or subtract (`SADDLBT`, and with `sub` `SSUBLBT`/`SSUBLTB`): each wide lane of
    /// `Zd` is the sum (or difference `Zn - Zm`) of two signed narrow lanes taken from opposite halves of `Zn` and
    /// `Zm`. With `tb` false the first source uses the even (bottom) lane and the second the odd (top) lane; with
    /// `tb` true the order is reversed. `esize` is the wide (result) size, 1..=3.
    WideningAddInterleaved {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        sub: bool,
        tb: bool,
    },
    /// SVE2 unpredicated widening multiply (`SMULLB`/`SMULLT`/`UMULLB`/`UMULLT`): each wide lane of `Zd` is the
    /// full product of the even (`top` false) or odd (`top` true) narrow lane of `Zn` and the same lane of `Zm`,
    /// both sign- or zero-extended (the product always fits, so there is no overflow). `esize` is the wide size, 1..=3.
    WideningMul {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        top: bool,
    },
    /// SVE2 unpredicated polynomial multiply long (`PMULLB`/`PMULLT`): each wide lane of `Zd` is the carryless product
    /// (polynomial over GF(2)) of the even (`top` false) or odd (`top` true) narrow lane of `Zn` and the same lane of
    /// `Zm`, at wide sizes 1 (H from B) and 3 (D from S) only. `esize` is the wide size.
    WideningPolyMul {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        top: bool,
    },
    /// SVE2 unpredicated widening absolute difference (`SABDLB`/`SABDLT`/`UABDLB`/`UABDLT`): each wide lane of `Zd`
    /// is `|Zn - Zm|` of the even (`top` false) or odd (`top` true) narrow lane, both sign- or zero-extended (the
    /// difference always fits the wide lane). `esize` is the wide size, 1..=3.
    WideningAbsDiff {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        top: bool,
    },
    /// SVE2 unpredicated widening absolute difference and accumulate (`SABALB`/`SABALT`/`UABALB`/`UABALT`): each wide
    /// lane of `Zda` gains `|Zn - Zm|` of the even (`top` false) or odd (`top` true) narrow lane, both sign- or
    /// zero-extended, with wrapping add. `esize` is the wide size, 1..=3.
    WideningAbsDiffAccum {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        top: bool,
    },
    /// SVE2 unpredicated widening multiply-accumulate (`SMLALB`/`SMLALT`/`UMLALB`/`UMLALT`, and the subtracting
    /// `SMLSLB`/`SMLSLT`/`UMLSLB`/`UMLSLT` when `sub`): each wide lane of `Zda` gains (or loses) the full product of
    /// the even (`top` false) or odd (`top` true) narrow lanes of `Zn` and `Zm`, both sign- or zero-extended, with a
    /// wrapping add. `esize` is the wide size, 1..=3.
    WideningMulAccum {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        signed: bool,
        top: bool,
        sub: bool,
    },
    /// SVE2 unpredicated saturating doubling widening multiply-accumulate (`SQDMLALB`/`SQDMLALT`, and the subtracting
    /// `SQDMLSLB`/`SQDMLSLT` when `sub`): `2 * a * b` of the even (`top` false) or odd (`top` true) signed narrow lanes
    /// of `Zn` and `Zm` is saturated to the signed wide size, then added to (or taken from) the `Zda` lane and saturated
    /// again. SVE does not set `FPSR.QC`. `esize` is the wide size, 1..=3.
    WideningDblMulAccum {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        top: bool,
        sub: bool,
    },
    /// SVE2 interleaved saturating doubling widening multiply-accumulate/subtract (`SQDMLALBT`, and with `sub`
    /// `SQDMLSLBT`): `2 * a * b` of the even (bottom) signed narrow lane of `Zn` and the odd (top) signed narrow lane
    /// of `Zm` is saturated to the signed wide size, then added to (or taken from) the `Zda` lane and saturated
    /// again. SVE does not set `FPSR.QC`. `esize` is the wide size, 1..=3.
    WideningDblMulAccumInterleaved {
        zda: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        sub: bool,
    },
    /// SVE2 unpredicated saturating doubling widening multiply (`SQDMULLB`/`SQDMULLT`): each wide lane of `Zd` is
    /// `2 * a * b` of the even (`top` false) or odd (`top` true) signed narrow lanes of `Zn` and `Zm`, saturated to the
    /// signed wide lane (only `MIN * MIN` overflows). SVE does not set `FPSR.QC`. `esize` is the wide size, 1..=3.
    WideningDblMul {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        top: bool,
    },
    /// SVE2 saturating extract narrow (`SQXTNB`/`SQXTNT`, `UQXTNB`/`UQXTNT`, `SQXTUNB`/`SQXTUNT`): each wide lane of
    /// `Zn` is saturated to half its width. Bottom forms write the even narrow lanes of `Zd` and zero the odd ones;
    /// top (`top` true) forms write the odd lanes and keep the even ones. `kind`: 0 signed to signed, 1 unsigned to
    /// unsigned, 2 signed to unsigned. SVE does not set `FPSR.QC`. `esize` is the wide size, 1..=3.
    SatExtractNarrow {
        zd: u8,
        zn: u8,
        esize: u8,
        kind: u8,
        top: bool,
    },
    /// SVE2 shift right narrow by immediate (`SHRNB` to `UQRSHRNT`, `SQSHRUNB`/`T`): each wide lane of `Zn` is shifted
    /// right by `shift` (1 to the narrow width) and written to half the width, placed like [`SveOp::SatExtractNarrow`].
    /// `opc` is the encoding field: bit 0 rounds; the other two bits are 0 signed to unsigned saturation, 1 truncate,
    /// 2 signed saturation, 3 unsigned saturation. SVE does not set `FPSR.QC`. `esize` is the wide size, 1..=3.
    ShiftRightNarrow {
        zd: u8,
        zn: u8,
        esize: u8,
        shift: u8,
        opc: u8,
        top: bool,
    },
    /// SVE2 add or subtract narrow, high part (`ADDHNB` to `RSUBHNT`): wide lanes of `Zn` and `Zm` are added or
    /// subtracted modulo the wide width (rounding adds half of a narrow unit first) and the high half is kept, placed
    /// like [`SveOp::SatExtractNarrow`]. `esize` is the wide size, 1..=3.
    AddSubNarrowHigh {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        sub: bool,
        round: bool,
        top: bool,
    },
    /// SVE2 shift left long (`SSHLLB`/`T`, `USHLLB`/`T`): the even (`B`) or odd (`T`) narrow lanes of `Zn` are
    /// widened and shifted left by `shift` (0 to the narrow width - 1). `esize` is the wide size, 1..=3.
    ShiftLeftLong {
        zd: u8,
        zn: u8,
        esize: u8,
        shift: u8,
        signed: bool,
        top: bool,
    },
    /// SVE2 shift right and accumulate (`SSRA`, `USRA`, `SRSRA`, `URSRA`): each lane of `Zn` is shifted right by
    /// `shift` (1 to the lane width), optionally rounded, and added to `Zda`, wrapping.
    ShiftRightAccum {
        zda: u8,
        zn: u8,
        esize: u8,
        shift: u8,
        signed: bool,
        round: bool,
    },
    /// SVE2 shift and insert (`SRI`, `SLI`): each lane of `Zn` is shifted (right 1 to the lane width, or left 0 to
    /// the width - 1) and written into `Zd`, which keeps the bits the shifted lane does not reach.
    ShiftInsert {
        zd: u8,
        zn: u8,
        esize: u8,
        shift: u8,
        left: bool,
    },
    PredShiftImm {
        zdn: u8,
        pg: u8,
        esize: u8,
        shift: u8,
        kind: ShiftKind,
    },
    Pfalse {
        pd: u8,
    },
    Ptest {
        pg: u8,
        pn: u8,
    },
    PredLogic {
        pd: u8,
        pg: u8,
        pn: u8,
        pm: u8,
        op: PredLogicOp,
        set_flags: bool,
    },
    IntCmpReg {
        pd: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        op: IntCmpOp,
    },
    IntCmpImm {
        pd: u8,
        pg: u8,
        zn: u8,
        imm: i64,
        esize: u8,
        op: IntCmpOp,
    },
    FpCmp {
        pd: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        op: FpCmpOp,
    },
    LdrP {
        pt: u8,
        rn: u8,
        simm9: i16,
    },
    StrP {
        pt: u8,
        rn: u8,
        simm9: i16,
    },
    DupImm {
        zd: u8,
        esize: u8,
        imm: i32,
    },
    CpyImm {
        zd: u8,
        pg: u8,
        esize: u8,
        imm: i32,
        merging: bool,
    },
    PredIntUnary {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        neg: bool,
    },
    PredFpUnary {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        neg: bool,
    },
    /// `LD1R*`: load one element and repeat it in every active lane (zeroing). `imm` counts elements of `msz`.
    Ld1Broadcast {
        zt: u8,
        pg: u8,
        rn: u8,
        imm: u8,
        esize: u8,
        msz: u8,
        signed: bool,
    },
    /// SVE2 `HISTSEG`: for each byte of `Zn`, how often it occurs among the bytes of `Zm` in the same quadword.
    HistSeg {
        zd: u8,
        zn: u8,
        zm: u8,
    },
    /// SVE2 `HISTCNT` (S and D): for each active lane of `Zn`, how many active lanes of `Zm` up to it are equal.
    HistCnt {
        zd: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    /// SVE2 `MATCH` and `NMATCH` (B and H): which active lanes of `Zn` occur in the same quadword of `Zm`.
    Match {
        pd: u8,
        pg: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        negate: bool,
    },
    /// `LD1*` and `LDFF1*` gather: each active lane loads from its own address (zeroing).
    Gather {
        zt: u8,
        pg: u8,
        address: VectorAddress,
        esize: u8,
        msz: u8,
        signed: bool,
        first_fault: bool,
    },
    /// `ST1*` scatter: each active lane stores to its own address. Nothing is written if any of them faults.
    Scatter {
        zt: u8,
        pg: u8,
        address: VectorAddress,
        esize: u8,
        msz: u8,
    },
    /// `ORV`, `EORV`, `ANDV`: combine the active lanes into a scalar.
    BitReduce {
        vd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        kind: BitReduceKind,
    },
    /// `LASTA`/`LASTB` take the element after or at the last active one. `CLASTA`/`CLASTB` (`conditional`) keep the
    /// destination's value when nothing is active, and also have a form that fills a vector.
    Last {
        rdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        after: bool,
        conditional: bool,
        dest: LastDest,
    },
    /// `CPY` (`MOV Zd.<T>, Pg/M, <R><n|SP>` or `<V><n>`): write a scalar to the active lanes. `simd` takes the
    /// value from `Vn`, otherwise from `Xn|SP`.
    CpyScalar {
        zd: u8,
        pg: u8,
        rn: u8,
        esize: u8,
        simd: bool,
    },
    /// SVE2 unpredicated `MUL`, `SMULH`, `UMULH`, and `SQADD`, `UQADD`, `SQSUB`, `UQSUB` (vectors).
    VecInt {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        op: VecIntOp,
    },
    /// SVE2 `TBL` with a two-register table (`Zn`, `Zn+1`): an index past both gives zero.
    Tbl2 {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    /// SVE2 `TBX`: like `TBL`, but an index past the table leaves the lane of `Zd`.
    Tbx {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    /// `LD2`/`LD3`/`LD4` (B, H, W, D): load `nregs` registers, one lane each from consecutive elements (zeroing).
    LdStruct {
        zt: u8,
        pg: u8,
        rn: u8,
        offset: ScalarOffset,
        msz: u8,
        nregs: u8,
    },
    /// `ST2`/`ST3`/`ST4`: store one lane of each of `nregs` registers to consecutive elements. An immediate offset
    /// counts `nregs` vector lengths.
    StStruct {
        zt: u8,
        pg: u8,
        rn: u8,
        offset: ScalarOffset,
        msz: u8,
        nregs: u8,
    },
    /// `LD1RQB`/`H`/`W`/`D`: load one quadword under a predicate and repeat it along the vector. The offset is
    /// `simm4 * 16` bytes or `Xm` elements.
    Ld1Quadword {
        zt: u8,
        pg: u8,
        rn: u8,
        offset: ScalarOffset,
        msz: u8,
    },
    /// `ASR`/`LSR`/`LSL` by vector, their reversed forms, and the forms with 64-bit shift amounts (predicated).
    PredShiftVec {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        kind: ShiftKind,
        wide: bool,
        reversed: bool,
    },
    /// `SXTB` to `UXTW`, `CLS`, `CLZ`, `CNT`, `CNOT`, `NOT`, `REVB`, `REVH`, `REVW` and `RBIT` (predicated, merging).
    PredUnary {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        op: UnaryOp,
    },
    PredFpSqrt {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
    },
    /// Predicated (`Pg/M`) conversion. `src` and `dst` are log2 element sizes in bytes (1 = half, 2 = single,
    /// 3 = double). The operation works on containers of the wider of the two sizes.
    Cvt {
        zd: u8,
        pg: u8,
        zn: u8,
        kind: CvtKind,
        dst: u8,
        src: u8,
    },
    PredFpMinMax {
        zdn: u8,
        pg: u8,
        zm: u8,
        esize: u8,
        kind: FpMinMaxKind,
    },
    IntReduce {
        vd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        kind: IntReduceKind,
    },
    FpReduce {
        vd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        kind: FpReduceKind,
    },
    Cntp {
        rd: u8,
        pg: u8,
        pn: u8,
        esize: u8,
    },
    Compact {
        zd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
    },
    Brk {
        pd: u8,
        pg: u8,
        pn: u8,
        before: bool,
        merging: bool,
        set_flags: bool,
    },
    Perm {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
        kind: PermKind,
    },
    PermPred {
        pd: u8,
        pn: u8,
        pm: u8,
        esize: u8,
        kind: PermKind,
    },
    Ext {
        zdn: u8,
        zm: u8,
        imm: u8,
    },
    Tbl {
        zd: u8,
        zn: u8,
        zm: u8,
        esize: u8,
    },
    Rev {
        zd: u8,
        zn: u8,
        esize: u8,
    },
    RevPred {
        pd: u8,
        pn: u8,
        esize: u8,
    },
    /// `SUNPKLO`/`SUNPKHI`/`UUNPKLO`/`UUNPKHI`: the low or high half of `Zn`'s narrow elements, widened into `Zd`.
    Unpack {
        zd: u8,
        zn: u8,
        /// Destination element size.
        esize: u8,
        unsigned: bool,
        hi: bool,
    },
    /// `PUNPKLO`/`PUNPKHI`: the low or high half of `Pn`'s bits, each widened to a halfword predicate element.
    PredUnpack {
        pd: u8,
        pn: u8,
        hi: bool,
    },
    /// `ADD`/`SUB`/`SUBR`/`SQADD`/`UQADD`/`SQSUB`/`UQSUB` (unsigned `imm8`, optionally `LSL #8`, already applied),
    /// `SMAX`/`SMIN`/`MUL` (signed `imm8`) and `UMAX`/`UMIN` (unsigned `imm8`). Unpredicated.
    IntImm {
        zdn: u8,
        esize: u8,
        op: IntImmOp,
        imm: i32,
    },
    /// Unpredicated `AND`/`ORR`/`EOR Zdn, Zdn, #bitmask`; `imm` is the decoded 64-bit pattern.
    LogicalImm {
        zdn: u8,
        op: BitwiseOp,
        imm: u64,
    },
    /// `DUPM` and `FDUP` (`FMOV Zd.<T>, #imm`): the 64-bit pattern repeated across the vector.
    DupPattern {
        zd: u8,
        imm: u64,
    },
    /// `FCPY` (`FMOV Zd.<T>, Pg/M, #imm`): `imm` is the expanded element; inactive lanes keep `Zd`.
    FcpyImm {
        zd: u8,
        pg: u8,
        esize: u8,
        imm: u64,
    },
    /// Unpredicated `LSL`/`LSR`/`ASR Zd.<T>, Zn.<T>, #shift` (right shifts 1 to the lane width, left 0 to width - 1).
    ShiftImm {
        zd: u8,
        zn: u8,
        esize: u8,
        shift: u8,
        kind: ShiftKind,
    },
    /// `ASRD`: each active lane is divided by `2^shift`, signed, rounding toward zero; inactive lanes keep `Zdn`.
    Asrd {
        zdn: u8,
        pg: u8,
        esize: u8,
        shift: u8,
    },
    /// Predicated (`Pg/M`) FP arithmetic with a fixed constant; `imm` is the constant in the element format.
    PredFpImm {
        zdn: u8,
        pg: u8,
        esize: u8,
        op: FpImmOp,
        imm: u64,
    },
    /// `FCM<cc> Pd.<T>, Pg/Z, Zn.<T>, #0.0`. Leaves NZCV alone.
    FpCmpZero {
        pd: u8,
        pg: u8,
        zn: u8,
        esize: u8,
        op: FpZeroCmpOp,
    },
}

fn sign_extend(val: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((val << shift) as i32) >> shift
}

fn sign_extend_u64(val: u64, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((val << shift) as i64) >> shift
}

fn lane_mask(bits: u32) -> u64 {
    if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 }
}

/// Arm `SatQ(Int(value) + delta, bits, unsigned)`: the low `bits` bits of `value` read as a signed or unsigned
/// integer, `delta` added, the sum clamped to that type's range.
fn sat_add(value: u64, delta: i128, bits: u32, unsigned: bool) -> u64 {
    let mask = lane_mask(bits);
    let (x, min, max) = if unsigned {
        (i128::from(value & mask), 0, i128::from(mask))
    } else {
        let x = sign_extend_u64(value & mask, bits);
        (i128::from(x), -(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    };
    (x + delta).clamp(min, max) as u64 & mask
}

/// `SDIV` of one lane: division by zero gives zero, and the most negative value divided by -1 gives itself.
fn signed_div(a: u64, b: u64, bits: u32) -> u64 {
    match sign_extend_u64(b, bits) {
        0 => 0,
        divisor => sign_extend_u64(a, bits).wrapping_div(divisor) as u64 & lane_mask(bits),
    }
}

/// One lane shifted by an unsigned element amount: at `bits` or more, `LSL`/`LSR` give zero and `ASR` the sign.
fn shift_by_amount(kind: ShiftKind, x: u64, amount: u64, bits: u32) -> u64 {
    let s = amount.min(64) as u32;
    let r = match kind {
        ShiftKind::Lsl if s < bits => x << s,
        ShiftKind::Lsr if s < bits => x >> s,
        ShiftKind::Lsl | ShiftKind::Lsr => 0,
        ShiftKind::Asr => (sign_extend_u64(x, bits) >> s.min(bits - 1)) as u64,
    };
    r & lane_mask(bits)
}

/// One lane of a predicated unary operation; `x` holds the `bits`-bit source lane.
fn unary_lane(op: UnaryOp, x: u64, bits: u32) -> u64 {
    let mask = lane_mask(bits);
    let signed = |from: u32| sign_extend_u64(x & lane_mask(from), from) as u64 & mask;
    // Reverses the order of the `chunk`-bit pieces of the lane.
    let reverse = |chunk: u32| {
        let n = bits / chunk;
        (0..n).fold(0, |out, k| {
            out | ((x >> (k * chunk)) & lane_mask(chunk)) << ((n - 1 - k) * chunk)
        })
    };
    match op {
        UnaryOp::Sxtb => signed(8),
        UnaryOp::Uxtb => x & 0xFF,
        UnaryOp::Sxth => signed(16),
        UnaryOp::Uxth => x & 0xFFFF,
        UnaryOp::Sxtw => signed(32),
        UnaryOp::Uxtw => x & 0xFFFF_FFFF,
        UnaryOp::Cls => {
            // The number of bits below the sign bit that equal it.
            let s = sign_extend_u64(x, bits);
            u64::from((s ^ (s >> 63)).leading_zeros() - (64 - bits) - 1)
        }
        UnaryOp::Clz => u64::from(x.leading_zeros() - (64 - bits)),
        UnaryOp::Cnt => u64::from(x.count_ones()),
        UnaryOp::Cnot => u64::from(x == 0),
        UnaryOp::Not => !x & mask,
        UnaryOp::Revb => reverse(8),
        UnaryOp::Revh => reverse(16),
        UnaryOp::Revw => reverse(32),
        UnaryOp::Rbit => reverse(1),
    }
}

/// One lane of an SVE2 shift by register: `a` shifted left by `by` (negative: right), optionally rounded on the
/// right shift and saturated on the left shift; returns the low `bits` bits.
fn shift_lane(a: u64, by: i64, bits: u32, sat: bool, round: bool, unsigned: bool) -> u64 {
    let v = if unsigned {
        i128::from(a)
    } else {
        i128::from(sign_extend_u64(a, bits))
    };
    let width = i64::from(bits);
    let mut r = if by >= width {
        // Every bit leaves the lane: the low bits are zero, and any non-zero value saturates.
        if sat { v.signum() << 100 } else { 0 }
    } else if by >= 0 {
        // At most a 64-bit value shifted by 63, which fits i128.
        v << by
    } else {
        // Shifting by more than `bits + 1` gives the same answer as `bits + 1`.
        let n = by.max(-(width + 1)).unsigned_abs();
        let bias = if round { 1i128 << (n - 1) } else { 0 };
        (v + bias) >> n
    };
    if sat {
        let (lo, hi) = if unsigned {
            (0, (1i128 << bits) - 1)
        } else {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        };
        r = r.clamp(lo, hi);
    }
    (r as u64) & lane_mask(bits)
}

/// `(msz, esize, signed)` for the 4-bit `dtype` field of a contiguous `LD1` (all 16 values are allocated).
fn ld1_dtype(dtype: u32) -> (u8, u8, bool) {
    let (hi, lo) = ((dtype >> 2) as u8, (dtype & 3) as u8);
    if lo >= hi {
        (hi, lo, false) // LD1B/H/W/D, zero-extending
    } else {
        (3 - hi, 3 - lo, true) // LD1SW, LD1SH, LD1SB
    }
}

/// The gather loads and scatter stores with vector addresses. Bit 13 of a load selects the first-faulting form,
/// which is not decoded.
fn gather_scatter(raw: u32) -> Option<SveOp> {
    let zt = (raw & 31) as u8;
    let pg = ((raw >> 10) & 7) as u8;
    let msz = ((raw >> 23) & 3) as u8;
    let (bit22, bit21, bit15) = ((raw >> 22) & 1, (raw >> 21) & 1, (raw >> 15) & 1);
    let field5 = ((raw >> 5) & 31) as u8;
    let field16 = ((raw >> 16) & 31) as u8;
    let offsets = |extend, scaled| VectorAddress::Offsets {
        rn: field5,
        zm: field16,
        extend,
        scaled,
    };
    let bases = VectorAddress::Bases {
        zn: field5,
        imm: field16,
    };
    let extend32 = |xs: u32| {
        if xs == 0 {
            OffsetExtend::Uxtw
        } else {
            OffsetExtend::Sxtw
        }
    };
    match raw >> 25 {
        // Loads of S lanes (0x84, 0x85) and D lanes (0xC4, 0xC5).
        // Bit 13 selects the first-faulting form.
        top @ (0x42 | 0x62) => {
            let esize = if top == 0x42 { 2 } else { 3 };
            // `LDNT1*` (vector plus scalar): bit 15 set and bits 22:21 both clear.
            if bit15 == 1 && bit22 == 0 && bit21 == 0 {
                let signed = match (esize, (raw >> 13) & 3) {
                    (_, 0) => true,
                    (2, 1) | (3, 2) => false,
                    _ => return None,
                };
                if msz > esize || (signed && msz == esize) {
                    return None;
                }
                return Some(SveOp::Gather {
                    zt,
                    pg,
                    address: VectorAddress::BaseScalar {
                        zn: field5,
                        rm: field16,
                    },
                    esize,
                    msz,
                    signed,
                    first_fault: false,
                });
            }
            let signed = (raw >> 14) & 1 == 0;
            if msz > esize || (signed && msz == esize) {
                return None;
            }
            let address = match (bit15, bit22, bit21) {
                // 32-bit offsets; a scaled byte load does not exist.
                (0, xs, scaled) if scaled == 0 || msz != 0 => offsets(extend32(xs), scaled != 0),
                (1, 0, 1) => bases,
                (1, 1, scaled) if esize == 3 && (scaled == 0 || msz != 0) => offsets(OffsetExtend::Lsl, scaled != 0),
                _ => return None,
            };
            Some(SveOp::Gather {
                zt,
                pg,
                address,
                esize,
                msz,
                signed,
                first_fault: (raw >> 13) & 1 != 0,
            })
        }
        // Stores (0xE4, 0xE5): bits 15:13 are 1x0 for 32-bit offsets and 101 for 64-bit offsets or vector bases.
        // `STNT1*` (vector plus scalar): bits 15:13 are 001 and bit 21 is clear; bit 22 picks S lanes.
        0x72 if (raw >> 13) & 7 == 1 && bit21 == 0 => {
            let esize = if bit22 == 1 { 2 } else { 3 };
            (msz <= esize).then_some(SveOp::Scatter {
                zt,
                pg,
                address: VectorAddress::BaseScalar {
                    zn: field5,
                    rm: field16,
                },
                esize,
                msz,
            })
        }
        0x72 if bit15 == 1 => {
            let (esize, address) = if (raw >> 13) & 1 == 0 {
                let xs = (raw >> 14) & 1;
                let scaled = bit21 != 0;
                if scaled && msz == 0 {
                    return None;
                }
                (if bit22 == 0 { 3 } else { 2 }, offsets(extend32(xs), scaled))
            } else if (raw >> 14) & 1 == 0 {
                match (bit22, bit21) {
                    (0, 0) => (3, offsets(OffsetExtend::Lsl, false)),
                    (0, 1) if msz != 0 => (3, offsets(OffsetExtend::Lsl, true)),
                    (1, 0) => (3, bases),
                    (1, 1) => (2, bases),
                    _ => return None,
                }
            } else {
                return None;
            };
            (msz <= esize).then_some(SveOp::Scatter {
                zt,
                pg,
                address,
                esize,
                msz,
            })
        }
        _ => None,
    }
}

/// `VFPExpandImm`: the floating-point value of `imm8` in the element format of `esize` (1 half, 2 single, 3 double).
fn vfp_expand_imm(imm8: u32, esize: u8) -> u64 {
    let (ebits, fbits) = match esize {
        1 => (5, 10),
        2 => (8, 23),
        _ => (11, 52),
    };
    let b = u64::from((imm8 >> 6) & 1);
    let exp = (b ^ 1) << (ebits - 1) | (b * ((1u64 << (ebits - 3)) - 1)) << 2 | u64::from((imm8 >> 4) & 3);
    u64::from(imm8 >> 7) << (ebits + fbits) | exp << fbits | u64::from(imm8 & 15) << (fbits - 4)
}

/// Data processing with an immediate operand: integer arithmetic, bitmask logicals and `DUPM`, `FDUP`/`FCPY`,
/// unpredicated shifts and `ASRD`, predicated FP arithmetic with a constant and FP compares with zero. Reserved
/// words return `None` (the accepted set was compared word by word with `qemu-aarch64` 8.2.2).
fn decode_immediate(raw: u32) -> Option<SveOp> {
    let esize = ((raw >> 22) & 3) as u8;
    let zd = (raw & 31) as u8;
    let zn = ((raw >> 5) & 31) as u8;
    let imm8 = (raw >> 5) & 0xFF;
    // ADD/SUB/SUBR/SQADD/UQADD/SQSUB/UQSUB: 0x25 | size | 100 | opc[18:16] | 11 | sh[13] | imm8 | Zdn.
    if (raw & 0xFF38_C000) == 0x2520_C000 {
        let sh = (raw >> 13) & 1;
        let op = match (raw >> 16) & 7 {
            0 => IntImmOp::Add,
            1 => IntImmOp::Sub,
            3 => IntImmOp::Subr,
            4 => IntImmOp::Sqadd,
            5 => IntImmOp::Uqadd,
            6 => IntImmOp::Sqsub,
            7 => IntImmOp::Uqsub,
            _ => return None,
        };
        if esize == 0 && sh == 1 {
            return None;
        }
        let imm = (imm8 << (8 * sh)) as i32;
        return Some(SveOp::IntImm {
            zdn: zd,
            esize,
            op,
            imm,
        });
    }
    // SMAX/UMAX/SMIN/UMIN: 0x25 | size | 1010 | opc[17:16] | 110 | imm8 | Zdn. MUL is bits[21:16] = 110000.
    if (raw & 0xFF3C_E000) == 0x2528_C000 || (raw & 0xFF3F_E000) == 0x2530_C000 {
        let op = match (raw >> 16) & 0x1F {
            8 => IntImmOp::Smax,
            9 => IntImmOp::Umax,
            10 => IntImmOp::Smin,
            11 => IntImmOp::Umin,
            _ => IntImmOp::Mul,
        };
        let imm = if matches!(op, IntImmOp::Umax | IntImmOp::Umin) {
            imm8 as i32
        } else {
            sign_extend(imm8, 8)
        };
        return Some(SveOp::IntImm {
            zdn: zd,
            esize,
            op,
            imm,
        });
    }
    // FDUP: 0x25 | size | 111001 | 110 | imm8 | Zd.
    if (raw & 0xFF3F_E000) == 0x2539_C000 {
        return (esize != 0).then(|| SveOp::DupPattern {
            zd,
            imm: broadcast_u64(vfp_expand_imm(imm8, esize), esize) as u64,
        });
    }
    // FCPY: 0x05 | size | 01 | Pg[19:16] | 110 | imm8 | Zd.
    if (raw & 0xFF30_E000) == 0x0510_C000 {
        return (esize != 0).then(|| SveOp::FcpyImm {
            zd,
            pg: ((raw >> 16) & 15) as u8,
            esize,
            imm: vfp_expand_imm(imm8, esize),
        });
    }
    // ORR/EOR/AND/DUPM: 0x05 | opc[23:22] | 0000 | imm13 (N:immr:imms) | Zdn.
    if (raw & 0xFF3C_0000) == 0x0500_0000 {
        let imm13 = (raw >> 5) & 0x1FFF;
        let imm = decode_bit_mask(true, (imm13 >> 12) as u8, (imm13 & 63) as u8, ((imm13 >> 6) & 63) as u8)?;
        let op = match esize {
            0 => BitwiseOp::Orr,
            1 => BitwiseOp::Eor,
            2 => BitwiseOp::And,
            _ => return Some(SveOp::DupPattern { zd, imm }),
        };
        return Some(SveOp::LogicalImm { zdn: zd, op, imm });
    }
    // Unpredicated shift by immediate: 0x04 | tszh[23:22] | 1 | tszl[20:19] | imm3[18:16] | 1001 | opc[11:10] | Zn |
    // Zd. tsz = tszh:tszl names the lane size by its top set bit (0 is not one); opc 10 is unallocated.
    if (raw & 0xFF20_F000) == 0x0420_9000 {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 19) & 3);
        let kind = match (raw >> 10) & 3 {
            0 => ShiftKind::Asr,
            1 => ShiftKind::Lsr,
            3 => ShiftKind::Lsl,
            _ => return None,
        };
        if tsz == 0 {
            return None;
        }
        let log = tsz.ilog2();
        let (bits, tsz_imm) = (8u32 << log, (tsz << 3) | ((raw >> 16) & 7));
        let shift = if kind == ShiftKind::Lsl {
            tsz_imm - bits
        } else {
            2 * bits - tsz_imm
        };
        return Some(SveOp::ShiftImm {
            zd,
            zn,
            esize: log as u8,
            shift: shift as u8,
            kind,
        });
    }
    // ASRD: 0x04 | tszh[23:22] | 000100 | 100 | Pg | tszl[9:8] | imm3[7:5] | Zdn.
    if (raw & 0xFF3F_E000) == 0x0404_8000 {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 8) & 3);
        if tsz == 0 {
            return None;
        }
        let log = tsz.ilog2();
        let tsz_imm = (tsz << 3) | ((raw >> 5) & 7);
        return Some(SveOp::Asrd {
            zdn: zd,
            pg: ((raw >> 10) & 7) as u8,
            esize: log as u8,
            shift: ((16u32 << log) - tsz_imm) as u8,
        });
    }
    // Predicated FP arithmetic with a constant: 0x65 | size | 011 | opc[18:16] | 100 | Pg | 0000 | i1[5] | Zdn.
    if (raw & 0xFF38_E3C0) == 0x6518_8000 {
        // (operation, constant for i1 = 0, constant for i1 = 1) as `VFPExpandImm` codes; `None` is +0.0.
        let (op, low, high) = match (raw >> 16) & 7 {
            0 => (FpImmOp::Add, Some(0x60), 0x70),  // #0.5, #1.0
            1 => (FpImmOp::Sub, Some(0x60), 0x70),  // #0.5, #1.0
            2 => (FpImmOp::Mul, Some(0x60), 0x00),  // #0.5, #2.0
            3 => (FpImmOp::Subr, Some(0x60), 0x70), // #0.5, #1.0
            4 => (FpImmOp::Maxnm, None, 0x70),      // #0.0, #1.0
            5 => (FpImmOp::Minnm, None, 0x70),      // #0.0, #1.0
            6 => (FpImmOp::Max, None, 0x70),        // #0.0, #1.0
            _ => (FpImmOp::Min, None, 0x70),        // #0.0, #1.0
        };
        let code = if (raw >> 5) & 1 == 0 { low } else { Some(high) };
        return (esize != 0).then(|| SveOp::PredFpImm {
            zdn: zd,
            pg: ((raw >> 10) & 7) as u8,
            esize,
            op,
            imm: code.map_or(0, |c| vfp_expand_imm(c, esize)),
        });
    }
    // FP compare with zero: 0x65 | size | 0100 | eq[17] | lt[16] | 001 | Pg | Zn | ne[4] | Pd.
    if (raw & 0xFF3C_E000) == 0x6510_2000 {
        let op = match ((raw >> 16) & 3, (raw >> 4) & 1) {
            (0, 0) => FpZeroCmpOp::Ge,
            (0, 1) => FpZeroCmpOp::Gt,
            (1, 0) => FpZeroCmpOp::Lt,
            (1, 1) => FpZeroCmpOp::Le,
            (2, 0) => FpZeroCmpOp::Eq,
            (3, 0) => FpZeroCmpOp::Ne,
            _ => return None,
        };
        return (esize != 0).then_some(SveOp::FpCmpZero {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn,
            esize,
            op,
        });
    }
    None
}

/// Decode a 32-bit instruction word into an [`SveOp`] if it belongs to the implemented subset.
pub fn decode(raw: u32) -> Option<SveOp> {
    if let Some(op) = maths::decode(raw) {
        return Some(op);
    }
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
    if (raw & 0xFFE0_F800) == 0x0420_5000 || (raw & 0xFFE0_F800) == 0x0460_5000 {
        return Some(SveOp::Addvl {
            rd: (raw & 31) as u8,
            rn: ((raw >> 16) & 31) as u8,
            imm6: sign_extend((raw >> 5) & 0x3F, 6) as i8,
            pl: ((raw >> 22) & 1) != 0,
        });
    }
    if (raw & 0xFF3E_FC10) == 0x2518_E000 {
        return Some(SveOp::Ptrue {
            pd: (raw & 15) as u8,
            esize: ((raw >> 22) & 3) as u8,
            pattern: ((raw >> 5) & 31) as u8,
            set_flags: ((raw >> 16) & 1) != 0,
        });
    }
    if raw == 0x252C_9000 {
        return Some(SveOp::SetFfr);
    }
    if (raw & 0xFFFF_FE1F) == 0x2528_9000 {
        return Some(SveOp::WrFfr {
            pn: ((raw >> 5) & 15) as u8,
        });
    }
    if (raw & 0xFFFF_FFF0) == 0x2519_F000 {
        return Some(SveOp::RdFfr {
            pd: (raw & 15) as u8,
            pg: None,
            set_flags: false,
        });
    }
    if (raw & 0xFFBF_FE10) == 0x2518_F000 {
        return Some(SveOp::RdFfr {
            pd: (raw & 15) as u8,
            pg: Some(((raw >> 5) & 15) as u8),
            set_flags: (raw >> 22) & 1 != 0,
        });
    }
    // `INCP`/`DECP` (bit 18 set, direction in bit 16) and the saturating forms (direction bit 17, unsigned bit 16),
    // on a vector (bit 11 clear; not `.B`) or a general register.
    if (raw & 0xFF38_F200) == 0x2528_8000 {
        let esize = ((raw >> 22) & 3) as u8;
        let wraps = (raw >> 18) & 1 != 0;
        let vector = (raw >> 11) & 1 == 0;
        let sf = (raw >> 10) & 1 != 0;
        let (d, u) = ((raw >> 17) & 1 != 0, (raw >> 16) & 1 != 0);
        if (wraps && d) || (vector && (esize == 0 || sf)) || (wraps && !vector && sf) {
            return None;
        }
        return Some(SveOp::PredCount {
            rdn: (raw & 31) as u8,
            pm: ((raw >> 5) & 15) as u8,
            esize,
            vector,
            dec: if wraps { u } else { d },
            saturate: (!wraps).then_some(u),
            sf: wraps || sf,
        });
    }
    // SVE2 `WHILEWR` (bit 4 clear) and `WHILERW`.
    if (raw & 0xFF20_FC00) == 0x2520_3000 {
        return Some(SveOp::WhileHazard {
            pd: (raw & 15) as u8,
            rn: ((raw >> 5) & 31) as u8,
            rm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            read_after_write: (raw >> 4) & 1 != 0,
        });
    }
    if (raw & 0xFF20_E000) == 0x2520_0000 {
        return Some(SveOp::While {
            pd: (raw & 15) as u8,
            rn: ((raw >> 5) & 31) as u8,
            rm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            sf: ((raw >> 12) & 1) != 0,
            unsigned: ((raw >> 11) & 1) != 0,
            eq: ((raw >> 4) & 1) != 0,
            down: ((raw >> 10) & 1) == 0,
        });
    }
    if (raw & 0xFF20_FC00) == 0x0520_2000 {
        let imm7 = (((raw >> 22) & 3) << 5) | ((raw >> 16) & 0x1F);
        if imm7 != 0 {
            let esize = imm7.trailing_zeros() as u8;
            if esize <= 4 {
                return Some(SveOp::DupElem {
                    zd: (raw & 31) as u8,
                    zn: ((raw >> 5) & 31) as u8,
                    esize,
                    index: (imm7 >> (esize + 1)) as u8,
                });
            }
        }
        return None;
    }
    if (raw & 0xFF3F_FC00) == 0x0520_3800 {
        return Some(SveOp::DupGpr {
            zd: (raw & 31) as u8,
            rn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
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
    // `LDFF1` (scalar plus scalar, `Rm` may be `XZR`) and `LDNF1` (scalar plus immediate).
    let first_fault = (raw & 0xFE00_E000) == 0xA400_6000;
    if first_fault || (raw & 0xFE10_E000) == 0xA410_A000 {
        let (msz, esize, signed) = ld1_dtype((raw >> 21) & 0xF);
        let (zt, pg, rn) = ((raw & 31) as u8, ((raw >> 10) & 7) as u8, ((raw >> 5) & 31) as u8);
        return Some(if first_fault {
            let rm = ((raw >> 16) & 31) as u8;
            SveOp::Ldff1Reg {
                zt,
                pg,
                rn,
                rm,
                esize,
                msz,
                signed,
            }
        } else {
            let simm4 = sign_extend((raw >> 16) & 0xF, 4) as i8;
            SveOp::Ldnf1Imm {
                zt,
                pg,
                rn,
                simm4,
                esize,
                msz,
                signed,
            }
        });
    }
    // Contiguous LD1/ST1: scalar+scalar (`..._4000`) and scalar+immediate (`LD1` `..._A000`, `ST1` `..._E000`).
    let reg_form = (raw & 0xFE00_E000) == 0xA400_4000 || (raw & 0xFE00_E000) == 0xE400_4000;
    if reg_form || (raw & 0xFE10_E000) == 0xA400_A000 || (raw & 0xFE10_E000) == 0xE400_E000 {
        let store = (raw >> 30) & 1 != 0;
        let (msz, esize, signed) = if store {
            let (msz, esize) = (((raw >> 23) & 3) as u8, ((raw >> 21) & 3) as u8);
            if esize < msz {
                return None;
            }
            (msz, esize, false)
        } else {
            ld1_dtype((raw >> 21) & 0xF)
        };
        let rm = ((raw >> 16) & 31) as u8;
        if reg_form && rm == 31 {
            return None;
        }
        let simm4 = sign_extend((raw >> 16) & 0xF, 4) as i8;
        let pg = ((raw >> 10) & 7) as u8;
        let rn = ((raw >> 5) & 31) as u8;
        let zt = (raw & 31) as u8;
        return Some(match (store, reg_form) {
            (false, true) => SveOp::Ld1Reg {
                zt,
                pg,
                rn,
                rm,
                esize,
                msz,
                signed,
            },
            (true, true) => SveOp::St1Reg {
                zt,
                pg,
                rn,
                rm,
                esize,
                msz,
            },
            (false, false) => SveOp::Ld1Imm {
                zt,
                pg,
                rn,
                simm4,
                esize,
                msz,
                signed,
            },
            (true, false) => SveOp::St1Imm {
                zt,
                pg,
                rn,
                simm4,
                esize,
                msz,
            },
        });
    }
    // LD2-LD4 and ST2-ST4. Bits 22:21 hold the register count less one. 00 there is the non-temporal `LDNT1`/`STNT1`:
    // one register, and the hint has no effect on the result.
    let structured = (raw & 0xFE00_0000) == 0xA400_0000 || (raw & 0xFE00_0000) == 0xE400_0000;
    if structured {
        let store = (raw >> 30) & 1 != 0;
        let rm = ((raw >> 16) & 31) as u8;
        let offset = match (store, (raw >> 13) & 7) {
            // Scalar plus immediate: bit 20 is 0 in the loads and 1 in the stores.
            (_, 7) if ((raw >> 20) & 1 != 0) == store => {
                Some(ScalarOffset::Imm(sign_extend((raw >> 16) & 0xF, 4) as i8))
            }
            (false, 6) | (true, 3) if rm != 31 => Some(ScalarOffset::Reg(rm)),
            _ => None,
        };
        if let Some(offset) = offset {
            let zt = (raw & 31) as u8;
            let pg = ((raw >> 10) & 7) as u8;
            let rn = ((raw >> 5) & 31) as u8;
            let msz = ((raw >> 23) & 3) as u8;
            let nregs = ((raw >> 21) & 3) as u8 + 1;
            return Some(if store {
                SveOp::StStruct {
                    zt,
                    pg,
                    rn,
                    offset,
                    msz,
                    nregs,
                }
            } else {
                SveOp::LdStruct {
                    zt,
                    pg,
                    rn,
                    offset,
                    msz,
                    nregs,
                }
            });
        }
    }
    if let Some(op) = gather_scatter(raw) {
        return Some(op);
    }
    // LD1R*: load and broadcast one element.
    if (raw & 0xFE40_8000) == 0x8440_8000 {
        let (msz, esize, signed) = ld1_dtype((((raw >> 23) & 3) << 2) | ((raw >> 13) & 3));
        return Some(SveOp::Ld1Broadcast {
            zt: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            rn: ((raw >> 5) & 31) as u8,
            imm: ((raw >> 16) & 63) as u8,
            esize,
            msz,
            signed,
        });
    }
    // LD1RQ*: load and replicate a quadword. Bits 22:21 other than 00 are the octaword forms or unallocated.
    let quad_imm = (raw & 0xFE70_E000) == 0xA400_2000;
    let quad_reg = (raw & 0xFE60_E000) == 0xA400_0000 && ((raw >> 16) & 31) != 31;
    if quad_imm || quad_reg {
        let offset = if quad_imm {
            ScalarOffset::Imm(sign_extend((raw >> 16) & 0xF, 4) as i8)
        } else {
            ScalarOffset::Reg(((raw >> 16) & 31) as u8)
        };
        return Some(SveOp::Ld1Quadword {
            zt: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            rn: ((raw >> 5) & 31) as u8,
            offset,
            msz: ((raw >> 23) & 3) as u8,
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
    // Unpredicated MUL/SMULH/UMULH (SVE2) and saturating add/subtract: opcode in bits 12:10 under 0x04.
    if (raw & 0xFF20_E000) == 0x0420_0000 || (raw & 0xFF20_E000) == 0x0420_6000 {
        let op = match (raw >> 10) & 63 {
            0b00_0100 => Some(VecIntOp::Sqadd),
            0b00_0101 => Some(VecIntOp::Uqadd),
            0b00_0110 => Some(VecIntOp::Sqsub),
            0b00_0111 => Some(VecIntOp::Uqsub),
            0b01_1000 => Some(VecIntOp::Mul),
            0b01_1010 => Some(VecIntOp::Smulh),
            0b01_1011 => Some(VecIntOp::Umulh),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::VecInt {
                zd: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                esize: ((raw >> 22) & 3) as u8,
                op,
            });
        }
    }
    // Predicated `ORR`/`EOR`/`AND`/`BIC`: before the predicated integer block, which shares their top bits and
    // returns for every operation it does not know.
    if (raw & 0xFF3C_E000) == 0x0418_0000 {
        let op = match (raw >> 16) & 3 {
            0 => BitwiseOp::Orr,
            1 => BitwiseOp::Eor,
            2 => BitwiseOp::And,
            _ => BitwiseOp::Bic,
        };
        return Some(SveOp::BitwisePred {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            op,
        });
    }
    if (raw & 0xFF20_E000) == 0x0400_0000 {
        let op = match (raw >> 16) & 0x1F {
            0 => PredIntOp::Add,
            1 => PredIntOp::Sub,
            8 => PredIntOp::Smax,
            9 => PredIntOp::Umax,
            10 => PredIntOp::Smin,
            11 => PredIntOp::Umin,
            16 => PredIntOp::Mul,
            3 => PredIntOp::Subr,
            12 => PredIntOp::Sabd,
            13 => PredIntOp::Uabd,
            18 => PredIntOp::Smulh,
            19 => PredIntOp::Umulh,
            // The divides have no byte or halfword forms.
            20 if (raw >> 23) & 1 != 0 => PredIntOp::Sdiv,
            21 if (raw >> 23) & 1 != 0 => PredIntOp::Udiv,
            22 if (raw >> 23) & 1 != 0 => PredIntOp::Sdivr,
            23 if (raw >> 23) & 1 != 0 => PredIntOp::Udivr,
            _ => return None,
        };
        return Some(SveOp::PredInt {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            op,
        });
    }
    if (raw & 0xFF20_4000) == 0x0400_4000 {
        return Some(SveOp::PredIntMla {
            zda: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            mad: ((raw >> 15) & 1) != 0,
            sub: ((raw >> 13) & 1) != 0,
        });
    }
    if (raw & 0xFF38_E000) == 0x0418_2000 {
        let kind = match (raw >> 16) & 7 {
            0 => Some(BitReduceKind::Orv),
            1 => Some(BitReduceKind::Eorv),
            2 => Some(BitReduceKind::Andv),
            _ => None,
        };
        if let Some(kind) = kind {
            return Some(SveOp::BitReduce {
                vd: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize: ((raw >> 22) & 3) as u8,
                kind,
            });
        }
    }
    if (raw & 0xFF3E_E000) == 0x0400_2000 {
        let esize = ((raw >> 22) & 3) as u8;
        let unsigned = ((raw >> 16) & 1) != 0;
        if esize == 3 && !unsigned {
            return None;
        }
        return Some(SveOp::Addv {
            vd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize,
            unsigned,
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
    if (raw & 0xFF3C_E000) == 0x6500_8000 {
        let esize = ((raw >> 22) & 3) as u8;
        let opc = (raw >> 16) & 3;
        if (1..=3).contains(&esize) && opc < 3 {
            let op = match opc {
                0 => BinOp::Add,
                1 => BinOp::Sub,
                _ => BinOp::Mul,
            };
            return Some(SveOp::PredFp {
                zdn: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zm: ((raw >> 5) & 31) as u8,
                esize,
                op,
            });
        }
    }
    if (raw & 0xFF20_0000) == 0x6520_0000 {
        let esize = ((raw >> 22) & 3) as u8;
        if (1..=3).contains(&esize) {
            return Some(SveOp::PredFma {
                zda: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                esize,
                mad: ((raw >> 15) & 1) != 0,
                neg: ((raw >> 14) & 1) != 0,
                sub: ((raw >> 13) & 1) != 0,
            });
        }
    }
    if (raw & 0xFF30_F800) == 0x0430_E000 {
        return Some(SveOp::IncDec {
            rd: (raw & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            pattern: ((raw >> 5) & 31) as u8,
            mul: (((raw >> 16) & 15) + 1) as u8,
            dec: ((raw >> 10) & 1) != 0,
        });
    }
    // Element count on a vector: bit 20 set is INC/DEC (bit 11 clear), bit 20 clear is SQ*/UQ*. No `.B` form.
    if (raw & 0xFF20_F000) == 0x0420_C000 && (raw >> 22) & 3 != 0 {
        let wraps = (raw >> 20) & 1 != 0;
        if !wraps || (raw >> 11) & 1 == 0 {
            return Some(SveOp::CountVec {
                zdn: (raw & 31) as u8,
                esize: ((raw >> 22) & 3) as u8,
                pattern: ((raw >> 5) & 31) as u8,
                mul: (((raw >> 16) & 15) + 1) as u8,
                dec: (raw >> if wraps { 10 } else { 11 }) & 1 != 0,
                saturate: (!wraps).then_some((raw >> 10) & 1 != 0),
            });
        }
    }
    // Saturating element count on a general register: every word of this space is allocated.
    if (raw & 0xFF20_F000) == 0x0420_F000 {
        return Some(SveOp::CountSat {
            rdn: (raw & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            pattern: ((raw >> 5) & 31) as u8,
            mul: (((raw >> 16) & 15) + 1) as u8,
            dec: (raw >> 11) & 1 != 0,
            unsigned: (raw >> 10) & 1 != 0,
            sf: (raw >> 20) & 1 != 0,
        });
    }
    if (raw & 0xFF20_F000) == 0x0420_A000 {
        let opc = (raw >> 22) & 3;
        return Some(SveOp::Adr {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: if opc == 2 { 2 } else { 3 },
            shift: ((raw >> 10) & 3) as u8,
            extend: match opc {
                0 => Some(true),
                1 => Some(false),
                _ => None,
            },
        });
    }
    if (raw & 0xFF20_F000) == 0x0420_4000 {
        return Some(SveOp::Index {
            zd: (raw & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            op1_reg: ((raw >> 10) & 1) != 0,
            op2_reg: ((raw >> 11) & 1) != 0,
            op1: ((raw >> 5) & 31) as u8,
            op2: ((raw >> 16) & 31) as u8,
        });
    }
    if (raw & 0xFF20_C000) == 0x0520_C000 {
        return Some(SveOp::Sel {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 15) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
        });
    }
    if (raw & 0xFFFF_FC00) == 0x0420_BC00 {
        return Some(SveOp::Movprfx {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
        });
    }
    if (raw & 0xFF3E_E000) == 0x0410_2000 {
        return Some(SveOp::MovprfxPred {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            merging: ((raw >> 16) & 1) != 0,
        });
    }
    if (raw & 0xFF20_FC00) == 0x0420_3000 {
        let op = match (raw >> 22) & 3 {
            0 => BitwiseOp::And,
            1 => BitwiseOp::Orr,
            2 => BitwiseOp::Eor,
            _ => BitwiseOp::Bic,
        };
        return Some(SveOp::BitwiseUnpred {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            op,
        });
    }
    // SVE2 bitwise ternary: 0x04 | opc[23:22] | 1 | Zm | 00111 | o2[10] | Zk | Zdn. opc:o2 = 00:0 EOR3,
    // 00:1 BSL, 01:0 BCAX, 01:1 BSL1N, 10:1 BSL2N, 11:1 NBSL; 10:0 and 11:0 are unallocated.
    if (raw & 0xFF20_F800) == 0x0420_3800 {
        let op = match (((raw >> 22) & 3), ((raw >> 10) & 1)) {
            (0, 0) => Some(TernaryOp::Eor3),
            (0, 1) => Some(TernaryOp::Bsl),
            (1, 0) => Some(TernaryOp::Bcax),
            (1, 1) => Some(TernaryOp::Bsl1n),
            (2, 1) => Some(TernaryOp::Bsl2n),
            (3, 1) => Some(TernaryOp::Nbsl),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::BitwiseTernary {
                zdn: (raw & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                zk: ((raw >> 5) & 31) as u8,
                op,
            });
        }
    }
    // SVE2 SADDLB/SADDLT/UADDLB/UADDLT and SSUBLB/SSUBLT/USUBLB/USUBLT: 0x45 | size[23:22] | 0 | Zm | 000 | S[12] |
    // U[11] | T[10] | Zn | Zd (size 0 is reserved; S = 1 is the subtract form).
    if (raw & 0xFF20_E000) == 0x4500_0000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningAdd {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
            sub: (raw >> 12) & 1 != 0,
            wide: false,
        });
    }
    // SVE2 SADDWB/SADDWT/UADDWB/UADDWT and SSUBWB/SSUBWT/USUBWB/USUBWT: the same fields with bits [15:13] = 010
    // (size 0 is reserved).
    if (raw & 0xFF20_E000) == 0x4500_4000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningAdd {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
            sub: (raw >> 12) & 1 != 0,
            wide: true,
        });
    }
    // SVE2 interleaved widening add/subtract: 0x45 | size[23:22] | 0 | Zm | 100 | 0[12] | S[11] | T[10] | Zn | Zd
    // (size 0 is reserved). S = 1 selects the subtract forms; T picks the lane order (0 = BT, 1 = TB). SADDLTB
    // (S = 0, T = 1) is unallocated.
    if (raw & 0xFF20_F000) == 0x4500_8000 && ((raw >> 22) & 3) != 0 {
        let (sub, tb) = (((raw >> 11) & 1) != 0, ((raw >> 10) & 1) != 0);
        if sub || !tb {
            return Some(SveOp::WideningAddInterleaved {
                zd: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                esize: ((raw >> 22) & 3) as u8,
                sub,
                tb,
            });
        }
    }
    // SVE2 PMULLB/PMULLT: 0x45 | size[23:22] | 0 | Zm | 0110 | 1[11] | T[10] | Zn | Zd, where only size 1 (H from B)
    // and size 3 (D from S) exist. The same fields with bit 11 clear are SQDMULLB/SQDMULLT.
    if (raw & 0xFF20_F800) == 0x4500_6800 && matches!((raw >> 22) & 3, 1 | 3) {
        return Some(SveOp::WideningPolyMul {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 SMULLB/SMULLT/UMULLB/UMULLT: 0x45 | size[23:22] | 0 | Zm | 0111 | U[11] | T[10] | Zn | Zd (size 0 is
    // reserved).
    if (raw & 0xFF20_F000) == 0x4500_7000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningMul {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 SABDLB/SABDLT/UABDLB/UABDLT: 0x45 | size[23:22] | 0 | Zm | 0011 | U[11] | T[10] | Zn | Zd (size 0 is
    // reserved).
    if (raw & 0xFF20_F000) == 0x4500_3000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningAbsDiff {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 SABALB/SABALT/UABALB/UABALT: 0x45 | size[23:22] | 0 | Zm | 1100 | U[11] | T[10] | Zn | Zda (size 0 is
    // reserved).
    if (raw & 0xFF20_F000) == 0x4500_C000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningAbsDiffAccum {
            zda: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 SMLALB/SMLALT/UMLALB/UMLALT and SMLSLB/SMLSLT/UMLSLB/UMLSLT: 0x44 | size[23:22] | 0 | Zm | 010 | S[12] |
    // U[11] | T[10] | Zn | Zda (size 0 is reserved).
    if (raw & 0xFF20_E000) == 0x4400_4000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningMulAccum {
            zda: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 11) & 1 == 0,
            top: (raw >> 10) & 1 != 0,
            sub: (raw >> 12) & 1 != 0,
        });
    }
    // SVE2 SQDMLALB/SQDMLALT/SQDMLSLB/SQDMLSLT: 0x44 | size[23:22] | 0 | Zm | 0110 | S[11] | T[10] | Zn | Zda (size 0
    // is reserved).
    if (raw & 0xFF20_F000) == 0x4400_6000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningDblMulAccum {
            zda: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            top: (raw >> 10) & 1 != 0,
            sub: (raw >> 11) & 1 != 0,
        });
    }
    // SVE2 interleaved saturating doubling widening multiply-accumulate/subtract: 0x44 | size[23:22] | 0 | Zm |
    // 000 | 0[12] | 1[11] | S[10] | Zn | Zda (size 0 is reserved). S = 1 is the subtracting form.
    if (raw & 0xFF20_F800) == 0x4400_0800 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningDblMulAccumInterleaved {
            zda: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            sub: ((raw >> 10) & 1) != 0,
        });
    }
    // SVE2 SQDMULLB/SQDMULLT: 0x45 | size[23:22] | 0 | Zm | 0110 | 0[11] | T[10] | Zn | Zd (size 0 is reserved; the
    // neighbours with bit 11 set are PMULLB/PMULLT, decoded above).
    if (raw & 0xFF20_F800) == 0x4500_6000 && ((raw >> 22) & 3) != 0 {
        return Some(SveOp::WideningDblMul {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 SQXTNB/T, UQXTNB/T, SQXTUNB/T: 0x45 | 0 | tszh[22] | 1 | tszl[20:19] | 000 | 010 | opc[12:11] | T[10] |
    // Zn | Zd. tsz = tszh:tszl names the narrow size (1, 2 or 4 bytes); other tsz values and opc 3 are not encodings.
    if (raw & 0xFFA7_E000) == 0x4520_4000 {
        let tsz = (((raw >> 22) & 1) << 2) | ((raw >> 19) & 3);
        let kind = ((raw >> 11) & 3) as u8;
        if tsz.is_power_of_two() && kind != 3 {
            return Some(SveOp::SatExtractNarrow {
                zd: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize: tsz.trailing_zeros() as u8 + 1,
                kind,
                top: (raw >> 10) & 1 != 0,
            });
        }
    }
    // SVE2 shift right narrow: 0x45 | 0 | tszh[22] | 1 | tszl[20:19] | imm3[18:16] | 00 | opc[13:11] | T[10] | Zn | Zd.
    // tsz = tszh:tszl names the narrow size by its top set bit; shift = 2 * narrow bits - tsz:imm3. tsz 0 is not one.
    if (raw & 0xFFA0_C000) == 0x4520_0000 {
        let tsz = (((raw >> 22) & 1) << 2) | ((raw >> 19) & 3);
        if tsz != 0 {
            let log = tsz.ilog2();
            let tsz_imm = (tsz << 3) | ((raw >> 16) & 7);
            return Some(SveOp::ShiftRightNarrow {
                zd: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize: log as u8 + 1,
                shift: ((16u32 << log) - tsz_imm) as u8,
                opc: ((raw >> 11) & 7) as u8,
                top: (raw >> 10) & 1 != 0,
            });
        }
    }
    // SVE2 shift left long: 0x45 | 0 | tszh[22] | 0 | tszl[20:19] | imm3[18:16] | 1010 | U[11] | T[10] | Zn | Zd.
    // tsz = tszh:tszl names the narrow size by its top set bit; shift = tsz:imm3 - narrow bits. tsz 0 is not one.
    if (raw & 0xFFA0_F000) == 0x4500_A000 {
        let tsz = (((raw >> 22) & 1) << 2) | ((raw >> 19) & 3);
        if tsz != 0 {
            let log = tsz.ilog2();
            let tsz_imm = (tsz << 3) | ((raw >> 16) & 7);
            return Some(SveOp::ShiftLeftLong {
                zd: (raw & 31) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize: log as u8 + 1,
                shift: (tsz_imm - (8u32 << log)) as u8,
                signed: (raw >> 11) & 1 == 0,
                top: (raw >> 10) & 1 != 0,
            });
        }
    }
    // SVE2 shift right and accumulate: 0x45 | tszh[23:22] | 0 | tszl[20:19] | imm3[18:16] | 1110 | R[11] | U[10] |
    // Zn | Zda. Shift and insert: the same with bits [15:11] = 11110 and bit 10 = SLI. tsz = tszh:tszl names the lane
    // size by its top set bit (0 is not one); a right shift is 2 * bits - tsz:imm3, a left shift tsz:imm3 - bits.
    if (raw & 0xFF20_E000) == 0x4500_E000 && (raw & 0x1800) != 0x1800 {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 19) & 3);
        if tsz != 0 {
            let log = tsz.ilog2();
            let bits = 8u32 << log;
            let tsz_imm = (tsz << 3) | ((raw >> 16) & 7);
            let (zd, zn, esize) = ((raw & 31) as u8, ((raw >> 5) & 31) as u8, log as u8);
            return Some(if (raw >> 12) & 1 == 0 {
                SveOp::ShiftRightAccum {
                    zda: zd,
                    zn,
                    esize,
                    shift: (2 * bits - tsz_imm) as u8,
                    signed: (raw >> 10) & 1 == 0,
                    round: (raw >> 11) & 1 != 0,
                }
            } else {
                let left = (raw >> 10) & 1 != 0;
                let shift = if left { tsz_imm - bits } else { 2 * bits - tsz_imm };
                SveOp::ShiftInsert {
                    zd,
                    zn,
                    esize,
                    shift: shift as u8,
                    left,
                }
            });
        }
    }
    // SVE2 add/subtract narrow high part: 0x45 | size[23:22] | 1 | Zm | 011 | S[12] | R[11] | T[10] | Zn | Zd.
    // size names the wide lane; 0 is not one.
    if (raw & 0xFF20_E000) == 0x4520_6000 && (raw >> 22) & 3 != 0 {
        return Some(SveOp::AddSubNarrowHigh {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            sub: (raw >> 12) & 1 != 0,
            round: (raw >> 11) & 1 != 0,
            top: (raw >> 10) & 1 != 0,
        });
    }
    // SVE2 absolute difference and accumulate: 0x45 | size[23:22] | 0 | Zm | 11111 | U[10] | Zn | Zda.
    if (raw & 0xFF20_F800) == 0x4500_F800 {
        return Some(SveOp::AbsDiffAccum {
            zda: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: (raw >> 10) & 1 == 0,
        });
    }
    // SVE2 pairwise, predicated: 0x44 | size | 010 | opc[18:16] | 101 | Pg | Zm | Zdn. opc 0, 2, 3 unallocated.
    if (raw & 0xFF38_E000) == 0x4410_A000 && matches!((raw >> 16) & 7, 1 | 4..=7) {
        return Some(SveOp::Pairwise {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            code: ((raw >> 16) & 7) as u8,
        });
    }
    // SVE2 halving add/subtract, predicated: 0x44 | size | 0 | 10 R S U | 100 | Pg | Zm | Zdn.
    // (R S) = 00 add, 01 subtract, 10 rounding add, 11 reversed subtract; U = unsigned. (R=1,S=0 is rounding add.)
    if (raw & 0xFF38_E000) == 0x4410_8000 {
        let (r, sub, u) = ((raw >> 18) & 1, (raw >> 17) & 1, (raw >> 16) & 1);
        let kind = match (r, sub) {
            (0, 0) => 0,
            (0, 1) => 1,
            (1, 0) => 2,
            _ => 3,
        };
        return Some(SveOp::HalvingPred {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            signed: u == 0,
            kind,
        });
    }
    // SVE2 saturating add/subtract, predicated: 0x44 | size | 0 | 11 code(3) | 100 | Pg | Zm | Zdn.
    if (raw & 0xFF38_E000) == 0x4418_8000 {
        return Some(SveOp::SatPred {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            code: ((raw >> 16) & 7) as u8,
        });
    }
    // SVE2 saturating/rounding shift by register, predicated: 0x44 | size | 00 | Q N R U | 100 | Pg | Zm | Zdn.
    // Q = R = 0 (codes 0, 1, 4, 5) is unallocated.
    if (raw & 0xFF30_E000) == 0x4400_8000 && (raw & 0x000A_0000) != 0 {
        return Some(SveOp::ShiftPred {
            zdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            code: ((raw >> 16) & 15) as u8,
        });
    }
    // SVE2 saturating absolute value / negate, predicated: 0x44 | size | 001000 | neg | 101 | Pg | Zn | Zd.
    if (raw & 0xFF3E_E000) == 0x4408_A000 {
        return Some(SveOp::SatUnary {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            neg: ((raw >> 16) & 1) != 0,
        });
    }
    // SVE2 SQDMULH / SQRDMULH (vectors): 0x04 | size | 1 | Zm | 011100 + R | Zn | Zd.
    if (raw & 0xFF20_FC00) == 0x0420_7000 || (raw & 0xFF20_FC00) == 0x0420_7400 {
        return Some(SveOp::SatDoublingMulHigh {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            round: ((raw >> 10) & 1) != 0,
        });
    }
    // Predicated shift by immediate: 0x04 | tszh[23:22] | 00 | opc[19:18]=00 | L[17] U[16] | 100 |
    // Pg | tszl[9:8] | imm3[7:5] | Zdn. `tsz:imm3` is `2*bits - shift` for right shifts and
    // `bits + shift` for left shifts. ASRD is not handled.
    // The SVE2 saturating/rounding forms share the layout with bits 19:16 = 0110, 0111, 1100, 1101, 1111.
    if (raw & 0xFF30_E000) == 0x0400_8000 && matches!((raw >> 16) & 15, 6 | 7 | 12 | 13 | 15) {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 8) & 3);
        if tsz != 0 {
            let esize = (31 - tsz.leading_zeros()) as u8;
            let bits = 8u32 << esize;
            let tsz_imm3 = (tsz << 3) | ((raw >> 5) & 7);
            let code = ((raw >> 16) & 15) as u8;
            let shift = if matches!(code, 12 | 13) {
                2 * bits - tsz_imm3
            } else {
                tsz_imm3 - bits
            };
            return Some(SveOp::SatShiftImm {
                zdn: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                esize,
                shift: shift as u8,
                code,
            });
        }
    }
    if (raw & 0xFF3C_E000) == 0x0400_8000 {
        let tsz = (((raw >> 22) & 3) << 2) | ((raw >> 8) & 3);
        if tsz != 0 {
            let esize = (31 - tsz.leading_zeros()) as u8;
            let bits = 8u32 << esize;
            let tsz_imm3 = (tsz << 3) | ((raw >> 5) & 7);
            let kind = match (raw >> 16) & 3 {
                0 => Some((ShiftKind::Asr, 2 * bits - tsz_imm3)),
                1 => Some((ShiftKind::Lsr, 2 * bits - tsz_imm3)),
                3 => Some((ShiftKind::Lsl, tsz_imm3 - bits)),
                _ => None,
            };
            if let Some((kind, shift)) = kind {
                return Some(SveOp::PredShiftImm {
                    zdn: (raw & 31) as u8,
                    pg: ((raw >> 10) & 7) as u8,
                    esize,
                    shift: shift as u8,
                    kind,
                });
            }
        }
    }
    if (raw & 0xFFFF_FFF0) == 0x2518_E400 {
        return Some(SveOp::Pfalse { pd: (raw & 15) as u8 });
    }
    if (raw & 0xFFFF_C21F) == 0x2550_C000 {
        return Some(SveOp::Ptest {
            pg: ((raw >> 10) & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
        });
    }
    // BRKAS / BRKBS (S = bit 22) exist only in the zeroing form: M = bit 4 must be clear.
    if (raw & 0xFF3F_C200) == 0x2510_4000 && (raw & 0x0040_0010) != 0x0040_0010 {
        return Some(SveOp::Brk {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
            before: ((raw >> 23) & 1) != 0,
            merging: ((raw >> 4) & 1) != 0,
            set_flags: ((raw >> 22) & 1) != 0,
        });
    }
    if (raw & 0xFF3F_C200) == 0x2520_8000 {
        return Some(SveOp::Cntp {
            rd: (raw & 31) as u8,
            pg: ((raw >> 10) & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
            esize: ((raw >> 22) & 3) as u8,
        });
    }
    if (raw & 0xFFBF_E000) == 0x05A1_8000 {
        return Some(SveOp::Compact {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize: if ((raw >> 22) & 1) == 0 { 2 } else { 3 },
        });
    }
    if (raw & 0xFF38_E000) == 0x6500_2000 {
        let esize = ((raw >> 22) & 3) as u8;
        if (1..=3).contains(&esize) {
            let kind = match (raw >> 16) & 7 {
                0 => Some(FpReduceKind::Faddv),
                4 => Some(FpReduceKind::Fmaxnmv),
                5 => Some(FpReduceKind::Fminnmv),
                6 => Some(FpReduceKind::Fmaxv),
                7 => Some(FpReduceKind::Fminv),
                _ => None,
            };
            if let Some(kind) = kind {
                return Some(SveOp::FpReduce {
                    vd: (raw & 31) as u8,
                    pg: ((raw >> 10) & 7) as u8,
                    zn: ((raw >> 5) & 31) as u8,
                    esize,
                    kind,
                });
            }
        }
    }
    if (raw & 0xFF30_C000) == 0x2500_4000 {
        let key = (((raw >> 23) & 1) << 2) | (((raw >> 9) & 1) << 1) | ((raw >> 4) & 1);
        let op = match key {
            0 => Some(PredLogicOp::And),
            1 => Some(PredLogicOp::Bic),
            2 => Some(PredLogicOp::Eor),
            // `SEL` has no flag-setting form.
            3 if (raw >> 22) & 1 == 0 => Some(PredLogicOp::Sel),
            4 => Some(PredLogicOp::Orr),
            5 => Some(PredLogicOp::Orn),
            6 => Some(PredLogicOp::Nor),
            7 => Some(PredLogicOp::Nand),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::PredLogic {
                pd: (raw & 15) as u8,
                pg: ((raw >> 10) & 15) as u8,
                pn: ((raw >> 5) & 15) as u8,
                pm: ((raw >> 16) & 15) as u8,
                op,
                set_flags: ((raw >> 22) & 1) != 0,
            });
        }
    }
    if (raw & 0xFF20_4000) == 0x2400_0000 {
        let key = (((raw >> 15) & 1) << 2) | (((raw >> 13) & 1) << 1) | ((raw >> 4) & 1);
        let op = match key {
            0 => Some(IntCmpOp::Hs),
            1 => Some(IntCmpOp::Hi),
            4 => Some(IntCmpOp::Ge),
            5 => Some(IntCmpOp::Gt),
            6 => Some(IntCmpOp::Eq),
            7 => Some(IntCmpOp::Ne),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::IntCmpReg {
                pd: (raw & 15) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                esize: ((raw >> 22) & 3) as u8,
                op,
            });
        }
    }
    if (raw & 0xFF20_6000) == 0x2500_0000 {
        let op = match (((raw >> 15) & 1) << 1) | ((raw >> 4) & 1) {
            0 => IntCmpOp::Ge,
            1 => IntCmpOp::Gt,
            2 => IntCmpOp::Eq,
            _ => IntCmpOp::Ne,
        };
        return Some(SveOp::IntCmpImm {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            imm: i64::from(sign_extend((raw >> 16) & 0x1F, 5)),
            esize: ((raw >> 22) & 3) as u8,
            op,
        });
    }
    // CMPLT/CMPLE (signed immediate): the same layout as CMPGE/CMPGT with bit 13 set.
    if (raw & 0xFF20_E000) == 0x2500_2000 {
        let op = if ((raw >> 4) & 1) == 0 {
            IntCmpOp::Lt
        } else {
            IntCmpOp::Le
        };
        return Some(SveOp::IntCmpImm {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            imm: i64::from(sign_extend((raw >> 16) & 0x1F, 5)),
            esize: ((raw >> 22) & 3) as u8,
            op,
        });
    }
    if (raw & 0xFF20_0000) == 0x2420_0000 {
        let op = match (((raw >> 13) & 1) << 1) | ((raw >> 4) & 1) {
            0 => IntCmpOp::Hs,
            1 => IntCmpOp::Hi,
            2 => IntCmpOp::Lo,
            _ => IntCmpOp::Ls,
        };
        return Some(SveOp::IntCmpImm {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            imm: i64::from((raw >> 14) & 0x7F),
            esize: ((raw >> 22) & 3) as u8,
            op,
        });
    }
    if (raw & 0xFF20_4000) == 0x6500_4000 {
        let esize = ((raw >> 22) & 3) as u8;
        // bit 15 picks the second group: unordered and the two absolute compares
        let op = match (((raw >> 15) & 1) << 2) | (((raw >> 13) & 1) << 1) | ((raw >> 4) & 1) {
            0 => Some(FpCmpOp::Ge),
            1 => Some(FpCmpOp::Gt),
            2 => Some(FpCmpOp::Eq),
            3 => Some(FpCmpOp::Ne),
            4 => Some(FpCmpOp::Uo),
            5 => Some(FpCmpOp::Age),
            7 => Some(FpCmpOp::Agt),
            _ => None,
        };
        if let Some(op) = op.filter(|_| (1..=3).contains(&esize)) {
            return Some(SveOp::FpCmp {
                pd: (raw & 15) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                zm: ((raw >> 16) & 31) as u8,
                esize,
                op,
            });
        }
    }
    if (raw & 0xFFC0_E010) == 0x8580_0000 || (raw & 0xFFC0_E010) == 0xE580_0000 {
        let imm6h = (raw >> 16) & 0x3F;
        let imm3l = (raw >> 10) & 7;
        let simm9 = sign_extend((imm6h << 3) | imm3l, 9) as i16;
        let rn = ((raw >> 5) & 31) as u8;
        let pt = (raw & 15) as u8;
        return Some(if (raw >> 30) & 1 == 0 {
            SveOp::LdrP { pt, rn, simm9 }
        } else {
            SveOp::StrP { pt, rn, simm9 }
        });
    }
    if (raw & 0xFF3F_C000) == 0x2538_C000 {
        let esize = ((raw >> 22) & 3) as u8;
        let sh = ((raw >> 13) & 1) != 0;
        if !(esize == 0 && sh) {
            let imm8 = sign_extend((raw >> 5) & 0xFF, 8);
            return Some(SveOp::DupImm {
                zd: (raw & 31) as u8,
                esize,
                imm: if sh { imm8 << 8 } else { imm8 },
            });
        }
    }
    if (raw & 0xFF30_8000) == 0x0510_0000 {
        let esize = ((raw >> 22) & 3) as u8;
        let sh = ((raw >> 13) & 1) != 0;
        if !(esize == 0 && sh) {
            let imm8 = sign_extend((raw >> 5) & 0xFF, 8);
            return Some(SveOp::CpyImm {
                zd: (raw & 31) as u8,
                pg: ((raw >> 16) & 15) as u8,
                esize,
                imm: if sh { imm8 << 8 } else { imm8 },
                merging: ((raw >> 14) & 1) != 0,
            });
        }
    }
    // Predicated shifts by vector: bit 19 selects 64-bit shift amounts, bit 18 the reversed form.
    if (raw & 0xFF30_E000) == 0x0410_8000 {
        let esize = ((raw >> 22) & 3) as u8;
        let wide = (raw >> 19) & 1 != 0;
        let reversed = (raw >> 18) & 1 != 0;
        let kind = match (raw >> 16) & 3 {
            0 => Some(ShiftKind::Asr),
            1 => Some(ShiftKind::Lsr),
            3 => Some(ShiftKind::Lsl),
            _ => None,
        };
        if let Some(kind) = kind
            && !(wide && (reversed || esize == 3))
        {
            return Some(SveOp::PredShiftVec {
                zdn: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zm: ((raw >> 5) & 31) as u8,
                esize,
                kind,
                wide,
                reversed,
            });
        }
    }
    // Predicated unary: bits 19:16 select the operation, ABS/NEG/FABS/FNEG (matched below) among them.
    if (raw & 0xFF30_E000) == 0x0410_A000 {
        let esize = ((raw >> 22) & 3) as u8;
        let op = match (raw >> 16) & 15 {
            0 if esize >= 1 => Some(UnaryOp::Sxtb),
            1 if esize >= 1 => Some(UnaryOp::Uxtb),
            2 if esize >= 2 => Some(UnaryOp::Sxth),
            3 if esize >= 2 => Some(UnaryOp::Uxth),
            4 if esize == 3 => Some(UnaryOp::Sxtw),
            5 if esize == 3 => Some(UnaryOp::Uxtw),
            8 => Some(UnaryOp::Cls),
            9 => Some(UnaryOp::Clz),
            10 => Some(UnaryOp::Cnt),
            11 => Some(UnaryOp::Cnot),
            14 => Some(UnaryOp::Not),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::PredUnary {
                zd: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize,
                op,
            });
        }
    }
    if (raw & 0xFF3C_E000) == 0x0524_8000 {
        let esize = ((raw >> 22) & 3) as u8;
        let op = match (raw >> 16) & 3 {
            0 if esize >= 1 => Some(UnaryOp::Revb),
            1 if esize >= 2 => Some(UnaryOp::Revh),
            2 if esize == 3 => Some(UnaryOp::Revw),
            3 => Some(UnaryOp::Rbit),
            _ => None,
        };
        if let Some(op) = op {
            return Some(SveOp::PredUnary {
                zd: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize,
                op,
            });
        }
    }
    if (raw & 0xFF3E_E000) == 0x0416_A000 {
        return Some(SveOp::PredIntUnary {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            neg: ((raw >> 16) & 1) != 0,
        });
    }
    if (raw & 0xFF3E_E000) == 0x041C_A000 {
        let esize = ((raw >> 22) & 3) as u8;
        if (1..=3).contains(&esize) {
            return Some(SveOp::PredFpUnary {
                zd: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize,
                neg: ((raw >> 16) & 1) != 0,
            });
        }
    }
    // Conversions: matched on the exact bits[23:16] (see `cvt_class`), before any broader 0x65 check, so that
    // BFCVT (0x658A_xxxx), FCVTX (SVE2, 0x650A_xxxx) and the other neighbours stay unimplemented.
    if (raw & 0xFF00_E000) == 0x6500_A000
        && let Some((kind, dst, src)) = cvt_class((raw >> 16) & 0xFF)
    {
        return Some(SveOp::Cvt {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            kind,
            dst,
            src,
        });
    }
    if (raw & 0xFF3F_E000) == 0x650D_A000 {
        let esize = ((raw >> 22) & 3) as u8;
        if (1..=3).contains(&esize) {
            return Some(SveOp::PredFpSqrt {
                zd: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zn: ((raw >> 5) & 31) as u8,
                esize,
            });
        }
    }
    if (raw & 0xFF3C_E000) == 0x6504_8000 {
        let esize = ((raw >> 22) & 3) as u8;
        if (1..=3).contains(&esize) {
            let kind = match (raw >> 16) & 3 {
                0 => FpMinMaxKind::Fmaxnm,
                1 => FpMinMaxKind::Fminnm,
                2 => FpMinMaxKind::Fmax,
                _ => FpMinMaxKind::Fmin,
            };
            return Some(SveOp::PredFpMinMax {
                zdn: (raw & 31) as u8,
                pg: ((raw >> 10) & 7) as u8,
                zm: ((raw >> 5) & 31) as u8,
                esize,
                kind,
            });
        }
    }
    if (raw & 0xFF3C_E000) == 0x0408_2000 {
        let kind = match (raw >> 16) & 3 {
            0 => IntReduceKind::Smax,
            1 => IntReduceKind::Umax,
            2 => IntReduceKind::Smin,
            _ => IntReduceKind::Umin,
        };
        return Some(SveOp::IntReduce {
            vd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            kind,
        });
    }
    if let Some(op) = decode_immediate(raw) {
        return Some(op);
    }
    // Permutes (unpredicated). Placed last so no earlier check can be shadowed by these masks.
    let esize = ((raw >> 22) & 3) as u8;
    if (raw & 0xFF20_E000) == 0x0520_6000
        && let Some(kind) = perm_kind((raw >> 10) & 7)
    {
        return Some(SveOp::Perm {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize,
            kind,
        });
    }
    if (raw & 0xFF30_E210) == 0x0520_4000
        && let Some(kind) = perm_kind((raw >> 10) & 7)
    {
        return Some(SveOp::PermPred {
            pd: (raw & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
            pm: ((raw >> 16) & 15) as u8,
            esize,
            kind,
        });
    }
    if (raw & 0xFFE0_E000) == 0x0520_0000 {
        return Some(SveOp::Ext {
            zdn: (raw & 31) as u8,
            zm: ((raw >> 5) & 31) as u8,
            imm: ((((raw >> 16) & 31) << 3) | ((raw >> 10) & 7)) as u8,
        });
    }
    if (raw & 0xFF20_F800) == 0x0520_2800 {
        let (zd, zn, zm) = ((raw & 31) as u8, ((raw >> 5) & 31) as u8, ((raw >> 16) & 31) as u8);
        let esize = ((raw >> 22) & 3) as u8;
        return Some(if (raw >> 10) & 1 == 0 {
            SveOp::Tbl2 { zd, zn, zm, esize }
        } else {
            SveOp::Tbx { zd, zn, zm, esize }
        });
    }
    if (raw & 0xFF3F_E000) == 0x0528_A000 || (raw & 0xFF3F_E000) == 0x0520_8000 {
        return Some(SveOp::CpyScalar {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            rn: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            simd: (raw >> 19) & 1 == 0,
        });
    }
    if (raw & 0xFFE0_FC00) == 0x4520_A000 {
        return Some(SveOp::HistSeg {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
        });
    }
    if (raw & 0xFFA0_E000) == 0x45A0_C000 {
        return Some(SveOp::HistCnt {
            zd: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
        });
    }
    if (raw & 0xFFA0_E000) == 0x4520_8000 {
        return Some(SveOp::Match {
            pd: (raw & 15) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize: ((raw >> 22) & 1) as u8,
            negate: (raw >> 4) & 1 != 0,
        });
    }
    // LASTA/LASTB/CLASTA/CLASTB: bit 16 chooses "at the last active element" (B) over "after it" (A).
    let last = match raw & 0xFF3E_E000 {
        0x0520_A000 => Some((false, LastDest::Gpr)),
        0x0522_8000 => Some((false, LastDest::Fp)),
        0x0530_A000 => Some((true, LastDest::Gpr)),
        0x052A_8000 => Some((true, LastDest::Fp)),
        0x0528_8000 => Some((true, LastDest::Vector)),
        _ => None,
    };
    if let Some((conditional, dest)) = last {
        return Some(SveOp::Last {
            rdn: (raw & 31) as u8,
            pg: ((raw >> 10) & 7) as u8,
            zm: ((raw >> 5) & 31) as u8,
            esize: ((raw >> 22) & 3) as u8,
            after: (raw >> 16) & 1 == 0,
            conditional,
            dest,
        });
    }
    if (raw & 0xFF20_FC00) == 0x0520_3000 {
        return Some(SveOp::Tbl {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            zm: ((raw >> 16) & 31) as u8,
            esize,
        });
    }
    if (raw & 0xFF3F_FC00) == 0x0538_3800 {
        return Some(SveOp::Rev {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize,
        });
    }
    // `SUNPKLO`/`SUNPKHI`/`UUNPKLO`/`UUNPKHI`: bit 17 is unsigned, bit 16 the high half. No `.B` destination.
    if (raw & 0xFF3C_FC00) == 0x0530_3800 && esize != 0 {
        return Some(SveOp::Unpack {
            zd: (raw & 31) as u8,
            zn: ((raw >> 5) & 31) as u8,
            esize,
            unsigned: (raw >> 17) & 1 != 0,
            hi: (raw >> 16) & 1 != 0,
        });
    }
    // `PUNPKLO`/`PUNPKHI`.
    if (raw & 0xFFFE_FE10) == 0x0530_4000 {
        return Some(SveOp::PredUnpack {
            pd: (raw & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
            hi: (raw >> 16) & 1 != 0,
        });
    }
    if (raw & 0xFF3F_FE10) == 0x0534_4000 {
        return Some(SveOp::RevPred {
            pd: (raw & 15) as u8,
            pn: ((raw >> 5) & 15) as u8,
            esize,
        });
    }
    mul::decode(raw)
        .or_else(|| integer::decode(raw))
        .or_else(|| float::decode(raw))
}

/// Map bits[23:16] of a `0x65xx_A000` conversion word to (kind, destination size, source size), sizes as log2
/// bytes (1 = half, 2 = single, 3 = double). Every other value is not implemented. The words were checked
/// with `clang -march=armv9-a+f64mm+bf16` and `llvm-objdump`.
fn cvt_class(byte: u32) -> Option<(CvtKind, u8, u8)> {
    // FCVT: the low bit selects the direction, not signedness.
    match byte {
        0x88 => return Some((CvtKind::Fcvt, 1, 2)),
        0x89 => return Some((CvtKind::Fcvt, 2, 1)),
        0xC8 => return Some((CvtKind::Fcvt, 1, 3)),
        0xC9 => return Some((CvtKind::Fcvt, 3, 1)),
        0xCA => return Some((CvtKind::Fcvt, 2, 3)),
        0xCB => return Some((CvtKind::Fcvt, 3, 2)),
        _ => {}
    }
    // SCVTF/UCVTF and FCVTZS/FCVTZU: the low bit of the byte selects unsigned.
    let unsigned = byte & 1 != 0;
    let (signed_kind, unsigned_kind, dst, src) = match byte & !1 {
        0x52 => (CvtKind::Scvtf, CvtKind::Ucvtf, 1, 1),
        0x54 => (CvtKind::Scvtf, CvtKind::Ucvtf, 1, 2),
        0x56 => (CvtKind::Scvtf, CvtKind::Ucvtf, 1, 3),
        0x94 => (CvtKind::Scvtf, CvtKind::Ucvtf, 2, 2),
        0xD0 => (CvtKind::Scvtf, CvtKind::Ucvtf, 3, 2),
        0xD4 => (CvtKind::Scvtf, CvtKind::Ucvtf, 2, 3),
        0xD6 => (CvtKind::Scvtf, CvtKind::Ucvtf, 3, 3),
        0x5A => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 1, 1),
        0x5C => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 2, 1),
        0x5E => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 3, 1),
        0x9C => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 2, 2),
        0xDC => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 3, 2),
        0xD8 => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 2, 3),
        0xDE => (CvtKind::Fcvtzs, CvtKind::Fcvtzu, 3, 3),
        _ => return None,
    };
    Some((if unsigned { unsigned_kind } else { signed_kind }, dst, src))
}

/// One lane of a predicated conversion. `a` is the source element (already masked to the source size); the
/// result is the destination element (not yet widened to the container). FPSR flags go to `softfp`'s accumulator.
fn cvt_lane(kind: CvtKind, dst: u8, src: u8, fpcr: u32, a: u64) -> u64 {
    let (dbits, sbits) = (8u32 << dst, 8u32 << src);
    let (df, sf) = (Fmt::from_esize(dbits), Fmt::from_esize(sbits));
    // `FPConvertSVE` clears FPCR.AHP: SVE FCVT always uses the IEEE half format.
    let env = Env {
        ahp: false,
        ..Env::from_fpcr(fpcr)
    };
    match kind {
        CvtKind::Scvtf | CvtKind::Ucvtf => {
            let (neg, mag) = if kind == CvtKind::Scvtf {
                let s = sign_extend_u64(a, sbits);
                (s < 0, s.unsigned_abs())
            } else {
                (false, a)
            };
            softfp::int_to_fp(df, env, neg, mag, 0) & lane_mask(dbits)
        }
        CvtKind::Fcvt => softfp::convert(sf, df, env, a) & lane_mask(dbits),
        CvtKind::Fcvtzs | CvtKind::Fcvtzu => {
            let signed = kind == CvtKind::Fcvtzs;
            if sbits == 16 {
                return super::simd::fp16_to_int(a, super::simd::Rm::Zero, signed, 0, dbits, fpcr);
            }
            let a = softfp::flush_input(sf, env, a);
            let v = if sbits == 32 {
                f64::from(f32::from_bits(a as u32))
            } else {
                f64::from_bits(a)
            };
            let t = v.trunc();
            softfp::raise_to_int_bits(sf, a, v, t, signed, dbits as i32);
            // Rust's float-to-int `as` saturates and maps NaN to 0, as `FPToFixed` does.
            match (signed, dbits) {
                (true, 32) => t as i32 as u32 as u64,
                (true, _) => t as i64 as u64,
                (false, 32) => t as u32 as u64,
                (false, _) => t as u64,
            }
        }
    }
}

/// Map the 3-bit `opc` field of the ZIP/UZP/TRN encodings; values 6 and 7 are not implemented.
fn perm_kind(opc: u32) -> Option<PermKind> {
    match opc {
        0 => Some(PermKind::Zip1),
        1 => Some(PermKind::Zip2),
        2 => Some(PermKind::Uzp1),
        3 => Some(PermKind::Uzp2),
        4 => Some(PermKind::Trn1),
        5 => Some(PermKind::Trn2),
        _ => None,
    }
}

/// Split `val` into little-endian `elem_bits`-wide chunks (at most 16 are kept).
fn split_chunks(val: u128, elem_bits: u32) -> [u64; 16] {
    let mask = lane_mask(elem_bits);
    let mut out = [0u64; 16];
    for (i, slot) in out.iter_mut().enumerate().take((128 / elem_bits) as usize) {
        *slot = ((val >> (i as u32 * elem_bits)) as u64) & mask;
    }
    out
}

fn join_chunks(chunks: &[u64; 16], elem_bits: u32) -> u128 {
    let mut out = 0u128;
    for (i, &c) in chunks.iter().enumerate().take((128 / elem_bits) as usize) {
        out |= u128::from(c & lane_mask(elem_bits)) << (i as u32 * elem_bits);
    }
    out
}

/// Arm `ZIP`/`UZP`/`TRN` element permutation over `lanes` chunks (`lanes` is even).
fn permute_chunks<const N: usize>(kind: PermKind, n: &[u64; N], m: &[u64; N], lanes: usize) -> [u64; N] {
    let mut out = [0u64; N];
    let half = lanes / 2;
    match kind {
        PermKind::Zip1 | PermKind::Zip2 => {
            let base = if kind == PermKind::Zip2 { half } else { 0 };
            for p in 0..half {
                out[2 * p] = n[base + p];
                out[2 * p + 1] = m[base + p];
            }
        }
        PermKind::Uzp1 | PermKind::Uzp2 => {
            let part = usize::from(kind == PermKind::Uzp2);
            for (e, slot) in out.iter_mut().enumerate().take(lanes) {
                // Source is Zm:Zn with Zn in the low half.
                let idx = 2 * e + part;
                *slot = if idx < lanes { n[idx] } else { m[idx - lanes] };
            }
        }
        PermKind::Trn1 | PermKind::Trn2 => {
            let part = usize::from(kind == PermKind::Trn2);
            for p in 0..half {
                out[2 * p] = n[2 * p + part];
                out[2 * p + 1] = m[2 * p + part];
            }
        }
    }
    out
}

/// Arm `DecodePredCount`: how many of `elements` the pattern selects.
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
        10..=13 => {
            // VL32, VL64, VL128, VL256
            let k = 32u64 << (pattern - 10);
            if elements >= k { k } else { 0 }
        }
        29 => elements - (elements % 4),
        30 => elements - (elements % 3),
        31 => elements,
        _ => 0,
    }
}

fn lane_active(pred: impl Into<u32>, lane: u32, esize: u8) -> bool {
    ((pred.into() >> (lane << esize)) & 1) != 0
}

/// Lane `i`, `bits` wide, of a whole `Z` register.
fn z_lane(z: [u128; 2], i: u32, bits: u32) -> u64 {
    (z[(i * bits / 128) as usize] >> (i * bits % 128)) as u64 & lane_mask(bits)
}

/// Sets lane `i` of a `Z` value that was built from zero.
fn put_lane(z: &mut [u128; 2], i: u32, bits: u32, value: u64) {
    z[(i * bits / 128) as usize] |= u128::from(value & lane_mask(bits)) << (i * bits % 128);
}

fn pred_from_count(count: u64, esize: u8) -> u32 {
    let mut pred = 0u32;
    for lane in 0..count {
        pred |= 1u32 << (lane << esize);
    }
    pred
}

/// Arm `PredTest(mask, result, esize)`: N = the first element active in `mask` is set in `res`, Z = no element active
/// in `mask` is set in `res`, C = the last element active in `mask` is not set in `res`, V = 0. Only the lowest bit
/// of each `esize` element counts, so garbage in the other predicate bits is ignored.
fn pred_test(cpu: &mut Cpu, mask: impl Into<u32>, res: impl Into<u32>, esize: u8) {
    let (mask, res): (u32, u32) = (mask.into(), res.into());
    let (mut n, mut z, mut last, mut seen_first) = (false, true, false, false);
    for lane in 0..(cpu.regs.vl_bytes() >> esize) as u32 {
        if lane_active(mask, lane, esize) {
            let set = lane_active(res, lane, esize);
            if !seen_first {
                n = set;
                seen_first = true;
            }
            z &= !set;
            last = set;
        }
    }
    cpu.regs.pstate.n = n;
    cpu.regs.pstate.z = z;
    cpu.regs.pstate.c = !last;
    cpu.regs.pstate.v = false;
}

/// `PredTest` with every element active in the mask (instructions that have no governing predicate).
fn pred_test_all_mask(cpu: &mut Cpu, res: u32, esize: u8) {
    let elements = (cpu.regs.vl_bytes() >> esize) as u32;
    let mut n = false;
    let mut z = true;
    let mut c = true;
    for lane in 0..elements {
        if lane_active(res, lane, esize) {
            if lane == 0 {
                n = true;
            }
            z = false;
            c = false;
        } else {
            c = true;
        }
    }
    cpu.regs.pstate.n = n;
    cpu.regs.pstate.z = z;
    cpu.regs.pstate.c = c;
    cpu.regs.pstate.v = false;
}

fn broadcast_u64(val: u64, esize: u8) -> u128 {
    let bits = 8u32 << esize;
    let mask = lane_mask(bits);
    let elem = val & mask;
    let lanes = 128 / bits;
    let mut out = 0u128;
    for i in 0..lanes {
        out |= u128::from(elem) << (i * bits);
    }
    out
}

fn lane_int_op(n: u128, m: u128, esize: u8, sub: bool) -> u128 {
    let bits = 8u32 << esize;
    let lanes = 128 / bits;
    let mask = lane_mask(bits);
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

fn lane_fp_op(cpu: &mut Cpu, zd: u8, zn: u8, zm: u8, esize: u8, op: BinOp, pg: Option<u8>) {
    let bits = 8u32 << esize;
    let f = Fmt::from_esize(bits);
    let env = fp_env(bits, cpu.regs.fpcr);
    let lanes = 128 / bits;
    let mask = lane_mask(bits);
    let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
    let pred = pg.map(|p| cpu.regs.p[p as usize]);
    let _ = softfp::take_flags();
    let mut out = 0u128;
    for i in 0..lanes {
        let shift = i * bits;
        let a = ((n >> shift) as u64) & mask;
        let r = if pred.is_none_or(|p| lane_active(p, i, esize)) {
            let b = ((m >> shift) as u64) & mask;
            softfp::binop(f, env, op, a, b) & mask
        } else {
            a
        };
        out |= u128::from(r) << shift;
    }
    cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
    cpu.regs.write_q(zd, out);
}

/// Byte offset of a `[Xn, #imm, MUL VL]` access: `imm` whole vectors' worth of memory elements.
fn imm_vl_offset(vl: u64, simm4: i8, esize: u8, msz: u8) -> u64 {
    (i64::from(simm4) * ((vl >> esize) << msz) as i64) as u64
}

/// Reads one element of `msz`, sign- or zero-extended to 64 bits.
fn load_element(mem: &mut Memory, addr: u64, msz: u8, signed: bool) -> Result<u64, CpuError> {
    let val = match msz {
        0 => u64::from(mem.read_u8(addr)?),
        1 => u64::from(mem.read_u16(addr)?),
        2 => u64::from(mem.read_u32(addr)?),
        _ => mem.read_u64(addr)?,
    };
    Ok(if signed {
        sign_extend_u64(val, 8u32 << msz) as u64
    } else {
        val
    })
}

fn exec_ld1(
    cpu: &mut Cpu,
    mem: &mut Memory,
    zt: u8,
    pg: u8,
    base: u64,
    (esize, msz, signed): (u8, u8, bool),
) -> Result<(), CpuError> {
    let pred = cpu.regs.read_p(pg);
    let bytes = 1u64 << msz;
    let bits = 8u32 << esize;
    let lanes = (cpu.regs.vl_bytes() >> esize) as u32;
    let mut out = [0u128; 2];
    for i in 0..lanes {
        if lane_active(pred, i, esize) {
            let val = load_element(mem, base.wrapping_add(u64::from(i) * bytes), msz, signed)?;
            put_lane(&mut out, i, bits, val);
        }
    }
    cpu.regs.write_z(zt, out);
    Ok(())
}

/// The loads of `LDFF1` and `LDNF1`. The first active lane of a first-fault load faults as any load does
/// (`may_fault`). Any other lane that cannot be read ends the load: FFR is cleared from that lane up, and the lanes not
/// read are zero.
fn load_until_fault(
    cpu: &mut Cpu,
    mem: &mut Memory,
    (zt, pg): (u8, u8),
    (esize, msz, signed): (u8, u8, bool),
    mut may_fault: bool,
    address: impl Fn(&Cpu, u32) -> u64,
) -> Result<(), CpuError> {
    let pred = cpu.regs.read_p(pg);
    let bits = 8u32 << esize;
    let lanes = (cpu.regs.vl_bytes() >> esize) as u32;
    let mut out = [0u128; 2];
    for i in (0..lanes).filter(|&i| lane_active(pred, i, esize)) {
        match load_element(mem, address(cpu, i), msz, signed) {
            Ok(val) => put_lane(&mut out, i, bits, val),
            Err(e) if may_fault => return Err(e),
            Err(_) => {
                cpu.regs.set_ffr(cpu.regs.ffr() & ((1u32 << (i << esize)) - 1));
                break;
            }
        }
        may_fault = false;
    }
    cpu.regs.write_z(zt, out);
    Ok(())
}

/// The bits of a predicate at this vector length.
fn all_predicate_bits(cpu: &Cpu) -> u32 {
    u32::MAX >> (32 - cpu.regs.vl_bytes())
}

fn exec_st1(cpu: &Cpu, mem: &mut Memory, zt: u8, pg: u8, base: u64, (esize, msz): (u8, u8)) -> Result<(), CpuError> {
    let pred = cpu.regs.read_p(pg);
    let bytes = 1u64 << msz;
    let bits = 8u32 << esize;
    let lanes = (cpu.regs.vl_bytes() >> esize) as u32;
    let src = cpu.regs.read_z(zt);
    for i in 0..lanes {
        if lane_active(pred, i, esize) {
            let addr = base.wrapping_add(u64::from(i) * bytes);
            let val = z_lane(src, i, bits);
            match msz {
                0 => mem.write_u8(addr, val as u8)?,
                1 => mem.write_u16(addr, val as u16)?,
                2 => mem.write_u32(addr, val as u32)?,
                _ => mem.write_u64(addr, val)?,
            }
        }
    }
    Ok(())
}

/// The address of the first element of a multi-register load or store.
fn struct_address(cpu: &Cpu, rn: u8, offset: ScalarOffset, nregs: u8, msz: u8) -> u64 {
    let offset = match offset {
        ScalarOffset::Imm(simm4) => (i64::from(simm4) * i64::from(nregs) * cpu.regs.vl_bytes() as i64) as u64,
        ScalarOffset::Reg(rm) => cpu.regs.read_x(rm) << msz,
    };
    cpu.regs.read_x_or_sp(rn).wrapping_add(offset)
}

fn exec_ld_struct(
    cpu: &mut Cpu,
    mem: &mut Memory,
    (zt, pg, base): (u8, u8, u64),
    (msz, nregs): (u8, u8),
) -> Result<(), CpuError> {
    let pred = cpu.regs.read_p(pg);
    let count = u64::from(nregs);
    let mut out = [[0u128; 2]; 4];
    for e in (0..(cpu.regs.vl_bytes() >> msz) as u32).filter(|&e| lane_active(pred, e, msz)) {
        for (r, reg) in (0..count).zip(out.iter_mut()) {
            let addr = base.wrapping_add((u64::from(e) * count + r) << msz);
            put_lane(reg, e, 8u32 << msz, load_element(mem, addr, msz, false)?);
        }
    }
    // Registers change only when every element was read.
    for (r, value) in (0..nregs).zip(out) {
        cpu.regs.write_z((zt + r) % 32, value);
    }
    Ok(())
}

fn exec_st_struct(
    cpu: &Cpu,
    mem: &mut Memory,
    (zt, pg, base): (u8, u8, u64),
    (msz, nregs): (u8, u8),
) -> Result<(), CpuError> {
    let pred = cpu.regs.read_p(pg);
    let count = u64::from(nregs);
    let lanes = (cpu.regs.vl_bytes() >> msz) as u32;
    let active = |&e: &u32| lane_active(pred, e, msz);
    // Nothing is written when an active element would fault: check the span they cover before the first write.
    if let (Some(first), Some(last)) = ((0..lanes).find(active), (0..lanes).rev().find(active)) {
        let structure = count << msz;
        mem.check_write_span(
            base.wrapping_add(u64::from(first) * structure),
            (u64::from(last - first + 1) * structure) as usize,
        )?;
    }
    for e in (0..lanes).filter(active) {
        for r in 0..nregs {
            let addr = base.wrapping_add((u64::from(e) * count + u64::from(r)) << msz);
            let value = z_lane(cpu.regs.read_z((zt + r) % 32), e, 8u32 << msz);
            match msz {
                0 => mem.write_u8(addr, value as u8)?,
                1 => mem.write_u16(addr, value as u16)?,
                2 => mem.write_u32(addr, value as u32)?,
                _ => mem.write_u64(addr, value)?,
            }
        }
    }
    Ok(())
}

/// The address one lane of a gather or scatter uses.
fn lane_address(cpu: &Cpu, address: VectorAddress, lane: u32, esize: u8, msz: u8) -> u64 {
    let bits = 8u32 << esize;
    let of = |z: u8| z_lane(cpu.regs.read_z(z), lane, bits);
    match address {
        VectorAddress::Offsets { rn, zm, extend, scaled } => {
            let offset = match extend {
                OffsetExtend::Uxtw => of(zm) & 0xFFFF_FFFF,
                OffsetExtend::Sxtw => sign_extend_u64(of(zm) & 0xFFFF_FFFF, 32) as u64,
                OffsetExtend::Lsl => of(zm),
            };
            let shift = if scaled { msz } else { 0 };
            cpu.regs.read_x_or_sp(rn).wrapping_add(offset << shift)
        }
        VectorAddress::Bases { zn, imm } => of(zn).wrapping_add(u64::from(imm) << msz),
        VectorAddress::BaseScalar { zn, rm } => of(zn).wrapping_add(cpu.regs.read_x(rm)),
    }
}

/// The SVE prefetches (`PRFB`/`H`/`W`/`D`) in all their addressing forms. They are hints that change nothing and
/// never fault, so the decoder makes them `Nop`, as it does `PRFM`.
pub(crate) fn is_prefetch(raw: u32) -> bool {
    // Bit 4, above the prefetch operation, is reserved.
    if raw & 0x10 != 0 {
        return false;
    }
    (raw & 0xFFC0_8000) == 0x85C0_0000 // [Xn, #imm, mul vl]
        || (raw & 0xFE60_E000) == 0x8400_C000 && (raw >> 16) & 31 != 31 // [Xn, Xm]
        || (raw & 0xFE60_E000) == 0x8400_E000 // [Zn.S, #imm]
        || (raw & 0xFE60_E000) == 0xC400_E000 // [Zn.D, #imm]
        || (raw & 0xFFA0_8000) == 0x8420_0000 // [Xn, Zm.S, <extend>]
        || (raw & 0xFFA0_8000) == 0xC420_0000 // [Xn, Zm.D, <extend>]
        || (raw & 0xFFE0_8000) == 0xC460_8000 // [Xn, Zm.D{, LSL}]
}

/// Execute a decoded [`SveOp`] on `cpu` and `mem`.
pub fn exec(cpu: &mut Cpu, mem: &mut Memory, op: SveOp) -> Result<(), CpuError> {
    if cpu.regs.vl_bytes() > 16 {
        return wide::exec(cpu, mem, op);
    }
    exec_vl(cpu, mem, op)
}

/// The instructions as written for a 128-bit vector. Counts, predicate generators, loads and stores use the whole
/// vector length, so `wide` runs them from here too.
fn exec_vl(cpu: &mut Cpu, mem: &mut Memory, op: SveOp) -> Result<(), CpuError> {
    let vl = cpu.regs.vl_bytes();
    match op {
        SveOp::Pfirst { .. }
        | SveOp::FmlaIndexed { .. }
        | SveOp::FmulIndexed { .. }
        | SveOp::PredFpExtra { .. }
        | SveOp::FpRound { .. }
        | SveOp::FpEstimate { .. }
        | SveOp::FpStep { .. }
        | SveOp::Ftsmul { .. }
        | SveOp::Ftssel { .. }
        | SveOp::Ftmad { .. }
        | SveOp::Fexpa { .. } => maths::exec(cpu, op),
        SveOp::MulSame { .. }
        | SveOp::MulLongElem { .. }
        | SveOp::IntDot { .. }
        | SveOp::ComplexInt { .. }
        | SveOp::MatMul { .. } => mul::exec(cpu, op),
        SveOp::ShiftWide { .. }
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
        | SveOp::Crypto { .. } => integer::exec(cpu, op),
        SveOp::ExtPair { .. }
        | SveOp::Splice { .. }
        | SveOp::Insert { .. }
        | SveOp::BrkPair { .. }
        | SveOp::BrkNext { .. }
        | SveOp::Pnext { .. }
        | SveOp::Cterm { .. } => integer::exec_whole(cpu, op),
        SveOp::FpPairwise { .. }
        | SveOp::FpComplexAdd { .. }
        | SveOp::FpComplexMla { .. }
        | SveOp::FpComplexMlaElem { .. }
        | SveOp::FpMulLong { .. }
        | SveOp::BfDot { .. }
        | SveOp::BfMatMul { .. }
        | SveOp::FpPart { .. }
        | SveOp::Flogb { .. }
        | SveOp::Frecpx { .. } => float::exec(cpu, op),
        SveOp::Fadda { vdn, pg, zm, esize } => float::fadda(cpu, vdn, pg, zm, esize),
        SveOp::Rdvl { rd, imm6 } => {
            if rd != 31 {
                cpu.regs.write_x(rd, (i64::from(imm6) * vl as i64) as u64);
            }
        }
        SveOp::Cnt {
            rd,
            esize,
            pattern,
            mul,
        } => {
            if rd != 31 {
                let elements = vl >> esize;
                let count = decode_pred_count(pattern, elements) * u64::from(mul);
                cpu.regs.write_x(rd, count);
            }
        }
        SveOp::Addvl { rd, rn, imm6, pl } => {
            let step = if pl { vl / 8 } else { vl } as i64;
            let val = cpu.regs.read_x_or_sp(rn).wrapping_add((i64::from(imm6) * step) as u64);
            cpu.regs.write_x_or_sp(rd, val);
        }
        SveOp::Ptrue {
            pd,
            esize,
            pattern,
            set_flags,
        } => {
            let count = decode_pred_count(pattern, vl >> esize);
            let pred = pred_from_count(count, esize);
            cpu.regs.write_p(pd, pred);
            if set_flags {
                // The host sets C = 0 whenever any element is set (N = 1, Z = 0): the result is its own mask.
                pred_test(cpu, pred, pred, esize);
            }
        }
        SveOp::While {
            pd,
            rn,
            rm,
            esize,
            sf,
            unsigned,
            eq,
            down,
        } => {
            let elements = vl >> esize;
            // Operands are `rsize` bits wide and the running operand wraps at that width (`operand1 + 1` in the Arm
            // pseudocode): whilele w0, w1 with w0 = 0x7fffffff goes on to compare 0x80000000, a negative number.
            let (rbits, rmask) = if sf { (64, u64::MAX) } else { (32, u64::from(u32::MAX)) };
            let mut cur = cpu.regs.read_x(rn) & rmask;
            let lim = cpu.regs.read_x(rm) & rmask;
            let mut count = 0u64;
            for _ in 0..elements {
                let order = if unsigned {
                    cur.cmp(&lim)
                } else {
                    sign_extend_u64(cur, rbits).cmp(&sign_extend_u64(lim, rbits))
                };
                let holds = match (down, eq) {
                    (false, false) => order.is_lt(),
                    (false, true) => order.is_le(),
                    (true, false) => order.is_ge(),
                    (true, true) => order.is_gt(),
                };
                if !holds {
                    break;
                }
                count += 1;
                cur = cur.wrapping_add(if down { u64::MAX } else { 1 }) & rmask;
            }
            let mut pred = pred_from_count(count, esize);
            if down {
                // The same number of lanes, at the top.
                pred = pred.checked_shl(((elements - count) << esize) as u32).unwrap_or(0);
            }
            cpu.regs.write_p(pd, pred);
            pred_test_all_mask(cpu, pred, esize);
        }
        SveOp::WhileHazard {
            pd,
            rn,
            rm,
            esize,
            read_after_write,
        } => {
            let elements = i128::from(vl >> esize);
            let bytes = 1i128 << esize;
            let distance = i128::from(cpu.regs.read_x(rm)) - i128::from(cpu.regs.read_x(rn));
            // Arm `WHILEWR`/`WHILERW`: the distance in whole elements, rounded down (also below zero).
            let diff = if read_after_write {
                distance.abs() / bytes
            } else {
                distance.div_euclid(bytes)
            };
            let all = if read_after_write { diff == 0 } else { diff <= 0 };
            let count = if all { elements } else { diff.min(elements) };
            let pred = pred_from_count(count as u64, esize);
            cpu.regs.write_p(pd, pred);
            pred_test_all_mask(cpu, pred, esize);
        }
        SveOp::DupElem { zd, zn, esize, index } => {
            let q = cpu.regs.read_q(zn);
            if esize == 4 {
                cpu.regs.write_q(zd, if index == 0 { q } else { 0 });
            } else {
                let bits = 8u32 << esize;
                let shift = u32::from(index) * bits;
                let elem = if shift < 128 { (q >> shift) as u64 } else { 0 };
                cpu.regs.write_q(zd, broadcast_u64(elem, esize));
            }
        }
        SveOp::DupGpr { zd, rn, esize } => {
            let val = cpu.regs.read_x_or_sp(rn);
            cpu.regs.write_q(zd, broadcast_u64(val, esize));
        }
        SveOp::LdrZ { zt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * vl as i64) as u64);
            let mut out = [0u128; 2];
            for (i, half) in out.iter_mut().enumerate().take((vl / 16) as usize) {
                let at = addr.wrapping_add(16 * i as u64);
                let lo = u128::from(mem.read_u64(at)?);
                let hi = u128::from(mem.read_u64(at.wrapping_add(8))?);
                *half = lo | (hi << 64);
            }
            cpu.regs.write_z(zt, out);
        }
        SveOp::StrZ { zt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * vl as i64) as u64);
            let z = cpu.regs.read_z(zt);
            for (i, half) in z.iter().enumerate().take((vl / 16) as usize) {
                let at = addr.wrapping_add(16 * i as u64);
                mem.write_u64(at, *half as u64)?;
                mem.write_u64(at.wrapping_add(8), (*half >> 64) as u64)?;
            }
        }
        SveOp::SetFfr => cpu.regs.set_ffr(all_predicate_bits(cpu)),
        SveOp::WrFfr { pn } => cpu.regs.set_ffr(cpu.regs.read_p(pn) & all_predicate_bits(cpu)),
        SveOp::RdFfr { pd, pg, set_flags } => {
            let mask = pg.map_or(all_predicate_bits(cpu), |pg| cpu.regs.read_p(pg));
            let res = cpu.regs.ffr() & mask;
            cpu.regs.write_p(pd, res);
            if set_flags {
                pred_test(cpu, mask, res, 0);
            }
        }
        SveOp::Ldff1Reg {
            zt,
            pg,
            rn,
            rm,
            esize,
            msz,
            signed,
        } => {
            let base = cpu.regs.read_x_or_sp(rn).wrapping_add(cpu.regs.read_x(rm) << msz);
            load_until_fault(cpu, mem, (zt, pg), (esize, msz, signed), true, |_, i| {
                base.wrapping_add(u64::from(i) << msz)
            })?;
        }
        SveOp::Ldnf1Imm {
            zt,
            pg,
            rn,
            simm4,
            esize,
            msz,
            signed,
        } => {
            let base = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add(imm_vl_offset(vl, simm4, esize, msz));
            load_until_fault(cpu, mem, (zt, pg), (esize, msz, signed), false, |_, i| {
                base.wrapping_add(u64::from(i) << msz)
            })?;
        }
        SveOp::PredCount {
            rdn,
            pm,
            esize,
            vector,
            dec,
            saturate,
            sf,
        } => {
            let pred = cpu.regs.read_p(pm);
            let count = (0..(vl >> esize) as u32)
                .filter(|&i| lane_active(pred, i, esize))
                .count() as i128;
            let delta = if dec { -count } else { count };
            let apply = |value: u64, bits: u32| match saturate {
                Some(unsigned) => sat_add(value, delta, bits, unsigned),
                None => value.wrapping_add(delta as u64) & lane_mask(bits),
            };
            if vector {
                let bits = 8u32 << esize;
                let src = cpu.regs.read_z(rdn);
                let mut out = [0u128; 2];
                for i in 0..(vl >> esize) as u32 {
                    put_lane(&mut out, i, bits, apply(z_lane(src, i, bits), bits));
                }
                cpu.regs.write_z(rdn, out);
            } else {
                let bits = if sf { 64 } else { 32 };
                let mut r = apply(cpu.regs.read_x(rdn), bits);
                if !sf && saturate == Some(false) {
                    r = sign_extend_u64(r, 32) as u64;
                }
                cpu.regs.write_x(rdn, r);
            }
        }
        SveOp::Ld1Reg {
            zt,
            pg,
            rn,
            rm,
            esize,
            msz,
            signed,
        } => {
            let base = cpu.regs.read_x_or_sp(rn).wrapping_add(cpu.regs.read_x(rm) << msz);
            exec_ld1(cpu, mem, zt, pg, base, (esize, msz, signed))?;
        }
        SveOp::St1Reg {
            zt,
            pg,
            rn,
            rm,
            esize,
            msz,
        } => {
            let base = cpu.regs.read_x_or_sp(rn).wrapping_add(cpu.regs.read_x(rm) << msz);
            exec_st1(cpu, mem, zt, pg, base, (esize, msz))?;
        }
        SveOp::Ld1Imm {
            zt,
            pg,
            rn,
            simm4,
            esize,
            msz,
            signed,
        } => {
            let base = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add(imm_vl_offset(vl, simm4, esize, msz));
            exec_ld1(cpu, mem, zt, pg, base, (esize, msz, signed))?;
        }
        SveOp::St1Imm {
            zt,
            pg,
            rn,
            simm4,
            esize,
            msz,
        } => {
            let base = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add(imm_vl_offset(vl, simm4, esize, msz));
            exec_st1(cpu, mem, zt, pg, base, (esize, msz))?;
        }
        SveOp::Adr {
            zd,
            zn,
            zm,
            esize,
            shift,
            extend,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let (base, offsets) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for at in (0..128).step_by(bits as usize) {
                let lane = (offsets >> at) as u64 & mask;
                let offset = match extend {
                    Some(true) => sign_extend_u64(lane, 32) as u64,
                    Some(false) => lane & 0xFFFF_FFFF,
                    None => lane,
                };
                out |= u128::from(((base >> at) as u64).wrapping_add(offset << shift) & mask) << at;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Add { zd, zn, zm, esize } => {
            let r = lane_int_op(cpu.regs.read_q(zn), cpu.regs.read_q(zm), esize, false);
            cpu.regs.write_q(zd, r);
        }
        SveOp::Sub { zd, zn, zm, esize } => {
            let r = lane_int_op(cpu.regs.read_q(zn), cpu.regs.read_q(zm), esize, true);
            cpu.regs.write_q(zd, r);
        }
        SveOp::PredInt { zdn, pg, zm, esize, op } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let a = ((dn >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let b = ((m >> shift) as u64) & mask;
                    match op {
                        PredIntOp::Add => a.wrapping_add(b) & mask,
                        PredIntOp::Sub => a.wrapping_sub(b) & mask,
                        PredIntOp::Mul => a.wrapping_mul(b) & mask,
                        PredIntOp::Smax => {
                            let sa = sign_extend_u64(a, bits);
                            let sb = sign_extend_u64(b, bits);
                            (sa.max(sb) as u64) & mask
                        }
                        PredIntOp::Umax => a.max(b) & mask,
                        PredIntOp::Smin => {
                            let sa = sign_extend_u64(a, bits);
                            let sb = sign_extend_u64(b, bits);
                            (sa.min(sb) as u64) & mask
                        }
                        PredIntOp::Umin => a.min(b) & mask,
                        PredIntOp::Subr => b.wrapping_sub(a) & mask,
                        PredIntOp::Sabd => sign_extend_u64(a, bits).abs_diff(sign_extend_u64(b, bits)) & mask,
                        PredIntOp::Uabd => a.abs_diff(b),
                        PredIntOp::Smulh => {
                            let product = i128::from(sign_extend_u64(a, bits)) * i128::from(sign_extend_u64(b, bits));
                            (product >> bits) as u64 & mask
                        }
                        PredIntOp::Umulh => ((u128::from(a) * u128::from(b)) >> bits) as u64,
                        PredIntOp::Sdiv => signed_div(a, b, bits),
                        PredIntOp::Udiv => a.checked_div(b).unwrap_or(0),
                        PredIntOp::Sdivr => signed_div(b, a, bits),
                        PredIntOp::Udivr => b.checked_div(a).unwrap_or(0),
                    }
                } else {
                    a
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::PredIntMla {
            zda,
            pg,
            zn,
            zm,
            esize,
            mad,
            sub,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (da, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let da_lane = ((da >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let n_lane = ((n >> shift) as u64) & mask;
                    let m_lane = ((m >> shift) as u64) & mask;
                    let (mul_lhs, mul_rhs, acc) = if mad {
                        (da_lane, m_lane, n_lane)
                    } else {
                        (n_lane, m_lane, da_lane)
                    };
                    let prod = mul_lhs.wrapping_mul(mul_rhs);
                    if sub {
                        acc.wrapping_sub(prod) & mask
                    } else {
                        acc.wrapping_add(prod) & mask
                    }
                } else {
                    da_lane
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::Addv {
            vd,
            pg,
            zn,
            esize,
            unsigned,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let mut sum = 0u64;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let raw = ((n >> (i * bits)) as u64) & mask;
                    let term = if unsigned {
                        raw
                    } else {
                        sign_extend_u64(raw, bits) as u64
                    };
                    sum = sum.wrapping_add(term);
                }
            }
            cpu.regs.write_q(vd, u128::from(sum));
        }
        SveOp::Fadd { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Add, None),
        SveOp::Fsub { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Sub, None),
        SveOp::Fmul { zd, zn, zm, esize } => lane_fp_op(cpu, zd, zn, zm, esize, BinOp::Mul, None),
        SveOp::PredFp { zdn, pg, zm, esize, op } => lane_fp_op(cpu, zdn, zdn, zm, esize, op, Some(pg)),
        SveOp::PredFma {
            zda,
            pg,
            zn,
            zm,
            esize,
            mad,
            neg,
            sub,
        } => {
            let bits = 8u32 << esize;
            let f = Fmt::from_esize(bits);
            let env = fp_env(bits, cpu.regs.fpcr);
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (da, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let _ = softfp::take_flags();
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let da_lane = ((da >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let n_lane = ((n >> shift) as u64) & mask;
                    let m_lane = ((m >> shift) as u64) & mask;
                    let (mut op1, op2, mut addend) = if mad {
                        (da_lane, n_lane, m_lane)
                    } else {
                        (n_lane, m_lane, da_lane)
                    };
                    if neg {
                        addend = f.neg(addend);
                    }
                    if neg != sub {
                        op1 = f.neg(op1);
                    }
                    softfp::fma(f, env, op1, op2, addend) & mask
                } else {
                    da_lane
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zda, out);
        }
        SveOp::IncDec {
            rd,
            esize,
            pattern,
            mul,
            dec,
        } => {
            let delta = decode_pred_count(pattern, vl >> esize).wrapping_mul(u64::from(mul));
            let cur = cpu.regs.read_x(rd);
            cpu.regs.write_x(
                rd,
                if dec {
                    cur.wrapping_sub(delta)
                } else {
                    cur.wrapping_add(delta)
                },
            );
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
            let mask = lane_mask(bits);
            let count = i128::from(decode_pred_count(pattern, vl >> esize) * u64::from(mul));
            let delta = if dec { -count } else { count };
            let src = cpu.regs.read_q(zdn);
            let mut out = 0u128;
            for i in 0..(vl >> esize) as u32 {
                let lane = (src >> (i * bits)) as u64 & mask;
                let r = match saturate {
                    None => lane.wrapping_add(delta as u64) & mask,
                    Some(unsigned) => sat_add(lane, delta, bits, unsigned),
                };
                out |= u128::from(r) << (i * bits);
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::CountSat {
            rdn,
            esize,
            pattern,
            mul,
            dec,
            unsigned,
            sf,
        } => {
            let count = i128::from(decode_pred_count(pattern, vl >> esize) * u64::from(mul));
            let delta = if dec { -count } else { count };
            let bits = if sf { 64 } else { 32 };
            let mut r = sat_add(cpu.regs.read_x(rdn), delta, bits, unsigned);
            if !sf && !unsigned {
                r = sign_extend_u64(r, 32) as u64;
            }
            cpu.regs.write_x(rdn, r);
        }
        SveOp::Index {
            zd,
            esize,
            op1_reg,
            op2_reg,
            op1,
            op2,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let start = if op1_reg {
                cpu.regs.read_x(op1)
            } else {
                sign_extend(u32::from(op1), 5) as i64 as u64
            };
            let step = if op2_reg {
                cpu.regs.read_x(op2)
            } else {
                sign_extend(u32::from(op2), 5) as i64 as u64
            };
            let mut out = 0u128;
            for i in 0..lanes {
                let val = start.wrapping_add(step.wrapping_mul(u64::from(i))) & mask;
                out |= u128::from(val) << (i * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Sel { zd, pg, zn, zm, esize } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let src = if lane_active(pred, i, esize) { n } else { m };
                let lane = ((src >> shift) as u64) & mask;
                out |= u128::from(lane) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Movprfx { zd, zn } => {
            cpu.regs.write_q(zd, cpu.regs.read_q(zn));
        }
        SveOp::MovprfxPred {
            zd,
            pg,
            zn,
            esize,
            merging,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let d = if merging { cpu.regs.read_q(zd) } else { 0 };
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let lane = if lane_active(pred, i, esize) {
                    ((n >> shift) as u64) & mask
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(lane) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::BitwiseUnpred { zd, zn, zm, op } => {
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let res = match op {
                BitwiseOp::And => n & m,
                BitwiseOp::Orr => n | m,
                BitwiseOp::Eor => n ^ m,
                BitwiseOp::Bic => n & !m,
            };
            cpu.regs.write_q(zd, res);
        }
        SveOp::BitwiseTernary { zdn, zm, zk, op } => {
            let (n, m, k) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm), cpu.regs.read_q(zk));
            let res = match op {
                TernaryOp::Eor3 => n ^ m ^ k,
                TernaryOp::Bcax => n ^ (m & !k),
                TernaryOp::Bsl => (n & k) | (m & !k),
                TernaryOp::Bsl1n => (!n & k) | (m & !k),
                TernaryOp::Bsl2n => (n & k) | (!m & !k),
                TernaryOp::Nbsl => !((n & k) | (m & !k)),
            };
            cpu.regs.write_q(zdn, res);
        }
        SveOp::SatExtractNarrow {
            zd,
            zn,
            esize,
            kind,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (wmask, nmask) = (lane_mask(wide), lane_mask(narrow));
            let n = cpu.regs.read_q(zn);
            let (lo, hi) = match kind {
                0 => (-(1i128 << (narrow - 1)), (1i128 << (narrow - 1)) - 1),
                _ => (0, i128::from(nmask)),
            };
            // Top forms keep the even lanes of Zd; bottom forms start from zero, which clears the odd lanes.
            let mut out = 0u128;
            if top {
                let old = cpu.regs.read_q(zd);
                for i in 0..(128 / wide) {
                    out |= old & (u128::from(nmask) << (i * wide));
                }
            }
            for i in 0..(128 / wide) {
                let raw = ((n >> (i * wide)) as u64) & wmask;
                let value = if kind == 1 {
                    i128::from(raw)
                } else {
                    i128::from(sign_extend_u64(raw, wide))
                };
                let result = value.clamp(lo, hi) as u128 & u128::from(nmask);
                out |= result << (i * wide + if top { narrow } else { 0 });
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::ShiftRightNarrow {
            zd,
            zn,
            esize,
            shift,
            opc,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (wmask, nmask) = (lane_mask(wide), lane_mask(narrow));
            let n = cpu.regs.read_q(zn);
            let round = if opc & 1 != 0 { 1i128 << (shift - 1) } else { 0 };
            let mut out = 0u128;
            if top {
                let old = cpu.regs.read_q(zd);
                for i in 0..(128 / wide) {
                    out |= old & (u128::from(nmask) << (i * wide));
                }
            }
            for i in 0..(128 / wide) {
                let raw = ((n >> (i * wide)) as u64) & wmask;
                // Signed source for SQSHRUN (0) and SQSHRN (2); truncation keeps only low bits, so either works.
                let value = if opc >> 1 == 3 {
                    i128::from(raw)
                } else {
                    i128::from(sign_extend_u64(raw, wide))
                };
                let shifted = (value + round) >> shift;
                let result = match opc >> 1 {
                    0 => shifted.clamp(0, i128::from(nmask)),
                    2 => shifted.clamp(-(1i128 << (narrow - 1)), (1i128 << (narrow - 1)) - 1),
                    3 => shifted.min(i128::from(nmask)),
                    _ => shifted,
                };
                let result = result as u128 & u128::from(nmask);
                out |= result << (i * wide + if top { narrow } else { 0 });
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::ShiftLeftLong {
            zd,
            zn,
            esize,
            shift,
            signed,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let n = cpu.regs.read_q(zn);
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let raw = ((n >> (i * wide + if top { narrow } else { 0 })) as u64) & lane_mask(narrow);
                let value = if signed {
                    sign_extend_u64(raw, narrow) as u64
                } else {
                    raw
                };
                out |= u128::from((value << shift) & lane_mask(wide)) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::ShiftRightAccum {
            zda,
            zn,
            esize,
            shift,
            signed,
            round,
        } => {
            let bits = 8u32 << esize;
            let (n, d) = (cpu.regs.read_q(zn), cpu.regs.read_q(zda));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let raw = ((n >> (i * bits)) as u64) & lane_mask(bits);
                // i128 holds any lane plus the rounding bit, and a shift by the whole width of a 64-bit lane.
                let mut value = if signed {
                    i128::from(sign_extend_u64(raw, bits))
                } else {
                    i128::from(raw)
                };
                if round {
                    value += 1i128 << (shift - 1);
                }
                let old = (d >> (i * bits)) as u64;
                let sum = old.wrapping_add((value >> shift) as u64) & lane_mask(bits);
                out |= u128::from(sum) << (i * bits);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::ShiftInsert {
            zd,
            zn,
            esize,
            shift,
            left,
        } => {
            let bits = 8u32 << esize;
            let (n, d) = (cpu.regs.read_q(zn), cpu.regs.read_q(zd));
            let ones = u128::from(lane_mask(bits));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let a = (n >> (i * bits)) & ones;
                let old = (d >> (i * bits)) & ones;
                // A right shift by the whole lane width reaches no bit, so `Zd` stays.
                let (moved, reached) = if left {
                    ((a << shift) & ones, (ones << shift) & ones)
                } else {
                    (a >> shift, ones >> shift)
                };
                out |= ((old & !reached) | moved) << (i * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::AddSubNarrowHigh {
            zd,
            zn,
            zm,
            esize,
            sub,
            round,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (wmask, nmask) = (lane_mask(wide), lane_mask(narrow));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let half = if round { 1u64 << (narrow - 1) } else { 0 };
            let mut out = 0u128;
            if top {
                let old = cpu.regs.read_q(zd);
                for i in 0..(128 / wide) {
                    out |= old & (u128::from(nmask) << (i * wide));
                }
            }
            for i in 0..(128 / wide) {
                let a = ((n >> (i * wide)) as u64) & wmask;
                let b = ((m >> (i * wide)) as u64) & wmask;
                let b = if sub { b.wrapping_neg() } else { b };
                let result = (a.wrapping_add(b).wrapping_add(half) & wmask) >> narrow;
                out |= u128::from(result) << (i * wide + if top { narrow } else { 0 });
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningDblMul { zd, zn, zm, esize, top } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let nmask = lane_mask(narrow);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let wmax = (1i128 << (wide - 1)) - 1;
            let wmin = -(1i128 << (wide - 1));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = i128::from(sign_extend_u64(((n >> src) as u64) & nmask, narrow));
                let b = i128::from(sign_extend_u64(((m >> src) as u64) & nmask, narrow));
                // The doubled product of two narrow lanes fits i128; only MIN * MIN (2^(wide-1)) leaves the wide lane.
                let prod = (2 * a * b).clamp(wmin, wmax);
                out |= (prod as u128 & u128::from(lane_mask(wide))) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningMul {
            zd,
            zn,
            zm,
            esize,
            signed,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                // A product of two narrow lanes always fits the wide lane, so wrapping_mul never wraps here.
                let prod = if signed {
                    sign_extend_u64(a, narrow).wrapping_mul(sign_extend_u64(b, narrow)) as u64
                } else {
                    a.wrapping_mul(b)
                };
                out |= u128::from(prod & wmask) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningPolyMul { zd, zn, zm, esize, top } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                // Carryless (GF(2)) multiply: add a, shifted by each set bit of b, with XOR instead of carries.
                let mut prod = 0u64;
                for bit in 0..narrow {
                    if (b >> bit) & 1 != 0 {
                        prod ^= a << bit;
                    }
                }
                out |= u128::from(prod & wmask) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningAdd {
            zd,
            zn,
            zm,
            esize,
            signed,
            top,
            sub,
            wide: wide_zn,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                // Narrow lane 2*i (bottom) or 2*i+1 (top) feeds wide lane i.
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                let (a, b) = if signed {
                    (sign_extend_u64(a, narrow) as u64, sign_extend_u64(b, narrow) as u64)
                } else {
                    (a, b)
                };
                let a = if wide_zn { ((n >> (i * wide)) as u64) & wmask } else { a };
                let sum = if sub { a.wrapping_sub(b) } else { a.wrapping_add(b) };
                out |= u128::from(sum & wmask) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningAddInterleaved {
            zd,
            zn,
            zm,
            esize,
            sub,
            tb,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                // The two sources take opposite halves of each narrow pair: Zn even / Zm odd (BT), or the reverse.
                let src_n = (2 * i + u32::from(tb)) * narrow;
                let src_m = (2 * i + u32::from(!tb)) * narrow;
                let a = sign_extend_u64(((n >> src_n) as u64) & nmask, narrow) as u64;
                let b = sign_extend_u64(((m >> src_m) as u64) & nmask, narrow) as u64;
                let sum = if sub { a.wrapping_sub(b) } else { a.wrapping_add(b) };
                out |= u128::from(sum & wmask) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningAbsDiff {
            zd,
            zn,
            zm,
            esize,
            signed,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                // The absolute difference of two narrow lanes always fits the wide lane.
                let diff = if signed {
                    sign_extend_u64(a, narrow).abs_diff(sign_extend_u64(b, narrow))
                } else {
                    a.abs_diff(b)
                };
                out |= u128::from(diff & wmask) << (i * wide);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::WideningAbsDiffAccum {
            zda,
            zn,
            zm,
            esize,
            signed,
            top,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m, acc) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm), cpu.regs.read_q(zda));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                let diff = if signed {
                    sign_extend_u64(a, narrow).abs_diff(sign_extend_u64(b, narrow))
                } else {
                    a.abs_diff(b)
                };
                let old = ((acc >> (i * wide)) as u64) & wmask;
                out |= u128::from(old.wrapping_add(diff) & wmask) << (i * wide);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::WideningDblMulAccum {
            zda,
            zn,
            zm,
            esize,
            top,
            sub,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let nmask = lane_mask(narrow);
            let (n, m, acc) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm), cpu.regs.read_q(zda));
            let wmax = (1i128 << (wide - 1)) - 1;
            let wmin = -(1i128 << (wide - 1));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = i128::from(sign_extend_u64(((n >> src) as u64) & nmask, narrow));
                let b = i128::from(sign_extend_u64(((m >> src) as u64) & nmask, narrow));
                // Two saturations, as in the Arm pseudocode: the doubled product, then the accumulate.
                let prod = (2 * a * b).clamp(wmin, wmax);
                let old = i128::from(sign_extend_u64(((acc >> (i * wide)) as u64) & lane_mask(wide), wide));
                let new = if sub { old - prod } else { old + prod }.clamp(wmin, wmax);
                out |= (new as u128 & u128::from(lane_mask(wide))) << (i * wide);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::WideningDblMulAccumInterleaved {
            zda,
            zn,
            zm,
            esize,
            sub,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let nmask = lane_mask(narrow);
            let (n, m, acc) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm), cpu.regs.read_q(zda));
            let wmax = (1i128 << (wide - 1)) - 1;
            let wmin = -(1i128 << (wide - 1));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                // Zn uses the even (bottom) lane and Zm the odd (top) lane.
                let a = i128::from(sign_extend_u64(((n >> ((2 * i) * narrow)) as u64) & nmask, narrow));
                let b = i128::from(sign_extend_u64(((m >> ((2 * i + 1) * narrow)) as u64) & nmask, narrow));
                // Two saturations, as in the Arm pseudocode: the doubled product, then the accumulate.
                let prod = (2 * a * b).clamp(wmin, wmax);
                let old = i128::from(sign_extend_u64(((acc >> (i * wide)) as u64) & lane_mask(wide), wide));
                let new = if sub { old - prod } else { old + prod }.clamp(wmin, wmax);
                out |= (new as u128 & u128::from(lane_mask(wide))) << (i * wide);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::WideningMulAccum {
            zda,
            zn,
            zm,
            esize,
            signed,
            top,
            sub,
        } => {
            let wide = 8u32 << esize;
            let narrow = wide / 2;
            let (nmask, wmask) = (lane_mask(narrow), lane_mask(wide));
            let (n, m, acc) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm), cpu.regs.read_q(zda));
            let mut out = 0u128;
            for i in 0..(128 / wide) {
                let src = (2 * i + u32::from(top)) * narrow;
                let a = ((n >> src) as u64) & nmask;
                let b = ((m >> src) as u64) & nmask;
                // The product of two narrow lanes always fits in 64 bits (at most 32 x 32 bits).
                let prod = if signed {
                    sign_extend_u64(a, narrow).wrapping_mul(sign_extend_u64(b, narrow)) as u64
                } else {
                    a.wrapping_mul(b)
                };
                let old = ((acc >> (i * wide)) as u64) & wmask;
                let new = if sub {
                    old.wrapping_sub(prod)
                } else {
                    old.wrapping_add(prod)
                };
                out |= u128::from(new & wmask) << (i * wide);
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::AbsDiffAccum {
            zda,
            zn,
            zm,
            esize,
            signed,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let (acc, n, m) = (cpu.regs.read_q(zda), cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let a = ((n >> shift) as u64) & mask;
                let b = ((m >> shift) as u64) & mask;
                let d = if signed {
                    let (sa, sb) = (sign_extend_u64(a, bits), sign_extend_u64(b, bits));
                    // Exact difference fits i128; its magnitude is taken modulo the lane width.
                    (i128::from(sa) - i128::from(sb)).unsigned_abs() as u64
                } else {
                    a.abs_diff(b)
                };
                let r = (((acc >> shift) as u64) & mask).wrapping_add(d) & mask;
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zda, out);
        }
        SveOp::Pairwise {
            zdn,
            pg,
            zm,
            esize,
            code,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            // Both sources are read before the write, so `Zm == Zdn` sees the old value.
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let lane = |v: u128, i: u32| ((v >> (i * bits)) as u64) & mask;
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let r = if lane_active(pred, i, esize) {
                    let src = if i % 2 == 0 { dn } else { m };
                    let (a, b) = (lane(src, i & !1), lane(src, i | 1));
                    let a_is_less = sign_extend_u64(a, bits) < sign_extend_u64(b, bits);
                    match code {
                        1 => a.wrapping_add(b) & mask,
                        4 => {
                            if a_is_less {
                                b
                            } else {
                                a
                            }
                        }
                        5 => a.max(b),
                        6 => {
                            if a_is_less {
                                a
                            } else {
                                b
                            }
                        }
                        _ => a.min(b),
                    }
                } else {
                    lane(dn, i)
                };
                out |= u128::from(r) << (i * bits);
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::HalvingPred {
            zdn,
            pg,
            zm,
            esize,
            signed,
            kind,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let a = ((dn >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let b = ((m >> shift) as u64) & mask;
                    let (x, y) = if signed {
                        (
                            i128::from(sign_extend_u64(a, bits)),
                            i128::from(sign_extend_u64(b, bits)),
                        )
                    } else {
                        (i128::from(a), i128::from(b))
                    };
                    // The exact result fits i128; the shift is arithmetic (floor), then the low lane bits are kept.
                    let exact = match kind {
                        0 => x + y,
                        1 => x - y,
                        2 => x + y + 1,
                        _ => y - x,
                    };
                    ((exact >> 1) as u64) & mask
                } else {
                    a
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::SatPred {
            zdn,
            pg,
            zm,
            esize,
            code,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let a = ((dn >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let b = ((m >> shift) as u64) & mask;
                    let (sa, sb) = (
                        i128::from(sign_extend_u64(a, bits)),
                        i128::from(sign_extend_u64(b, bits)),
                    );
                    let (ua, ub) = (i128::from(a), i128::from(b));
                    let smax = (1i128 << (bits - 1)) - 1;
                    let smin = -(1i128 << (bits - 1));
                    let umax = (1i128 << bits) - 1;
                    // The exact result always fits i128 (lanes are at most 64 bits); clamp to the lane range.
                    let (exact, lo, hi) = match code {
                        0 => (sa + sb, smin, smax),
                        1 => (ua + ub, 0, umax),
                        2 => (sa - sb, smin, smax),
                        3 => (ua - ub, 0, umax),
                        4 => (sa + ub, smin, smax),
                        5 => (ua + sb, 0, umax),
                        6 => (sb - sa, smin, smax),
                        _ => (ub - ua, 0, umax),
                    };
                    (exact.clamp(lo, hi) as u64) & mask
                } else {
                    a
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::ShiftPred {
            zdn,
            pg,
            zm,
            esize,
            code,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let (sat, round, unsigned) = (code & 8 != 0, code & 2 != 0, code & 1 != 0);
            let (value, amount) = if code & 4 != 0 { (m, dn) } else { (dn, m) };
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    let a = ((value >> shift) as u64) & mask;
                    let by = sign_extend_u64(((amount >> shift) as u64) & mask, bits);
                    shift_lane(a, by, bits, sat, round, unsigned)
                } else {
                    ((dn >> shift) as u64) & mask
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::SatShiftImm {
            zdn,
            pg,
            esize,
            shift,
            code,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let dn = cpu.regs.read_q(zdn);
            let right = matches!(code, 12 | 13);
            let by = if right { -i64::from(shift) } else { i64::from(shift) };
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let at = i * bits;
                let a = ((dn >> at) as u64) & mask;
                let r = if !lane_active(pred, i, esize) {
                    a
                } else if code == 15 {
                    // SQSHLU: signed input, unsigned limits. A negative lane sticks at zero.
                    let a = if sign_extend_u64(a, bits) < 0 { 0 } else { a };
                    shift_lane(a, by, bits, true, false, true)
                } else {
                    // SQSHL / UQSHL saturate; SRSHR / URSHR round. Odd codes are unsigned.
                    shift_lane(a, by, bits, !right, right, code & 1 != 0)
                };
                out |= u128::from(r) << at;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::SatUnary { zd, pg, zn, esize, neg } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let smax = (1i128 << (bits - 1)) - 1;
            let smin = -(1i128 << (bits - 1));
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    let v = i128::from(sign_extend_u64(((n >> shift) as u64) & mask, bits));
                    // The most negative value has no positive counterpart, so both forms stick at the maximum.
                    let exact = if neg { -v } else { v.abs() };
                    (exact.clamp(smin, smax) as u64) & mask
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::SatDoublingMulHigh {
            zd,
            zn,
            zm,
            esize,
            round,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let smax = (1i128 << (bits - 1)) - 1;
            let mut out = 0u128;
            for i in 0..(128 / bits) {
                let shift = i * bits;
                let a = i128::from(sign_extend_u64(((n >> shift) as u64) & mask, bits));
                let b = i128::from(sign_extend_u64(((m >> shift) as u64) & mask, bits));
                // Double the product, add half a unit in the last place when rounding, keep the high half.
                // Only most-negative * most-negative overflows (to 2^(bits-1)); it sticks at the maximum.
                let wide = 2 * a * b + if round { 1i128 << (bits - 1) } else { 0 };
                let r = (wide >> bits).min(smax);
                out |= u128::from((r as u64) & mask) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::BitwisePred { zdn, pg, zm, esize, op } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let a = ((dn >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let b = ((m >> shift) as u64) & mask;
                    match op {
                        BitwiseOp::And => a & b,
                        BitwiseOp::Orr => a | b,
                        BitwiseOp::Eor => a ^ b,
                        BitwiseOp::Bic => a & !b,
                    }
                } else {
                    a
                };
                out |= u128::from(r & mask) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::PredShiftImm {
            zdn,
            pg,
            esize,
            shift,
            kind,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let dn = cpu.regs.read_q(zdn);
            let mut out = 0u128;
            for i in 0..lanes {
                let sh = i * bits;
                let a = ((dn >> sh) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let s = u32::from(shift);
                    if s >= bits {
                        match kind {
                            ShiftKind::Lsl | ShiftKind::Lsr => 0,
                            ShiftKind::Asr => {
                                if ((a >> (bits - 1)) & 1) != 0 {
                                    mask
                                } else {
                                    0
                                }
                            }
                        }
                    } else {
                        match kind {
                            ShiftKind::Lsl => (a << s) & mask,
                            ShiftKind::Lsr => (a & mask) >> s,
                            ShiftKind::Asr => ((sign_extend_u64(a, bits) >> s) as u64) & mask,
                        }
                    }
                } else {
                    a
                };
                out |= u128::from(r) << sh;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::Pfalse { pd } => {
            cpu.regs.p[pd as usize] = 0;
        }
        SveOp::Ptest { pg, pn } => {
            let g = cpu.regs.p[pg as usize];
            let n_reg = cpu.regs.p[pn as usize];
            let mut first = true;
            let mut n = false;
            let mut z = true;
            let mut c = true;
            for byte in 0..16 {
                if ((g >> byte) & 1) != 0 {
                    let bit = ((n_reg >> byte) & 1) != 0;
                    if first {
                        n = bit;
                        first = false;
                    }
                    if bit {
                        z = false;
                    }
                    c = !bit;
                }
            }
            cpu.regs.pstate.n = n;
            cpu.regs.pstate.z = z;
            cpu.regs.pstate.c = c;
            cpu.regs.pstate.v = false;
        }
        SveOp::PredLogic {
            pd,
            pg,
            pn,
            pm,
            op,
            set_flags,
        } => {
            let g = cpu.regs.p[pg as usize];
            let n = cpu.regs.p[pn as usize];
            let m = cpu.regs.p[pm as usize];
            let raw = match op {
                PredLogicOp::And => n & m,
                PredLogicOp::Bic => n & !m,
                PredLogicOp::Eor => n ^ m,
                PredLogicOp::Orr => n | m,
                PredLogicOp::Orn => n | !m,
                PredLogicOp::Nor => !(n | m),
                PredLogicOp::Nand => !(n & m),
                PredLogicOp::Sel => (n & g) | (m & !g),
            };
            // `SEL` takes `Pm` where `Pg` is false; every other operation gives false there.
            let res = if op == PredLogicOp::Sel { raw } else { raw & g };
            cpu.regs.p[pd as usize] = res;
            if set_flags {
                pred_test(cpu, g, res, 0);
            }
        }
        SveOp::IntCmpReg {
            pd,
            pg,
            zn,
            zm,
            esize,
            op,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u16;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let a = ((n >> (i * bits)) as u64) & mask;
                    let b = ((m >> (i * bits)) as u64) & mask;
                    let cond = match op {
                        IntCmpOp::Eq => a == b,
                        IntCmpOp::Ne => a != b,
                        IntCmpOp::Hs => a >= b,
                        IntCmpOp::Hi => a > b,
                        IntCmpOp::Ge => sign_extend_u64(a, bits) >= sign_extend_u64(b, bits),
                        IntCmpOp::Gt => sign_extend_u64(a, bits) > sign_extend_u64(b, bits),
                        IntCmpOp::Lt | IntCmpOp::Le | IntCmpOp::Lo | IntCmpOp::Ls => {
                            unreachable!("the register compare decoder never produces these")
                        }
                    };
                    if cond {
                        out |= 1u16 << (i << esize);
                    }
                }
            }
            cpu.regs.p[pd as usize] = out;
            pred_test(cpu, pred, out, esize);
        }
        SveOp::IntCmpImm {
            pd,
            pg,
            zn,
            imm,
            esize,
            op,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let mut out = 0u16;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let a = ((n >> (i * bits)) as u64) & mask;
                    let cond = match op {
                        IntCmpOp::Eq => sign_extend_u64(a, bits) == imm,
                        IntCmpOp::Ne => sign_extend_u64(a, bits) != imm,
                        IntCmpOp::Ge => sign_extend_u64(a, bits) >= imm,
                        IntCmpOp::Gt => sign_extend_u64(a, bits) > imm,
                        IntCmpOp::Hs => a >= (imm as u64),
                        IntCmpOp::Hi => a > (imm as u64),
                        IntCmpOp::Lt => sign_extend_u64(a, bits) < imm,
                        IntCmpOp::Le => sign_extend_u64(a, bits) <= imm,
                        IntCmpOp::Lo => a < (imm as u64),
                        IntCmpOp::Ls => a <= (imm as u64),
                    };
                    if cond {
                        out |= 1u16 << (i << esize);
                    }
                }
            }
            cpu.regs.p[pd as usize] = out;
            pred_test(cpu, pred, out, esize);
        }
        SveOp::FpCmp {
            pd,
            pg,
            zn,
            zm,
            esize,
            op,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let fmt = match esize {
                1 => softfp::F16,
                2 => softfp::F32,
                _ => softfp::F64,
            };
            let env = fp_env(bits, cpu.regs.fpcr);
            let _ = softfp::take_flags();
            let mut out = 0u16;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let a = softfp::flush_input(fmt, env, ((n >> (i * bits)) as u64) & mask);
                    let b = softfp::flush_input(fmt, env, ((m >> (i * bits)) as u64) & mask);
                    let absolute = matches!(op, FpCmpOp::Age | FpCmpOp::Agt);
                    let (a, b) = if absolute { (fmt.abs(a), fmt.abs(b)) } else { (a, b) };
                    let signalling = absolute || matches!(op, FpCmpOp::Ge | FpCmpOp::Gt);
                    softfp::raise_compare(fmt, a, b, signalling);
                    let cond = if fmt.is_nan(a) || fmt.is_nan(b) {
                        matches!(op, FpCmpOp::Ne | FpCmpOp::Uo)
                    } else if esize == 1 {
                        let (_, z, c, _) = softfp::compare_f16_nzcv(a, b);
                        match op {
                            FpCmpOp::Eq => z,
                            FpCmpOp::Ne => !z,
                            FpCmpOp::Ge | FpCmpOp::Age => c,
                            FpCmpOp::Gt | FpCmpOp::Agt => c && !z,
                            FpCmpOp::Uo => false,
                        }
                    } else if esize == 2 {
                        let fa = f32::from_bits(a as u32);
                        let fb = f32::from_bits(b as u32);
                        match op {
                            FpCmpOp::Eq => fa == fb,
                            FpCmpOp::Ne => fa != fb,
                            FpCmpOp::Ge | FpCmpOp::Age => fa >= fb,
                            FpCmpOp::Gt | FpCmpOp::Agt => fa > fb,
                            FpCmpOp::Uo => false,
                        }
                    } else {
                        let fa = f64::from_bits(a);
                        let fb = f64::from_bits(b);
                        match op {
                            FpCmpOp::Eq => fa == fb,
                            FpCmpOp::Ne => fa != fb,
                            FpCmpOp::Ge | FpCmpOp::Age => fa >= fb,
                            FpCmpOp::Gt | FpCmpOp::Agt => fa > fb,
                            FpCmpOp::Uo => false,
                        }
                    };
                    if cond {
                        out |= 1u16 << (i << esize);
                    }
                }
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            // Unlike the integer compares, the FP compares leave NZCV alone.
            cpu.regs.p[pd as usize] = out;
        }
        SveOp::LdrP { pt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * (vl as i64 / 8)) as u64);
            let value = if vl == 16 {
                u32::from(mem.read_u16(addr)?)
            } else {
                mem.read_u32(addr)?
            };
            cpu.regs.write_p(pt, value);
        }
        SveOp::StrP { pt, rn, simm9 } => {
            let addr = cpu
                .regs
                .read_x_or_sp(rn)
                .wrapping_add((i64::from(simm9) * (vl as i64 / 8)) as u64);
            if vl == 16 {
                mem.write_u16(addr, cpu.regs.read_p(pt) as u16)?;
            } else {
                mem.write_u32(addr, cpu.regs.read_p(pt))?;
            }
        }
        SveOp::IntImm { zdn, esize, op, imm } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let umax = i128::from(mask);
            let (smin, smax) = (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1);
            let dn = cpu.regs.read_q(zdn);
            let k = i128::from(imm);
            let mut out = 0u128;
            for i in 0..128 / bits {
                let a = ((dn >> (i * bits)) as u64) & mask;
                let (u, s) = (i128::from(a), i128::from(sign_extend_u64(a, bits)));
                let r = match op {
                    IntImmOp::Add => u + k,
                    IntImmOp::Sub => u - k,
                    IntImmOp::Subr => k - u,
                    IntImmOp::Sqadd => (s + k).clamp(smin, smax),
                    IntImmOp::Uqadd => (u + k).min(umax),
                    IntImmOp::Sqsub => (s - k).clamp(smin, smax),
                    IntImmOp::Uqsub => (u - k).max(0),
                    IntImmOp::Smax => s.max(k),
                    IntImmOp::Umax => u.max(k),
                    IntImmOp::Smin => s.min(k),
                    IntImmOp::Umin => u.min(k),
                    IntImmOp::Mul => u * k,
                };
                out |= u128::from(r as u64 & mask) << (i * bits);
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::LogicalImm { zdn, op, imm } => {
            let dn = cpu.regs.read_q(zdn);
            let k = broadcast_u64(imm, 3);
            let out = match op {
                BitwiseOp::And => dn & k,
                BitwiseOp::Orr => dn | k,
                BitwiseOp::Eor => dn ^ k,
                BitwiseOp::Bic => dn & !k,
            };
            cpu.regs.write_q(zdn, out);
        }
        SveOp::DupPattern { zd, imm } => cpu.regs.write_q(zd, broadcast_u64(imm, 3)),
        SveOp::FcpyImm { zd, pg, esize, imm } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let d = cpu.regs.read_q(zd);
            let mut out = 0u128;
            for i in 0..128 / bits {
                let lane = if lane_active(pred, i, esize) {
                    imm
                } else {
                    ((d >> (i * bits)) as u64) & mask
                };
                out |= u128::from(lane) << (i * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::ShiftImm {
            zd,
            zn,
            esize,
            shift,
            kind,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let n = cpu.regs.read_q(zn);
            let s = u32::from(shift);
            let mut out = 0u128;
            for i in 0..128 / bits {
                let a = ((n >> (i * bits)) as u64) & mask;
                // A right shift by the whole lane (64 for D) leaves zero, or the sign for `ASR`.
                let r = match kind {
                    ShiftKind::Lsl => a << s,
                    ShiftKind::Lsr => a.checked_shr(s).unwrap_or(0),
                    ShiftKind::Asr => (sign_extend_u64(a, bits) >> s.min(bits - 1)) as u64,
                };
                out |= u128::from(r & mask) << (i * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Asrd { zdn, pg, esize, shift } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let dn = cpu.regs.read_q(zdn);
            let mut out = 0u128;
            for i in 0..128 / bits {
                let mut a = ((dn >> (i * bits)) as u64) & mask;
                if lane_active(pred, i, esize) {
                    a = (i128::from(sign_extend_u64(a, bits)) / (1i128 << shift)) as u64 & mask;
                }
                out |= u128::from(a) << (i * bits);
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::PredFpImm {
            zdn,
            pg,
            esize,
            op,
            imm,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let f = Fmt::from_esize(bits);
            let env = fp_env(bits, cpu.regs.fpcr);
            let pred = cpu.regs.p[pg as usize];
            let dn = cpu.regs.read_q(zdn);
            let _ = softfp::take_flags();
            let mut out = 0u128;
            for i in 0..128 / bits {
                let mut a = ((dn >> (i * bits)) as u64) & mask;
                if lane_active(pred, i, esize) {
                    let minmax = |is_min, numeric| sve_fp_minmax(f, env, a, imm, bits, is_min, numeric);
                    a = mask
                        & match op {
                            FpImmOp::Add => softfp::binop(f, env, BinOp::Add, a, imm),
                            FpImmOp::Sub => softfp::binop(f, env, BinOp::Sub, a, imm),
                            FpImmOp::Mul => softfp::binop(f, env, BinOp::Mul, a, imm),
                            FpImmOp::Subr => softfp::binop(f, env, BinOp::Sub, imm, a),
                            FpImmOp::Maxnm => minmax(false, true),
                            FpImmOp::Minnm => minmax(true, true),
                            FpImmOp::Max => minmax(false, false),
                            FpImmOp::Min => minmax(true, false),
                        };
                }
                out |= u128::from(a) << (i * bits);
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zdn, out);
        }
        SveOp::FpCmpZero { pd, pg, zn, esize, op } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let f = Fmt::from_esize(bits);
            let env = fp_env(bits, cpu.regs.fpcr);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let _ = softfp::take_flags();
            let mut out = 0u16;
            for i in 0..128 / bits {
                if !lane_active(pred, i, esize) {
                    continue;
                }
                let a = softfp::flush_input(f, env, ((n >> (i * bits)) as u64) & mask);
                // The ordered compares signal on any NaN, `EQ`/`NE` only on a signalling one.
                softfp::raise_compare(f, a, 0, !matches!(op, FpZeroCmpOp::Eq | FpZeroCmpOp::Ne));
                let ordered = !f.is_nan(a);
                let (zero, negative) = (f.is_zero(a), a >> (bits - 1) != 0);
                let cond = match op {
                    FpZeroCmpOp::Ge => ordered && (zero || !negative),
                    FpZeroCmpOp::Gt => ordered && !zero && !negative,
                    FpZeroCmpOp::Lt => ordered && !zero && negative,
                    FpZeroCmpOp::Le => ordered && (zero || negative),
                    FpZeroCmpOp::Eq => ordered && zero,
                    FpZeroCmpOp::Ne => !(ordered && zero),
                };
                out |= u16::from(cond) << (i << esize);
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.p[pd as usize] = out;
        }
        SveOp::DupImm { zd, esize, imm } => {
            cpu.regs.write_q(zd, broadcast_u64(i64::from(imm) as u64, esize));
        }
        SveOp::CpyImm {
            zd,
            pg,
            esize,
            imm,
            merging,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let d = if merging { cpu.regs.read_q(zd) } else { 0 };
            let imm_lane = (i64::from(imm) as u64) & mask;
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let lane = if lane_active(pred, i, esize) {
                    imm_lane
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(lane) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::PredIntUnary { zd, pg, zn, esize, neg } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    let s = sign_extend_u64(((n >> shift) as u64) & mask, bits);
                    let res = if neg { s.wrapping_neg() } else { s.wrapping_abs() };
                    (res as u64) & mask
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::HistSeg { zd, zn, zm } => {
            // One quadword segment per 128 bits; today the register is one segment.
            let (n, m) = (cpu.regs.read_q(zn).to_le_bytes(), cpu.regs.read_q(zm).to_le_bytes());
            let out = n.map(|x| m.iter().filter(|&&y| y == x).count() as u8);
            cpu.regs.write_q(zd, u128::from_le_bytes(out));
        }
        SveOp::HistCnt { zd, pg, zn, zm, esize } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for e in (0..(vl >> esize) as u32).filter(|&e| lane_active(pred, e, esize)) {
                let x = (n >> (e * bits)) as u64 & mask;
                let count = (0..=e)
                    .filter(|&i| lane_active(pred, i, esize) && (m >> (i * bits)) as u64 & mask == x)
                    .count();
                out |= (count as u128) << (e * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Match {
            pd,
            pg,
            zn,
            zm,
            esize,
            negate,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let per_segment = 128 / bits;
            let pred = cpu.regs.p[pg as usize];
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut res = 0u16;
            for e in (0..(vl >> esize) as u32).filter(|&e| lane_active(pred, e, esize)) {
                let x = (n >> (e * bits)) as u64 & mask;
                let found = (0..per_segment).any(|i| (m >> (i * bits)) as u64 & mask == x);
                if found != negate {
                    res |= 1 << (e << esize);
                }
            }
            cpu.regs.p[pd as usize] = res;
            pred_test(cpu, pred, res, esize);
        }
        SveOp::Gather {
            zt,
            pg,
            address,
            esize,
            msz,
            signed,
            first_fault,
        } => {
            if first_fault {
                return load_until_fault(cpu, mem, (zt, pg), (esize, msz, signed), true, |cpu, i| {
                    lane_address(cpu, address, i, esize, msz)
                });
            }
            let bits = 8u32 << esize;
            let pred = cpu.regs.read_p(pg);
            let mut out = [0u128; 2];
            for i in (0..(vl >> esize) as u32).filter(|&i| lane_active(pred, i, esize)) {
                let addr = lane_address(cpu, address, i, esize, msz);
                put_lane(&mut out, i, bits, load_element(mem, addr, msz, signed)?);
            }
            // Written last: `Zt` may be the offset register.
            cpu.regs.write_z(zt, out);
        }
        SveOp::Scatter {
            zt,
            pg,
            address,
            esize,
            msz,
        } => {
            let bits = 8u32 << esize;
            let pred = cpu.regs.read_p(pg);
            let active = || (0..(vl >> esize) as u32).filter(move |&i| lane_active(pred, i, esize));
            // Check every address before the first write.
            for i in active() {
                mem.check_write(lane_address(cpu, address, i, esize, msz), 1 << msz)?;
            }
            let src = cpu.regs.read_z(zt);
            for i in active() {
                let addr = lane_address(cpu, address, i, esize, msz);
                let val = z_lane(src, i, bits);
                match msz {
                    0 => mem.write_u8(addr, val as u8)?,
                    1 => mem.write_u16(addr, val as u16)?,
                    2 => mem.write_u32(addr, val as u32)?,
                    _ => mem.write_u64(addr, val)?,
                }
            }
        }
        SveOp::BitReduce {
            vd,
            pg,
            zn,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let active = (0..(vl >> esize) as u32)
                .filter(|&i| lane_active(pred, i, esize))
                .map(|i| (n >> (i * bits)) as u64 & mask);
            // With nothing active the result is the identity of the operation.
            let res = match kind {
                BitReduceKind::Orv => active.fold(0, |a, x| a | x),
                BitReduceKind::Eorv => active.fold(0, |a, x| a ^ x),
                BitReduceKind::Andv => active.fold(mask, |a, x| a & x),
            };
            cpu.regs.write_q(vd, u128::from(res));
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
            let lanes = (vl >> esize) as u32;
            let pred = cpu.regs.p[pg as usize];
            let found = (0..lanes).rev().find(|&i| lane_active(pred, i, esize));
            // With nothing active, "after" means lane 0 and "at" the final lane; the conditional forms take neither.
            let index = match found {
                Some(i) if after => (i + 1) % lanes,
                Some(i) => i,
                None if after => 0,
                None => lanes - 1,
            };
            let element = (cpu.regs.read_q(zm) >> (index * bits)) as u64 & mask;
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
                        cpu.regs.write_q(rdn, broadcast_u64(element, esize));
                    }
                }
            }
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
            } & lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let mut out = cpu.regs.read_q(zd);
            for i in (0..(vl >> esize) as u32).filter(|&i| lane_active(pred, i, esize)) {
                let shift = i * bits;
                out = out & !(u128::from(lane_mask(bits)) << shift) | u128::from(value) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::VecInt { zd, zn, zm, esize, op } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let (n, m) = (cpu.regs.read_q(zn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(vl >> esize) as u32 {
                let shift = i * bits;
                let (a, b) = ((n >> shift) as u64 & mask, (m >> shift) as u64 & mask);
                let (sa, sb) = (sign_extend_u64(a, bits), sign_extend_u64(b, bits));
                let r = match op {
                    VecIntOp::Mul => a.wrapping_mul(b) & mask,
                    VecIntOp::Smulh => ((i128::from(sa) * i128::from(sb)) >> bits) as u64 & mask,
                    VecIntOp::Umulh => ((u128::from(a) * u128::from(b)) >> bits) as u64,
                    VecIntOp::Sqadd => sat_add(a, i128::from(sb), bits, false),
                    VecIntOp::Uqadd => sat_add(a, i128::from(b), bits, true),
                    VecIntOp::Sqsub => sat_add(a, -i128::from(sb), bits, false),
                    VecIntOp::Uqsub => sat_add(a, -i128::from(b), bits, true),
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Tbl2 { zd, zn, zm, esize } | SveOp::Tbx { zd, zn, zm, esize } => {
            let extends = matches!(op, SveOp::Tbx { .. });
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let lanes = vl >> esize;
            let table = [cpu.regs.read_q(zn), cpu.regs.read_q((zn + 1) % 32)];
            // `TBX` indexes one register and keeps the lane of `Zd` past it; `TBL` indexes both and gives zero.
            let entries = if extends { lanes } else { 2 * lanes };
            let (old, indices) = (cpu.regs.read_q(zd), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..lanes as u32 {
                let shift = i * bits;
                let index = (indices >> shift) as u64 & mask;
                let r = if index < entries {
                    (table[(index / lanes) as usize] >> ((index % lanes) as u32 * bits)) as u64 & mask
                } else if extends {
                    (old >> shift) as u64 & mask
                } else {
                    0
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::LdStruct {
            zt,
            pg,
            rn,
            offset,
            msz,
            nregs,
        } => {
            let base = struct_address(cpu, rn, offset, nregs, msz);
            exec_ld_struct(cpu, mem, (zt, pg, base), (msz, nregs))?;
        }
        SveOp::StStruct {
            zt,
            pg,
            rn,
            offset,
            msz,
            nregs,
        } => {
            let base = struct_address(cpu, rn, offset, nregs, msz);
            exec_st_struct(cpu, mem, (zt, pg, base), (msz, nregs))?;
        }
        SveOp::Ld1Broadcast {
            zt,
            pg,
            rn,
            imm,
            esize,
            msz,
            signed,
        } => {
            let pred = cpu.regs.read_p(pg);
            let bits = 8u32 << esize;
            let lanes = (vl >> esize) as u32;
            let mut out = [0u128; 2];
            // The element is read once, and only when some lane is active.
            if (0..lanes).any(|i| lane_active(pred, i, esize)) {
                let addr = cpu.regs.read_x_or_sp(rn).wrapping_add(u64::from(imm) << msz);
                let val = load_element(mem, addr, msz, signed)?;
                for i in (0..lanes).filter(|&i| lane_active(pred, i, esize)) {
                    put_lane(&mut out, i, bits, val);
                }
            }
            cpu.regs.write_z(zt, out);
        }
        SveOp::Ld1Quadword {
            zt,
            pg,
            rn,
            offset,
            msz,
        } => {
            let pred = cpu.regs.p[pg as usize];
            let offset = match offset {
                ScalarOffset::Imm(simm4) => (i64::from(simm4) * 16) as u64,
                ScalarOffset::Reg(rm) => cpu.regs.read_x(rm) << msz,
            };
            let base = cpu.regs.read_x_or_sp(rn).wrapping_add(offset);
            // Always 16 bytes, whatever the vector length, under the first segment's predicate bits.
            let bits = 8u32 << msz;
            let mut out = 0u128;
            for i in (0..16u32 >> msz).filter(|&i| lane_active(pred, i, msz)) {
                let val = load_element(mem, base.wrapping_add(u64::from(i) << msz), msz, false)?;
                out |= u128::from(val) << (i * bits);
            }
            // A longer vector repeats them.
            cpu.regs.write_z(zt, [out, if vl == 16 { 0 } else { out }]);
        }
        SveOp::PredShiftVec {
            zdn,
            pg,
            zm,
            esize,
            kind,
            wide,
            reversed,
        } => {
            let bits = 8u32 << esize;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let mut out = 0u128;
            for i in 0..(vl >> esize) as u32 {
                let shift = i * bits;
                let a = (dn >> shift) as u64 & mask;
                let r = if lane_active(pred, i, esize) {
                    let b = (m >> shift) as u64 & mask;
                    let (value, amount) = if reversed { (b, a) } else { (a, b) };
                    // The wide forms take the amount from the 64-bit element that holds the lane.
                    let amount = if wide { (m >> (shift & !63)) as u64 } else { amount };
                    shift_by_amount(kind, value, amount, bits)
                } else {
                    a
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zdn, out);
        }
        SveOp::PredUnary { zd, pg, zn, esize, op } => {
            let bits = 8u32 << esize;
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let mut out = 0u128;
            for i in 0..(vl >> esize) as u32 {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    unary_lane(op, (n >> shift) as u64 & lane_mask(bits), bits)
                } else {
                    (d >> shift) as u64 & lane_mask(bits)
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::PredFpUnary { zd, pg, zn, esize, neg } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let sign_bit = 1u64 << (bits - 1);
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    let v = ((n >> shift) as u64) & mask;
                    if neg { v ^ sign_bit } else { v & !sign_bit }
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::PredFpSqrt { zd, pg, zn, esize } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let f = match esize {
                1 => softfp::F16,
                2 => softfp::F32,
                _ => softfp::F64,
            };
            let env = fp_env(bits, cpu.regs.fpcr);
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let _ = softfp::take_flags();
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let r = if lane_active(pred, i, esize) {
                    softfp::sqrt(f, env, ((n >> shift) as u64) & mask) & mask
                } else {
                    ((d >> shift) as u64) & mask
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zd, out);
        }
        SveOp::Cvt {
            zd,
            pg,
            zn,
            kind,
            dst,
            src,
        } => {
            // The governing predicate is tested at the wider size; each container of that size holds one
            // source element in its low bits and gets the result extended to the container.
            let cesize = dst.max(src);
            let cbits = 8u32 << cesize;
            let sbits = 8u32 << src;
            let pred = cpu.regs.p[pg as usize];
            let (d, n) = (cpu.regs.read_q(zd), cpu.regs.read_q(zn));
            let fpcr = cpu.regs.fpcr;
            let _ = softfp::take_flags();
            let mut out = 0u128;
            for i in 0..128 / cbits {
                let shift = i * cbits;
                let r = if lane_active(pred, i, cesize) {
                    let a = ((n >> shift) as u64) & lane_mask(sbits);
                    let r = cvt_lane(kind, dst, src, fpcr, a);
                    // Hardware (Neoverse N2, differential run, #648 PR 7) sign-extends an FCVTZS result that is
                    // narrower than its container (`FCVTZS Zd.S, Pg/M, Zn.D`); every other result is zero-extended.
                    if kind == CvtKind::Fcvtzs && dst < cesize {
                        sign_extend_u64(r, 8u32 << dst) as u64 & lane_mask(cbits)
                    } else {
                        r
                    }
                } else {
                    ((d >> shift) as u64) & lane_mask(cbits)
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zd, out);
        }
        SveOp::PredFpMinMax {
            zdn,
            pg,
            zm,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let f = match esize {
                1 => softfp::F16,
                2 => softfp::F32,
                _ => softfp::F64,
            };
            let env = fp_env(bits, cpu.regs.fpcr);
            let pred = cpu.regs.p[pg as usize];
            let (dn, m) = (cpu.regs.read_q(zdn), cpu.regs.read_q(zm));
            let is_min = matches!(kind, FpMinMaxKind::Fmin | FpMinMaxKind::Fminnm);
            let numeric = matches!(kind, FpMinMaxKind::Fmaxnm | FpMinMaxKind::Fminnm);
            let _ = softfp::take_flags();
            let mut out = 0u128;
            for i in 0..lanes {
                let shift = i * bits;
                let a_raw = ((dn >> shift) as u64) & mask;
                let r = if lane_active(pred, i, esize) {
                    let b_raw = ((m >> shift) as u64) & mask;
                    sve_fp_minmax(f, env, a_raw, b_raw, bits, is_min, numeric) & mask
                } else {
                    a_raw
                };
                out |= u128::from(r) << shift;
            }
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(zdn, out);
        }
        SveOp::IntReduce {
            vd,
            pg,
            zn,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let mut any = false;
            let mut acc_s = 0i64;
            let mut acc_u = 0u64;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let raw_lane = ((n >> (i * bits)) as u64) & mask;
                    let s = sign_extend_u64(raw_lane, bits);
                    if !any {
                        acc_s = s;
                        acc_u = raw_lane;
                        any = true;
                    } else {
                        acc_s = match kind {
                            IntReduceKind::Smax => acc_s.max(s),
                            IntReduceKind::Smin => acc_s.min(s),
                            _ => acc_s,
                        };
                        acc_u = match kind {
                            IntReduceKind::Umax => acc_u.max(raw_lane),
                            IntReduceKind::Umin => acc_u.min(raw_lane),
                            _ => acc_u,
                        };
                    }
                }
            }
            let res = if !any {
                match kind {
                    IntReduceKind::Smax => (1u64 << (bits - 1)) & mask,
                    IntReduceKind::Smin => (mask >> 1) & mask,
                    IntReduceKind::Umax => 0,
                    IntReduceKind::Umin => mask,
                }
            } else {
                match kind {
                    IntReduceKind::Smax | IntReduceKind::Smin => (acc_s as u64) & mask,
                    IntReduceKind::Umax | IntReduceKind::Umin => acc_u & mask,
                }
            };
            cpu.regs.write_q(vd, u128::from(res));
        }
        SveOp::FpReduce {
            vd,
            pg,
            zn,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let f = match esize {
                1 => softfp::F16,
                2 => softfp::F32,
                _ => softfp::F64,
            };
            let env = fp_env(bits, cpu.regs.fpcr);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let _ = softfp::take_flags();
            // Arm `ReducePredicated`: inactive elements become the operation's identity and the vector is reduced
            // as a balanced binary tree (lower half first), not left to right. Identities: FADDV +0, FMAXV -Inf,
            // FMINV +Inf, FMAXNMV and FMINNMV the default quiet NaN (a NaN operand is "missing" for the NM forms).
            let sign_bit = 1u64 << (bits - 1);
            let pos_inf = f.infinity(false);
            let identity = match kind {
                FpReduceKind::Faddv => 0,
                FpReduceKind::Fmaxv => pos_inf | sign_bit,
                FpReduceKind::Fminv => pos_inf,
                FpReduceKind::Fmaxnmv | FpReduceKind::Fminnmv => f.default_nan(),
            };
            let mut level: Vec<u64> = (0..lanes)
                .map(|i| {
                    if lane_active(pred, i, esize) {
                        ((n >> (i * bits)) as u64) & mask
                    } else {
                        identity
                    }
                })
                .collect();
            while level.len() > 1 {
                level = level
                    .chunks(2)
                    .map(|pair| match kind {
                        FpReduceKind::Faddv => softfp::binop(f, env, BinOp::Add, pair[0], pair[1]) & mask,
                        FpReduceKind::Fmaxnmv => sve_fp_minmax(f, env, pair[0], pair[1], bits, false, true) & mask,
                        FpReduceKind::Fminnmv => sve_fp_minmax(f, env, pair[0], pair[1], bits, true, true) & mask,
                        FpReduceKind::Fmaxv => sve_fp_minmax(f, env, pair[0], pair[1], bits, false, false) & mask,
                        FpReduceKind::Fminv => sve_fp_minmax(f, env, pair[0], pair[1], bits, true, false) & mask,
                    })
                    .collect();
            }
            let res = level[0];
            cpu.regs.fpsr = (cpu.regs.fpsr | softfp::take_flags()) & FPSR_MASK;
            cpu.regs.write_q(vd, u128::from(res));
        }
        SveOp::Cntp { rd, pg, pn, esize } => {
            let elements = (vl >> esize) as u32;
            let active = cpu.regs.p[pg as usize] & cpu.regs.p[pn as usize];
            let mut count = 0u64;
            for i in 0..elements {
                if lane_active(active, i, esize) {
                    count += 1;
                }
            }
            cpu.regs.write_x(rd, count);
        }
        SveOp::Compact { zd, pg, zn, esize } => {
            let bits = 8u32 << esize;
            let lanes = 128 / bits;
            let mask = lane_mask(bits);
            let pred = cpu.regs.p[pg as usize];
            let n = cpu.regs.read_q(zn);
            let mut out = 0u128;
            let mut dst_lane = 0u32;
            for i in 0..lanes {
                if lane_active(pred, i, esize) {
                    let lane = ((n >> (i * bits)) as u64) & mask;
                    out |= u128::from(lane) << (dst_lane * bits);
                    dst_lane += 1;
                }
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::Brk {
            pd,
            pg,
            pn,
            before,
            merging,
            set_flags,
        } => {
            let g = cpu.regs.p[pg as usize];
            let n = cpu.regs.p[pn as usize];
            let old = if merging { cpu.regs.p[pd as usize] } else { 0 };
            let mut res = 0u16;
            let mut brk = false;
            for byte in 0..16 {
                let bit = 1u16 << byte;
                if (g & bit) != 0 {
                    let is_true = (n & bit) != 0;
                    if before {
                        // BRKB: break strictly BEFORE the first true element.
                        if is_true {
                            brk = true;
                        }
                        if !brk {
                            res |= bit;
                        }
                    } else {
                        // BRKA: break AFTER (including) the first true element.
                        if !brk {
                            res |= bit;
                        }
                        if is_true {
                            brk = true;
                        }
                    }
                } else {
                    res |= old & bit;
                }
            }
            cpu.regs.p[pd as usize] = res;
            if set_flags {
                pred_test(cpu, g, res, 0);
            }
        }
        SveOp::Perm {
            zd,
            zn,
            zm,
            esize,
            kind,
        } => {
            let bits = 8u32 << esize;
            let n = split_chunks(cpu.regs.read_q(zn), bits);
            let m = split_chunks(cpu.regs.read_q(zm), bits);
            let out = permute_chunks(kind, &n, &m, (128 / bits) as usize);
            cpu.regs.write_q(zd, join_chunks(&out, bits));
        }
        SveOp::PermPred {
            pd,
            pn,
            pm,
            esize,
            kind,
        } => {
            // Predicates hold one bit per vector byte; each element owns a `1 << esize`-bit chunk.
            let bits = 1u32 << esize;
            let n = split_chunks(u128::from(cpu.regs.p[pn as usize]), bits);
            let m = split_chunks(u128::from(cpu.regs.p[pm as usize]), bits);
            let out = permute_chunks(kind, &n, &m, (16 / bits) as usize);
            cpu.regs.p[pd as usize] = join_chunks(&out, bits) as u16;
        }
        SveOp::Ext { zdn, zm, imm } => {
            // Bytes [pos, pos + 16) of Zm:Zdn (Zdn is the low half); imm8 >= 16 behaves as 0.
            let pos = if u64::from(imm) < vl { u32::from(imm) } else { 0 };
            let lo = cpu.regs.read_q(zdn);
            let hi = cpu.regs.read_q(zm);
            let out = if pos == 0 {
                lo
            } else {
                (lo >> (pos * 8)) | (hi << (128 - pos * 8))
            };
            cpu.regs.write_q(zdn, out);
        }
        SveOp::Tbl { zd, zn, zm, esize } => {
            let bits = 8u32 << esize;
            let lanes = (128 / bits) as usize;
            let table = split_chunks(cpu.regs.read_q(zn), bits);
            let idx = split_chunks(cpu.regs.read_q(zm), bits);
            let mut out = [0u64; 16];
            for e in 0..lanes {
                out[e] = if idx[e] < lanes as u64 {
                    table[idx[e] as usize]
                } else {
                    0
                };
            }
            cpu.regs.write_q(zd, join_chunks(&out, bits));
        }
        SveOp::Rev { zd, zn, esize } => {
            let bits = 8u32 << esize;
            let lanes = (128 / bits) as usize;
            let src = split_chunks(cpu.regs.read_q(zn), bits);
            let mut out = [0u64; 16];
            for e in 0..lanes {
                out[e] = src[lanes - 1 - e];
            }
            cpu.regs.write_q(zd, join_chunks(&out, bits));
        }
        SveOp::RevPred { pd, pn, esize } => {
            let bits = 1u32 << esize;
            let lanes = (16 / bits) as usize;
            let src = split_chunks(u128::from(cpu.regs.p[pn as usize]), bits);
            let mut out = [0u64; 16];
            for e in 0..lanes {
                out[e] = src[lanes - 1 - e];
            }
            cpu.regs.p[pd as usize] = join_chunks(&out, bits) as u16;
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
            let lanes = (vl >> esize) as u32;
            let first = if hi { lanes } else { 0 };
            let src = cpu.regs.read_q(zn);
            let mut out = 0u128;
            for i in 0..lanes {
                let narrow = (src >> ((first + i) * half)) as u64 & lane_mask(half);
                let wide = if unsigned {
                    narrow
                } else {
                    sign_extend_u64(narrow, half) as u64 & lane_mask(bits)
                };
                out |= u128::from(wide) << (i * bits);
            }
            cpu.regs.write_q(zd, out);
        }
        SveOp::PredUnpack { pd, pn, hi } => {
            // Halfword elements of the result; each takes one bit of the chosen half of `Pn`.
            let elements = (vl / 2) as u32;
            let first = if hi { elements } else { 0 };
            let src = cpu.regs.p[pn as usize];
            let mut out = 0u16;
            for e in 0..elements {
                out |= ((src >> (first + e)) & 1) << (2 * e);
            }
            cpu.regs.p[pd as usize] = out;
        }
    }
    Ok(())
}

fn sve_fp_minmax(f: Fmt, env: Env, mut a: u64, mut b: u64, bits: u32, is_min: bool, numeric: bool) -> u64 {
    let sign_bit = 1u64 << (bits - 1);
    let qbit = match bits {
        16 => 1u64 << 9,
        32 => 1u64 << 22,
        _ => 1u64 << 51,
    };
    a = softfp::flush_input(f, env, a);
    b = softfp::flush_input(f, env, b);
    if f.is_snan(a) {
        softfp::raise(softfp::IOC);
        return if env.dn { f.default_nan() } else { a | qbit };
    }
    if f.is_snan(b) {
        softfp::raise(softfp::IOC);
        return if env.dn { f.default_nan() } else { b | qbit };
    }
    if f.is_nan(a) || f.is_nan(b) {
        if numeric {
            if f.is_nan(a) && !f.is_nan(b) {
                return b;
            }
            if f.is_nan(b) && !f.is_nan(a) {
                return a;
            }
        }
        let nan = if f.is_nan(a) { a } else { b };
        return if env.dn { f.default_nan() } else { nan | qbit };
    }
    if f.is_zero(a) && f.is_zero(b) {
        let a_neg = (a & sign_bit) != 0;
        return if is_min {
            if a_neg { a } else { b }
        } else if !a_neg {
            a
        } else {
            b
        };
    }
    let a_lt_b = match bits {
        16 => {
            let (n, _, _, _) = softfp::compare_f16_nzcv(a, b);
            n
        }
        32 => f32::from_bits(a as u32) < f32::from_bits(b as u32),
        _ => f64::from_bits(a) < f64::from_bits(b),
    };
    if is_min == a_lt_b { a } else { b }
}

#[cfg(test)]
mod pred_shift_imm_decode_tests {
    use super::*;

    /// Encode `LSL/LSR/ASR Zdn.<T>, Pg/M, Zdn.<T>, #shift` straight from the Arm ARM layout:
    /// `0x04 | tszh[23:22] | 00 | opc[19:18]=00 | L[17] U[16] | 100 | Pg | tszl[9:8] | imm3[7:5] | Zdn`.
    /// Right shifts encode `2*bits - shift`, left shifts encode `bits + shift`, in `tsz:imm3`.
    fn encode(kind: ShiftKind, esize: u8, shift: u32, zdn: u32, pg: u32) -> u32 {
        let bits = 8u32 << esize;
        let (lu, v) = match kind {
            ShiftKind::Asr => (0b00, 2 * bits - shift),
            ShiftKind::Lsr => (0b01, 2 * bits - shift),
            ShiftKind::Lsl => (0b11, bits + shift),
        };
        let (tsz, imm3) = (v >> 3, v & 7);
        0x0400_8000 | ((tsz >> 2) << 22) | (lu << 16) | (pg << 10) | ((tsz & 3) << 8) | (imm3 << 5) | zdn
    }

    fn decode_shift(raw: u32) -> (u8, u8, ShiftKind, u8, u8) {
        match decode(raw) {
            Some(SveOp::PredShiftImm {
                zdn,
                pg,
                esize,
                shift,
                kind,
            }) => (esize, shift, kind, zdn, pg),
            other => panic!("{raw:#010x} decoded to {other:?}"),
        }
    }

    #[test]
    fn asr_d_tszh3_is_shift_32_not_64() {
        // asr z0.d, p0/m, z0.d, #32: tsz:imm3 = 1100_000 = 96, so shift = 128 - 96 = 32.
        assert_eq!(decode_shift(0x04c0_8000), (3, 32, ShiftKind::Asr, 0, 0));
    }

    #[test]
    fn fixed_words_for_b_h_s_d() {
        assert_eq!(decode_shift(0x0400_8100), (0, 8, ShiftKind::Asr, 0, 0)); // asr z0.b, #8
        assert_eq!(decode_shift(0x0401_83e0), (1, 1, ShiftKind::Lsr, 0, 0)); // lsr z0.h, #1
        assert_eq!(decode_shift(0x0443_8062), (2, 3, ShiftKind::Lsl, 2, 0)); // lsl z2.s, #3
    }

    #[test]
    fn every_valid_shift_decodes_for_all_element_sizes() {
        for esize in 0..4u8 {
            let bits = 8u32 << esize;
            for kind in [ShiftKind::Lsl, ShiftKind::Lsr, ShiftKind::Asr] {
                let range = match kind {
                    ShiftKind::Lsl => 0..bits,
                    _ => 1..bits + 1,
                };
                for shift in range {
                    let raw = encode(kind, esize, shift, 5, 3);
                    assert_eq!(
                        decode_shift(raw),
                        (esize, shift as u8, kind, 5, 3),
                        "{raw:#010x} esize {esize} {kind:?} #{shift}"
                    );
                }
            }
        }
    }

    #[test]
    fn tsz_zero_and_asrd_are_not_decoded_as_shifts() {
        assert!(!matches!(decode(0x0400_8000), Some(SveOp::PredShiftImm { .. })));
        // ASRD (opc = 01) is a different instruction.
        assert!(!matches!(decode(0x0414_8100), Some(SveOp::PredShiftImm { .. })));
    }
}

#[cfg(test)]
mod pred_bitwise_tests {
    use super::*;

    /// The words a compiler emits for `svorr_u32_m` and its siblings: `<op> z0.<T>, p2/m, z0.<T>, z1.<T>`.
    #[test]
    fn predicated_logical_operations_decode_and_merge() {
        let ops = [
            (0u32, BitwiseOp::Orr),
            (1, BitwiseOp::Eor),
            (2, BitwiseOp::And),
            (3, BitwiseOp::Bic),
        ];
        for esize in 0u8..4 {
            for (opc, op) in ops {
                let raw = 0x0418_0000 | (u32::from(esize) << 22) | (opc << 16) | (2 << 10) | (1 << 5);
                let Some(SveOp::BitwisePred {
                    zdn: 0,
                    pg: 2,
                    zm: 1,
                    esize: got,
                    op: found,
                }) = decode(raw)
                else {
                    panic!("{raw:#010x} decoded to {:?}", decode(raw));
                };
                assert_eq!((got, found), (esize, op), "{raw:#010x}");
            }
        }
        assert_eq!(decode(0x0418_0820), decode(0x0418_0000 | (2 << 10) | (1 << 5)));
    }
}
