//! Tier-4: hot guest blocks translated to host code by `ounce-recompiler` (M4 step 2,
//! docs/design/m4-native-jit.md). Safe code only; executable memory and raw calls stay in the
//! recompiler crate.
//!
//! Lowering mirrors `Cpu::step` instruction by instruction (the interpreter is the reference), so
//! Integer ALU, moves, logical, shifts, bitfield, extract, carry add/sub, 1-source bit ops,
//! conditional select/compare, multiply/divide/long/high, `ADR`, literal loads, loads/stores/pairs
//! (general and SIMD&FP registers), `LD1R`, vector `EXT`, by-element `FMUL`/`FMLA`/`FMLS`, vector
//! `FADD`/`FSUB`/`FMUL`/`FDIV`/`FMLA`/`FMLS` (`.2S`, `.4S`, `.2D`), LSE `LD<op>`/`SWP`/`CAS`, `LDAR`/`STLR`,
//! `LDXR`/`LDAXR`, `STXR`/`STLXR`, `CLREX`, branches and `SVC` are translated. A block stops before anything else;
//! cold code and those instructions (exclusive pairs and `CASP` among them) run on Tier-3.
//!
//! Memory goes through [`MemoryBus`] callbacks, except that a load from a page already read in this run reads it
//! directly (the page is held until it is written or the run ends). Guest registers live in memory while a
//! block runs, so a fault leaves the state exactly as the interpreter would at the faulting
//! instruction. A store into translated code ends the block after that instruction and the stale
//! translations are dropped through `Memory::code_written_since`, like Tier-2/3.

use super::decoder::decode;
use super::instructions::{
    AtomicOp, BranchRegOp, Condition, DataProc1Op, FpOp2, Instruction, LogicalOp, MoveWideOp, ShiftType,
    SimdFpElementOp, SimdFpOp3, SimdImmOp, SimdOp2, SimdOp3, SimdShiftOp,
};
use super::interpreter::Cpu;
use super::page_index::PageIndex;
use super::tier2_jit::BlockExit;
use super::tier3_jit::{Tier3Code, Tier3JitEngine};
use crate::mmu::Memory;
use crate::mmu::u64_map::{give_back_room, most_room};
use ounce_recompiler::ir::{
    BinOp, BlockBuilder, ExitTo, FaultSite, FpBinOp, FpWidth, Op, Reg, Terminator, Value, Width,
};
use ounce_recompiler::{
    BlockId, BlockSet, ExitKind, GuestState, LentBytes, MemFault, MemoryBus, PageBytes, PageMapping, PageReadMapping,
    Recompiler, WriteEffect,
};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Most guest instructions in one translated block.
const MAX_BLOCK_INSNS: usize = 64;
/// Most guest blocks, and guest instructions, compiled into one region (one host function).
const MAX_REGION_BLOCKS: usize = 8;
const MAX_REGION_INSNS: usize = 256;
/// Most lanes of scalarised FP (by element and vector forms together) in one translated block, and in one region.
/// Each lane is one scalar FP op (on x86-64 with its own NaN rewrite), and compile time grows much faster than
/// linearly with them, steeply so in a region with loops.
const MAX_FP_LANES: usize = 32;

// Exit codes of translated blocks (low 16 bits; `SVC` puts its immediate in bits 16..32).
const EXIT_BRANCH: u32 = 0;
const EXIT_COND_TAKEN: u32 = 1;
const EXIT_FALLTHROUGH: u32 = 2;
const EXIT_RETURN: u32 = 3;
const EXIT_SVC: u32 = 4;
/// The next instruction is not translated; continue on Tier-3.
const EXIT_UNSUPPORTED: u32 = 5;

/// Guest memory for generated code. Reports writes that bumped the code-write generation.
struct MmuBus<'a> {
    mmu: &'a mut Memory,
}

impl MemoryBus for MmuBus<'_> {
    fn read(&mut self, va: u64, size: u8) -> Result<u64, MemFault> {
        let r = match size {
            1 => self.mmu.read_u8(va).map(u64::from),
            2 => self.mmu.read_u16(va).map(u64::from),
            4 => self.mmu.read_u32(va).map(u64::from),
            _ => self.mmu.read_u64(va),
        };
        r.map_err(|_| MemFault)
    }

    fn write(&mut self, va: u64, size: u8, value: u64) -> Result<WriteEffect, MemFault> {
        let gen_before = self.mmu.code_write_gen();
        let r = match size {
            1 => self.mmu.write_u8(va, value as u8),
            2 => self.mmu.write_u16(va, value as u16),
            4 => self.mmu.write_u32(va, value as u32),
            _ => self.mmu.write_u64(va, value),
        };
        r.map_err(|_| MemFault)?;
        Ok(if self.mmu.code_write_gen() != gen_before {
            WriteEffect::CodeWritten
        } else {
            WriteEffect::Done
        })
    }

    fn check_write(&mut self, va: u64, size: u8) -> Result<(), MemFault> {
        self.mmu.check_write(va, size as usize).map_err(|_| MemFault)
    }

    fn pin_page(&mut self, page_num: u64) -> Option<Rc<dyn PageBytes>> {
        self.mmu.hold_page(page_num)
    }

    fn lend_page(&mut self, page_num: u64) -> Option<Rc<dyn LentBytes>> {
        self.mmu.lend_page(page_num)
    }

    fn return_page(&mut self, page_num: u64, bytes: Rc<dyn LentBytes>) {
        self.mmu.take_back_page(page_num, bytes);
    }

    fn query_page_read(&mut self, page_num: u64) -> Option<PageReadMapping<'_>> {
        let page = self.mmu.get_page(page_num)?;
        Some(PageReadMapping {
            data: page.data(),
            read: page.perm.read,
            write: page.perm.write,
            holds_code: page.holds_code,
        })
    }

    fn query_page(&mut self, page_num: u64) -> Option<PageMapping<'_>> {
        let page = self.mmu.direct_page(page_num)?;
        let (read, write, holds_code) = (page.perm.read, page.perm.write, page.holds_code);
        Some(PageMapping {
            data: page.data_mut(),
            read,
            write,
            holds_code,
        })
    }
}

/// Whether `Op::FpFma` compiles here. On x86-64 without AVX and FMA3, Cranelift needs a libcall for it, which the
/// recompiler cannot link, so it rejects the whole block.
fn host_has_fma() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::is_x86_feature_detected!("avx") && std::arch::is_x86_feature_detected!("fma");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// What [`Lowerer::lower_fp_lanes`] does with each lane.
#[derive(Clone, Copy)]
enum LaneOp {
    /// `Vn op Vm`.
    Bin(FpBinOp),
    /// Fused `Vd + Vn * Vm`: `FMLA`, or with `negate` `FMLS`.
    Fma { negate: bool },
}

/// The second operand of [`Lowerer::lower_fp_lanes`].
#[derive(Clone, Copy)]
enum LaneOperand {
    /// One element, in the low bits, for every lane.
    Element(Value),
    /// The same lane of this register.
    Register(u8),
}

/// Lowers decoded guest instructions to recompiler IR with the interpreter's semantics.
struct Lowerer {
    b: BlockBuilder,
    /// Mark `BR`/`BLR`/`RET` exits linkable.
    indirect_links: bool,
    /// Leave the FP instructions that raise FPSR flags (arithmetic, compares) to the interpreter: compiled
    /// code does not accumulate the flags.
    exact_fp: bool,
    /// Set by a `BL`/`BLR` terminator (see [`LoweredBlock::return_site`]).
    return_site: Option<u64>,
    /// Lanes of scalarised FP lowered into the block, counted against [`MAX_FP_LANES`].
    fp_lanes: usize,
}

impl Lowerer {
    fn k(&mut self, v: u64) -> Value {
        self.b.konst(v)
    }

    /// `read_x`: register 31 reads as zero.
    fn x(&mut self, r: u8) -> Value {
        if r < 31 { self.b.get(Reg::X(r)) } else { self.k(0) }
    }

    /// `read_x_or_sp`.
    fn x_or_sp(&mut self, r: u8) -> Value {
        if r < 31 {
            self.b.get(Reg::X(r))
        } else {
            self.b.get(Reg::Sp)
        }
    }

    /// `write_x`: writes to register 31 are dropped.
    /// Swaps each adjacent pair of `shift`-bit groups.
    fn swap_groups(&mut self, w: Width, v: Value, shift: u64) -> Value {
        let mask = u64::MAX / ((1u64 << shift) + 1);
        let lo = self.b.bin_imm(BinOp::And, w, v, mask);
        let lo = self.b.bin_imm(BinOp::Shl, w, lo, shift);
        let hi = self.b.bin_imm(BinOp::Lshr, w, v, shift);
        let hi = self.b.bin_imm(BinOp::And, w, hi, mask);
        self.b.bin(BinOp::Or, w, lo, hi)
    }

    /// Leading zeros at width `w`, by binary search: shift the value up past each empty top half.
    fn clz(&mut self, w: Width, v: Value) -> Value {
        let bits = if w == Width::W64 { 64 } else { 32 };
        let mut v = v;
        let mut n = self.k(0);
        for step in [32, 16, 8, 4, 2, 1].into_iter().filter(|&s| s < bits) {
            let top = self.b.bin_imm(BinOp::Lshr, w, v, bits - step);
            let empty = self.b.push(Op::IsZero(w, top));
            let shifted = self.b.bin_imm(BinOp::Shl, w, v, step);
            v = self.b.push(Op::Select(empty, shifted, v));
            let more = self.b.bin_imm(BinOp::Add, w, n, step);
            n = self.b.push(Op::Select(empty, more, n));
        }
        // The top bit is now clear only if the value was zero.
        let top = self.b.bin_imm(BinOp::Lshr, w, v, bits - 1);
        let zero = self.b.push(Op::IsZero(w, top));
        self.b.bin(BinOp::Add, w, n, zero)
    }

    /// High 64 bits of the unsigned 128-bit product, from four 32x32 products.
    fn umulh(&mut self, a: Value, b: Value) -> Value {
        let w = Width::W64;
        let a_lo = self.b.bin_imm(BinOp::And, w, a, 0xffff_ffff);
        let a_hi = self.b.bin_imm(BinOp::Lshr, w, a, 32);
        let b_lo = self.b.bin_imm(BinOp::And, w, b, 0xffff_ffff);
        let b_hi = self.b.bin_imm(BinOp::Lshr, w, b, 32);
        let ll = self.b.bin(BinOp::Mul, w, a_lo, b_lo);
        let carry = self.b.bin_imm(BinOp::Lshr, w, ll, 32);
        let hl = self.b.bin(BinOp::Mul, w, a_hi, b_lo);
        let t = self.b.bin(BinOp::Add, w, hl, carry);
        let t_lo = self.b.bin_imm(BinOp::And, w, t, 0xffff_ffff);
        let t_hi = self.b.bin_imm(BinOp::Lshr, w, t, 32);
        let lh = self.b.bin(BinOp::Mul, w, a_lo, b_hi);
        let mid = self.b.bin(BinOp::Add, w, lh, t_lo);
        let mid_hi = self.b.bin_imm(BinOp::Lshr, w, mid, 32);
        let hh = self.b.bin(BinOp::Mul, w, a_hi, b_hi);
        let top = self.b.bin(BinOp::Add, w, hh, t_hi);
        self.b.bin(BinOp::Add, w, top, mid_hi)
    }

    fn set_x(&mut self, r: u8, v: Value) {
        if r < 31 {
            self.b.set(Reg::X(r), v);
        }
    }

    /// `write_x_or_sp`.
    fn set_x_or_sp(&mut self, r: u8, v: Value) {
        if r < 31 {
            self.b.set(Reg::X(r), v)
        } else {
            self.b.set(Reg::Sp, v)
        }
    }

    /// `write_w`: zero-extends.
    fn set_w(&mut self, r: u8, v: Value) {
        let z = self.zext32(v);
        self.set_x(r, z);
    }

    fn zext32(&mut self, v: Value) -> Value {
        self.b.push(Op::Zext(32, v))
    }

    fn width(is_64: bool) -> Width {
        if is_64 { Width::W64 } else { Width::W32 }
    }

    fn nzcv(&mut self) -> Value {
        self.b.get(Reg::Nzcv)
    }

    fn cond(&mut self, cond: Condition) -> Value {
        let f = self.nzcv();
        self.b.push(Op::Cond(cond as u8, f))
    }

    /// The interpreter's register shift for `AddSubReg`/`LogicalReg` (constant amount, non-zero).
    fn shifted(&mut self, raw: Value, shift_type: ShiftType, amount: u8, is_64: bool) -> Value {
        if amount == 0 {
            return raw;
        }
        let op = match shift_type {
            ShiftType::Lsl => BinOp::Shl,
            ShiftType::Lsr => BinOp::Lshr,
            ShiftType::Asr => BinOp::Ashr,
            ShiftType::Ror => BinOp::Rotr,
        };
        let w = Self::width(is_64);
        let amt = if is_64 { amount & 63 } else { amount & 31 };
        self.b.bin_imm(op, w, raw, amt as u64)
    }

    fn add_sub(&mut self, a: Value, b: Value, is_sub: bool, set_flags: bool, is_64: bool) -> Value {
        let w = Self::width(is_64);
        let res = self.b.bin(if is_sub { BinOp::Sub } else { BinOp::Add }, w, a, b);
        if set_flags {
            let f = self.b.push(if is_sub {
                Op::SubFlags(w, a, b)
            } else {
                Op::AddFlags(w, a, b)
            });
            self.b.set(Reg::Nzcv, f);
        }
        res
    }

    fn logic(&mut self, op: LogicalOp, a: Value, b: Value) -> Value {
        let bop = match op {
            LogicalOp::And | LogicalOp::Ands => BinOp::And,
            LogicalOp::Orr => BinOp::Or,
            LogicalOp::Eor => BinOp::Xor,
        };
        self.b.bin(bop, Width::W64, a, b)
    }

    fn logic_flags(&mut self, res: Value, is_64: bool) {
        let f = self.b.push(Op::LogicFlags(Self::width(is_64), res));
        self.b.set(Reg::Nzcv, f);
    }

    fn exit(&mut self, code: u32, pc: u64, insns: u32) -> ExitTo {
        let pc = self.k(pc);
        // Direct branches and fall-throughs may jump straight to the next translated block.
        let link = matches!(code, EXIT_BRANCH | EXIT_COND_TAKEN | EXIT_FALLTHROUGH);
        ExitTo { code, pc, insns, link }
    }

    fn load(&mut self, size: u8, addr: Value, site: FaultSite) -> Value {
        self.b.push(Op::Load(size, addr, site))
    }

    fn store(&mut self, size: u8, addr: Value, val: Value, site: FaultSite) {
        self.b.push(Op::Store(size, addr, val, site));
    }

    /// The address of a register-offset access: `base + (extended index << shift)`.
    fn reg_offset_addr(&mut self, rn: u8, rm: u8, option: u8, shift: u8) -> Value {
        let base = self.x_or_sp(rn);
        let raw = self.x(rm);
        let index = match option {
            0b010 => self.b.push(Op::Zext(32, raw)),
            0b110 => self.b.push(Op::Sext(32, raw)),
            _ => raw,
        };
        let index = self.b.bin_imm(BinOp::Shl, Width::W64, index, shift as u64);
        self.b.bin(BinOp::Add, Width::W64, base, index)
    }

    /// Loads a B, H, S, D or Q register (`size` bytes), zeroing the rest. Both halves of a Q are read
    /// before either is written, so a fault leaves the register as it was.
    fn load_v(&mut self, rt: u8, size: u8, addr: Value, site: FaultSite) {
        let (lo, hi) = if size == 16 {
            let lo = self.load(8, addr, site);
            let addr_hi = self.b.bin_imm(BinOp::Add, Width::W64, addr, 8);
            (lo, self.load(8, addr_hi, site))
        } else {
            (self.load(size, addr, site), self.k(0))
        };
        self.b.set(Reg::VLo(rt), lo);
        self.b.set(Reg::VHi(rt), hi);
    }

    /// Stores the low `size` (1, 2, 4, 8 or 16) bytes of a V register. Like the interpreter, a 16-byte
    /// store checks both its pages before it writes either 8-byte half, so a fault writes nothing.
    fn store_v(&mut self, rt: u8, size: u8, addr: Value, site: FaultSite) {
        let lo = self.b.get(Reg::VLo(rt));
        if size == 16 {
            self.b.push(Op::CheckWrite(16, addr, site));
            self.store(8, addr, lo, site);
            let addr_hi = self.b.bin_imm(BinOp::Add, Width::W64, addr, 8);
            let hi = self.b.get(Reg::VHi(rt));
            self.store(8, addr_hi, hi, site);
        } else {
            self.store(size, addr, lo, site);
        }
    }

    /// The address of an atomic or acquire/release access. Like the interpreter's `check_lse_block` it
    /// must fault before memory is touched if the `size` bytes are not inside one aligned 16-byte block, so
    /// it becomes `u64::MAX`, which faults for 2 to 8 bytes; `deliver_fault` re-steps and reports SIGBUS.
    fn lse_addr(&mut self, size: u8, addr: Value) -> Value {
        self.lse_addr_and_crosses(size, addr).0
    }

    /// [`Self::lse_addr`], and a value that is non-zero if the access crosses a block (`None`: a byte, which cannot).
    fn lse_addr_and_crosses(&mut self, size: u8, addr: Value) -> (Value, Option<Value>) {
        if size == 1 {
            return (addr, None);
        }
        let low = self.b.bin_imm(BinOp::And, Width::W64, addr, 15);
        let last = self.b.bin_imm(BinOp::Add, Width::W64, low, u64::from(size) - 1);
        let crosses = self.b.bin_imm(BinOp::And, Width::W64, last, 16);
        let fault = self.k(u64::MAX);
        (self.b.push(Op::Select(crosses, fault, addr)), Some(crosses))
    }

    /// Writes one half of the exclusive monitor, unless the access crosses a block: the interpreter takes that
    /// fault before it touches the monitor.
    fn set_monitor(&mut self, reg: Reg, v: Value, crosses: Option<Value>) {
        let v = match crosses {
            Some(c) => {
                let old = self.b.get(reg);
                self.b.push(Op::Select(c, old, v))
            }
            None => v,
        };
        self.b.set(reg, v);
    }

    /// What `LD<op>`/`SWP` of `size` bytes stores over `old` (zero-extended); the store drops higher bits.
    fn atomic_new(&mut self, op: AtomicOp, size: u8, old: Value, operand: Value) -> Value {
        let w = Width::W64;
        // Minimum and maximum compare both values extended from the access size.
        let (signed, keep_old) = match op {
            AtomicOp::Add => return self.b.bin(BinOp::Add, w, old, operand),
            AtomicOp::Clr => {
                let inverted = self.b.push(Op::Not(w, operand));
                return self.b.bin(BinOp::And, w, old, inverted);
            }
            AtomicOp::Eor => return self.b.bin(BinOp::Xor, w, old, operand),
            AtomicOp::Set => return self.b.bin(BinOp::Or, w, old, operand),
            AtomicOp::Swp => return operand,
            AtomicOp::Smax => (true, 12), // GT
            AtomicOp::Smin => (true, 11), // LT
            AtomicOp::Umax => (false, 8), // HI
            AtomicOp::Umin => (false, 3), // LO
        };
        let extend = |v| {
            if signed {
                Op::Sext(size * 8, v)
            } else {
                Op::Zext(size * 8, v)
            }
        };
        let a = self.b.push(extend(old));
        let b = self.b.push(extend(operand));
        let flags = self.b.push(Op::SubFlags(w, a, b));
        let keep = self.b.push(Op::Cond(keep_old, flags));
        self.b.push(Op::Select(keep, old, operand))
    }

    /// Lowers one instruction. `Ok(None)`: done, continue the block. `Ok(Some(t))`: the block ends
    /// here with `t`. `Err(())`: not translated, the block must end before it.
    fn insn(&mut self, pc: u64, idx: u32, inst: Instruction) -> Result<Option<Terminator>, ()> {
        let site = FaultSite { pc, insns: idx };
        let done = idx + 1;
        match inst {
            Instruction::Nop => {}

            Instruction::Svc { imm } => {
                let e = self.exit(EXIT_SVC | (imm as u32) << 16, pc.wrapping_add(4), done);
                return Ok(Some(Terminator::Exit(e)));
            }

            Instruction::Adr { rd, imm, is_page } => {
                let base = if is_page { pc & !0xFFF } else { pc };
                let v = self.k((base as i64).wrapping_add(imm) as u64);
                self.set_x(rd, v);
            }

            Instruction::MoveWide {
                rd,
                imm,
                shift,
                op,
                is_64,
            } => {
                let shifted = (imm as u64) << shift;
                let v = match op {
                    MoveWideOp::Movz => self.k(if is_64 { shifted } else { shifted as u32 as u64 }),
                    MoveWideOp::Movn => {
                        let mask = if is_64 { u64::MAX } else { u32::MAX as u64 };
                        self.k((!shifted) & mask)
                    }
                    MoveWideOp::Movk => {
                        let cur = self.x(rd);
                        let cur = if is_64 { cur } else { self.zext32(cur) };
                        let kept = self.b.bin_imm(BinOp::And, Width::W64, cur, !(0xFFFFu64 << shift));
                        let r = self.b.bin_imm(BinOp::Or, Width::W64, kept, shifted);
                        if is_64 { r } else { self.zext32(r) }
                    }
                };
                self.set_x(rd, v);
            }

            Instruction::AddSubImm {
                rd,
                rn,
                imm,
                is_sub,
                set_flags,
                is_64,
            } => {
                let a = if rn == 31 { self.b.get(Reg::Sp) } else { self.x(rn) };
                let b = self.k(imm);
                let res = self.add_sub(a, b, is_sub, set_flags, is_64);
                if set_flags {
                    self.set_x(rd, res)
                } else {
                    self.set_x_or_sp(rd, res)
                }
            }

            Instruction::AddSubReg {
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
            } => {
                let a = if is_extended && rn == 31 {
                    self.b.get(Reg::Sp)
                } else {
                    self.x(rn)
                };
                let raw = self.x(rm);
                let b = if is_extended {
                    let ext = match extend_option {
                        0b000 => self.b.push(Op::Zext(8, raw)),
                        0b001 => self.b.push(Op::Zext(16, raw)),
                        0b010 => self.b.push(Op::Zext(32, raw)),
                        0b100 => self.b.push(Op::Sext(8, raw)),
                        0b101 => self.b.push(Op::Sext(16, raw)),
                        0b110 => self.b.push(Op::Sext(32, raw)),
                        _ => raw,
                    };
                    match shift_amount & 7 {
                        0 => ext,
                        sh => self.b.bin_imm(BinOp::Shl, Width::W64, ext, sh as u64),
                    }
                } else {
                    self.shifted(raw, shift_type, shift_amount, is_64)
                };
                let res = self.add_sub(a, b, is_sub, set_flags, is_64);
                // Extended-register ADD/SUB (not ADDS/SUBS) writes SP for Rd = 31, e.g. `sub sp, sp, x12`.
                // W32 results are already zero-extended.
                if is_extended && !set_flags {
                    self.set_x_or_sp(rd, res)
                } else {
                    self.set_x(rd, res)
                }
            }

            Instruction::LogicalReg {
                rd,
                rn,
                rm,
                shift_type,
                shift_amount,
                invert_rm,
                op,
                set_flags,
                is_64,
            } => {
                let a = self.x(rn);
                let raw = self.x(rm);
                let sh = self.shifted(raw, shift_type, shift_amount, is_64);
                let b = if invert_rm {
                    self.b.push(Op::Not(Width::W64, sh))
                } else {
                    sh
                };
                let res = self.logic(op, a, b);
                let res = if is_64 { res } else { self.zext32(res) };
                self.set_x(rd, res);
                if set_flags {
                    self.logic_flags(res, is_64);
                }
            }

            Instruction::LogicalImm {
                rd,
                rn,
                imm,
                op,
                set_flags,
                is_64,
            } => {
                let a = self.x(rn);
                let b = self.k(imm);
                let res = self.logic(op, a, b);
                let res = if is_64 { res } else { self.zext32(res) };
                if set_flags {
                    self.logic_flags(res, is_64);
                    self.set_x(rd, res);
                } else {
                    self.set_x_or_sp(rd, res);
                }
            }

            Instruction::Bitfield {
                rd,
                rn,
                immr,
                imms,
                opc,
                is_64,
            } => {
                let w64 = Width::W64;
                let src = self.x(rn);
                let src = if is_64 { src } else { self.zext32(src) };
                let bits: u8 = if is_64 { 64 } else { 32 };
                let (r, s) = (immr % bits, imms % bits);
                let mask_of = |width: u32| if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
                let res = if s >= r {
                    let width = (s - r + 1) as u32;
                    let mask = mask_of(width);
                    let sh = self.b.bin_imm(BinOp::Lshr, w64, src, r as u64);
                    let extracted = self.b.bin_imm(BinOp::And, w64, sh, mask);
                    match opc {
                        0 => {
                            let shift = (64 - width) as u64;
                            let up = self.b.bin_imm(BinOp::Shl, w64, extracted, shift);
                            self.b.bin_imm(BinOp::Ashr, w64, up, shift)
                        }
                        1 => {
                            let dst = self.x(rd);
                            let dst = if is_64 { dst } else { self.zext32(dst) };
                            let kept = self.b.bin_imm(BinOp::And, w64, dst, !mask);
                            self.b.bin(BinOp::Or, w64, kept, extracted)
                        }
                        _ => extracted,
                    }
                } else {
                    let lshift = (bits - r) as u32;
                    let width = (s + 1) as u32;
                    let mask = mask_of(width);
                    let extracted = self.b.bin_imm(BinOp::And, w64, src, mask);
                    let positioned = self.b.bin_imm(BinOp::Shl, w64, extracted, lshift as u64);
                    match opc {
                        0 => {
                            let top_shift = lshift + width;
                            let top_mask = if top_shift >= 64 { 0 } else { u64::MAX << top_shift };
                            let sign = self.b.bin_imm(BinOp::Lshr, w64, extracted, s as u64);
                            let sign = self.b.bin_imm(BinOp::And, w64, sign, 1);
                            let filled = self.b.bin_imm(BinOp::Or, w64, positioned, top_mask);
                            self.b.push(Op::Select(sign, filled, positioned))
                        }
                        1 => {
                            let dst = self.x(rd);
                            let dst = if is_64 { dst } else { self.zext32(dst) };
                            let kept = self.b.bin_imm(BinOp::And, w64, dst, !mask.wrapping_shl(lshift));
                            self.b.bin(BinOp::Or, w64, kept, positioned)
                        }
                        _ => positioned,
                    }
                };
                if is_64 {
                    self.set_x(rd, res)
                } else {
                    self.set_w(rd, res)
                }
            }

            Instruction::Extract { rd, rn, rm, lsb, is_64 } => {
                let w64 = Width::W64;
                if is_64 {
                    let l = (lsb & 63) as u64;
                    let lo = self.x(rm);
                    let res = if l == 0 {
                        lo
                    } else {
                        let hi = self.x(rn);
                        let a = self.b.bin_imm(BinOp::Lshr, w64, lo, l);
                        let b = self.b.bin_imm(BinOp::Shl, w64, hi, 64 - l);
                        self.b.bin(BinOp::Or, w64, a, b)
                    };
                    self.set_x(rd, res);
                } else {
                    let hi = self.x(rn);
                    let hi = self.b.bin_imm(BinOp::Shl, w64, hi, 32);
                    let lo = self.x(rm);
                    let lo = self.zext32(lo);
                    let c = self.b.bin(BinOp::Or, w64, hi, lo);
                    let res = self.b.bin_imm(BinOp::Lshr, w64, c, (lsb & 31) as u64);
                    self.set_w(rd, res);
                }
            }

            Instruction::CondSelect {
                rd,
                rn,
                rm,
                cond,
                op,
                is_64,
            } => {
                let c = self.cond(cond);
                let n = self.x(rn);
                let m = self.x(rm);
                let alt = match op {
                    0 => m,
                    1 => self.b.bin_imm(BinOp::Add, Width::W64, m, 1),
                    2 => self.b.push(Op::Not(Width::W64, m)),
                    _ => {
                        let z = self.k(0);
                        self.b.bin(BinOp::Sub, Width::W64, z, m)
                    }
                };
                let res = self.b.push(Op::Select(c, n, alt));
                if is_64 {
                    self.set_x(rd, res)
                } else {
                    self.set_w(rd, res)
                }
            }

            Instruction::CondCompare {
                rn,
                rm_or_imm,
                nzcv,
                cond,
                is_imm,
                is_sub,
                is_64,
            } => {
                let c = self.cond(cond);
                let a = self.x(rn);
                let b = if is_imm {
                    self.k(rm_or_imm as u64)
                } else {
                    self.x(rm_or_imm)
                };
                let w = Self::width(is_64);
                let f = self.b.push(if is_sub {
                    Op::SubFlags(w, a, b)
                } else {
                    Op::AddFlags(w, a, b)
                });
                let alt = self.k(((nzcv & 0xF) as u64) << 28);
                let res = self.b.push(Op::Select(c, f, alt));
                self.b.set(Reg::Nzcv, res);
            }

            Instruction::MultiplyAddSub {
                rd,
                rn,
                rm,
                ra,
                is_sub,
                is_64,
            } => {
                let w = Self::width(is_64);
                let n = self.x(rn);
                let m = self.x(rm);
                let a = self.x(ra);
                let p = self.b.bin(BinOp::Mul, w, n, m);
                let res = self.b.bin(if is_sub { BinOp::Sub } else { BinOp::Add }, w, a, p);
                self.set_x(rd, res);
            }

            Instruction::Divide {
                rd,
                rn,
                rm,
                is_signed,
                is_64,
            } => {
                let n = self.x(rn);
                let m = self.x(rm);
                let res = self.b.bin(
                    if is_signed { BinOp::Sdiv } else { BinOp::Udiv },
                    Self::width(is_64),
                    n,
                    m,
                );
                self.set_x(rd, res);
            }

            Instruction::MultiplyLong {
                rd,
                rn,
                rm,
                ra,
                is_signed,
                is_sub,
            } => {
                let n = self.x(rn);
                let m = self.x(rm);
                let a = self.x(ra);
                let n64 = self.b.push(if is_signed { Op::Sext(32, n) } else { Op::Zext(32, n) });
                let m64 = self.b.push(if is_signed { Op::Sext(32, m) } else { Op::Zext(32, m) });
                let prod = self.b.bin(BinOp::Mul, Width::W64, n64, m64);
                let res = self
                    .b
                    .bin(if is_sub { BinOp::Sub } else { BinOp::Add }, Width::W64, a, prod);
                self.set_x(rd, res);
            }

            Instruction::MultiplyHigh { rd, rn, rm, is_signed } => {
                let n = self.x(rn);
                let m = self.x(rm);
                let mut res = self.umulh(n, m);
                if is_signed {
                    // smulh = umulh - (n < 0 ? m : 0) - (m < 0 ? n : 0)
                    for (x, y) in [(n, m), (m, n)] {
                        let sign = self.b.bin_imm(BinOp::Ashr, Width::W64, x, 63);
                        let adj = self.b.bin(BinOp::And, Width::W64, sign, y);
                        res = self.b.bin(BinOp::Sub, Width::W64, res, adj);
                    }
                }
                self.set_x(rd, res);
            }

            Instruction::DataProc1 { rd, rn, op, is_64 } => {
                let w = Self::width(is_64);
                let src = self.x(rn);
                // Each entry swaps adjacent groups of that many bits.
                let shifts: &[u64] = match op {
                    DataProc1Op::Rbit => &[1, 2, 4, 8, 16, 32],
                    DataProc1Op::Rev16 => &[8],
                    DataProc1Op::Rev32 => &[8, 16],
                    DataProc1Op::Rev64 => &[8, 16, 32],
                    DataProc1Op::Clz | DataProc1Op::Cls => &[],
                };
                let bits = if is_64 { 64 } else { 32 };
                let res = match op {
                    DataProc1Op::Clz => self.clz(w, src),
                    DataProc1Op::Cls => {
                        // CLS(x) = CLZ(((x ^ (x ASR 1)) << 1) | 1)
                        let half = self.b.bin_imm(BinOp::Ashr, w, src, 1);
                        let diff = self.b.bin(BinOp::Xor, w, src, half);
                        let up = self.b.bin_imm(BinOp::Shl, w, diff, 1);
                        let guarded = self.b.bin_imm(BinOp::Or, w, up, 1);
                        self.clz(w, guarded)
                    }
                    _ => shifts
                        .iter()
                        .filter(|&&s| s < bits)
                        .fold(src, |v, &shift| self.swap_groups(w, v, shift)),
                };
                self.set_x(rd, res);
            }

            Instruction::AddSubCarry {
                rd,
                rn,
                rm,
                is_sub,
                set_flags,
                is_64,
            } => {
                let w = Self::width(is_64);
                let a = self.x(rn);
                let b_raw = self.x(rm);
                let b = if is_sub { self.b.push(Op::Not(w, b_raw)) } else { b_raw };
                let nzcv = self.nzcv();
                let c_shifted = self.b.bin_imm(BinOp::Lshr, Width::W64, nzcv, 29);
                let cin = self.b.bin_imm(BinOp::And, Width::W64, c_shifted, 1);
                let s1 = self.b.bin(BinOp::Add, w, a, b);
                let res = self.b.bin(BinOp::Add, w, s1, cin);
                if set_flags {
                    // Two additions: N and Z from the second, C from either, V if exactly one overflows.
                    let f1 = self.b.push(Op::AddFlags(w, a, b));
                    let f2 = self.b.push(Op::AddFlags(w, s1, cin));
                    let any = self.b.bin(BinOp::Or, Width::W64, f1, f2);
                    let one = self.b.bin(BinOp::Xor, Width::W64, f1, f2);
                    let nz = self.b.bin_imm(BinOp::And, Width::W64, f2, 0xC000_0000);
                    let c = self.b.bin_imm(BinOp::And, Width::W64, any, 0x2000_0000);
                    let v = self.b.bin_imm(BinOp::And, Width::W64, one, 0x1000_0000);
                    let nzc = self.b.bin(BinOp::Or, Width::W64, nz, c);
                    let f = self.b.bin(BinOp::Or, Width::W64, nzc, v);
                    self.b.set(Reg::Nzcv, f);
                }
                self.set_x(rd, res);
            }

            Instruction::LoadLiteral {
                rt,
                offset,
                size_bytes,
                is_signed,
                simd,
            } => {
                let addr_val = (pc as i64).wrapping_add(offset) as u64;
                let addr = self.k(addr_val);
                if simd {
                    match size_bytes {
                        4 | 8 => {
                            let lo = self.load(size_bytes, addr, site);
                            let zero = self.k(0);
                            self.b.set(Reg::VLo(rt), lo);
                            self.b.set(Reg::VHi(rt), zero);
                        }
                        16 => {
                            let lo = self.load(8, addr, site);
                            let addr_hi = self.k(addr_val.wrapping_add(8));
                            let hi = self.load(8, addr_hi, site);
                            self.b.set(Reg::VLo(rt), lo);
                            self.b.set(Reg::VHi(rt), hi);
                        }
                        _ => return Err(()),
                    }
                } else {
                    match size_bytes {
                        4 => {
                            let mut v = self.load(4, addr, site);
                            if is_signed {
                                v = self.b.push(Op::Sext(32, v));
                            }
                            self.set_x(rt, v);
                        }
                        8 => {
                            let v = self.load(8, addr, site);
                            self.set_x(rt, v);
                        }
                        _ => return Err(()),
                    }
                }
            }

            Instruction::ShiftReg {
                rd,
                rn,
                rm,
                shift_type,
                is_64,
            } => {
                let op = match shift_type {
                    ShiftType::Lsl => BinOp::Shl,
                    ShiftType::Lsr => BinOp::Lshr,
                    ShiftType::Asr => BinOp::Ashr,
                    ShiftType::Ror => BinOp::Rotr,
                };
                let n = self.x(rn);
                let m = self.x(rm); // IR shifts take the amount modulo the width, as the interpreter's mask
                let res = self.b.bin(op, Self::width(is_64), n, m);
                self.set_x(rd, res);
            }

            Instruction::LoadStoreReg {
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
                if !matches!(size_bytes, 1 | 2 | 4 | 8) {
                    return Err(());
                }
                let addr = self.reg_offset_addr(rn, rm, option, shift);
                if is_load {
                    let v = self.load(size_bytes, addr, site);
                    let v = if is_signed && size_bytes < 8 {
                        self.b.push(Op::Sext(size_bytes * 8, v))
                    } else {
                        v
                    };
                    if is_64_target || size_bytes == 8 {
                        self.set_x(rt, v)
                    } else {
                        self.set_w(rt, v)
                    }
                } else {
                    let v = self.x(rt);
                    self.store(size_bytes, addr, v, site);
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::LoadStoreImm {
                rt,
                rn,
                offset,
                size_bytes,
                is_load,
                is_signed,
                is_64_target,
                writeback,
                post_index,
            } => {
                if !matches!(size_bytes, 1 | 2 | 4 | 8) {
                    return Err(());
                }
                let base = self.x_or_sp(rn);
                let updated = self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64);
                let addr = if post_index { base } else { updated };
                if is_load {
                    let v = self.load(size_bytes, addr, site);
                    let v = if is_signed && size_bytes < 8 {
                        self.b.push(Op::Sext(size_bytes * 8, v))
                    } else {
                        v
                    };
                    if is_64_target {
                        self.set_x(rt, v)
                    } else {
                        self.set_w(rt, v)
                    }
                } else {
                    let v = self.x(rt);
                    self.store(size_bytes, addr, v, site);
                }
                if writeback || post_index {
                    self.set_x_or_sp(rn, updated);
                }
                if !is_load {
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::LoadStorePair {
                rt1,
                rt2,
                rn,
                offset,
                is_load,
                is_64,
                signed_word,
                writeback,
                post_index,
            } => {
                let base = self.x_or_sp(rn);
                let size: u8 = if is_64 { 8 } else { 4 };
                let updated = self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64);
                let addr = if post_index { base } else { updated };
                let addr2 = self.b.bin_imm(BinOp::Add, Width::W64, addr, size as u64);
                if is_load {
                    let mut v1 = self.load(size, addr, site);
                    let mut v2 = self.load(size, addr2, site);
                    if signed_word {
                        v1 = self.b.push(Op::Sext(32, v1));
                        v2 = self.b.push(Op::Sext(32, v2));
                    }
                    self.set_x(rt1, v1);
                    self.set_x(rt2, v2);
                } else {
                    let v1 = self.x(rt1);
                    let v2 = self.x(rt2);
                    self.b.push(Op::CheckWrite(2 * size, addr, site));
                    self.store(size, addr, v1, site);
                    self.store(size, addr2, v2, site);
                }
                if writeback || post_index {
                    self.set_x_or_sp(rn, updated);
                }
                if !is_load {
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::SimdLoadStore {
                rt,
                rn,
                offset,
                size_bytes,
                is_load,
                writeback,
                post_index,
            } => {
                let base = self.x_or_sp(rn);
                let updated = self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64);
                let addr = if post_index { base } else { updated };
                if is_load {
                    self.load_v(rt, size_bytes, addr, site);
                } else {
                    self.store_v(rt, size_bytes, addr, site);
                }
                if writeback {
                    self.set_x_or_sp(rn, updated);
                }
                if !is_load {
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::SimdLoadStoreReg {
                rt,
                rn,
                rm,
                option,
                shift,
                size_bytes,
                is_load,
            } => {
                let addr = self.reg_offset_addr(rn, rm, option, shift);
                if is_load {
                    self.load_v(rt, size_bytes, addr, site);
                } else {
                    self.store_v(rt, size_bytes, addr, site);
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::SimdLoadStorePair {
                rt1,
                rt2,
                rn,
                offset,
                size_bytes,
                is_load,
                writeback,
                post_index,
            } => {
                let base = self.x_or_sp(rn);
                let updated = self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64);
                let addr = if post_index { base } else { updated };
                let addr2 = self.b.bin_imm(BinOp::Add, Width::W64, addr, size_bytes as u64);
                if is_load {
                    // Unlike integer `LDP`, the first register is written before the second is read,
                    // so it stays loaded if the second faults.
                    self.load_v(rt1, size_bytes, addr, site);
                    self.load_v(rt2, size_bytes, addr2, site);
                } else {
                    // The pair writes all or nothing; a 32-byte one is checked as two halves.
                    if size_bytes == 16 {
                        self.b.push(Op::CheckWrite(16, addr, site));
                        self.b.push(Op::CheckWrite(16, addr2, site));
                    } else {
                        self.b.push(Op::CheckWrite(2 * size_bytes, addr, site));
                    }
                    self.store_v(rt1, size_bytes, addr, site);
                    self.store_v(rt2, size_bytes, addr2, site);
                }
                if writeback {
                    self.set_x_or_sp(rn, updated);
                }
                if !is_load {
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            // `LD1R`. `LD2R`-`LD4R` and the one-lane `LD1`/`ST1` stay on the interpreter.
            Instruction::SimdLoadStoreSingle {
                rt,
                rn,
                rm,
                esize,
                q,
                replicate: true,
                post_index,
                nregs: 1,
                ..
            } => {
                let base = self.x_or_sp(rn);
                let bytes = esize / 8;
                // The load comes before any register write, so a fault changes nothing.
                let mut lanes = self.load(bytes, base, site);
                if esize < 64 {
                    // A copy of the zero-extended element in every lane of the 64 bits.
                    let ones = u64::MAX / ((1u64 << esize) - 1);
                    lanes = self.b.bin_imm(BinOp::Mul, Width::W64, lanes, ones);
                }
                let hi = if q { lanes } else { self.k(0) };
                self.b.set(Reg::VLo(rt), lanes);
                self.b.set(Reg::VHi(rt), hi);
                if post_index {
                    // `Rm` = 31 means the element size. `Rm` is read before the base is written: it may be the base.
                    let step = if rm == 31 { self.k(u64::from(bytes)) } else { self.x(rm) };
                    let updated = self.b.bin(BinOp::Add, Width::W64, base, step);
                    self.set_x_or_sp(rn, updated);
                }
            }

            Instruction::BranchImm { offset, link } => {
                if link {
                    let ret = self.k(pc.wrapping_add(4));
                    self.set_x(30, ret);
                    self.return_site = Some(pc.wrapping_add(4));
                }
                let e = self.exit(EXIT_BRANCH, (pc as i64).wrapping_add(offset) as u64, done);
                return Ok(Some(Terminator::Exit(e)));
            }

            Instruction::BranchCond { offset, cond } => {
                let c = self.cond(cond);
                return Ok(Some(self.two_way(c, pc, offset, done)));
            }

            Instruction::CompareBranch {
                rt,
                offset,
                is_cbnz,
                is_64,
            } => {
                let v = self.x(rt);
                let z = self.b.push(Op::IsZero(Self::width(is_64), v));
                let c = if is_cbnz {
                    self.b.bin_imm(BinOp::Xor, Width::W64, z, 1)
                } else {
                    z
                };
                return Ok(Some(self.two_way(c, pc, offset, done)));
            }

            Instruction::TestBranch {
                rt,
                bit,
                offset,
                is_tbnz,
            } => {
                let v = self.x(rt);
                let sh = self.b.bin_imm(BinOp::Lshr, Width::W64, v, (bit & 63) as u64);
                let set = self.b.bin_imm(BinOp::And, Width::W64, sh, 1);
                let c = if is_tbnz {
                    set
                } else {
                    self.b.bin_imm(BinOp::Xor, Width::W64, set, 1)
                };
                return Ok(Some(self.two_way(c, pc, offset, done)));
            }

            Instruction::BranchReg { rn, op } => {
                let target = self.x(rn);
                if op == BranchRegOp::Blr {
                    let ret = self.k(pc.wrapping_add(4));
                    self.set_x(30, ret);
                    self.return_site = Some(pc.wrapping_add(4));
                }
                let code = if op == BranchRegOp::Ret {
                    EXIT_RETURN
                } else {
                    EXIT_BRANCH
                };
                // Looked up at run time in the link table (indirect-target cache). A miss returns
                // to Rust as before; a `RET` miss still ends the slice with `BlockExit::Return`.
                let link = self.indirect_links;
                return Ok(Some(Terminator::Exit(ExitTo {
                    code,
                    pc: target,
                    insns: done,
                    link,
                })));
            }

            Instruction::FpMovGen { rd, rn, to_fp, is_64 } => {
                let zero = self.k(0);
                if to_fp {
                    if is_64 {
                        let val = self.x(rn);
                        self.b.set(Reg::VLo(rd), val);
                        self.b.set(Reg::VHi(rd), zero);
                    } else {
                        let xn = self.x(rn);
                        let val = self.zext32(xn);
                        self.b.set(Reg::VLo(rd), val);
                        self.b.set(Reg::VHi(rd), zero);
                    }
                } else if is_64 {
                    let val = self.b.get(Reg::VLo(rn));
                    self.set_x(rd, val);
                } else {
                    let val = self.b.get(Reg::VLo(rn));
                    self.set_w(rd, val);
                }
            }

            Instruction::FpLoadStoreImm {
                rt,
                rn,
                offset,
                is_load,
                is_double,
            } => {
                let base = self.x_or_sp(rn);
                let addr = if offset != 0 {
                    self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64)
                } else {
                    base
                };
                let fault = site;
                let zero = self.k(0);
                if is_load {
                    if is_double {
                        let val = self.b.push(Op::Load(8, addr, fault));
                        self.b.set(Reg::VLo(rt), val);
                        self.b.set(Reg::VHi(rt), zero);
                    } else {
                        let val = self.b.push(Op::Load(4, addr, fault));
                        self.b.set(Reg::VLo(rt), val);
                        self.b.set(Reg::VHi(rt), zero);
                    }
                } else {
                    let val = self.b.get(Reg::VLo(rt));
                    if is_double {
                        self.b.push(Op::Store(8, addr, val, fault));
                    } else {
                        self.b.push(Op::Store(4, addr, val, fault));
                    }
                    self.b.push(Op::EndInsn {
                        next_pc: pc + 4,
                        insns: done,
                    });
                }
            }

            // Guest threads run one at a time on one host thread and are not switched inside a block, so a
            // load, an operation and a store are atomic. Parallel threads (#1096) must revisit this.
            Instruction::AtomicRmw {
                rs,
                rt,
                rn,
                size_bytes,
                op,
            } => {
                let addr = self.x_or_sp(rn);
                let addr = self.lse_addr(size_bytes, addr);
                let operand = self.x(rs);
                let old = self.load(size_bytes, addr, site);
                let new = self.atomic_new(op, size_bytes, old, operand);
                self.store(size_bytes, addr, new, site);
                self.set_x(rt, old);
                self.b.push(Op::EndInsn {
                    next_pc: pc.wrapping_add(4),
                    insns: done,
                });
            }

            // `LDXR`/`LDAXR` and `STXR`/`STLXR`, in the interpreter's order, so that a faulting one leaves the
            // monitor as it does there: a load tags it before it reads, and a store takes it before it writes. A
            // failed store-exclusive writes nothing but faults as the write would.
            Instruction::LoadStoreExclusive {
                rt,
                rn,
                rs,
                size_bytes,
                is_load,
                is_exclusive: true,
            } => {
                let base = self.x_or_sp(rn);
                let (addr, crosses) = self.lse_addr_and_crosses(size_bytes, base);
                let bytes = self.k(u64::from(size_bytes));
                if is_load {
                    self.set_monitor(Reg::ExclusiveAddr, base, crosses);
                    self.set_monitor(Reg::ExclusiveSize, bytes, crosses);
                    let v = self.load(size_bytes, addr, site);
                    self.set_x(rt, v);
                } else {
                    // Both address and size must be the tagged ones.
                    let tagged_addr = self.b.get(Reg::ExclusiveAddr);
                    let tagged_size = self.b.get(Reg::ExclusiveSize);
                    let other_addr = self.b.bin(BinOp::Xor, Width::W64, tagged_addr, base);
                    let other_size = self.b.bin(BinOp::Xor, Width::W64, tagged_size, bytes);
                    let differs = self.b.bin(BinOp::Or, Width::W64, other_addr, other_size);
                    let ok = self.b.push(Op::IsZero(Width::W64, differs));
                    let open = self.k(0);
                    self.set_monitor(Reg::ExclusiveSize, open, crosses);
                    let v = self.x(rt);
                    self.b.push(Op::StoreIf {
                        cond: ok,
                        size: size_bytes,
                        addr,
                        value: v,
                        check_else: true,
                        site,
                    });
                    let status = self.b.push(Op::IsZero(Width::W64, ok));
                    self.set_x(rs, status);
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::Clrex => {
                let open = self.k(0);
                self.b.set(Reg::ExclusiveSize, open);
            }

            // `CAS`: a compare that fails writes nothing and, unlike a failed `STXR`, needs no write permission.
            // Atomic for guest threads for the same reason as `LD<op>` above.
            Instruction::Cas { rs, rt, rn, size_bytes } => {
                let addr = self.x_or_sp(rn);
                let addr = self.lse_addr(size_bytes, addr);
                let old = self.load(size_bytes, addr, site);
                let expected = self.x(rs);
                let expected = self.b.push(Op::Zext(size_bytes * 8, expected));
                let differs = self.b.bin(BinOp::Xor, Width::W64, old, expected);
                let equal = self.b.push(Op::IsZero(Width::W64, differs));
                let new = self.x(rt);
                self.b.push(Op::StoreIf {
                    cond: equal,
                    size: size_bytes,
                    addr,
                    value: new,
                    check_else: false,
                    site,
                });
                self.set_x(rs, old);
                self.b.push(Op::EndInsn {
                    next_pc: pc.wrapping_add(4),
                    insns: done,
                });
            }

            // `LDAR` and `STLR` (and `LDLAR`, `STLLR`).
            Instruction::LoadStoreExclusive {
                rt,
                rn,
                size_bytes,
                is_load,
                is_exclusive: false,
                ..
            } => {
                let addr = self.x_or_sp(rn);
                let addr = self.lse_addr(size_bytes, addr);
                if is_load {
                    let v = self.load(size_bytes, addr, site);
                    self.set_x(rt, v);
                } else {
                    let v = self.x(rt);
                    self.store(size_bytes, addr, v, site);
                    self.b.push(Op::EndInsn {
                        next_pc: pc.wrapping_add(4),
                        insns: done,
                    });
                }
            }

            Instruction::SimdLoadStoreQ {
                rt,
                rn,
                offset,
                is_load,
            } => {
                let base = self.x_or_sp(rn);
                let addr = if offset != 0 {
                    self.b.bin_imm(BinOp::Add, Width::W64, base, offset as u64)
                } else {
                    base
                };
                let fault = site;
                if is_load {
                    let lo = self.b.push(Op::Load(8, addr, fault));
                    let addr_hi = self.b.bin_imm(BinOp::Add, Width::W64, addr, 8);
                    let hi = self.b.push(Op::Load(8, addr_hi, fault));
                    self.b.set(Reg::VLo(rt), lo);
                    self.b.set(Reg::VHi(rt), hi);
                } else {
                    let lo = self.b.get(Reg::VLo(rt));
                    let hi = self.b.get(Reg::VHi(rt));
                    self.b.push(Op::CheckWrite(16, addr, fault));
                    self.b.push(Op::Store(8, addr, lo, fault));
                    let addr_hi = self.b.bin_imm(BinOp::Add, Width::W64, addr, 8);
                    self.b.push(Op::Store(8, addr_hi, hi, fault));
                    self.b.push(Op::EndInsn {
                        next_pc: pc + 4,
                        insns: done,
                    });
                }
            }

            Instruction::FpData2 { rd, rn, rm, op, esize } => {
                if self.exact_fp || esize == 16 {
                    return Err(());
                }
                let is_double = esize == 64;
                let a = self.b.get(Reg::VLo(rn));
                let b = self.b.get(Reg::VLo(rm));
                let fop = match op {
                    FpOp2::Fadd => FpBinOp::Fadd,
                    FpOp2::Fsub => FpBinOp::Fsub,
                    FpOp2::Fmul | FpOp2::Fnmul => FpBinOp::Fmul,
                    FpOp2::Fdiv => FpBinOp::Fdiv,
                    // The interpreter honours FPCR.FZ/DN for these; the compiled form cannot, so they use the reference path.
                    FpOp2::Fmax | FpOp2::Fmin | FpOp2::Fmaxnm | FpOp2::Fminnm => return Err(()),
                };
                let w = if is_double { FpWidth::F64 } else { FpWidth::F32 };
                let res = self.b.push(Op::FpBin(fop, w, a, b));
                let res = if op == FpOp2::Fnmul {
                    self.b
                        .bin_imm(BinOp::Xor, Width::W64, res, if is_double { 1 << 63 } else { 1 << 31 })
                } else {
                    res
                };
                let zero = self.k(0);
                self.b.set(Reg::VLo(rd), res);
                self.b.set(Reg::VHi(rd), zero);
            }

            Instruction::FpData1 { rd, rn, op, esize } => {
                let src = self.b.get(Reg::VLo(rn));
                if op == 3 && !self.exact_fp && (esize == 32 || esize == 64) {
                    let w = if esize == 64 { FpWidth::F64 } else { FpWidth::F32 };
                    let res = self.b.push(Op::FpSqrt(w, src));
                    let zero = self.k(0);
                    self.b.set(Reg::VLo(rd), res);
                    self.b.set(Reg::VHi(rd), zero);
                } else if matches!(op, 4 | 5) && !self.exact_fp && (esize == 32 || esize == 64) {
                    let from = if esize == 64 { FpWidth::F64 } else { FpWidth::F32 };
                    let to = if op == 5 { FpWidth::F64 } else { FpWidth::F32 };
                    let res = self.b.push(Op::FpCvt(from, to, src));
                    let zero = self.k(0);
                    self.b.set(Reg::VLo(rd), res);
                    self.b.set(Reg::VHi(rd), zero);
                } else {
                    let (mask, abs_mask, neg_bit) = match esize {
                        16 => (0xFFFFu64, 0x7FFFu64, 0x8000u64),
                        32 => (0xFFFF_FFFFu64, 0x7FFF_FFFFu64, 0x8000_0000u64),
                        64 => (u64::MAX, 0x7FFF_FFFF_FFFF_FFFFu64, 0x8000_0000_0000_0000u64),
                        _ => return Err(()),
                    };
                    let res = match op {
                        0 => {
                            if esize == 64 {
                                src
                            } else {
                                self.b.bin_imm(BinOp::And, Width::W64, src, mask)
                            }
                        }
                        1 => self.b.bin_imm(BinOp::And, Width::W64, src, abs_mask),
                        2 => {
                            let clipped = if esize == 64 {
                                src
                            } else {
                                self.b.bin_imm(BinOp::And, Width::W64, src, mask)
                            };
                            self.b.bin_imm(BinOp::Xor, Width::W64, clipped, neg_bit)
                        }
                        _ => return Err(()),
                    };
                    let zero = self.k(0);
                    self.b.set(Reg::VLo(rd), res);
                    self.b.set(Reg::VHi(rd), zero);
                }
            }

            Instruction::FpCondSelect {
                rd,
                rn,
                rm,
                cond,
                esize,
            } => {
                let mask = match esize {
                    16 => Some(0xFFFFu64),
                    32 => Some(0xFFFF_FFFFu64),
                    64 => None,
                    _ => return Err(()),
                };
                let c = self.cond(cond);
                let n = self.b.get(Reg::VLo(rn));
                let m = self.b.get(Reg::VLo(rm));
                let sel = self.b.push(Op::Select(c, n, m));
                let res = match mask {
                    Some(mask) => self.b.bin_imm(BinOp::And, Width::W64, sel, mask),
                    None => sel,
                };
                let zero = self.k(0);
                self.b.set(Reg::VLo(rd), res);
                self.b.set(Reg::VHi(rd), zero);
            }

            Instruction::FpIntConv {
                rd,
                rn,
                opcode,
                rmode,
                is_64,
                is_double,
            } => {
                if self.exact_fp {
                    return Err(());
                }
                let int_w = if is_64 { Width::W64 } else { Width::W32 };
                let fp_w = if is_double { FpWidth::F64 } else { FpWidth::F32 };
                match (opcode, rmode) {
                    (2 | 3, 0) => {
                        let is_signed = opcode == 2;
                        let src = self.x(rn);
                        let res = self.b.push(Op::IntToFp(int_w, is_signed, fp_w, src));
                        let zero = self.k(0);
                        self.b.set(Reg::VLo(rd), res);
                        self.b.set(Reg::VHi(rd), zero);
                    }
                    (0 | 1, 3) => {
                        let is_signed = opcode == 0;
                        let src = self.b.get(Reg::VLo(rn));
                        let res = self.b.push(Op::FpToIntSat(fp_w, int_w, is_signed, src));
                        self.set_x(rd, res);
                    }
                    _ => return Err(()),
                }
            }

            Instruction::FpData3 {
                rd,
                rn,
                rm,
                ra,
                o1,
                o0,
                esize,
            } => {
                if self.exact_fp || esize == 16 {
                    return Err(());
                }
                let is_double = esize == 64;
                let w = if is_double { FpWidth::F64 } else { FpWidth::F32 };
                let sign_bit = if is_double { 1u64 << 63 } else { 1u64 << 31 };
                let mut n = self.b.get(Reg::VLo(rn));
                let m = self.b.get(Reg::VLo(rm));
                let mut a = self.b.get(Reg::VLo(ra));
                if o0 != o1 {
                    n = self.b.bin_imm(BinOp::Xor, Width::W64, n, sign_bit);
                }
                if o1 {
                    a = self.b.bin_imm(BinOp::Xor, Width::W64, a, sign_bit);
                }
                let res = self.b.push(Op::FpFma(w, n, m, a));
                let zero = self.k(0);
                self.b.set(Reg::VLo(rd), res);
                self.b.set(Reg::VHi(rd), zero);
            }

            Instruction::FpCompare {
                rn, rm, is_zero, esize, ..
            } => {
                if self.exact_fp || esize == 16 {
                    return Err(());
                }
                let a = self.b.get(Reg::VLo(rn));
                let b = if is_zero { self.k(0) } else { self.b.get(Reg::VLo(rm)) };
                let w = if esize == 64 { FpWidth::F64 } else { FpWidth::F32 };
                let flags = self.b.push(Op::FpCompare(w, a, b));
                self.b.set(Reg::Nzcv, flags);
            }

            Instruction::SimdModImm { rd, imm, op, q } => {
                let pattern = if q {
                    imm as u128 | ((imm as u128) << 64)
                } else {
                    imm as u128
                };
                let pat_lo = pattern as u64;
                let pat_hi = (pattern >> 64) as u64;
                let (res_lo, res_hi) = match op {
                    SimdImmOp::Mov => (self.k(pat_lo), self.k(pat_hi)),
                    SimdImmOp::Orr => {
                        let d_lo = self.b.get(Reg::VLo(rd));
                        let d_hi = self.b.get(Reg::VHi(rd));
                        let r_lo = self.b.bin_imm(BinOp::Or, Width::W64, d_lo, pat_lo);
                        let r_hi = if q {
                            self.b.bin_imm(BinOp::Or, Width::W64, d_hi, pat_hi)
                        } else {
                            self.k(0)
                        };
                        (r_lo, r_hi)
                    }
                    SimdImmOp::Bic => {
                        let d_lo = self.b.get(Reg::VLo(rd));
                        let d_hi = self.b.get(Reg::VHi(rd));
                        let r_lo = self.b.bin_imm(BinOp::And, Width::W64, d_lo, !pat_lo);
                        let r_hi = if q {
                            self.b.bin_imm(BinOp::And, Width::W64, d_hi, !pat_hi)
                        } else {
                            self.k(0)
                        };
                        (r_lo, r_hi)
                    }
                };
                self.b.set(Reg::VLo(rd), res_lo);
                self.b.set(Reg::VHi(rd), res_hi);
            }

            Instruction::SimdDupGeneral { rd, rn, esize, q } => {
                let val = self.x(rn);
                let (lo, hi) = match esize {
                    8 => {
                        let b = self.b.bin_imm(BinOp::And, Width::W64, val, 0xFF);
                        let rep = self.b.bin_imm(BinOp::Mul, Width::W64, b, 0x0101_0101_0101_0101);
                        let hi = if q { rep } else { self.k(0) };
                        (rep, hi)
                    }
                    16 => {
                        let h = self.b.bin_imm(BinOp::And, Width::W64, val, 0xFFFF);
                        let rep = self.b.bin_imm(BinOp::Mul, Width::W64, h, 0x0001_0001_0001_0001);
                        let hi = if q { rep } else { self.k(0) };
                        (rep, hi)
                    }
                    32 => {
                        let w = self.zext32(val);
                        let sh = self.b.bin_imm(BinOp::Shl, Width::W64, w, 32);
                        let rep = self.b.bin(BinOp::Or, Width::W64, w, sh);
                        let hi = if q { rep } else { self.k(0) };
                        (rep, hi)
                    }
                    64 => {
                        let hi = if q { val } else { self.k(0) };
                        (val, hi)
                    }
                    _ => return Err(()),
                };
                self.b.set(Reg::VLo(rd), lo);
                self.b.set(Reg::VHi(rd), hi);
            }

            Instruction::SimdMovToGeneral { rd, rn, esize, index } => {
                let (reg, lane_idx) = match esize {
                    8 => {
                        if index < 8 {
                            (Reg::VLo(rn), index)
                        } else {
                            (Reg::VHi(rn), index - 8)
                        }
                    }
                    16 => {
                        if index < 4 {
                            (Reg::VLo(rn), index)
                        } else {
                            (Reg::VHi(rn), index - 4)
                        }
                    }
                    32 => {
                        if index < 2 {
                            (Reg::VLo(rn), index)
                        } else {
                            (Reg::VHi(rn), index - 2)
                        }
                    }
                    64 => {
                        if index == 0 {
                            (Reg::VLo(rn), 0)
                        } else {
                            (Reg::VHi(rn), 0)
                        }
                    }
                    _ => return Err(()),
                };
                let half = self.b.get(reg);
                let shift = (lane_idx as u64) * (esize as u64);
                let shifted = if shift != 0 {
                    self.b.bin_imm(BinOp::Lshr, Width::W64, half, shift)
                } else {
                    half
                };
                let mask = if esize == 64 { u64::MAX } else { (1u64 << esize) - 1 };
                let val = self.b.bin_imm(BinOp::And, Width::W64, shifted, mask);
                if esize == 64 {
                    self.set_x(rd, val);
                } else {
                    self.set_w(rd, val);
                }
            }

            Instruction::SimdThreeSame {
                rd,
                rn,
                rm,
                op,
                esize,
                q,
            } => match op {
                SimdOp3::And | SimdOp3::Orr | SimdOp3::Eor | SimdOp3::Bic | SimdOp3::Orn => {
                    let n_lo = self.b.get(Reg::VLo(rn));
                    let n_hi = self.b.get(Reg::VHi(rn));
                    let m_lo = self.b.get(Reg::VLo(rm));
                    let m_hi = self.b.get(Reg::VHi(rm));
                    let (lo, hi) = match op {
                        SimdOp3::And => (
                            self.b.bin(BinOp::And, Width::W64, n_lo, m_lo),
                            if q {
                                self.b.bin(BinOp::And, Width::W64, n_hi, m_hi)
                            } else {
                                self.k(0)
                            },
                        ),
                        SimdOp3::Orr => (
                            self.b.bin(BinOp::Or, Width::W64, n_lo, m_lo),
                            if q {
                                self.b.bin(BinOp::Or, Width::W64, n_hi, m_hi)
                            } else {
                                self.k(0)
                            },
                        ),
                        SimdOp3::Eor => (
                            self.b.bin(BinOp::Xor, Width::W64, n_lo, m_lo),
                            if q {
                                self.b.bin(BinOp::Xor, Width::W64, n_hi, m_hi)
                            } else {
                                self.k(0)
                            },
                        ),
                        SimdOp3::Bic => {
                            let not_m_lo = self.b.push(Op::Not(Width::W64, m_lo));
                            let not_m_hi = self.b.push(Op::Not(Width::W64, m_hi));
                            (
                                self.b.bin(BinOp::And, Width::W64, n_lo, not_m_lo),
                                if q {
                                    self.b.bin(BinOp::And, Width::W64, n_hi, not_m_hi)
                                } else {
                                    self.k(0)
                                },
                            )
                        }
                        SimdOp3::Orn => {
                            let not_m_lo = self.b.push(Op::Not(Width::W64, m_lo));
                            let not_m_hi = self.b.push(Op::Not(Width::W64, m_hi));
                            (
                                self.b.bin(BinOp::Or, Width::W64, n_lo, not_m_lo),
                                if q {
                                    self.b.bin(BinOp::Or, Width::W64, n_hi, not_m_hi)
                                } else {
                                    self.k(0)
                                },
                            )
                        }
                        _ => unreachable!(),
                    };
                    self.b.set(Reg::VLo(rd), lo);
                    self.b.set(Reg::VHi(rd), hi);
                }
                SimdOp3::Bsl | SimdOp3::Bit | SimdOp3::Bif => {
                    let d_lo = self.b.get(Reg::VLo(rd));
                    let n_lo = self.b.get(Reg::VLo(rn));
                    let m_lo = self.b.get(Reg::VLo(rm));
                    let lo = self.lower_simd_bitselect_half(op, d_lo, n_lo, m_lo);
                    let hi = if q {
                        let d_hi = self.b.get(Reg::VHi(rd));
                        let n_hi = self.b.get(Reg::VHi(rn));
                        let m_hi = self.b.get(Reg::VHi(rm));
                        self.lower_simd_bitselect_half(op, d_hi, n_hi, m_hi)
                    } else {
                        self.k(0)
                    };
                    self.b.set(Reg::VLo(rd), lo);
                    self.b.set(Reg::VHi(rd), hi);
                }
                SimdOp3::Add | SimdOp3::Sub if esize == 64 => {
                    let bin = if matches!(op, SimdOp3::Add) {
                        BinOp::Add
                    } else {
                        BinOp::Sub
                    };
                    let n_lo = self.b.get(Reg::VLo(rn));
                    let m_lo = self.b.get(Reg::VLo(rm));
                    let lo = self.b.bin(bin, Width::W64, n_lo, m_lo);
                    let hi = if q {
                        let n_hi = self.b.get(Reg::VHi(rn));
                        let m_hi = self.b.get(Reg::VHi(rm));
                        self.b.bin(bin, Width::W64, n_hi, m_hi)
                    } else {
                        self.k(0)
                    };
                    self.b.set(Reg::VLo(rd), lo);
                    self.b.set(Reg::VHi(rd), hi);
                }
                SimdOp3::Add | SimdOp3::Sub | SimdOp3::Mul if esize == 32 => {
                    let bin = match op {
                        SimdOp3::Add => BinOp::Add,
                        SimdOp3::Sub => BinOp::Sub,
                        SimdOp3::Mul => BinOp::Mul,
                        _ => unreachable!(),
                    };
                    let n_lo = self.b.get(Reg::VLo(rn));
                    let m_lo = self.b.get(Reg::VLo(rm));
                    let lo = self.lower_simd_2x32_half(bin, n_lo, m_lo);
                    let hi = if q {
                        let n_hi = self.b.get(Reg::VHi(rn));
                        let m_hi = self.b.get(Reg::VHi(rm));
                        self.lower_simd_2x32_half(bin, n_hi, m_hi)
                    } else {
                        self.k(0)
                    };
                    self.b.set(Reg::VLo(rd), lo);
                    self.b.set(Reg::VHi(rd), hi);
                }
                SimdOp3::Add | SimdOp3::Sub if esize == 8 || esize == 16 => {
                    let is_add = matches!(op, SimdOp3::Add);
                    let n_lo = self.b.get(Reg::VLo(rn));
                    let m_lo = self.b.get(Reg::VLo(rm));
                    let lo = self.lower_simd_swar_add_sub_half(is_add, esize, n_lo, m_lo);
                    let hi = if q {
                        let n_hi = self.b.get(Reg::VHi(rn));
                        let m_hi = self.b.get(Reg::VHi(rm));
                        self.lower_simd_swar_add_sub_half(is_add, esize, n_hi, m_hi)
                    } else {
                        self.k(0)
                    };
                    self.b.set(Reg::VLo(rd), lo);
                    self.b.set(Reg::VHi(rd), hi);
                }
                _ => return Err(()),
            },

            Instruction::SimdShiftImm {
                rd,
                rn,
                op: op @ (SimdShiftOp::Shl | SimdShiftOp::Ushr | SimdShiftOp::Sshr),
                esize: esize @ (32 | 64),
                shift,
                q,
            } => {
                let n_lo = self.b.get(Reg::VLo(rn));
                let lo = self.lower_simd_shift_half(op, esize, shift, n_lo);
                let hi = if q {
                    let n_hi = self.b.get(Reg::VHi(rn));
                    self.lower_simd_shift_half(op, esize, shift, n_hi)
                } else {
                    self.k(0)
                };
                self.b.set(Reg::VLo(rd), lo);
                self.b.set(Reg::VHi(rd), hi);
            }

            Instruction::SimdTwoMisc {
                rd,
                rn,
                op: SimdOp2::Not,
                esize: _,
                q,
            } => {
                let n_lo = self.b.get(Reg::VLo(rn));
                let n_hi = self.b.get(Reg::VHi(rn));
                let lo = self.b.push(Op::Not(Width::W64, n_lo));
                let hi = if q {
                    self.b.push(Op::Not(Width::W64, n_hi))
                } else {
                    self.k(0)
                };
                self.b.set(Reg::VLo(rd), lo);
                self.b.set(Reg::VHi(rd), hi);
            }

            Instruction::SimdExt { rd, rn, rm, index, q } => {
                // Bytes `index..` of `Vm:Vn`, as 64-bit words from the low end. Every source is read before the
                // first write, since Vd may be Vn, Vm or both.
                let n_lo = self.b.get(Reg::VLo(rn));
                let m_lo = self.b.get(Reg::VLo(rm));
                let shift = u64::from(index % 8) * 8;
                let (lo, hi) = if q {
                    let n_hi = self.b.get(Reg::VHi(rn));
                    let m_hi = self.b.get(Reg::VHi(rm));
                    let [a, b, c] = if index < 8 {
                        [n_lo, n_hi, m_lo]
                    } else {
                        [n_hi, m_lo, m_hi]
                    };
                    (self.funnel_shr(a, b, shift), self.funnel_shr(b, c, shift))
                } else {
                    // The decoder rejects `index >= 8` here.
                    (self.funnel_shr(n_lo, m_lo, shift), self.k(0))
                };
                self.b.set(Reg::VLo(rd), lo);
                self.b.set(Reg::VHi(rd), hi);
            }

            // `FMUL`/`FMLA`/`FMLS` on singles and doubles, lane by lane with the scalar FP ops, which carry Arm's NaN
            // rules. FMULX, half precision and FMLAL/FMLSL stay in the interpreter.
            Instruction::SimdFpByElement {
                rd,
                rn,
                rm,
                index,
                op,
                esize,
                q,
                scalar,
            } => {
                let lane_op = match op {
                    SimdFpElementOp::Fmul => LaneOp::Bin(FpBinOp::Fmul),
                    SimdFpElementOp::Fmla | SimdFpElementOp::Fmls if host_has_fma() => LaneOp::Fma {
                        negate: op == SimdFpElementOp::Fmls,
                    },
                    _ => return Err(()),
                };
                if self.exact_fp || esize == 16 {
                    return Err(());
                }
                let bit = u64::from(index) * u64::from(esize);
                let mut elem = self.b.get(if bit < 64 { Reg::VLo(rm) } else { Reg::VHi(rm) });
                if bit % 64 != 0 {
                    elem = self.b.bin_imm(BinOp::Lshr, Width::W64, elem, bit % 64);
                }
                // A scalar form is lane 0 alone.
                let shape = if scalar {
                    (1, 1)
                } else {
                    (1 + usize::from(q), 64 / usize::from(esize))
                };
                self.lower_fp_lanes(lane_op, esize == 64, shape, rd, rn, LaneOperand::Element(elem));
            }

            // The decoder's older vector FP forms: `FADD`/`FSUB` on `.4S` and `.2D`, `FMUL`/`FDIV` on `.4S`.
            Instruction::SimdVec2D { rd, rn, rm, op } | Instruction::SimdVec4S { rd, rn, rm, op } => {
                let bin = match op {
                    FpOp2::Fadd => FpBinOp::Fadd,
                    FpOp2::Fsub => FpBinOp::Fsub,
                    FpOp2::Fmul => FpBinOp::Fmul,
                    FpOp2::Fdiv => FpBinOp::Fdiv,
                    FpOp2::Fnmul | FpOp2::Fmax | FpOp2::Fmin | FpOp2::Fmaxnm | FpOp2::Fminnm => return Err(()),
                };
                if self.exact_fp {
                    return Err(());
                }
                let double = matches!(inst, Instruction::SimdVec2D { .. });
                let shape = (2, if double { 1 } else { 2 });
                self.lower_fp_lanes(LaneOp::Bin(bin), double, shape, rd, rn, LaneOperand::Register(rm));
            }

            // The other vector `FADD`/`FSUB`/`FMUL`/`FDIV`, and `FMLA`/`FMLS`. Every other FP three-same operation
            // stays in the interpreter.
            Instruction::SimdFpThreeSame {
                rd,
                rn,
                rm,
                op,
                double,
                q,
            } => {
                let lane_op = match op {
                    SimdFpOp3::Fadd => LaneOp::Bin(FpBinOp::Fadd),
                    SimdFpOp3::Fsub => LaneOp::Bin(FpBinOp::Fsub),
                    SimdFpOp3::Fmul => LaneOp::Bin(FpBinOp::Fmul),
                    SimdFpOp3::Fdiv => LaneOp::Bin(FpBinOp::Fdiv),
                    SimdFpOp3::Fmla | SimdFpOp3::Fmls if host_has_fma() => LaneOp::Fma {
                        negate: op == SimdFpOp3::Fmls,
                    },
                    _ => return Err(()),
                };
                if self.exact_fp {
                    return Err(());
                }
                let shape = (1 + usize::from(q), if double { 1 } else { 2 });
                self.lower_fp_lanes(lane_op, double, shape, rd, rn, LaneOperand::Register(rm));
            }

            // FEAT_SHA3, the other crypto forms, FEAT_SM3, and SVE use the decoded Tier-3 implementation on every
            // host. Returning before emitting IR preserves all source registers when Vd/Zd aliases a source.
            Instruction::Sha3 { .. } | Instruction::Crypto { .. } | Instruction::Sm3 { .. } | Instruction::Sve(_) => {
                return Err(());
            }

            // System registers, exclusive pairs, `CASP` and untranslated encodings stay on Tier-3.
            _ => return Err(()),
        }
        Ok(None)
    }

    /// Bits `shift..shift + 64` of `hi:lo`, for `shift` below 64.
    fn funnel_shr(&mut self, lo: Value, hi: Value, shift: u64) -> Value {
        if shift == 0 {
            return lo; // IR shifts are modulo 64, so `hi << 64` would be `hi`
        }
        let low = self.b.bin_imm(BinOp::Lshr, Width::W64, lo, shift);
        let high = self.b.bin_imm(BinOp::Shl, Width::W64, hi, 64 - shift);
        self.b.bin(BinOp::Or, Width::W64, low, high)
    }

    /// One FP instruction lane by lane: `lanes` lanes in each of `halves` 64-bit halves of `rn` and `m` (and, fused,
    /// of `rd`) go to the same lanes of `rd`, whose other bits are zeroed. Every source half is read before the first
    /// write, since Vd may be a source. The lanes count against [`MAX_FP_LANES`].
    fn lower_fp_lanes(
        &mut self,
        op: LaneOp,
        double: bool,
        (halves, lanes): (usize, usize),
        rd: u8,
        rn: u8,
        m: LaneOperand,
    ) {
        // FMLS negates `n` before the fused add, NaNs included. The mask covers both singles of a half.
        let (w, sign) = if double {
            (FpWidth::F64, 1u64 << 63)
        } else {
            (FpWidth::F32, 0x8000_0000_8000_0000)
        };
        self.fp_lanes += halves * lanes;
        let half_of = |r: u8, half: usize| if half == 0 { Reg::VLo(r) } else { Reg::VHi(r) };
        let mut res = [self.k(0), self.k(0)];
        for (half, res) in res.iter_mut().enumerate().take(halves) {
            let mut n = self.b.get(half_of(rn, half));
            if matches!(op, LaneOp::Fma { negate: true }) {
                n = self.b.bin_imm(BinOp::Xor, Width::W64, n, sign);
            }
            let (mut m, per_lane) = match m {
                LaneOperand::Element(elem) => (elem, false),
                LaneOperand::Register(rm) => (self.b.get(half_of(rm, half)), true),
            };
            let mut d = matches!(op, LaneOp::Fma { .. }).then(|| self.b.get(half_of(rd, half)));
            for i in 0..lanes {
                // The scalar ops take the low 32 bits of a single and return it zero-extended.
                if i == 1 {
                    n = self.b.bin_imm(BinOp::Lshr, Width::W64, n, 32);
                    if per_lane {
                        m = self.b.bin_imm(BinOp::Lshr, Width::W64, m, 32);
                    }
                    d = d.map(|d| self.b.bin_imm(BinOp::Lshr, Width::W64, d, 32));
                }
                let lane = match (op, d) {
                    (LaneOp::Bin(bin), _) => self.b.push(Op::FpBin(bin, w, n, m)),
                    (LaneOp::Fma { .. }, d) => self.b.push(Op::FpFma(w, n, m, d.expect("read for a fused op"))),
                };
                *res = if i == 0 {
                    lane
                } else {
                    let upper = self.b.bin_imm(BinOp::Shl, Width::W64, lane, 32);
                    self.b.bin(BinOp::Or, Width::W64, *res, upper)
                };
            }
        }
        self.b.set(Reg::VLo(rd), res[0]);
        self.b.set(Reg::VHi(rd), res[1]);
    }

    fn lower_simd_bitselect_half(&mut self, op: SimdOp3, d: Value, n: Value, m: Value) -> Value {
        let (base, alt, mask) = match op {
            SimdOp3::Bsl => (m, n, d),
            SimdOp3::Bit => (d, n, m),
            SimdOp3::Bif => (n, d, m),
            _ => unreachable!(),
        };
        let diff = self.b.bin(BinOp::Xor, Width::W64, base, alt);
        let masked = self.b.bin(BinOp::And, Width::W64, diff, mask);
        self.b.bin(BinOp::Xor, Width::W64, base, masked)
    }

    fn lower_simd_2x32_half(&mut self, bin: BinOp, n_half: Value, m_half: Value) -> Value {
        let lo_raw = self.b.bin(bin, Width::W32, n_half, m_half);
        let lo = self.b.bin_imm(BinOp::And, Width::W64, lo_raw, 0xffff_ffff);
        let n_hi = self.b.bin_imm(BinOp::Lshr, Width::W64, n_half, 32);
        let m_hi = self.b.bin_imm(BinOp::Lshr, Width::W64, m_half, 32);
        let hi_raw = self.b.bin(bin, Width::W32, n_hi, m_hi);
        let hi = self.b.bin_imm(BinOp::Shl, Width::W64, hi_raw, 32);
        self.b.bin(BinOp::Or, Width::W64, lo, hi)
    }

    fn lower_simd_swar_add_sub_half(&mut self, is_add: bool, esize: u8, a: Value, b: Value) -> Value {
        let (lo_mask, msb_mask) = match esize {
            8 => (0x7f7f_7f7f_7f7f_7f7fu64, 0x8080_8080_8080_8080u64),
            16 => (0x7fff_7fff_7fff_7fffu64, 0x8000_8000_8000_8000u64),
            _ => unreachable!(),
        };
        let b_lo = self.b.bin_imm(BinOp::And, Width::W64, b, lo_mask);
        let xor_ab = self.b.bin(BinOp::Xor, Width::W64, a, b);
        if is_add {
            let a_lo = self.b.bin_imm(BinOp::And, Width::W64, a, lo_mask);
            let sum_lo = self.b.bin(BinOp::Add, Width::W64, a_lo, b_lo);
            let msb = self.b.bin_imm(BinOp::And, Width::W64, xor_ab, msb_mask);
            self.b.bin(BinOp::Xor, Width::W64, sum_lo, msb)
        } else {
            let a_hi = self.b.bin_imm(BinOp::Or, Width::W64, a, msb_mask);
            let diff_lo = self.b.bin(BinOp::Sub, Width::W64, a_hi, b_lo);
            let not_xor = self.b.push(Op::Not(Width::W64, xor_ab));
            let msb = self.b.bin_imm(BinOp::And, Width::W64, not_xor, msb_mask);
            self.b.bin(BinOp::Xor, Width::W64, diff_lo, msb)
        }
    }

    fn lower_simd_shift_half(&mut self, op: SimdShiftOp, esize: u8, shift: u8, half: Value) -> Value {
        let bin = match op {
            SimdShiftOp::Shl => BinOp::Shl,
            SimdShiftOp::Ushr => BinOp::Lshr,
            SimdShiftOp::Sshr => BinOp::Ashr,
            _ => unreachable!(),
        };
        if esize == 64 {
            if shift == 0 {
                return half;
            }
            if shift >= 64 {
                return if matches!(op, SimdShiftOp::Sshr) {
                    self.b.bin_imm(BinOp::Ashr, Width::W64, half, 63)
                } else {
                    self.k(0)
                };
            }
            return self.b.bin_imm(bin, Width::W64, half, shift as u64);
        }
        // esize == 32: two packed 32-bit lanes in one 64-bit half
        if shift == 0 {
            return half;
        }
        let eff_shift = if shift >= 32 { 31 } else { shift as u64 };
        let lo_shifted = if shift >= 32 && !matches!(op, SimdShiftOp::Sshr) {
            self.k(0)
        } else {
            let r = self.b.bin_imm(bin, Width::W32, half, eff_shift);
            self.b.bin_imm(BinOp::And, Width::W64, r, 0xffff_ffff)
        };
        let hi_lane = self.b.bin_imm(BinOp::Lshr, Width::W64, half, 32);
        let hi_shifted = if shift >= 32 && !matches!(op, SimdShiftOp::Sshr) {
            self.k(0)
        } else {
            let r = self.b.bin_imm(bin, Width::W32, hi_lane, eff_shift);
            self.b.bin_imm(BinOp::Shl, Width::W64, r, 32)
        };
        self.b.bin(BinOp::Or, Width::W64, lo_shifted, hi_shifted)
    }

    fn two_way(&mut self, cond: Value, pc: u64, offset: i64, insns: u32) -> Terminator {
        let taken = self.exit(EXIT_COND_TAKEN, (pc as i64).wrapping_add(offset) as u64, insns);
        let not_taken = self.exit(EXIT_FALLTHROUGH, pc.wrapping_add(4), insns);
        Terminator::Branch { cond, taken, not_taken }
    }
}

/// A translated guest block: IR plus the guest range `[start, end)` it was read from.
pub struct LoweredBlock {
    pub ir: ounce_recompiler::ir::Block,
    pub start: u64,
    pub end: u64,
    /// Guest instructions in the block.
    pub insns: usize,
    /// Lanes of scalarised FP in the block.
    pub fp_lanes: usize,
    /// `pc + 4` of a `BL`/`BLR` that ends the block: where the callee's `RET` will most likely go.
    pub return_site: Option<u64>,
}

/// Decodes from `pc` and lowers up to the first terminator, untranslated instruction,
/// [`MAX_BLOCK_INSNS`] or [`MAX_FP_LANES`]. `None` if the first instruction cannot be read or translated.
#[cfg(test)]
pub fn lower_block(pc: u64, mmu: &Memory) -> Option<LoweredBlock> {
    lower_block_with(pc, mmu, true, false)
}

/// [`lower_block`], choosing whether indirect branches and returns are linkable.
fn lower_block_with(pc: u64, mmu: &Memory, indirect_links: bool, exact_fp: bool) -> Option<LoweredBlock> {
    let mut l = Lowerer {
        b: BlockBuilder::new(),
        indirect_links,
        exact_fp,
        return_site: None,
        fp_lanes: 0,
    };
    let mut cur = pc;
    let mut count = 0u32;
    let term = loop {
        if count as usize == MAX_BLOCK_INSNS {
            break Terminator::Exit(l.exit(EXIT_FALLTHROUGH, cur, count));
        }
        let Ok(raw) = mmu.fetch_u32(cur) else {
            if count == 0 {
                return None;
            }
            break Terminator::Exit(l.exit(EXIT_UNSUPPORTED, cur, count));
        };
        let before = l.b.len();
        let fp_lanes = l.fp_lanes;
        match l.insn(cur, count, decode(raw)) {
            Ok(t) => {
                // Over the lane budget: this instruction starts the next block. The first one of a block
                // always stays, so that every block makes progress.
                if l.fp_lanes > MAX_FP_LANES && count > 0 {
                    l.b.truncate(before);
                    l.fp_lanes = fp_lanes;
                    break Terminator::Exit(l.exit(EXIT_FALLTHROUGH, cur, count));
                }
                count += 1;
                cur = cur.wrapping_add(4);
                if let Some(t) = t {
                    break t;
                }
            }
            Err(()) => {
                // A rejected instruction may already have emitted operand reads; discard them so
                // the fallback to Tier-3 sees no partial effect.
                l.b.truncate(before);
                if count == 0 {
                    return None;
                }
                break Terminator::Exit(l.exit(EXIT_UNSUPPORTED, cur, count));
            }
        }
    };
    Some(LoweredBlock {
        ir: l.b.finish(term),
        start: pc,
        end: cur,
        insns: count as usize,
        fp_lanes: l.fp_lanes,
        return_site: l.return_site,
    })
}

/// Guest PCs are well-distributed 4-byte-aligned keys; a multiply hash beats SipHash on the
/// per-block lookup.
#[derive(Default, Clone, Copy)]
struct PcHasher(u64);

impl std::hash::Hasher for PcHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x100_0000_01B3);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (v >> 2).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

type PcMap<V> = HashMap<u64, V, std::hash::BuildHasherDefault<PcHasher>>;

/// Why Tier-4 handed control to Tier-3 for a fallback step.
#[derive(Clone, Copy)]
enum FallbackReason {
    Cold,
    Unsupported,
    Fpcr,
    Bti,
}

struct Translation {
    id: BlockId,
    /// Guest code `[start, end)` of every block compiled into this translation (one per block of
    /// its region); a write to any of them drops it.
    ranges: Vec<(u64, u64)>,
}

/// Tier-4 engine: translated blocks for hot code, Tier-3 for the rest.
pub struct Tier4JitEngine {
    rec: Option<Recompiler>,
    blocks: PcMap<Translation>,
    /// Where the guest code of `blocks` lies.
    by_page: PageIndex,
    hot: PcMap<u32>,
    no_compile: HashSet<u64>,
    threshold: u32,
    /// Live translations allowed before `flush_translations` frees them all (see
    /// [`Tier4JitEngine::MAX_TRANSLATIONS`]).
    max_translations: usize,
    /// Cold-code hot counters kept before they all restart ([`Tier3JitEngine::MAX_HOT_PCS`]).
    max_hot_pcs: usize,
    seen_code_gen: u64,
    /// Runs cold and untranslatable code.
    pub tier3: Tier3JitEngine,
    pub native_block_runs: u64,
    pub native_insns: u64,
    pub chained_jumps: u64,
    pub fallback_insns: u64,
    /// Per-reason fallback counts `(events, insns)` when `track_fallbacks` is enabled.
    track_fallbacks: bool,
    fallback_counts: HashMap<&'static str, (u64, u64)>,
    /// Guest blocks compiled (a region counts each of its blocks).
    pub blocks_compiled: u64,
    /// Host functions compiled (one per region).
    pub regions_compiled: u64,
    /// Guest instructions covered by all translations made so far.
    pub translated_insns: u64,
    pub blocks_invalidated: u64,
    /// Translations that invalidation sweeps looked at.
    pub blocks_swept: u64,
    /// Times every translation was freed at once (the [`Self::MAX_TRANSLATIONS`] cap or FPSR tracking).
    pub flushes: u64,
    pub compile_failures: u64,
    /// Why native code is off, if it is (no recompiler for this host).
    pub unavailable: Option<String>,
    /// Translated blocks jump straight to each other on direct branches
    /// (docs/design/m4-native-linking.md). On by default; off runs every block from Rust.
    pub linking: bool,
    /// With `linking`, `BR`/`BLR`/`RET` also look their target up in the link table at run time
    /// instead of always returning to Rust. On by default; set before blocks are compiled.
    pub indirect_links: bool,
    /// Set once the program has touched FPSR (`Cpu::fp_flags_tracked`): FP arithmetic and compares are no longer
    /// compiled, because compiled code does not accumulate the exception flags. Blocks translated earlier are dropped.
    exact_fp: bool,
    /// With `linking`, compile each hot block together with the blocks its direct branches reach
    /// (up to `MAX_REGION_BLOCKS`), so loops that span them run inside one function. On by
    /// default; set before blocks are compiled.
    pub regions: bool,
    fast_cache: Box<[(u64, BlockId); 1024]>,
}

/// What [`Tier4JitEngine`] keeps for one guest address space. Dropping it frees the compiled code.
pub struct Tier4Code {
    set: BlockSet,
    blocks: PcMap<Translation>,
    by_page: PageIndex,
    hot: PcMap<u32>,
    no_compile: HashSet<u64>,
    seen_code_gen: u64,
    exact_fp: bool,
    fast_cache: Box<[(u64, BlockId); 1024]>,
    tier3: Tier3Code,
}

impl Default for Tier4Code {
    fn default() -> Self {
        Self {
            set: BlockSet::default(),
            blocks: PcMap::default(),
            by_page: PageIndex::default(),
            hot: PcMap::default(),
            no_compile: HashSet::new(),
            seen_code_gen: 0,
            exact_fp: false,
            fast_cache: Box::new([(u64::MAX, BlockId::default()); 1024]),
            tier3: Tier3Code::default(),
        }
    }
}

impl Default for Tier4JitEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Tier4JitEngine {
    /// Block entries before a block is translated (design section 7).
    pub const HOT_THRESHOLD: u32 = 64;

    /// Live translations (regions) allowed before the engine frees them all. This is the host-memory
    /// bound: the 11 Dec audit measured about 5.8 KB of host memory per compiled block, and that cost is
    /// per region (one executable mapping and one compiled function), so 131,072 regions is roughly
    /// 760 MB at worst, on top of the 4 GiB of guest memory a run may hold (SECURITY.md lists unbounded host
    /// resource use as in scope). Reaching the cap costs hotness and recompilation, not correctness. That 760 MB is an
    /// estimate, not the process peak: on an Apple M3 a program of 500,000 hot two-instruction blocks peaked
    /// at about 2.3 GB (14 Dec; docs/LIMITS.md).
    pub const MAX_TRANSLATIONS: usize = 131_072;

    pub fn new() -> Self {
        Self::with_threshold(Self::HOT_THRESHOLD)
    }

    /// Changes how many entries a block needs before it is translated.
    pub(crate) fn set_threshold(&mut self, threshold: u32) {
        self.threshold = threshold.max(1);
    }

    pub fn with_threshold(threshold: u32) -> Self {
        let (rec, unavailable) = match Recompiler::new() {
            Ok(r) => (Some(r), None),
            Err(e) => (None, Some(e.to_string())),
        };
        let track_fallbacks = std::env::var("OUNCE_TIER4_FALLBACK_HIST").is_ok_and(|v| !v.is_empty() && v != "0");
        Self {
            rec,
            blocks: PcMap::default(),
            by_page: PageIndex::default(),
            hot: PcMap::default(),
            no_compile: HashSet::new(),
            threshold: threshold.max(1),
            max_translations: Self::MAX_TRANSLATIONS,
            max_hot_pcs: Tier3JitEngine::MAX_HOT_PCS,
            seen_code_gen: 0,
            tier3: Tier3JitEngine::new(),
            native_block_runs: 0,
            native_insns: 0,
            chained_jumps: 0,
            fallback_insns: 0,
            track_fallbacks,
            fallback_counts: HashMap::new(),
            blocks_compiled: 0,
            regions_compiled: 0,
            translated_insns: 0,
            blocks_invalidated: 0,
            blocks_swept: 0,
            flushes: 0,
            compile_failures: 0,
            unavailable,
            linking: true,
            indirect_links: true,
            exact_fp: false,
            regions: true,
            fast_cache: Box::new([(u64::MAX, BlockId::default()); 1024]),
        }
    }

    /// Explicitly enables or disables per-variant fallback histogram tracking.
    #[cfg(test)]
    pub fn with_fallback_tracking(mut self, enabled: bool) -> Self {
        self.track_fallbacks = enabled;
        if !enabled {
            self.fallback_counts.clear();
        }
        self
    }

    /// Whether per-variant fallback histogram tracking is enabled on this engine.
    pub fn fallback_tracking_enabled(&self) -> bool {
        self.track_fallbacks
    }

    /// Returns `(reason, events, insns)` sorted by `insns` desc, `events` desc, `reason` asc.
    pub fn fallback_histogram(&self) -> Vec<(&'static str, u64, u64)> {
        let mut rows: Vec<(&'static str, u64, u64)> = self
            .fallback_counts
            .iter()
            .map(|(&name, &(events, insns))| (name, events, insns))
            .collect();
        rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.1.cmp(&a.1)).then_with(|| a.0.cmp(b.0)));
        rows
    }

    /// Drops translations whose guest pages were written since the last sweep.
    /// The program touched FPSR: from now on FP arithmetic and compares run in the interpreter (they raise the
    /// exception flags), everything else stays compiled. Translations made before this point contain compiled FP.
    fn enter_exact_fp(&mut self) {
        self.exact_fp = true;
        self.flush_translations();
    }

    /// Frees every translation and its executable memory, and restarts the hot counters. Called when
    /// [`Self::MAX_TRANSLATIONS`] is reached and when FPSR becomes tracked.
    fn flush_translations(&mut self) {
        for (_, t) in self.blocks.drain() {
            if let Some(rec) = self.rec.as_mut() {
                rec.remove(t.id);
            }
            self.blocks_invalidated += 1;
        }
        self.by_page.clear();
        self.flushes += 1;
        self.hot.clear();
        self.no_compile.clear();
        self.fast_cache.fill((u64::MAX, BlockId::default()));
        if let Some(rec) = self.rec.as_mut() {
            rec.flush_tlb();
        }
    }

    /// Exchanges what this engine keeps for the current address space for `code`, another one's.
    pub fn swap_code(&mut self, code: &mut Tier4Code) {
        if let Some(rec) = self.rec.as_mut() {
            rec.swap_blocks(&mut code.set);
        }
        std::mem::swap(&mut self.blocks, &mut code.blocks);
        std::mem::swap(&mut self.by_page, &mut code.by_page);
        std::mem::swap(&mut self.hot, &mut code.hot);
        std::mem::swap(&mut self.no_compile, &mut code.no_compile);
        std::mem::swap(&mut self.seen_code_gen, &mut code.seen_code_gen);
        std::mem::swap(&mut self.exact_fp, &mut code.exact_fp);
        std::mem::swap(&mut self.fast_cache, &mut code.fast_cache);
        self.tier3.swap_code(&mut code.tier3);
        // `code` is put aside now
        give_back_room(&mut code.blocks);
        give_back_room(&mut code.hot);
        if code.no_compile.capacity() > most_room(code.no_compile.len()) {
            code.no_compile.shrink_to_fit();
        }
    }

    /// Translations, live or with a slot still kept for one, and hot counters.
    pub fn usage(&self) -> [usize; 2] {
        [self.rec.as_ref().map_or(0, Recompiler::slots), self.hot.len()]
    }

    /// The caps on [`Self::usage`].
    pub fn caps(&self) -> [usize; 2] {
        [self.max_translations, self.max_hot_pcs]
    }

    pub fn sync_code_writes(&mut self, mmu: &Memory) {
        let code_gen = mmu.code_write_gen();
        if code_gen == self.seen_code_gen {
            return;
        }
        let since = self.seen_code_gen;
        let stale: Vec<u64> = match mmu.code_pages_stored_since(since) {
            Some(pages) => {
                let stale = self.by_page.on_pages(pages);
                self.blocks_swept += stale.len() as u64;
                stale
            }
            None => {
                self.blocks_swept += self.blocks.len() as u64;
                self.blocks
                    .iter()
                    .filter(|(_, t)| {
                        t.ranges
                            .iter()
                            .any(|&(start, end)| mmu.code_written_since(start, end, since))
                    })
                    .map(|(&pc, _)| pc)
                    .collect()
            }
        };
        for pc in stale {
            if let Some(t) = self.blocks.remove(&pc) {
                self.by_page.remove(pc, t.ranges.iter().copied());
                if let Some(rec) = self.rec.as_mut() {
                    rec.remove(t.id);
                }
            }
            self.hot.remove(&pc);
            self.blocks_invalidated += 1;
        }
        // Code that changed may be translatable now.
        self.no_compile.clear();
        self.fast_cache.fill((u64::MAX, BlockId::default()));
        if let Some(rec) = self.rec.as_mut() {
            rec.flush_tlb();
        }
        self.seen_code_gen = code_gen;
    }

    #[inline]
    fn lookup_or_compile_fast(&mut self, pc: u64, mmu: &mut Memory) -> Option<BlockId> {
        // Misaligned guest targets fault through Tier-3. In particular, u64::MAX
        // must not match the empty fast-cache tag and reuse BlockId::default().
        if pc & 3 != 0 {
            return None;
        }
        let idx = ((pc >> 2) as usize) & 1023;
        if self.fast_cache[idx].0 == pc {
            return Some(self.fast_cache[idx].1);
        }
        let id = self.lookup_or_compile(pc, mmu)?;
        self.fast_cache[idx] = (pc, id);
        Some(id)
    }

    fn lookup_or_compile(&mut self, pc: u64, mmu: &mut Memory) -> Option<BlockId> {
        if let Some(t) = self.blocks.get(&pc) {
            return Some(t.id);
        }
        if self.no_compile.contains(&pc) {
            return None;
        }
        // Code run too rarely to be translated must not grow host memory without bound either.
        if self.hot.len() >= self.max_hot_pcs {
            self.hot.clear();
            self.no_compile.clear();
        }
        let n = self.hot.entry(pc).or_insert(0);
        *n += 1;
        if *n < self.threshold {
            return None;
        }
        // Bound host memory: free every translation before adding another past the cap.
        if self.blocks.len() >= self.max_translations {
            self.flush_translations();
        }
        let rec = self.rec.as_mut()?;
        let Some(lowered) = lower_block_with(pc, mmu, self.indirect_links, self.exact_fp) else {
            self.no_compile.insert(pc);
            return None;
        };
        // Region: this block plus the blocks its direct branches reach (breadth first, bounded),
        // compiled into one function so loops across them stay in host registers.
        let mut region = vec![(pc, lowered)];
        if self.linking && self.regions {
            let mut insns = region[0].1.insns;
            let mut fp_lanes = region[0].1.fp_lanes;
            let mut next = 0;
            while next < region.len() && region.len() < MAX_REGION_BLOCKS {
                // Direct branches, plus the return site of a call so the callee's RET can come
                // back inside the region.
                let mut targets = region[next].1.ir.direct_targets();
                targets.extend(region[next].1.return_site);
                for target in targets {
                    if region.len() >= MAX_REGION_BLOCKS || region.iter().any(|(p, _)| *p == target) {
                        continue;
                    }
                    // A block that already has its own translation is reached by a linked exit; compiling it
                    // again inside this region costs more than the jump it saves.
                    if self.no_compile.contains(&target) || self.blocks.contains_key(&target) {
                        continue;
                    }
                    if let Some(l) = lower_block_with(target, mmu, self.indirect_links, self.exact_fp)
                        && insns + l.insns <= MAX_REGION_INSNS
                        && fp_lanes + l.fp_lanes <= MAX_FP_LANES
                    {
                        insns += l.insns;
                        fp_lanes += l.fp_lanes;
                        region.push((target, l));
                    }
                }
                next += 1;
            }
        }
        let ranges: Vec<(u64, u64)> = region.iter().map(|(_, l)| (l.start, l.end)).collect();
        let insns: usize = region.iter().map(|(_, l)| l.insns).sum();
        let blocks: Vec<_> = region
            .into_iter()
            .map(|(p, l)| {
                let mut ir = l.ir;
                ir.set_entry_pc(p);
                ir
            })
            .collect();
        match rec.compile_region(&blocks) {
            Ok(id) => {
                for &(start, end) in &ranges {
                    mmu.mark_code_range(start, end);
                }
                // The TLB may hold a writable entry for this page from before it held code; a
                // store through it would skip the code-write check.
                rec.flush_tlb();
                if self.linking {
                    rec.link(id, pc);
                }
                self.blocks_compiled += ranges.len() as u64;
                self.regions_compiled += 1;
                self.by_page.insert(pc, ranges.iter().copied());
                self.blocks.insert(pc, Translation { id, ranges });
                self.translated_insns += insns as u64;
                Some(id)
            }
            Err(_) => {
                self.compile_failures += 1;
                self.no_compile.insert(pc);
                None
            }
        }
    }

    /// Runs translated blocks back to back, keeping guest state in a [`GuestState`] until a block
    /// exits with anything but a plain branch, the next `pc` has no translation, or `budget` is
    /// used up. `None` if `cpu.regs.pc` has no translation (yet).
    /// Returns (instructions, exit to report, continue on Tier-3).
    fn run_native(
        &mut self,
        cpu: &mut Cpu,
        mmu: &mut Memory,
        budget: usize,
    ) -> Option<(usize, Option<BlockExit>, bool)> {
        let mut id = self.lookup_or_compile_fast(cpu.regs.pc, mmu)?;
        let r = &mut cpu.regs;
        let mut state = GuestState {
            x: r.x,
            sp: r.sp,
            pc: r.pc,
            nzcv: r.pstate.to_bits() as u64,
            v: r.v,
            exclusive_addr: cpu.exclusive.map_or(0, |(addr, _)| addr),
            exclusive_size: cpu.exclusive.map_or(0, |(_, size)| u64::from(size)),
        };
        let mut executed = 0usize;
        let outcome = loop {
            let rec = self.rec.as_mut()?;
            let links_before = rec.links_taken();
            let exit = if self.linking {
                let left = u32::try_from(budget - executed).unwrap_or(u32::MAX);
                rec.run_linked(id, &mut state, &mut MmuBus { mmu }, left)
            } else {
                rec.run(id, &mut state, &mut MmuBus { mmu })
            };
            let links = rec.links_taken() - links_before;
            self.chained_jumps += links;
            self.native_block_runs += 1 + links;
            self.native_insns += exit.insns as u64;
            executed += exit.insns as usize;
            let pc = state.pc;
            match exit.kind {
                ExitKind::Fault => break (Some(BlockExit::Fault { pc }), false),
                ExitKind::CodeWritten => break (None, false),
                ExitKind::Code(code) => match code & 0xFFFF {
                    EXIT_RETURN => break (Some(BlockExit::Return { target: pc }), false),
                    EXIT_SVC => {
                        break (
                            Some(BlockExit::Svc {
                                svc_id: (code >> 16) as u16,
                            }),
                            false,
                        );
                    }
                    EXIT_UNSUPPORTED => break (None, true),
                    _ => {
                        self.chained_jumps += 1;
                    }
                },
            }
            if executed >= budget {
                break (None, false);
            }
            // Guest code pages only change through a store, which exits with `CodeWritten`, so the
            // translations looked up here are current.
            match self.lookup_or_compile_fast(pc, mmu) {
                Some(next) => id = next,
                None => break (None, false),
            }
        };
        let r = &mut cpu.regs;
        r.x = state.x;
        r.sp = state.sp;
        r.pc = state.pc;
        r.pstate.set_bits(state.nzcv as u32);
        r.v = state.v;
        // The size is 1, 2, 4 or 8, or 16 for a pair that Tier-3 tagged, so it fits.
        cpu.exclusive = (state.exclusive_size != 0).then_some((state.exclusive_addr, state.exclusive_size as u8));
        if cpu.counter_hz == 1_000_000_000 && cpu.counter_started.is_none() {
            cpu.counter_ticks = cpu.counter_ticks.wrapping_add(executed as u64);
        }
        Some((executed, outcome.0, outcome.1))
    }

    /// Runs one Tier-3 step (one super-block or one interpreted instruction).
    fn run_fallback(&mut self, cpu: &mut Cpu, mmu: &mut Memory, reason: FallbackReason) -> (usize, Option<BlockExit>) {
        let key = if self.track_fallbacks {
            Some(match reason {
                FallbackReason::Cold => "<cold>",
                FallbackReason::Unsupported => mmu
                    .fetch_u32(cpu.regs.pc)
                    .ok()
                    .map(|w| decode(w).variant_name())
                    .unwrap_or("<unreadable>"),
                FallbackReason::Fpcr => "<fpcr>",
                FallbackReason::Bti => "<bti>",
            })
        } else {
            None
        };
        let (n, exit) = self.tier3.run_slice(cpu, mmu, 1);
        self.fallback_insns += n as u64;
        if let Some(key) = key {
            let entry = self.fallback_counts.entry(key).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += n as u64;
        }
        (
            n,
            if exit == BlockExit::BudgetExceeded {
                None
            } else {
                Some(exit)
            },
        )
    }

    /// Same contract as [`Tier3JitEngine::run_slice`]: runs until `max_instructions`, or returns
    /// early on `SVC`, `RET` or a fault. With `indirect_links`, a `RET` whose target is already
    /// translated continues natively, so `BlockExit::Return` only reports the others; callers
    /// treat it as a yield either way.
    pub fn run_slice(&mut self, cpu: &mut Cpu, mmu: &mut Memory, max_instructions: usize) -> (usize, BlockExit) {
        // Native BR/BLR does not yet preserve the architectural BTYPE state. Route
        // code in guarded pages through Tier-3 so it handles both setting BTYPE on
        // the branch and checking the landing pad at the destination.
        if (cpu.regs.pstate.btype != 0 || mmu.has_guarded_pages()) && max_instructions > 0 {
            let (n, exit) = self.run_fallback(cpu, mmu, FallbackReason::Bti);
            return (n, exit.unwrap_or(BlockExit::BudgetExceeded));
        }
        let mut executed = 0usize;
        let mut result = BlockExit::BudgetExceeded;
        while executed < max_instructions {
            self.sync_code_writes(mmu);
            // Compiled FP arithmetic uses the host's round-to-nearest, no-flush, propagating-NaN behaviour. With
            // FPCR.RMode, FZ or DN set the interpreter's soft-float path is the reference, and translated blocks
            // cannot change FPCR themselves (MSR is not translated), so checking here is enough. FPSR exception
            // flags are handled by `enter_exact_fp` once the program touches FPSR.
            if cpu.fp_flags_tracked && !self.exact_fp {
                self.enter_exact_fp();
            }
            if cpu.regs.fpcr & crate::cpu::softfp::FPCR_ARITH_MASK != 0 {
                let (n, exit) = self.run_fallback(cpu, mmu, FallbackReason::Fpcr);
                executed += n;
                if let Some(exit) = exit {
                    result = exit;
                    break;
                }
                continue;
            }
            let (n, exit) = match self.run_native(cpu, mmu, max_instructions - executed) {
                Some((n, exit, false)) => (n, exit),
                Some((n, None, true)) => {
                    let (m, exit) = self.run_fallback(cpu, mmu, FallbackReason::Unsupported);
                    (n + m, exit)
                }
                Some((n, exit, true)) => (n, exit),
                None => {
                    let reason = if self.no_compile.contains(&cpu.regs.pc) {
                        FallbackReason::Unsupported
                    } else {
                        FallbackReason::Cold
                    };
                    self.run_fallback(cpu, mmu, reason)
                }
            };
            executed += n;
            if let Some(exit) = exit {
                result = exit;
                break;
            }
        }
        (executed, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::interpreter::StepResult;
    use crate::mmu::Permission;

    const CODE: u64 = 0x8000_0000;
    const DATA: u64 = 0x9000_0000;

    fn setup(words: &[u32]) -> (Cpu, Memory) {
        let mut mmu = Memory::new();
        mmu.map_range(CODE, 0x4000, Permission::READ_WRITE_EXECUTE);
        mmu.map_range(DATA, 0x1000, Permission::READ_WRITE);
        for (i, &w) in words.iter().enumerate() {
            mmu.write_u32(CODE + 4 * i as u64, w).unwrap();
        }
        let mut cpu = Cpu::new();
        cpu.regs.pc = CODE;
        cpu.regs.sp = DATA + 0x800;
        (cpu, mmu)
    }

    #[derive(Debug, PartialEq)]
    struct Outcome {
        x: [u64; 31],
        sp: u64,
        pc: u64,
        nzcv: u32,
        fpsr: u32,
        fpcr: u32,
        v: [u128; 32],
        exit: BlockExit,
        data: Vec<u8>,
        exclusive: Option<(u64, u8)>,
    }

    fn outcome(cpu: &Cpu, mmu: &Memory, exit: BlockExit) -> Outcome {
        // The raw page bytes, so that a page the guest cannot read is compared too.
        let mut data = mmu.get_page(DATA >> 12).unwrap().data().to_vec();
        // The page after it, for the tests that map one.
        if let Some(next) = mmu.get_page((DATA + 0x1000) >> 12) {
            data.extend_from_slice(next.data());
        }
        Outcome {
            x: cpu.regs.x,
            sp: cpu.regs.sp,
            pc: cpu.regs.pc,
            nzcv: cpu.regs.pstate.to_bits(),
            // compiled FP does not accumulate exception flags (see `touching_fpsr_drops_compiled_fp_and_raises_flags`)
            fpsr: cpu.regs.fpsr & crate::cpu::registers::FPSR_QC,
            fpcr: cpu.regs.fpcr,
            v: cpu.regs.v,
            exit,
            data,
            exclusive: cpu.exclusive,
        }
    }

    /// Reference: the interpreter, one instruction at a time, until `SVC` or a fault.
    fn run_interp(mut cpu: Cpu, mut mmu: Memory, limit: usize) -> Outcome {
        for _ in 0..limit {
            let pc = cpu.regs.pc;
            match cpu.step(&mut mmu) {
                Ok(StepResult::Continue) => {}
                Ok(StepResult::Svc(imm)) => return outcome(&cpu, &mmu, BlockExit::Svc { svc_id: imm }),
                _ => return outcome(&cpu, &mmu, BlockExit::Fault { pc }),
            }
        }
        outcome(&cpu, &mmu, BlockExit::BudgetExceeded)
    }

    /// Runs slices until `SVC`, a fault or `limit`; `RET` exits are stepped over like the harness.
    fn run_engine(
        mut slice: impl FnMut(&mut Cpu, &mut Memory, usize) -> (usize, BlockExit),
        mut cpu: Cpu,
        mut mmu: Memory,
        limit: usize,
    ) -> Outcome {
        let mut total = 0;
        while total < limit {
            let (n, exit) = slice(&mut cpu, &mut mmu, limit - total);
            total += n;
            match exit {
                BlockExit::Return { .. } | BlockExit::BudgetExceeded if total < limit => {}
                BlockExit::Svc { .. } | BlockExit::Fault { .. } => return outcome(&cpu, &mmu, exit),
                _ => break,
            }
        }
        outcome(&cpu, &mmu, BlockExit::BudgetExceeded)
    }

    fn run_tier4(cpu: Cpu, mmu: Memory, limit: usize) -> (Outcome, Tier4JitEngine) {
        let mut e = Tier4JitEngine::with_threshold(1);
        let o = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, limit);
        (o, e)
    }

    #[test]
    fn indirect_branch_checks_guarded_landing_pad_before_native_execution() {
        let target = CODE + 0x1000;
        let (mut cpu, mut mmu) = setup(&[0xD63F0000]); // blr x0
        mmu.write_u32(target, 0xD503201F).unwrap(); // nop, not a landing pad
        mmu.set_guarded(CODE, 0x1000, true);
        mmu.set_guarded(target, 0x1000, true);
        cpu.regs.write_x(0, target);

        let (outcome, engine) = run_tier4(cpu, mmu, 8);
        assert_eq!(outcome.exit, BlockExit::Fault { pc: target });
        assert!(engine.fallback_insns > 0, "pending BTI check must use Tier-3");
    }

    #[test]
    fn indirect_branch_from_unguarded_code_checks_guarded_target() {
        let target = CODE + 0x1000;
        let (mut cpu, mut mmu) = setup(&[0xD63F0000]); // blr x0
        mmu.write_u32(target, 0xD503201F).unwrap(); // nop, not a landing pad
        mmu.set_guarded(target, 0x1000, true);
        cpu.regs.write_x(0, target);

        let (outcome, engine) = run_tier4(cpu, mmu, 8);
        assert_eq!(outcome.exit, BlockExit::Fault { pc: target });
        assert!(
            engine.fallback_insns > 0,
            "guarded targets require Tier-3 branch handling"
        );
    }

    #[test]
    fn indirect_branch_accepts_guarded_bti_call_target() {
        let target = CODE + 0x1000;
        let (mut cpu, mut mmu) = setup(&[0xD63F0000, 0xD4000001]); // blr x0; svc #0
        mmu.write_u32(target, 0xD503245F).unwrap(); // bti c
        mmu.write_u32(target + 4, 0xD65F03C0).unwrap(); // ret
        mmu.set_guarded(CODE, 0x1000, true);
        mmu.set_guarded(target, 0x1000, true);
        cpu.regs.write_x(0, target);

        let (outcome, _) = run_tier4(cpu, mmu, 8);
        assert_eq!(outcome.exit, BlockExit::Svc { svc_id: 0 });
    }

    /// The translation cap bounds host memory (audit N2): with a cap of one, compiling another region
    /// frees the previous one, and the program still runs exactly as the interpreter does.
    #[test]
    fn translations_are_capped_and_freed() {
        let mut words = vec![
            0xD280_0062u32, // mov x2, #3
            0xD280_0084,    // mov x4, #3
            0x9100_0400,    // loop1: add x0, x0, #1
            0xF100_0442,    // subs x2, x2, #1
            0x54FF_FFC1,    // b.ne loop1
            0xD61F_0060,    // br x3 (an indirect jump, so the region builder stops)
        ];
        while words.len() < 0x100 / 4 {
            words.push(0xD503_201F); // nop
        }
        words.extend([
            0x9100_0421, // loop2: add x1, x1, #1
            0xF100_0484, // subs x4, x4, #1
            0x54FF_FFC1, // b.ne loop2
            0xD400_0001, // svc #0
        ]);
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.write_x(3, CODE + 0x100);
        let (c2, m2) = clone(&cpu, &mmu);
        let want = run_interp(c2, m2, 100);
        let mut e = Tier4JitEngine::with_threshold(1);
        e.max_translations = 1;
        let got = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
        assert_eq!(got, want);
        assert!(e.flushes >= 1, "compiling a second region must free the first");
        assert!(e.blocks.len() <= 1, "{} translations are live", e.blocks.len());
    }

    /// Code that never gets hot enough to translate still leaves a counter per address, so the
    /// counters have their own cap.
    #[test]
    fn cold_code_counters_are_capped() {
        let mut words = vec![0xD503_201Fu32; 500]; // nop
        words.push(0xD400_0001); // svc #0
        let (cpu, mmu) = setup(&words);
        let mut e = Tier4JitEngine::new();
        e.max_hot_pcs = 16;
        let (c2, m2) = clone(&cpu, &mmu);
        let want = run_interp(c2, m2, 1_000);
        let got = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 1_000);
        assert_eq!(got, want);
        assert!(e.hot.len() <= 16, "{} counters are live", e.hot.len());
    }

    fn run_tier3(cpu: Cpu, mmu: Memory, limit: usize) -> Outcome {
        let mut e = Tier3JitEngine::new();
        run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, limit)
    }

    fn clone(cpu: &Cpu, mmu: &Memory) -> (Cpu, Memory) {
        let mut c = Cpu::new();
        c.regs = cpu.regs.clone();
        c.exclusive = cpu.exclusive;
        let mut m = Memory::new();
        m.map_range(CODE, 0x4000, Permission::READ_WRITE_EXECUTE);
        m.map_range(DATA, 0x1000, Permission::READ_WRITE);
        let mut buf = vec![0u8; 0x4000];
        mmu.read_bytes(CODE, &mut buf).unwrap();
        m.write_bytes(CODE, &buf).unwrap();
        let mut buf = vec![0u8; 0x1000];
        mmu.read_bytes(DATA, &mut buf).unwrap();
        m.write_bytes(DATA, &buf).unwrap();
        (c, m)
    }

    /// A hot FADD loop that would be compiled must still see FPCR.RMode (#363): translated code only runs with the
    /// default FPCR, otherwise Tier-4 hands the block to the interpreter's soft-float path.
    #[test]
    fn hot_fp_loop_honours_fpcr_rounding_mode() {
        let words = [
            0xd51b4408, // msr fpcr, x8
            0x1e212800, // loop: fadd s0, s0, s1
            0xf1000442, // subs x2, x2, #1
            0x54ffffc1, // b.ne loop
            0xd4000001, // svc #0
        ];
        for (fpcr, want) in [(0u64, 0x3f80_0000u128), (1 << 22, 0x3f80_0000 + 200)] {
            let init = |c: &mut Cpu| {
                c.regs.write_x(8, fpcr);
                c.regs.write_x(2, 200);
                c.regs.write_q(0, 0x3f80_0000);
                c.regs.write_q(1, 1);
            };
            let (mut cpu, mmu) = setup(&words);
            init(&mut cpu);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100_000);
            assert_eq!(reference.v[0], want, "interpreter, fpcr {fpcr:#x}");
            let (t4, engine) = run_tier4(cpu, mmu, 100_000);
            assert_eq!(t4, reference, "Tier-4, fpcr {fpcr:#x}");
            if fpcr == 0 {
                assert!(engine.native_insns > 0, "the default-FPCR loop should run natively");
            }
        }
    }

    /// FPSR.QC is set by a saturating op that Tier-3/4 hand to the interpreter, stays set, and clears on `msr`.
    #[test]
    fn qc_flag_matches_interpreter_on_all_tiers() {
        let words = [
            0xd51b443f, // msr fpsr, xzr
            0x91000421, // add x1, x1, #1 (native)
            0xd53b4425, // mrs x5, fpsr            -> 0
            0x0e61d002, // sqdmull v2.4s, v0.4h, v1.4h (v0/v1 = 0x8000: saturates lane 0)
            0xd53b4426, // mrs x6, fpsr            -> QC
            0x0e65d083, // sqdmull v3.4s, v4.4h, v5.4h (zeros, no saturation; QC stays set)
            0xd51b443f, // msr fpsr, xzr
            0xd53b4427, // mrs x7, fpsr            -> 0
            0xd51b4408, // msr fpcr, x8
            0xd53b4409, // mrs x9, fpcr            -> x8
            0xd4000001, // svc #0
        ];
        let init = |c: &mut Cpu| {
            c.regs.write_q(0, 0x8000);
            c.regs.write_q(1, 0x8000);
            c.regs.write_x(8, 0x0300_0000);
            c.regs.fpsr = 0xFFFF_FFFF & crate::cpu::registers::FPSR_MASK;
        };
        let (mut cpu, mmu) = setup(&words);
        init(&mut cpu);
        let (c, m) = clone(&cpu, &mmu);
        let r = run_interp(c, m, 1000);
        assert_eq!((r.x[5], r.x[6], r.x[7], r.x[9]), (0, 1 << 27, 0, 0x0300_0000));
        check_all_tiers(&words, init);
    }

    /// FPSR exception flags: once the program has touched FPSR (the first `msr`), Tier-4 runs FP through the
    /// interpreter, so its flags equal the interpreter's and Tier-3's.
    #[test]
    fn fp_exception_flags_match_interpreter_on_all_tiers() {
        let words = [
            0xd51b443f, // msr fpsr, xzr
            0x1e211802, // fdiv s2, s0, s1         1.0 / 0.0: DZC
            0xd53b4425, // mrs x5, fpsr            -> DZC
            0x1e242803, // fadd s3, s0, s4         1.0 + 2^-24: IXC (sticky with DZC)
            0xd53b4426, // mrs x6, fpsr            -> DZC | IXC
            0x1e200805, // fmul s5, s0, s0         exact: nothing new
            0xd51b443f, // msr fpsr, xzr
            0x1e202807, // fadd s7, s0, s0         exact
            0xd53b4427, // mrs x7, fpsr            -> 0
            0xd4000001, // svc #0
        ];
        let init = |c: &mut Cpu| {
            c.regs.write_q(0, 0x3f80_0000);
            c.regs.write_q(1, 0);
            c.regs.write_q(4, 0x3380_0000);
        };
        let (mut cpu, mmu) = setup(&words);
        init(&mut cpu);
        let (c, m) = clone(&cpu, &mmu);
        let r = run_interp(c, m, 1000);
        assert_eq!((r.x[5], r.x[6], r.x[7]), (0x02, 0x12, 0));
        check_all_tiers(&words, init);
    }

    /// Compiled FP leaves no exception flags (the documented limit); once the program touches FPSR the translations
    /// that contain FP are dropped and the same code raises them.
    #[test]
    fn touching_fpsr_drops_compiled_fp_and_raises_flags() {
        let (mut cpu, mut mmu) = setup(&[0x1e24_2803, 0xD4000001]); // fadd s3, s0, s4; svc #0
        let mut e = Tier4JitEngine::with_threshold(1);
        if e.unavailable.is_some() {
            return; // no native code on this host: nothing to compare
        }
        let init = |c: &mut Cpu| {
            c.regs.pc = CODE;
            c.regs.write_q(0, 0x3f80_0000); // 1.0
            c.regs.write_q(4, 0x3380_0000); // 2^-24: the sum is inexact
        };
        init(&mut cpu);
        e.run_slice(&mut cpu, &mut mmu, 10);
        assert!(e.native_insns > 0, "the fadd should have been compiled");
        assert_eq!(cpu.regs.fpsr, 0, "compiled FP does not accumulate flags");
        cpu.fp_flags_tracked = true;
        init(&mut cpu);
        e.run_slice(&mut cpu, &mut mmu, 10);
        assert!(e.blocks_invalidated > 0, "the translation containing FP was dropped");
        assert_eq!(cpu.regs.fpsr, crate::cpu::softfp::IXC);
    }

    /// Interpreter, Tier-3 and Tier-4 must agree.
    fn check_all_tiers(words: &[u32], init: impl Fn(&mut Cpu)) -> Tier4JitEngine {
        let (mut cpu, mmu) = setup(words);
        init(&mut cpu);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100_000);
        assert!(
            matches!(reference.exit, BlockExit::Svc { .. }),
            "guest did not reach SVC: {:?}",
            reference.exit
        );
        let (c, m) = clone(&cpu, &mmu);
        assert_eq!(
            run_tier3(c, m, 100_000),
            reference,
            "Tier-3 differs from the interpreter"
        );
        let (t4, engine) = run_tier4(cpu, mmu, 100_000);
        assert_eq!(t4, reference, "Tier-4 differs from the interpreter");
        assert!(engine.native_insns > 0, "nothing ran natively");
        engine
    }

    /// An unmapped target equal to the link table's empty tag must fault in the guest (#391).
    #[test]
    fn indirect_branch_to_empty_link_sentinel_faults_all_tiers() {
        for (word, rn) in [
            (0xd61f_0000, 0),  // br x0
            (0xd63f_0000, 0),  // blr x0
            (0xd65f_0000, 0),  // ret x0
            (0xd61f_01c0, 14), // br x14
        ] {
            let (mut cpu, mmu) = setup(&[word, 0xd400_0001]);
            cpu.regs.x[rn] = u64::MAX;
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 16);
            assert_eq!(reference.exit, BlockExit::Fault { pc: u64::MAX });
            assert_eq!(reference.x[rn], u64::MAX);
            if word == 0xd63f_0000 {
                assert_eq!(reference.x[30], CODE + 4);
            }
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 16), reference, "tier3 {word:08x}");
            let (result, engine) = run_tier4(cpu, mmu, 16);
            assert_eq!(result, reference, "tier4 {word:08x}");
            assert!(engine.native_insns > 0);
        }
    }

    /// Seed 20261111 word: opc 1100 is unallocated (SIGILL on the Apple M3), so it faults at its own address.
    #[test]
    fn unallocated_branch_register_word_faults_on_itself_all_tiers() {
        let (mut cpu, mmu) = setup(&[0xd79f_01c0, 0xd400_0001]);
        cpu.regs.x[14] = u64::MAX;
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 16);
        assert_eq!(reference.exit, BlockExit::Fault { pc: CODE });
        let (c, m) = clone(&cpu, &mmu);
        assert_eq!(run_tier3(c, m, 16), reference, "tier3");
        assert_eq!(run_tier4(cpu, mmu, 16).0, reference, "tier4");
    }

    /// `LDR (literal)` is lowered natively in Tier-4; all tiers must agree on the registers it writes.
    #[test]
    fn load_literal_all_tiers() {
        let e = check_all_tiers(
            &[
                0x14000005, 0xccddeeff, 0x8899aabb, 0x89abcdef, 0x01234567, 0x92800009, 0x9280000a, 0x18ffff49,
                0x98ffff2a, 0xd503201f, 0x9280000b, 0x5800020b, 0x980001cc, 0xd503201f, 0x4f07e7e1, 0x4f07e7e2,
                0x1cfffe21, 0x5c000102, 0xd503201f, 0xd503201f, 0x9cfffda3, 0xd503201f, 0xd4000001, 0xd503201f,
                0xd503201f, 0x87654321, 0x7fedcba9, 0x76543210, 0xfedcba98,
            ],
            |_| {},
        );
        assert_eq!(e.fallback_insns, 0);
    }

    /// Exact Arm FPCR=0 scalar results, including the x86 default-NaN sign regression (#362).
    #[test]
    fn scalar_arithmetic_nan_bits_all_tiers() {
        for (double, one, two, three, inf, dn, sign, quiet) in [
            (
                false,
                0x3f80_0000u64,
                0x4000_0000u64,
                0x4040_0000u64,
                0x7f80_0000u64,
                0x7fc0_0000u64,
                1u64 << 31,
                1u64 << 22,
            ),
            (
                true,
                0x3ff0_0000_0000_0000,
                0x4000_0000_0000_0000,
                0x4008_0000_0000_0000,
                0x7ff0_0000_0000_0000,
                0x7ff8_0000_0000_0000,
                1u64 << 63,
                1u64 << 51,
            ),
        ] {
            // Rd=3, Rn=0, Rm=1; FNMUL negates after processing NaNs.
            for (base, finite, invalids, negate) in [
                (0x1e21_2803, three, vec![(inf, inf | sign)], false),
                (0x1e21_3803, one, vec![(inf, inf)], false),
                (0x1e21_0803, two, vec![(0, inf), (inf, 0)], false),
                (0x1e21_1803, two, vec![(0, 0), (inf, inf)], false),
                (0x1e21_8803, two, vec![(0, inf), (inf, 0)], true),
            ] {
                let word = base | if double { 1 << 22 } else { 0 };
                let neg = if negate { sign } else { 0 };
                let mut cases = vec![(two, one, finite ^ neg)];
                cases.extend(invalids.into_iter().map(|(a, b)| (a, b, dn ^ neg)));
                cases.extend([
                    (dn | sign | 1, dn | 2, (dn | sign | 1) ^ neg),
                    (dn | 1, (dn - quiet) | 2, (dn | 2) ^ neg),
                    ((dn - quiet) | sign | 1, (dn - quiet) | 2, (dn | sign | 1) ^ neg),
                    (one, dn | sign | 2, (dn | sign | 2) ^ neg),
                    (one, (dn - quiet) | sign | 2, (dn | sign | 2) ^ neg),
                ]);
                for (a, b, expected) in cases {
                    let (mut cpu, mmu) = setup(&[word, 0xd400_0001]);
                    cpu.regs.v[0] = a as u128;
                    cpu.regs.v[1] = b as u128;
                    cpu.regs.v[3] = u128::MAX;
                    let (c, m) = clone(&cpu, &mmu);
                    assert_eq!(run_interp(c, m, 10).v[3], expected as u128, "interp {word:08x}");
                    let (c, m) = clone(&cpu, &mmu);
                    assert_eq!(run_tier3(c, m, 10).v[3], expected as u128, "tier3 {word:08x}");
                    let (result, engine) = run_tier4(cpu, mmu, 10);
                    assert_eq!(result.v[3], expected as u128, "tier4 {word:08x}: {a:x}, {b:x}");
                    assert!(engine.native_insns > 0, "scalar arithmetic must run natively");
                }
            }
        }
    }

    /// A region takes in the blocks its branches reach, but not one that already has its own translation: a linked
    /// exit reaches that one, and compiling it again costs more than the jump it saves.
    #[test]
    fn a_region_does_not_compile_a_block_again() {
        #[rustfmt::skip]
        let words = [
            0x14000002, // 00: b    0x08
            0xD503201F, // 04: nop
            0x91000400, // 08: add  x0, x0, #1
            0xD40000E1, // 0C: svc  #7
        ];
        let (_, mut mmu) = setup(&words);
        let mut fresh = Tier4JitEngine::with_threshold(1);
        assert!(fresh.lookup_or_compile(CODE, &mut mmu).is_some());
        assert_eq!(fresh.blocks_compiled, 2, "the region takes in the branch target");

        let mut warm = Tier4JitEngine::with_threshold(1);
        assert!(warm.lookup_or_compile(CODE + 8, &mut mmu).is_some());
        assert!(warm.lookup_or_compile(CODE, &mut mmu).is_some());
        assert_eq!(warm.blocks_compiled, 2, "the target is not compiled a second time");
    }

    #[test]
    fn fibonacci_loop_matches_all_tiers() {
        #[rustfmt::skip]
        let e = check_all_tiers(&[
            0xD2800141, // movz x1, #10
            0xD2800002, // movz x2, #0
            0xD2800023, // movz x3, #1
            0xB40000C1, // cbz  x1, done
            0x8B030044, // add  x4, x2, x3
            0x91000062, // add  x2, x3, #0
            0x91000083, // add  x3, x4, #0
            0xF1000421, // subs x1, x1, #1
            0x17FFFFFB, // b    loop
            0x91000040, // add  x0, x2, #0
            0xD40000E1, // svc  #7
        ], |_| {});
        assert!(e.blocks_compiled >= 3);
    }

    #[test]
    fn fibonacci_loop_block_chaining() {
        let (mut cpu, mut mmu) = setup(&[
            0xD2800141, // movz x1, #10
            0xD2800002, // movz x2, #0
            0xD2800023, // movz x3, #1
            // loop:
            0xB40000C1, // cbz  x1, done
            0x8B030044, // add  x4, x2, x3
            0x91000062, // add  x2, x3, #0
            0x91000083, // add  x3, x4, #0
            0xF1000421, // subs x1, x1, #1
            0x17FFFFFB, // b    loop
            // done:
            0x91000040, // add  x0, x2, #0
            0xD40000E1, // svc  #7
        ]);
        let mut e = Tier4JitEngine::with_threshold(1);
        let (_n, exit) = e.run_slice(&mut cpu, &mut mmu, 10_000);
        assert_eq!(exit, BlockExit::Svc { svc_id: 7 });
        assert_eq!(cpu.regs.read_x(0), 55);
        assert!(e.native_insns >= 50);
        assert!(
            e.chained_jumps >= 9,
            "loop must chain consecutive blocks directly (got {})",
            e.chained_jumps
        );
    }

    #[test]
    fn stage20_nested_loop_matches_all_tiers() {
        #[rustfmt::skip]
        check_all_tiers(&[
            0xD2800C81, 0xD2800002, 0xD2800643, 0x8B030042,
            0xF1000463, 0x54FFFFC1, 0xF1000421, 0x54FFFF41,
            0xD2815540, 0xD40000E1,
        ], |_| {});
    }

    /// Steady-state throughput (docs/design/m4-native-linking.md, "Acceptance"): median of 5 runs
    /// per scale, with block linking off and on, each checked against the interpreter.
    #[test]
    fn stage20_benchmark_scaling() {
        fn median(mut v: Vec<f64>) -> f64 {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        }
        fn mips(n: usize, secs: f64) -> f64 {
            n as f64 / secs / 1_000_000.0
        }
        for &(outer, inner, label) in &[
            (100u32, 50u32, "15k (Stage 20 baseline)"),
            (2_000u32, 50u32, "308k (scaled baseline)"),
            (50_000u32, 100u32, "15M (steady-state hot loop)"),
        ] {
            let mov_x1 = 0xD2800001 | (outer << 5);
            let mov_x3 = 0xD2800003 | (inner << 5);
            let words = [
                mov_x1,     // movz x1, #outer
                0xD2800002, // movz x2, #0
                mov_x3,     // movz x3, #inner
                0x8B030042, // add  x2, x2, x3
                0xF1000463, // subs x3, x3, #1
                0x54FFFFC1, // b.ne inner_loop
                0xF1000421, // subs x1, x1, #1
                0x54FFFF41, // b.ne outer_loop
                0xD2815540, // movz x0, #0xAAA
                0xD40000E1, // svc  #7
            ];
            const LIMIT: usize = 100_000_000;
            let (cpu, mmu) = setup(&words);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, LIMIT);
            assert_eq!(reference.exit, BlockExit::Svc { svc_id: 7 });

            let mut t3 = Vec::new();
            let mut results = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())]; // (cold, warm)
            for _ in 0..5 {
                let (mut c, mut m) = clone(&cpu, &mmu);
                let t = std::time::Instant::now();
                let (n, exit) = Tier3JitEngine::new().run_slice(&mut c, &mut m, LIMIT);
                t3.push(mips(n, t.elapsed().as_secs_f64()));
                assert_eq!(outcome(&c, &m, exit), reference, "Tier-3 differs");

                for (linking, (cold, warm)) in [false, true].into_iter().zip(results.iter_mut()) {
                    let (mut c, mut m) = clone(&cpu, &mmu);
                    let mut e = Tier4JitEngine::with_threshold(1);
                    e.linking = linking;
                    let t = std::time::Instant::now();
                    let (n, exit) = e.run_slice(&mut c, &mut m, LIMIT);
                    cold.push(mips(n, t.elapsed().as_secs_f64()));
                    assert_eq!(
                        outcome(&c, &m, exit),
                        reference,
                        "Tier-4 cold differs (linking {linking})"
                    );

                    // Warm: same engine and memory (the guest stores nothing), fresh registers.
                    let mut c = Cpu::new();
                    c.regs = cpu.regs.clone();
                    let t = std::time::Instant::now();
                    let (n, exit) = e.run_slice(&mut c, &mut m, LIMIT);
                    warm.push(mips(n, t.elapsed().as_secs_f64()));
                    assert_eq!(
                        outcome(&c, &m, exit),
                        reference,
                        "Tier-4 warm differs (linking {linking})"
                    );
                    assert_eq!(e.fallback_insns, 0, "Tier-4 fell back (linking {linking})");
                    if linking {
                        assert!(e.chained_jumps > 0 && e.native_block_runs > 0);
                    }
                }
            }
            let [(cold_off, warm_off), (cold_on, warm_on)] = results;
            eprintln!(
                "[Benchmark Scale {}] median of 5: Tier-3: {:.2} MIPS | Tier-4 unlinked cold/warm: {:.2}/{:.2} MIPS | Tier-4 linked cold/warm: {:.2}/{:.2} MIPS",
                label,
                median(t3),
                median(cold_off),
                median(warm_off),
                median(cold_on),
                median(warm_on)
            );
        }
    }

    #[test]
    fn memory_pairs_writeback_and_calls_match_all_tiers() {
        #[rustfmt::skip]
        check_all_tiers(&[
            0xA9BF7BFD, // 00: stp  x29, x30, [sp, #-16]!
            0xD2824681, // 04: movz x1, #0x1234
            0xF81F8FE1, // 08: str  x1, [sp, #-8]!
            0x39400FE2, // 0C: ldrb w2, [sp, #3]
            0x79C003E3, // 10: ldrsh x3, [sp]
            0x94000004, // 14: bl   0x24
            0xF84087E4, // 18: ldr  x4, [sp], #8
            0xA8C17BFD, // 1C: ldp  x29, x30, [sp], #16
            0xD4000001, // 20: svc  #0
            0xB8256BE1, // 24: str  w1, [sp, x5]
            0xD65F03C0, // 28: ret
        ], |cpu| {
            cpu.regs.write_x(29, 0x29);
            cpu.regs.write_x(5, 8);
        });
    }

    #[test]
    fn ldpsw_matches_all_tiers() {
        #[rustfmt::skip]
        check_all_tiers(&[
            0x12800001, // 00: movn w1, #0       (w1 = 0xFFFFFFFF)
            0xB81F8FE1, // 04: str  w1, [sp, #-8]!
            0xB9000BE1, // 08: str  w1, [sp, #8]
            0x69400FE2, // 0C: ldpsw x2, x3, [sp]
            0xD4000001, // 10: svc  #0
        ], |_| {});
    }

    #[test]
    fn alu_mix_matches_interpreter_and_tier3() {
        #[rustfmt::skip]
        check_all_tiers(&[
            0x92800000, // movn x0, #0
            0x12800001, // movn w1, #0
            0xF2A00020, // movk x0, #1, lsl #16
            0xD3441C02, // ubfx x2, x0, #4, #4
            0x93407C23, // sxtw x3, w1
            0xD37CEC24, // lsl  x4, x1, #4
            0xB3410C05, // bfxil x5, x0, #1, #3
            0x93C02025, // extr x5, x1, x0, #8
            0xAB010006, // adds x6, x0, x1
            0x9A8103E7, // csel x7, xzr, x1, eq
            0xFA410804, // ccmp x0, #1, #4, eq
            0x9B017C08, // mul  x8, x0, x1
            0x9AC10C09, // sdiv x9, x0, x1
            0x9ADF080A, // udiv x10, x0, xzr
            0x9AC1200B, // lsl  x11, x0, x1
            0x8A20000C, // bic  x12, x0, x0
            0xEA01001F, // tst  x0, x1
            0x1A9F17ED, // cset w13, eq
            0x10000020, // adr  x0, #4
            0xD4000001, // svc  #0
        ], |_| {});
    }

    #[test]
    fn fp_memory_exits_count_only_completed_instructions() {
        for word in [0xFD40_0000, 0x3DC0_0000] {
            // ldr d0/q0, [x0]
            let (mut cpu, mut memory) = setup(&[word, 0xD400_0001]);
            cpu.regs.write_x(0, 0xdead_0000);
            let mut engine = Tier4JitEngine::with_threshold(1);
            let (count, exit) = engine.run_slice(&mut cpu, &mut memory, 10);
            assert_eq!(exit, BlockExit::Fault { pc: CODE });
            assert_eq!(count, 0);
        }
        for word in [0xFD00_0000, 0x3D80_0000] {
            // str d0/q0, [x0]
            let (mut cpu, mut memory) = setup(&[word, 0xD400_0001]);
            cpu.regs.write_x(0, CODE + 0x100);
            let mut engine = Tier4JitEngine::with_threshold(1);
            let (count, _) = engine.run_slice(&mut cpu, &mut memory, 1);
            assert_eq!(count, 1);
            assert_eq!(cpu.regs.pc, CODE + 4);
        }
    }

    #[test]
    fn precise_fault_matches_interpreter() {
        // The second load of the pair faults: neither register may change.
        #[rustfmt::skip]
        let words = [
            0xD2800041, // movz x1, #2
            0xA9400C02, // ldp  x2, x3, [x0]
            0xD4000001, // svc  #0
        ];
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.write_x(0, DATA + 0x1000 - 8);
        cpu.regs.write_x(2, 0x22);
        cpu.regs.write_x(3, 0x33);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100);
        assert_eq!(reference.exit, BlockExit::Fault { pc: CODE + 4 });
        let (t4, _) = run_tier4(cpu, mmu, 100);
        assert_eq!(t4, reference);
        assert_eq!((t4.x[1], t4.x[2], t4.x[3]), (2, 0x22, 0x33));
    }

    #[test]
    fn store_into_translated_code_is_seen_next_run() {
        #[rustfmt::skip]
        let words = [
            0xD2800020, // 00: movz x0, #1
            0xB9000041, // 04: str  w1, [x2]      ; patches 0x00 after the first round
            0xD4000001, // 08: svc  #0
        ];
        let (mut cpu, mut mmu) = setup(&words);
        let mut e = Tier4JitEngine::with_threshold(1);
        cpu.regs.write_x(1, 0xD280_0040); // movz x0, #2
        cpu.regs.write_x(2, CODE);
        assert_eq!(e.run_slice(&mut cpu, &mut mmu, 100).1, BlockExit::Svc { svc_id: 0 });
        assert_eq!(cpu.regs.read_x(0), 1);
        cpu.regs.pc = CODE;
        assert_eq!(e.run_slice(&mut cpu, &mut mmu, 100).1, BlockExit::Svc { svc_id: 0 });
        assert_eq!(cpu.regs.read_x(0), 2, "ran stale translation");
        assert!(e.blocks_invalidated >= 1);
    }

    #[test]
    fn unmap_and_remap_code_invalidates_cached_blocks_in_all_engines() {
        let original = [0xD2800020, 0xD4000001]; // movz x0, #1; svc #0
        let replace_code = |mmu: &mut Memory| {
            // Replace the page before a block engine next sweeps its cache.
            mmu.unmap_range(CODE, 0x1000);
            mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(CODE, 0xD2800040).unwrap(); // movz x0, #2
            mmu.write_u32(CODE + 4, 0xD4000001).unwrap(); // svc #0
        };

        let (interp_cpu, mut interp_mmu) = setup(&original);
        replace_code(&mut interp_mmu);
        let interpreted = run_interp(interp_cpu, interp_mmu, 100);
        assert_eq!(interpreted.exit, BlockExit::Svc { svc_id: 0 });
        assert_eq!(interpreted.x[0], 2);

        let (mut tier3_cpu, mut tier3_mmu) = setup(&original);
        let mut tier3 = Tier3JitEngine::new();
        for _ in 0..=Tier3JitEngine::HOT_THRESHOLD {
            assert_eq!(
                tier3.run_slice(&mut tier3_cpu, &mut tier3_mmu, 100).1,
                BlockExit::Svc { svc_id: 0 }
            );
            tier3_cpu.regs.pc = CODE;
        }
        assert!(tier3.super_blocks.contains_key(&CODE));
        replace_code(&mut tier3_mmu);
        tier3_cpu.regs.pc = CODE;
        assert_eq!(
            tier3.run_slice(&mut tier3_cpu, &mut tier3_mmu, 100).1,
            BlockExit::Svc { svc_id: 0 }
        );
        assert_eq!(tier3_cpu.regs.read_x(0), 2, "Tier-3 ran stale code after unmap/remap");
        assert!(tier3.super_blocks_invalidated >= 1);

        let (mut tier4_cpu, mut tier4_mmu) = setup(&original);
        let mut tier4 = Tier4JitEngine::with_threshold(1);
        assert_eq!(
            tier4.run_slice(&mut tier4_cpu, &mut tier4_mmu, 100).1,
            BlockExit::Svc { svc_id: 0 }
        );
        replace_code(&mut tier4_mmu);
        tier4_cpu.regs.pc = CODE;
        assert_eq!(
            tier4.run_slice(&mut tier4_cpu, &mut tier4_mmu, 100).1,
            BlockExit::Svc { svc_id: 0 }
        );
        assert_eq!(
            tier4_cpu.regs.read_x(0),
            2,
            "Tier-4 ran stale translation after unmap/remap"
        );
        assert!(tier4.blocks_invalidated >= 1);
    }

    #[test]
    fn moving_translated_code_invalidates_the_old_address() {
        let (mut cpu, mut mmu) = setup(&[0xD2800020, 0xD4000001]); // movz x0, #1; svc #0
        let mut e = Tier4JitEngine::with_threshold(1);
        assert_eq!(e.run_slice(&mut cpu, &mut mmu, 100).1, BlockExit::Svc { svc_id: 0 });

        mmu.move_range(CODE, CODE + 0x1000, 0x1000);
        cpu.regs.pc = CODE;

        assert_eq!(e.run_slice(&mut cpu, &mut mmu, 100).1, BlockExit::Fault { pc: CODE });
        assert!(e.blocks_invalidated >= 1);
    }

    #[test]
    fn a_store_drops_the_code_on_its_page_without_looking_at_the_rest() {
        let (mut cpu, mut mmu) = setup(&[]);
        let page = |n: u64| CODE + n * 0x1000;
        mmu.map_range(CODE, 200 * 0x1000, Permission::READ_WRITE_EXECUTE);
        let mut e = Tier4JitEngine::with_threshold(1);
        let mut run = |e: &mut Tier4JitEngine, mmu: &mut Memory, n: u64| {
            cpu.regs.pc = page(n);
            assert_eq!(e.run_slice(&mut cpu, mmu, 100).1, BlockExit::Svc { svc_id: 0 });
            cpu.regs.read_x(0)
        };
        for n in 0..200 {
            mmu.write_u32(page(n), 0xD280_0000 | (n as u32) << 5).unwrap(); // movz x0, #n
            mmu.write_u32(page(n) + 4, 0xD400_0001).unwrap(); // svc #0
        }
        // page 0 branches to page 1, so its region has code on both
        mmu.write_u32(page(0), 0x1400_0400).unwrap(); // b page(1)
        for n in 0..200 {
            assert_eq!(run(&mut e, &mut mmu, n), n.max(1));
        }
        let live = e.blocks.len();
        let (swept, invalidated) = (e.blocks_swept, e.blocks_invalidated);
        for i in 0..100 {
            mmu.write_u32(page(7) + 0x800, i).unwrap(); // data next to code
            assert_eq!(run(&mut e, &mut mmu, 9), 9);
        }
        assert_eq!((e.blocks.len(), e.blocks_invalidated), (live - 1, invalidated + 1));
        let swept = e.blocks_swept - swept;
        assert!(swept <= 100, "{swept} translations looked at for 100 stores");

        mmu.write_u32(page(1), 0xD280_0000 | 500 << 5).unwrap(); // movz x0, #500
        assert_eq!(run(&mut e, &mut mmu, 0), 500, "the region entered on page 0 is stale");
        assert_eq!(run(&mut e, &mut mmu, 1), 500);
    }

    /// Linked blocks must see a store into code they link to (design m4-native-linking.md, risk 2).
    #[test]
    fn store_into_linked_code_is_seen() {
        #[rustfmt::skip]
        let words = [
            0x91000400, // 00: add  x0, x0, #1     ; patched to add x0, x0, #100
            0x14000001, // 04: b    0x08           ; linked 00 -> 08
            0xF1000463, // 08: subs x3, x3, #1
            0x54FFFFA1, // 0C: b.ne 0x00           ; linked 08 -> 00
            0xB9000041, // 10: str  w1, [x2]
            0xD2800063, // 14: movz x3, #3
            0xF1000484, // 18: subs x4, x4, #1
            0x54FFFF21, // 1C: b.ne 0x00
            0xD40000E1, // 20: svc  #7
        ];
        let e = check_all_tiers(&words, |cpu| {
            cpu.regs.write_x(1, 0x9101_9000); // add x0, x0, #100
            cpu.regs.write_x(2, CODE);
            cpu.regs.write_x(3, 3);
            cpu.regs.write_x(4, 2);
        });
        assert!(e.chained_jumps > 0 && e.blocks_invalidated >= 1);
    }

    #[test]
    fn untranslated_instruction_falls_back_to_tier3() {
        #[rustfmt::skip]
        let e = check_all_tiers(&[
            0xD2800540, // movz x0, #42
            0xD53BD041, // mrs  x1, tpidr_el0      ; not translated
            0x91000421, // add  x1, x1, #1
            0xD4000001, // svc  #0
        ], |cpu| cpu.regs.tpidr_el0 = 0x77);
        assert!(e.fallback_insns >= 1);
    }

    #[test]
    fn lowering_stops_before_untranslated_instruction() {
        let (_, mmu) = setup(&[0xD2800540, 0xD53BD041, 0xD4000001]); // movz, mrs, svc
        let b = lower_block(CODE, &mmu).unwrap();
        assert_eq!((b.insns, b.start, b.end), (1, CODE, CODE + 4));
        assert!(lower_block(CODE + 4, &mmu).is_none(), "a block cannot start with MRS");
    }

    #[test]
    fn hot_threshold_delays_translation() {
        let (mut cpu, mut mmu) = setup(&[0xD2800020, 0xD4000001]);
        let mut e = Tier4JitEngine::with_threshold(3);
        for _ in 0..2 {
            cpu.regs.pc = CODE;
            e.run_slice(&mut cpu, &mut mmu, 10);
        }
        assert_eq!(e.blocks_compiled, 0);
        cpu.regs.pc = CODE;
        e.run_slice(&mut cpu, &mut mmu, 10);
        assert_eq!(e.blocks_compiled, 1);
    }

    /// Fixed-instruction single-threaded countdown loop: Tier-4 compiles blocks after
    /// `HOT_THRESHOLD` (64), runs the rest natively, and retires the exact 2,002 guest
    /// instructions across runs while producing identical state. Cross-tier / multi-threaded
    /// non-determinism notes live in `docs/LIMITS.md` ("Tier-4 instruction counts are not
    /// deterministic").
    #[test]
    fn tier4_counts_can_vary_between_runs() {
        // A tight loop: counter = 1000; loop: counter--; if counter != 0 goto loop; svc #0
        let words: &[u32] = &[
            0xD280_7D00, // movz x0, #1000
            0xD100_0400, // sub x0, x0, #1
            0xB5FF_FFE0, // cbnz x0, CODE+4  (loop back)
            0xD400_0001, // svc #0
        ];

        // Run 1 with default threshold (64)
        let (cpu1, mmu1) = setup(words);
        let mut e1 = Tier4JitEngine::new();
        let outcome1 = run_engine(|c, m, n| e1.run_slice(c, m, n), cpu1, mmu1, 100_000);

        // Run 2 with default threshold
        let (cpu2, mmu2) = setup(words);
        let mut e2 = Tier4JitEngine::new();
        let outcome2 = run_engine(|c, m, n| e2.run_slice(c, m, n), cpu2, mmu2, 100_000);

        // State and exact retired count match on this deterministic countdown loop.
        assert_eq!(outcome1, outcome2, "Tier-4 output differs between runs");
        assert_eq!(outcome1.x[0], 0);
        assert_eq!(outcome1.exit, BlockExit::Svc { svc_id: 0 });
        assert!(e1.native_insns > 0, "expected native execution after warmup");

        let total1 = e1.native_insns + e1.fallback_insns;
        let total2 = e2.native_insns + e2.fallback_insns;
        assert_eq!(total1, 2002);
        assert_eq!(total2, 2002);
        eprintln!(
            "Tier-4 count run 1: {} (native={}, fallback={})",
            total1, e1.native_insns, e1.fallback_insns
        );
        eprintln!(
            "Tier-4 count run 2: {} (native={}, fallback={})",
            total2, e2.native_insns, e2.fallback_insns
        );
    }

    #[test]
    fn tier4_single_thread_count_matches_interpreter_across_flush() {
        // Two alternating blocks: `sub; cbnz -> b` forces translation flushes when max_translations = 1
        // and regions = false, while retiring 1 + 1000*2 + 999*1 + 1 = 3001 instructions.
        let words: &[u32] = &[
            0xD280_7D00, // movz x0, #1000
            0xD100_0400, // sub x0, x0, #1
            0xB500_0040, // cbnz x0, CODE+16
            0xD400_0001, // svc #0
            0x17FF_FFFD, // b CODE+4
        ];

        let (mut cpu_i, mut mmu_i) = setup(words);
        let mut count_i = 0usize;
        let out_i = loop {
            let pc = cpu_i.regs.pc;
            match cpu_i.step(&mut mmu_i) {
                Ok(StepResult::Continue) => count_i += 1,
                Ok(StepResult::Svc(imm)) => {
                    count_i += 1;
                    break outcome(&cpu_i, &mmu_i, BlockExit::Svc { svc_id: imm });
                }
                _ => break outcome(&cpu_i, &mmu_i, BlockExit::Fault { pc }),
            }
        };
        assert_eq!(out_i.x[0], 0);
        assert_eq!(out_i.exit, BlockExit::Svc { svc_id: 0 });
        assert_eq!(count_i, 3001);

        let (cpu3, mmu3) = setup(words);
        let mut e3 = Tier3JitEngine::new();
        let mut count3 = 0usize;
        let out3 = run_engine(
            |c, m, n| {
                let r = e3.run_slice(c, m, n);
                count3 += r.0;
                r
            },
            cpu3,
            mmu3,
            100_000,
        );
        assert_eq!(out3, out_i);
        assert_eq!(count3, 3001);

        let (cpu4, mmu4) = setup(words);
        let mut e4 = Tier4JitEngine::new();
        let out4 = run_engine(|c, m, n| e4.run_slice(c, m, n), cpu4, mmu4, 100_000);
        assert_eq!(out4, out_i);
        assert_eq!(e4.native_insns + e4.fallback_insns, 3001);
        assert!(e4.native_insns > 0);

        let (cpu_f, mmu_f) = setup(words);
        let mut ef = Tier4JitEngine::with_threshold(1);
        ef.regions = false;
        ef.max_translations = 1;
        let out_f = run_engine(|c, m, n| ef.run_slice(c, m, n), cpu_f, mmu_f, 100_000);
        assert_eq!(out_f, out_i);
        assert_eq!(ef.native_insns + ef.fallback_insns, 3001);
        assert!(ef.flushes > 0, "expected max_translations=1 to trigger flushes");
    }

    #[test]
    fn tier4_deterministic_cntvct_matches_interpreter_after_native_loop() {
        // Run past HOT_THRESHOLD=64 so Tier-4 executes natively before falling back for MRS CNTVCT_EL0.
        let words: &[u32] = &[
            0xD280_0C80, // movz x0, #100
            0xD100_0400, // sub x0, x0, #1
            0xB5FF_FFE0, // cbnz x0, CODE+4
            0xD53B_E041, // mrs x1, CNTVCT_EL0
            0xD400_0001, // svc #0
        ];

        let (mut cpu_i, mmu_i) = setup(words);
        cpu_i.set_linux_counter(true);
        let out_i = run_interp(cpu_i, mmu_i, 100_000);
        assert_eq!(out_i.x[0], 0);
        assert_eq!(out_i.x[1], 202);
        assert_eq!(out_i.exit, BlockExit::Svc { svc_id: 0 });

        let (mut cpu3, mut mmu3) = setup(words);
        cpu3.set_linux_counter(true);
        let mut e3 = Tier3JitEngine::new();
        let (n3, exit3) = e3.run_slice(&mut cpu3, &mut mmu3, 100_000);
        let out3 = outcome(&cpu3, &mmu3, exit3);
        assert_eq!(n3, 203);
        assert_eq!(out3, out_i);

        let (mut cpu4, mut mmu4) = setup(words);
        cpu4.set_linux_counter(true);
        let mut e4 = Tier4JitEngine::new();
        let (n4, exit4) = e4.run_slice(&mut cpu4, &mut mmu4, 100_000);
        let out4 = outcome(&cpu4, &mmu4, exit4);
        assert_eq!(n4, 203);
        assert_eq!(out4, out_i);
        assert!(e4.native_insns > 0, "expected Tier-4 to run loop natively before MRS");
    }

    /// Small seeded generator (xorshift64*), so every failure reproduces from its seed.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    fn translatable_straight_line(inst: Instruction) -> bool {
        matches!(
            inst,
            Instruction::AddSubImm { .. }
                | Instruction::AddSubReg { .. }
                | Instruction::LogicalReg { .. }
                | Instruction::LogicalImm { .. }
                | Instruction::Bitfield { .. }
                | Instruction::Extract { .. }
                | Instruction::CondSelect { .. }
                | Instruction::CondCompare { .. }
                | Instruction::MoveWide { .. }
                | Instruction::MultiplyAddSub { .. }
                | Instruction::Divide { .. }
                | Instruction::ShiftReg { .. }
                | Instruction::Adr { .. }
                | Instruction::LoadStoreImm { .. }
                | Instruction::LoadStoreReg { .. }
                | Instruction::LoadStorePair { .. }
                | Instruction::AtomicRmw { .. }
                | Instruction::LoadStoreExclusive {
                    is_exclusive: false,
                    ..
                }
                | Instruction::FpMovGen { .. }
                | Instruction::FpLoadStoreImm { .. }
                | Instruction::SimdLoadStoreQ { .. }
                | Instruction::SimdLoadStore { .. }
                | Instruction::SimdLoadStoreReg { .. }
                | Instruction::SimdLoadStorePair { .. }
                | Instruction::FpData2 { .. }
                | Instruction::FpCompare { .. }
                | Instruction::SimdModImm { .. }
                | Instruction::SimdDupGeneral { .. }
                | Instruction::SimdMovToGeneral { .. }
                | Instruction::SimdThreeSame { .. }
                | Instruction::SimdTwoMisc { .. }
                | Instruction::SimdExt { .. }
                | Instruction::SimdFpByElement { .. }
                | Instruction::SimdVec2D {
                    op: FpOp2::Fadd | FpOp2::Fsub | FpOp2::Fmul | FpOp2::Fdiv,
                    ..
                }
                | Instruction::SimdVec4S {
                    op: FpOp2::Fadd | FpOp2::Fsub | FpOp2::Fmul | FpOp2::Fdiv,
                    ..
                }
                | Instruction::SimdFpThreeSame {
                    op: SimdFpOp3::Fadd
                        | SimdFpOp3::Fsub
                        | SimdFpOp3::Fmul
                        | SimdFpOp3::Fdiv
                        | SimdFpOp3::Fmla
                        | SimdFpOp3::Fmls,
                    ..
                }
        )
    }

    #[test]
    fn sha3_fallback_between_native_blocks() {
        let e = check_all_tiers(
            &[
                0xd2800020, // mov x0, #1 (native prefix)
                0xce000e10, // Issue #414 EOR3
                0xce220c24, // bcax v4.16b, v1.16b, v2.16b, v3.16b
                0xce628c25, // rax1 v5.2d, v1.2d, v2.2d
                0xce82fc26, // xar v6.2d, v1.2d, v2.2d, #63
                0x91000400, // add x0, x0, #1
                0xd4000001,
            ],
            |cpu| {
                for (i, v) in cpu.regs.v.iter_mut().enumerate() {
                    *v = 0x8001020304050607fedcba9876543210u128.rotate_left(i as u32);
                }
            },
        );
        assert!(e.fallback_insns >= 4);
    }

    /// FJCVTZS, vector fixed-point converts, and scalar-SIMD fixed-point converts are interpreter-only (#469):
    /// Tier-4 falls back for them and the results, NZCV and FPSR must equal the interpreter's.
    #[test]
    fn fjcvtzs_and_vector_fixed_converts_fall_back_in_all_tiers() {
        let e = check_all_tiers(
            &[
                0xd2800020, // mov x0, #1 (native prefix)
                0x4f39e402, // scvtf v2.4s, v0.4s, #7
                0x6f6ce403, // ucvtf v3.2d, v0.2d, #20
                0x4f39fc04, // fcvtzs v4.4s, v0.4s, #7
                0x6f6cfc05, // fcvtzu v5.2d, v0.2d, #20
                0x5f39e406, // scvtf s6, s0, #7
                0x7f6ce407, // ucvtf d7, d0, #20
                0x5f39fc08, // fcvtzs s8, s0, #7
                0x7f6cfc09, // fcvtzu d9, d0, #20
                0x1e7e0008, // fjcvtzs w8, d0
                0x91000400, // add x0, x0, #1 (native suffix)
                0xd4000001,
            ],
            |cpu| {
                cpu.regs.v[0] = 0x4b80_0001_c020_0000_41f7_ffff_fff0_0000u128;
            },
        );
        assert!(e.fallback_insns >= 9);
    }

    #[test]
    fn scalar_fp16_edge_forms_fall_back_in_all_tiers() {
        let e = check_all_tiers(
            &[
                0xd2800020, // mov x0, #1
                0x5ef9d820, // frecpe h0, h1
                0x7ef9d840, // frsqrte h0, h2
                0x5e423c60, // frecps h0, h3, h2
                0x5ec23c80, // frsqrts h0, h4, h2
                0x7ec214a0, // fabd h0, h5, h2
                0x5ef8d8c0, // fcmeq h0, h6, #0.0
                0x91000400, // add x0, x0, #1
                0xd4000001, // svc #1
            ],
            |cpu| {
                cpu.regs.v[1] = 0x3c00;
                cpu.regs.v[2] = 0x3c00;
                cpu.regs.v[3] = 0x4000;
                cpu.regs.v[4] = 0x3c00;
                cpu.regs.v[5] = 0x4000;
            },
        );
        assert!(e.fallback_insns >= 6);
    }

    /// FEAT_LSE `LD<op>`/`ST<op>`/`SWP`/`CAS`/`CASP` (B/H/W/X, hit and miss, Rt = ZR). Each row is a digest of memory and
    /// x2..x5 after one instruction, from the same operations run natively on Apple M3. They were silently decoded as
    /// plain loads/stores before; Tier-3 and Tier-4 hand them to the interpreter, so all three engines must agree.
    #[test]
    fn lse_atomics_match_apple_m3_on_all_tiers() {
        #[rustfmt::skip]
        let insns: [(u32, u32); 60] = [
        (0x38220004, 0), (0x78a20004, 0), (0xb8620004, 0), (0xf8e20004, 0),
        (0x38a21004, 0), (0x78621004, 0), (0xb8e21004, 0), (0xf8221004, 0),
        (0x38622004, 0), (0x78e22004, 0), (0xb8222004, 0), (0xf8a22004, 0),
        (0x38e23004, 0), (0x78223004, 0), (0xb8a23004, 0), (0xf8623004, 0),
        (0x38224004, 0), (0x78a24004, 0), (0xb8624004, 0), (0xf8e24004, 0),
        (0x38a25004, 0), (0x78625004, 0), (0xb8e25004, 0), (0xf8225004, 0),
        (0x38626004, 0), (0x78e26004, 0), (0xb8226004, 0), (0xf8a26004, 0),
        (0x38e27004, 0), (0x78227004, 0), (0xb8a27004, 0), (0xf8627004, 0),
        (0x38228004, 0), (0x78a28004, 0), (0xb8628004, 0), (0xf8e28004, 0),
        (0x3822001f, 0), (0x7822001f, 0), (0xb822001f, 0), (0xf822001f, 0),
        (0x3822301f, 0), (0x7822301f, 0), (0xb822301f, 0), (0xf822301f, 0),
        (0x3822501f, 0), (0x7822501f, 0), (0xb822501f, 0), (0xf822501f, 0),
        (0x3822601f, 0), (0x7822601f, 0), (0xb822601f, 0), (0xf822601f, 0),
        (0x08e2fc04, 1), (0x48e2fc04, 2), (0x88e27c04, 4), (0xc8e27c04, 8),
        (0x0862fc04, 12), (0x48227c04, 16), (0xf8e2001f, 0), (0x3822801f, 0),
        ];
        #[rustfmt::skip]
        let digests: [u64; 120] = [
        0x5f0f74ee84e031d1, 0xf92e2e43af2380fd, 0xdbf570aca545ca90,
        0xec43470caadf7b6c, 0x6a33a68453477000, 0x640d31b37c4a9a02,
        0xa753a3224e3e06e0, 0xeae6208db112513e, 0xcd45c79bd7d8de12,
        0x3c357f8c4e3fa27d, 0x62f958972a267412, 0x2f4a985549fb9cec,
        0xd0a385ddc803c4f2, 0x04dad7f6ba3b8182, 0x3930dd39f7a44e32,
        0x4cd953718bb5ba3e, 0x92db8946c25ea471, 0xf92e2e43af2380fd,
        0x575c83ecdfaa0370, 0xec43470caadf7b6c, 0x53f82505b09fdbfe,
        0x640d31b37c4a9a02, 0xf58a0a10ae77b6ca, 0xeae6208db112513e,
        0xe330562f5b8e9d01, 0xf92e2e43af2380fd, 0x41d8fbe965696480,
        0xec43470caadf7b6c, 0x84b4b967562a5bbe, 0x640d31b37c4a9a02,
        0x7803ec9d9cd0086a, 0xeae6208db112513e, 0xe330562f5b8e9d01,
        0x3c357f8c4e3fa27d, 0xab52886a64657502, 0x2f4a985549fb9cec,
        0xc1ac0668cb21e6b2, 0x04dad7f6ba3b8182, 0xc19691f5a86063ea,
        0x4cd953718bb5ba3e, 0x4bc306da7960b7a2, 0x2a8f89798ca239b6,
        0x41d8fbe965696480, 0xfd70108d8249e806, 0x84b4b967562a5bbe,
        0x3e5046dfcb444a26, 0x0569cf3786159eb2, 0x6103b7ccb22914a6,
        0xe330562f5b8e9d01, 0x2a8f89798ca239b6, 0x41d8fbe965696480,
        0x2f4a985549fb9cec, 0x84b4b967562a5bbe, 0x04dad7f6ba3b8182,
        0x0569cf3786159eb2, 0x6103b7ccb22914a6, 0x4bc306da7960b7a2,
        0x3c357f8c4e3fa27d, 0xab52886a64657502, 0xfd70108d8249e806,
        0xc1ac0668cb21e6b2, 0x3e5046dfcb444a26, 0xc19691f5a86063ea,
        0x4cd953718bb5ba3e, 0xe330562f5b8e9d01, 0x2a8f89798ca239b6,
        0x41d8fbe965696480, 0xfd70108d8249e806, 0x84b4b967562a5bbe,
        0x3e5046dfcb444a26, 0xc19691f5a86063ea, 0x6103b7ccb22914a6,
        0x8de83a03fb6b6629, 0xf5599b66649c88c6, 0x5d5635166a8ae7d8,
        0xf5599b66649c88c6, 0x5d5635166a8ae7d8, 0xf5599b66649c88c6,
        0xfe94667ac9852658, 0x10f00e982a9f5f46, 0x6e6017ca85dadb39,
        0xf5599b66649c88c6, 0xb3ace1ba05e83ae8, 0xf5599b66649c88c6,
        0xf3b81224573f7b36, 0xf5599b66649c88c6, 0x4dff70272a645922,
        0x10f00e982a9f5f46, 0x1784baad3eb9222a, 0x22b3708ed13571ad,
        0xb3ace1ba05e83ae8, 0xec85c5dc1a2a1fa0, 0xf3b81224573f7b36,
        0x6317923f3414364a, 0x1784baad3eb9222a, 0xa07360bdf1379c4e,
        0x6e6017ca85dadb39, 0x22b3708ed13571ad, 0xb3ace1ba05e83ae8,
        0x72e3417c0542c846, 0xf3b81224573f7b36, 0x72e3417c0542c846,
        0x1784baad3eb9222a, 0xa07360bdf1379c4e, 0x9271b514b96c25a2,
        0x98664ffaba80c0dd, 0x660db0f5e755f202, 0x833e19c465da0082,
        0x2b46536a4ed2e4b2, 0x6488d14c91c8ec2e, 0x4b042e1bb9261492,
        0x8755bfea0e165716, 0xdfd50597b5a48cdb, 0xd1211fb0845eda31,
        0xa544fa21448837e3, 0x781d419a9cbb03d1, 0xfe94667ac9852658,
        0x10f00e982a9f5f46, 0x6e6017ca85dadb39, 0x22b3708ed13571ad,
        ];
        let sets = [
            (
                0x8070_6050_4030_2010u64,
                0x7fff_ffff_ffff_ff7fu64,
                0xa5a5_a5a5_a5a5_a5a5u64,
            ),
            (0x7f7f_7f7f_7f7f_7f7f, 0x8000_0000_0000_0080, 0x0123_4567_89ab_cdef),
        ];
        for (i, &(word, k)) in insns.iter().enumerate() {
            for (si, &(m0, a, b)) in sets.iter().enumerate() {
                let m1 = m0 ^ 0x1111_1111_1111_1111;
                let hit = si == 1;
                let mask = if k == 8 {
                    u64::MAX
                } else {
                    (1u64 << (8 * (k % 12).min(4))) - 1
                };
                let (x2, x3) = match k {
                    0 => (a, m1 ^ 1),
                    12 => (
                        if hit { m0 } else { m0 ^ 1 } & 0xffff_ffff,
                        if hit { m0 >> 32 } else { (m0 >> 32) ^ 1 } & 0xffff_ffff,
                    ),
                    16 => (if hit { m0 } else { m0 ^ 1 }, if hit { m1 } else { m1 ^ 1 }),
                    _ => (if hit { m0 } else { m0 ^ 1 } & mask, m1 ^ 1),
                };
                let (mut cpu, mut mmu) = setup(&[0xd280_0021, word, 0xd400_0001]);
                mmu.write_u64(DATA, m0).unwrap();
                mmu.write_u64(DATA + 8, m1).unwrap();
                for (r, v) in [(0, DATA), (2, x2), (3, x3), (4, b), (5, b ^ 0xffff)] {
                    cpu.regs.x[r] = v;
                }
                let (c, m) = clone(&cpu, &mmu);
                let reference = run_interp(c, m, 100);
                assert!(
                    matches!(reference.exit, BlockExit::Svc { .. }),
                    "row {i}.{si}: {:?}",
                    reference.exit
                );
                let mut h = 0xcbf2_9ce4_8422_2325u64;
                let mem = [
                    u64::from_le_bytes(reference.data[..8].try_into().unwrap()),
                    u64::from_le_bytes(reference.data[8..16].try_into().unwrap()),
                ];
                for v in [
                    mem[0],
                    mem[1],
                    reference.x[2],
                    reference.x[3],
                    reference.x[4],
                    reference.x[5],
                ] {
                    for byte in v.to_le_bytes() {
                        h = (h ^ byte as u64).wrapping_mul(0x100_0000_01b3);
                    }
                }
                assert_eq!(
                    h,
                    digests[2 * i + si],
                    "row {i}.{si} word {word:#010x} differs from Apple M3"
                );
                let (c, m) = clone(&cpu, &mmu);
                assert_eq!(run_tier3(c, m, 100), reference, "row {i}.{si}: Tier-3 differs");
                let (c, m) = clone(&cpu, &mmu);
                let (t4, engine) = run_tier4(c, m, 100);
                assert_eq!(t4, reference, "row {i}.{si}: Tier-4 differs");
                // `LD<op>`, `ST<op>` and `SWP` are lowered; `CAS` and `CASP` (`k != 0`) still run on Tier-3.
                if k == 0 {
                    assert_eq!(engine.fallback_insns, 0, "row {i}.{si}");
                }
            }
        }
    }

    #[test]
    fn fp_and_simd_ops_match_all_tiers() {
        #[rustfmt::skip]
        let e = check_all_tiers(&[
            0x1E622820, // fadd d0, d1, d2
            0x1E222020, // fsub s0, s1, s2
            0x1E620820, // fmul d0, d1, d2
            0x1E621820, // fdiv d0, d1, d2
            0x1E622020, // fcmp d1, d2
            0x9E670020, // fmov x0, d1
            0x9E660001, // fmov d1, x0
            0x4F000403, // movi v3.16b, #0x20
            0x4E081CE4, // dup  v4.16b, w7
            0x4EA31C85, // and  v5.16b, v4.16b, v3.16b
            0x4E2058A6, // not  v6.16b, v5.16b
            0x4E083C87, // umov w7, v4.b[0]
            0xD40000E1, // svc  #7
        ], |cpu| {
            cpu.regs.write_d(1, 12.5);
            cpu.regs.write_d(2, 2.5);
            cpu.regs.write_s(1, 10.0);
            cpu.regs.write_s(2, 4.0);
            cpu.regs.write_x(7, 0x55);
        });
        assert!(e.blocks_compiled >= 1);
    }

    /// Random straight-line blocks of translatable instructions: Tier-3 and Tier-4 must match the
    /// interpreter bit for bit (registers, SP, PC, NZCV, exit, data page).
    #[test]
    fn random_blocks_match_interpreter_and_tier3() {
        let mut rng = Rng(0x0BAD_5EED_1234_5678);
        // Opcode classes the decoder translates: data processing (imm and reg), loads/stores, FP and SIMD.
        let classes: [(u32, u32); 6] = [
            (0x1000_0000, 0x1C00_0000), // data processing, immediate
            (0x0A00_0000, 0x0E00_0000), // data processing, register
            (0x0800_0000, 0x0A00_0000), // loads and stores
            (0x1A00_0000, 0x1E00_0000), // data processing, register (cont.)
            (0x1E00_0000, 0x1E00_0000), // scalar FP and data processing
            (0x0E00_0000, 0x1E00_0000), // AdvSIMD vector instructions
        ];
        let mut cases = 0;
        let (mut native, mut faults, mut kinds) = (0u64, 0u32, HashSet::new());
        while cases < 10_000 {
            let len = 1 + (rng.next() % 12) as usize;
            let mut words = Vec::with_capacity(len + 1);
            while words.len() < len {
                let (val, mask) = classes[(rng.next() as usize) % classes.len()];
                let raw = ((rng.next() as u32) & !mask) | val;
                if translatable_straight_line(decode(raw)) {
                    words.push(raw);
                }
            }
            words.push(0xD4000001); // svc #0
            let (mut cpu, mmu) = setup(&words);
            for r in 0..31u8 {
                let v = match rng.next() % 6 {
                    0 => rng.next(),
                    1 => rng.next() % 64,
                    2 => DATA + 0xFF8 + (rng.next() % 16), // near page boundary
                    3 => DATA + 0x1000 + (rng.next() % 0x100), // unmapped page
                    _ => (DATA + (rng.next() % 0x800)) & !7,
                };
                cpu.regs.write_x(r, v);
            }
            for v in 0..32u8 {
                let lo = rng.next() as u128;
                let hi = (rng.next() as u128) << 64;
                cpu.regs.write_q(v, lo | hi);
            }
            cpu.regs.pstate.set_bits((rng.next() as u32) & 0xF000_0000);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 1_000);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, case {cases}: {words:08X?}");
            let (t4, e) = run_tier4(cpu, mmu, 1_000);
            assert_eq!(
                t4,
                reference,
                "case {cases}: {words:08X?}; decoded: {:?}; x diff: {:?}; v diff: {:?}; pc/nzcv/exit: {:?} vs {:?}",
                words.iter().map(|&w| decode(w)).collect::<Vec<_>>(),
                t4.x.iter()
                    .zip(reference.x.iter())
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .collect::<Vec<_>>(),
                t4.v.iter()
                    .zip(reference.v.iter())
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .collect::<Vec<_>>(),
                (t4.pc, t4.nzcv, &t4.exit),
                (reference.pc, reference.nzcv, &reference.exit)
            );
            native += e.native_insns;
            faults += matches!(reference.exit, BlockExit::Fault { .. }) as u32;
            for w in &words {
                kinds.insert(std::mem::discriminant(&decode(*w)));
            }
            cases += 1;
        }
        eprintln!(
            "random: {native} native insns, {faults}/10000 faulted, {} instruction kinds",
            kinds.len()
        );
        assert!(native > 25_000 && faults < 7_500 && kinds.len() >= 14);
    }

    /// The differential fuzzer with block linking exercised: two random straight-line bodies
    /// joined by `b +4` inside a 3-round loop on X28, so later rounds run linked blocks.
    #[test]
    fn random_linked_loops_match_interpreter_and_tier3() {
        let mut rng = Rng(0x00C0_FFEE_0000_0042);
        let classes: [(u32, u32); 5] = [
            (0x1000_0000, 0x1C00_0000),
            (0x0A00_0000, 0x0E00_0000),
            (0x0800_0000, 0x0A00_0000),
            (0x1A00_0000, 0x1E00_0000),
            (0x1E00_0000, 0x1E00_0000),
        ];
        // Keep X28 (the loop counter) and X30 (the return address) out of every register field.
        let uses_x28 = |raw: u32| [0, 5, 10, 16].iter().any(|&sh| matches!((raw >> sh) & 0x1F, 28 | 30));
        let body = |rng: &mut Rng| {
            let len = 1 + (rng.next() % 8) as usize;
            let mut words = Vec::with_capacity(len);
            while words.len() < len {
                let (val, mask) = classes[(rng.next() as usize) % classes.len()];
                let raw = ((rng.next() as u32) & !mask) | val;
                if !uses_x28(raw) && translatable_straight_line(decode(raw)) {
                    words.push(raw);
                }
            }
            words
        };
        let (mut linked, mut faults) = (0u64, 0u32);
        for case in 0..3_000 {
            let mut words = body(&mut rng);
            let second = body(&mut rng);
            if case % 2 == 0 {
                words.push(0x1400_0001); // b +4
                words.extend(&second);
            } else {
                // The second body becomes a function after the SVC: BL to it, RET back (links
                // through the run-time lookup).
                let func = words.len() + 4;
                words.push(0x9400_0000 | (func - words.len()) as u32); // bl func
            }
            words.push(0xF100_079C); // subs x28, x28, #1
            let back = -(words.len() as i32) as u32 & 0x7FFFF;
            words.push(0x5400_0001 | back << 5); // b.ne start
            words.push(0xD400_0001); // svc #0
            if case % 2 == 1 {
                words.extend(&second);
                words.push(0xD65F_03C0); // ret
            }
            let (mut cpu, mmu) = setup(&words);
            for r in 0..31u8 {
                let v = match rng.next() % 5 {
                    0 => rng.next(),
                    1 => rng.next() % 64,
                    2 => DATA + 0xFF8 + (rng.next() % 16),
                    _ => (DATA + (rng.next() % 0x800)) & !7,
                };
                cpu.regs.write_x(r, v);
            }
            cpu.regs.write_x(28, 3);
            cpu.regs.pstate.set_bits((rng.next() as u32) & 0xF000_0000);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 1_000);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, case {case}: {words:08X?}");
            let (t4, e) = run_tier4(cpu, mmu, 1_000);
            assert_eq!(t4, reference, "case {case}: {words:08X?}");
            linked += e.chained_jumps;
            faults += matches!(reference.exit, BlockExit::Fault { .. }) as u32;
        }
        eprintln!("random linked loops: {linked} links taken, {faults}/3000 faulted");
        assert!(linked > 3_000, "linking was not exercised ({linked} links)");
    }

    /// Calls and returns: `BL` (direct link), `BLR` (run-time lookup) and `RET` (run-time lookup),
    /// matching the interpreter, plus a store that patches the called function between rounds.
    #[test]
    fn calls_and_returns_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0xD2800061, // 00: movz x1, #3
            0x10000145, // 04: adr  x5, 0x2C (func)
            0x9400000A, // 08: bl   0x30 (func + 4, skips the first add)
            0xD63F00A0, // 0C: blr  x5
            0xF1000421, // 10: subs x1, x1, #1
            0x54FFFFA1, // 14: b.ne 0x08
            0xB90000C7, // 18: str  w7, [x6]       ; patch func: add x2, x2, #1 -> #100
            0xF1000508, // 1C: subs x8, x8, #1
            0x54FFFF01, // 20: b.ne 0x00
            0xAA0203E0, // 24: mov  x0, x2
            0xD40000E1, // 28: svc  #7
            0x91000442, // 2C: func: add x2, x2, #1
            0x91000463, // 30:       add x3, x3, #1
            0xD65F03C0, // 34:       ret
        ];
        let e = check_all_tiers(&words, |cpu| {
            cpu.regs.write_x(6, CODE + 0x2C);
            cpu.regs.write_x(7, 0x9101_9042); // add x2, x2, #100
            cpu.regs.write_x(8, 2);
        });
        assert!(e.chained_jumps > 0 && e.blocks_invalidated >= 1);
    }

    /// Call-heavy throughput: indirect links off vs on, median of 5, checked against the
    /// interpreter. The loop body is a BL and a BLR to a two-instruction function.
    #[test]
    fn stage20_call_benchmark() {
        fn median(mut v: Vec<f64>) -> f64 {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        }
        #[rustfmt::skip]
        let words = [
            0xD2A00101, // 00: movz x1, #8, lsl 16  (524,288 rounds)
            0x100000E5, // 04: adr  x5, 0x20 (func)
            0x94000006, // 08: bl   0x20
            0xD63F00A0, // 0C: blr  x5
            0xF1000421, // 10: subs x1, x1, #1
            0x54FFFFA1, // 14: b.ne 0x08
            0xD2815540, // 18: movz x0, #0xAAA
            0xD40000E1, // 1C: svc  #7
            0x91000442, // 20: func: add x2, x2, #1
            0xD65F03C0, // 24:       ret
        ];
        const LIMIT: usize = 100_000_000;
        let (cpu, mmu) = setup(&words);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, LIMIT);
        assert_eq!(reference.exit, BlockExit::Svc { svc_id: 7 });
        // (indirect links, regions): old main, #68, regions with return sites.
        let mut results = [Vec::new(), Vec::new(), Vec::new()];
        for _ in 0..5 {
            for ((indirect, regions), warm) in [(false, false), (true, false), (true, true)]
                .into_iter()
                .zip(results.iter_mut())
            {
                let (c, m) = clone(&cpu, &mmu);
                let mut e = Tier4JitEngine::with_threshold(1);
                e.indirect_links = indirect;
                e.regions = regions;
                let cold = run_engine(|c, m, n| e.run_slice(c, m, n), c, m, LIMIT);
                assert_eq!(cold, reference, "cold differs (indirect links {indirect})");
                // Warm: same engine and translations, fresh guest state (the guest stores nothing).
                let (c, m) = clone(&cpu, &mmu);
                let t = std::time::Instant::now();
                let mut total = 0usize;
                let out = run_engine(
                    |c, m, n| {
                        let r = e.run_slice(c, m, n);
                        total += r.0;
                        r
                    },
                    c,
                    m,
                    LIMIT,
                );
                warm.push(total as f64 / t.elapsed().as_secs_f64() / 1_000_000.0);
                assert_eq!(out, reference, "warm differs (indirect links {indirect})");
                assert_eq!(e.fallback_insns, 0);
            }
        }
        let [off, on, region] = results;
        eprintln!(
            "[Call Benchmark] median of 5, warm: Tier-4 indirect links off: {:.2} MIPS | on: {:.2} MIPS | on + regions: {:.2} MIPS",
            median(off),
            median(on),
            median(region)
        );
    }

    /// A loop whose body branches (TBZ, two arms joining) spans four blocks; regions compile them
    /// into one function. Regions off vs on, median of 5, checked against the interpreter.
    #[test]
    fn stage20_branchy_loop_benchmark() {
        fn median(mut v: Vec<f64>) -> f64 {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        }
        #[rustfmt::skip]
        let words = [
            0xD2A00201, // 00: movz x1, #16, lsl 16  (1,048,576 rounds)
            0xD2800002, // 04: movz x2, #0
            0x36000061, // 08: loop: tbz x1, #0, 0x14
            0x91000C42, // 0C:   add  x2, x2, #3
            0x14000002, // 10:   b    0x18
            0x91001442, // 14:   add  x2, x2, #5   (even)
            0xF1000421, // 18:   subs x1, x1, #1
            0x54FFFF81, // 1C:   b.ne 0x08
            0xD2815540, // 20: movz x0, #0xAAA
            0xD40000E1, // 24: svc  #7
        ];
        const LIMIT: usize = 100_000_000;
        let (cpu, mmu) = setup(&words);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, LIMIT);
        assert_eq!(reference.exit, BlockExit::Svc { svc_id: 7 });
        let mut results = [Vec::new(), Vec::new()];
        for _ in 0..5 {
            for (regions, warm) in [false, true].into_iter().zip(results.iter_mut()) {
                let (c, m) = clone(&cpu, &mmu);
                let mut e = Tier4JitEngine::with_threshold(1);
                e.regions = regions;
                assert_eq!(
                    run_engine(|c, m, n| e.run_slice(c, m, n), c, m, LIMIT),
                    reference,
                    "cold differs (regions {regions})"
                );
                let (c, m) = clone(&cpu, &mmu);
                let t = std::time::Instant::now();
                let mut total = 0usize;
                let out = run_engine(
                    |c, m, n| {
                        let r = e.run_slice(c, m, n);
                        total += r.0;
                        r
                    },
                    c,
                    m,
                    LIMIT,
                );
                warm.push(total as f64 / t.elapsed().as_secs_f64() / 1_000_000.0);
                assert_eq!(out, reference, "warm differs (regions {regions})");
                assert_eq!(e.fallback_insns, 0);
            }
        }
        let [off, on] = results;
        eprintln!(
            "[Branchy Loop Benchmark] median of 5, warm: Tier-4 regions off: {:.2} MIPS | on: {:.2} MIPS",
            median(off),
            median(on)
        );
    }

    #[test]
    fn fp_data1_and_fcsel_match_interpreter_with_zero_fallback() {
        // fmov d2, d0; fabs d3, d0; fneg d4, d0; fmov s5, s1; fabs s6, s1; fneg s7, s1;
        // fcmp d0, #0.0; fcsel d8, d2, d3, lt; fcsel s9, s6, s7, eq; svc #0
        let words = [
            0x1e60_4002u32, // fmov d2, d0
            0x1e60_c003,    // fabs d3, d0
            0x1e61_4004,    // fneg d4, d0
            0x1e20_4025,    // fmov s5, s1
            0x1e20_c026,    // fabs s6, s1
            0x1e21_4027,    // fneg s7, s1
            0x1e60_2008,    // fcmp d0, #0.0
            0x1e63_bc48,    // fcsel d8, d2, d3, lt
            0x1e27_0cc9,    // fcsel s9, s6, s7, eq
            0xd400_0001,    // svc #0
        ];
        for (d0_bits, s1_bits) in [
            ((-3.5f64).to_bits(), (-1.25f32).to_bits() as u64 | 0xdead_beef_0000_0000),
            (0.0f64.to_bits(), 2.5f32.to_bits() as u64 | 0x1234_5678_0000_0000),
            ((-0.0f64).to_bits(), (-0.0f32).to_bits() as u64),
        ] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.v[0] = (0xaaaa_bbbb_cccc_ddddu128 << 64) | d0_bits as u128;
            cpu.regs.v[1] = (0x1111_2222_3333_4444u128 << 64) | s1_bits as u128;
            for r in 2..=9 {
                cpu.regs.v[r] = u128::MAX;
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100);
            let mut e = Tier4JitEngine::with_threshold(1);
            let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
            assert_eq!(out, reference, "d0={d0_bits:#x} s1={s1_bits:#x}");
            assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
        }
    }

    #[test]
    fn fp_int_conv_matches_interpreter_with_zero_fallback() {
        // scvtf d0, x0; ucvtf d1, x1; scvtf s2, w0; ucvtf s3, w1;
        // fcvtzs x2, d4; fcvtzu x3, d4; fcvtzs w4, s5; fcvtzu w5, s5; svc #0
        let words = [
            0x9e62_0000u32, // scvtf d0, x0
            0x9e63_0021,    // ucvtf d1, x1
            0x1e22_0002,    // scvtf s2, w0
            0x1e23_0023,    // ucvtf s3, w1
            0x9e78_0082,    // fcvtzs x2, d4
            0x9e79_0083,    // fcvtzu x3, d4
            0x1e38_00a4,    // fcvtzs w4, s5
            0x1e39_00a5,    // fcvtzu w5, s5
            0xd400_0001,    // svc #0
        ];
        for (x0, x1, d4, s5) in [
            ((-42i64) as u64, u64::MAX, -123.75f64, 99.9f32),
            (i64::MIN as u64, 0, f64::NAN, f32::INFINITY),
            (i64::MAX as u64, 1 << 40, -1e30, -1e20f32),
        ] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.x[0] = x0;
            cpu.regs.x[1] = x1;
            cpu.regs.v[4] = d4.to_bits() as u128;
            cpu.regs.v[5] = s5.to_bits() as u128;
            for r in 0..=3 {
                cpu.regs.v[r] = u128::MAX;
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100);
            let mut e = Tier4JitEngine::with_threshold(1);
            let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
            assert_eq!(out, reference, "x0={x0:#x} x1={x1:#x} d4={d4} s5={s5}");
            assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
        }
    }

    #[test]
    fn fp_sqrt_and_fcvt_match_interpreter_with_zero_fallback() {
        // fsqrt d2, d0; fsqrt s3, s1; fcvt s4, d0; fcvt d5, s1; svc #0
        let words = [
            0x1e61_c002u32, // fsqrt d2, d0
            0x1e21_c023,    // fsqrt s3, s1
            0x1e62_4004,    // fcvt s4, d0
            0x1e22_c025,    // fcvt d5, s1
            0xd400_0001,    // svc #0
        ];
        for (d0, s1) in [(2.0f64, 9.0f32), (-0.0f64, -4.0f32), (f64::INFINITY, 1.2345679f32)] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.v[0] = (0xaaaa_bbbb_cccc_ddddu128 << 64) | d0.to_bits() as u128;
            cpu.regs.v[1] = (0x1111_2222_3333_4444u128 << 64) | s1.to_bits() as u128;
            for r in 2..=5 {
                cpu.regs.v[r] = u128::MAX;
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100);
            let mut e = Tier4JitEngine::with_threshold(1);
            let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
            assert_eq!(out, reference, "d0={d0} s1={s1}");
            assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
        }
    }

    #[test]
    fn fp_fma_matches_interpreter_with_zero_fallback() {
        // fmadd d3, d0, d1, d2; fmsub d4, d0, d1, d2; fnmadd d5, d0, d1, d2; fnmsub d6, d0, d1, d2;
        // fmadd s7, s0, s1, s2; svc #0
        let words = [
            0x1f41_0803u32, // fmadd d3, d0, d1, d2
            0x1f41_8804,    // fmsub d4, d0, d1, d2
            0x1f61_0805,    // fnmadd d5, d0, d1, d2
            0x1f61_8806,    // fnmsub d6, d0, d1, d2
            0x1f01_0807,    // fmadd s7, s0, s1, s2
            0xd400_0001,    // svc #0
        ];
        for (d0, d1, d2) in [(1.5f64, -2.25f64, 0.375f64), (1e16, 1.0, -1e16), (-0.0, 0.0, -0.0)] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.v[0] = d0.to_bits() as u128;
            cpu.regs.v[1] = d1.to_bits() as u128;
            cpu.regs.v[2] = d2.to_bits() as u128;
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100);
            let mut e = Tier4JitEngine::with_threshold(1);
            let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
            assert_eq!(out, reference, "d0={d0} d1={d1} d2={d2}");
            assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
        }
    }

    /// Zeros, infinities and NaNs in every operand position of FMADD, FMSUB, FNMADD and FNMSUB. `FPMulAdd` gives the
    /// default NaN for inf * 0 even when the addend is a quiet NaN; x86-64 native code returned the addend.
    #[test]
    fn fp_fma_special_operands_match_interpreter() {
        // fmadd s3, fmsub s4, fnmadd s5, fnmsub s6 (all: s0, s1, s2); bit 22 selects the D forms
        let forms = [0x1f01_0803u32, 0x1f01_8804, 0x1f21_0805, 0x1f21_8806];
        // +0, -0, +inf, -inf, 1.0, two quiet NaNs, two signalling NaNs
        let singles: [u64; 9] = [
            0,
            0x8000_0000,
            0x7f80_0000,
            0xff80_0000,
            0x3f80_0000,
            0x7fc0_beef,
            0xffd2_3456,
            0x7f80_0001,
            0xffa0_0002,
        ];
        let doubles: [u64; 9] = [
            0,
            0x8000_0000_0000_0000,
            0x7ff0_0000_0000_0000,
            0xfff0_0000_0000_0000,
            0x3ff0_0000_0000_0000,
            0x7ff8_0000_dead_beef,
            0xfffa_0000_0002_3456,
            0x7ff0_0000_0000_0001,
            0xfff4_0000_0000_0002,
        ];
        for (double, values, dn) in [
            (false, singles, 0x7fc0_0000u128),
            (true, doubles, 0x7ff8_0000_0000_0000),
        ] {
            let mut words: Vec<u32> = forms.iter().map(|w| w | (u32::from(double) << 22)).collect();
            words.push(0xd400_0001); // svc #0
            let (cpu, mmu) = setup(&words);
            let mut e = Tier4JitEngine::with_threshold(1);
            // values[0..2] are the zeros, values[2..4] the infinities, values[5..7] the quiet NaNs
            let zero_times_inf = |i: usize, j: usize| (i < 2 && (2..4).contains(&j)) || (j < 2 && (2..4).contains(&i));
            for (i, n) in values.into_iter().enumerate() {
                for (j, m) in values.into_iter().enumerate() {
                    for (k, a) in values.into_iter().enumerate() {
                        let case = format!("double={double} n={n:#x} m={m:#x} a={a:#x}");
                        let run = || {
                            let (mut c, mm) = clone(&cpu, &mmu);
                            c.regs.v[0] = n as u128;
                            c.regs.v[1] = m as u128;
                            c.regs.v[2] = a as u128;
                            (c, mm)
                        };
                        let (c, mm) = run();
                        let reference = run_interp(c, mm, 10);
                        if zero_times_inf(i, j) && (5..7).contains(&k) {
                            assert_eq!(reference.v[3..7], [dn; 4], "interpreter: {case}");
                        }
                        let (c, mm) = run();
                        let out = run_engine(|c, m, n| e.run_slice(c, m, n), c, mm, 10);
                        assert_eq!(out, reference, "Tier-4: {case}");
                    }
                }
            }
            assert!(e.native_insns > 0, "the fused multiply-adds must run natively");
            assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
        }
    }

    #[test]
    fn simd_three_same_bitselect_and_arith_match_interpreter() {
        let words = [
            0x6e61_1c03u32, // bsl v3.16b, v0.16b, v1.16b
            0x6ea1_1c04,    // bit v4.16b, v0.16b, v1.16b
            0x6ee1_1c05,    // bif v5.16b, v0.16b, v1.16b
            0x4ee1_8406,    // add v6.2d, v0.2d, v1.2d
            0x4ea1_8407,    // add v7.4s, v0.4s, v1.4s
            0x0ea1_8408,    // add v8.2s, v0.2s, v1.2s
            0x6ee1_8409,    // sub v9.2d, v0.2d, v1.2d
            0x6ea1_840a,    // sub v10.4s, v0.4s, v1.4s
            0x4ea1_9c0b,    // mul v11.4s, v0.4s, v1.4s
            0x0ea1_9c0c,    // mul v12.2s, v0.2s, v1.2s
            0xd400_0001,    // svc #0
        ];
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.v[0] = 0xffff_ffff_8000_0001_1234_5678_9abc_def0u128;
        cpu.regs.v[1] = 0x0000_0002_7fff_ffff_fedc_ba98_7654_3210u128;
        cpu.regs.v[3] = 0x0f0f_f0f0_00ff_ff00_5555_aaaa_3333_ccccu128;
        cpu.regs.v[4] = 0xaaaa_bbbb_cccc_dddd_1111_2222_3333_4444u128;
        cpu.regs.v[5] = 0xdead_beef_cafe_babe_0123_4567_89ab_cdefu128;
        for r in 6..=12 {
            cpu.regs.v[r] = u128::MAX;
        }
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100);
        let mut e = Tier4JitEngine::with_threshold(1);
        let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
        assert_eq!(out, reference);
        assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
    }

    #[test]
    fn simd_swar_add_sub_and_shifts_match_interpreter() {
        let words = [
            0x4e21_8402u32, // add v2.16b, v0.16b, v1.16b
            0x6e21_8403,    // sub v3.16b, v0.16b, v1.16b
            0x4e61_8404,    // add v4.8h, v0.8h, v1.8h
            0x6e61_8405,    // sub v5.8h, v0.8h, v1.8h
            0x4f45_5406,    // shl v6.2d, v0.2d, #5
            0x6f45_0407,    // ushr v7.2d, v0.2d, #59 (64 - 5 = 59 -> immh=1, immb=5 -> 128-69? wait: 64-59=5)
            0x4f45_0408,    // sshr v8.2d, v0.2d, #59
            0x4f23_5409,    // shl v9.4s, v0.4s, #3
            0x6f23_040a,    // ushr v10.4s, v0.4s, #29
            0x0f23_040b,    // sshr v11.2s, v0.2s, #29
            0x4f20_040c,    // sshr v12.4s, v0.4s, #32 (shift == esize)
            0xd400_0001,    // svc #0
        ];
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.v[0] = 0x80ff_007f_8001_ffff_7fff_8000_0102_fe00u128;
        cpu.regs.v[1] = 0x8001_ffff_7fff_0001_0001_8000_ff03_02ffu128;
        for r in 2..=12 {
            cpu.regs.v[r] = u128::MAX;
        }
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100);
        let mut e = Tier4JitEngine::with_threshold(1);
        let out = run_engine(|c, m, n| e.run_slice(c, m, n), cpu, mmu, 100);
        assert_eq!(out, reference);
        assert_eq!(e.fallback_insns, 0, "expected 0 fallback insns");
    }

    fn ext_word(q: bool, rm: u8, index: u8, rn: u8, rd: u8) -> u32 {
        0x2E00_0000
            | u32::from(q) << 30
            | u32::from(rm) << 16
            | u32::from(index) << 11
            | u32::from(rn) << 5
            | u32::from(rd)
    }

    /// `EXT` byte by byte: bytes `index..` of the pair `Vm:Vn` (8 or 16 bytes of each), the rest of `Vd` zero.
    /// Independent of the interpreter's `simd::extract`.
    fn ext_bytes(n: u128, m: u128, index: u8, q: bool) -> u128 {
        let width = if q { 16 } else { 8 };
        let pair = [&n.to_le_bytes()[..width], &m.to_le_bytes()[..width]].concat();
        let mut out = [0u8; 16];
        out[..width].copy_from_slice(&pair[usize::from(index)..][..width]);
        u128::from_le_bytes(out)
    }

    #[test]
    fn simd_ext_every_index_and_alias_runs_natively() {
        // (rd, rn, rm): distinct, rd == rn, rd == rm, rn == rm, all three equal, and the highest registers.
        const REGS: [(u8, u8, u8); 6] = [(2, 0, 1), (0, 0, 1), (1, 0, 1), (2, 0, 0), (0, 0, 0), (31, 30, 29)];
        assert_eq!(ext_word(false, 3, 7, 2, 1), 0x2E03_3841); // ext v1.8b, v2.8b, v3.8b, #7
        assert_eq!(ext_word(true, 6, 15, 5, 4), 0x6E06_78A4); // ext v4.16b, v5.16b, v6.16b, #15
        for q in [false, true] {
            for index in 0..if q { 16 } else { 8 } {
                for (rd, rn, rm) in REGS {
                    let word = ext_word(q, rm, index, rn, rd);
                    let (mut cpu, mmu) = setup(&[word, 0xD4000001]); // ext; svc #0
                    for (i, v) in cpu.regs.v.iter_mut().enumerate() {
                        *v = u128::from_le_bytes(std::array::from_fn(|j| (i * 16 + j) as u8));
                    }
                    let mut want = cpu.regs.v;
                    want[usize::from(rd)] = ext_bytes(want[usize::from(rn)], want[usize::from(rm)], index, q);
                    let case = format!("{word:08X}: q {q}, index {index}, rd {rd}, rn {rn}, rm {rm}");
                    let (c, m) = clone(&cpu, &mmu);
                    let reference = run_interp(c, m, 100);
                    assert_eq!(reference.v, want, "interpreter, {case}");
                    let (c, m) = clone(&cpu, &mmu);
                    assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, {case}");
                    let (t4, engine) = run_tier4(cpu, mmu, 100);
                    assert_eq!(t4, reference, "Tier-4, {case}");
                    assert_eq!(engine.fallback_insns, 0, "{case}");
                    assert!(engine.native_insns > 0, "{case}");
                }
            }
        }
    }

    /// Random chains of `EXT` mixed with native vector `EOR` and `ADD`, mostly over `v0`-`v3` so that sources
    /// and destinations overlap within one block.
    #[test]
    fn random_simd_ext_chains_match_all_tiers() {
        let mut rng = Rng(0xE878_AC7E_D000_0001);
        for case in 0..1_000 {
            let len = 1 + (rng.next() % 24) as usize;
            let mut words = Vec::with_capacity(len + 1);
            while words.len() < len {
                let mut reg = || (rng.next() % if rng.next().is_multiple_of(4) { 32 } else { 4 }) as u8;
                let (rd, rn, rm) = (reg(), reg(), reg());
                let q = rng.next() % 2 == 1;
                let regs = u32::from(rm) << 16 | u32::from(rn) << 5 | u32::from(rd);
                words.push(match rng.next() % 6 {
                    0 => 0x6E20_1C00 | regs, // eor vd.16b, vn.16b, vm.16b
                    1 => 0x4E20_8400 | regs, // add vd.16b, vn.16b, vm.16b
                    _ => ext_word(q, rm, (rng.next() % if q { 16 } else { 8 }) as u8, rn, rd),
                });
            }
            words.push(0xD4000001); // svc #0
            let (mut cpu, mmu) = setup(&words);
            for v in cpu.regs.v.iter_mut() {
                *v = u128::from(rng.next()) << 64 | u128::from(rng.next());
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, case {case}: {words:08X?}");
            let (t4, engine) = run_tier4(cpu, mmu, 100);
            assert_eq!(t4, reference, "case {case}: {words:08X?}");
            assert_eq!(engine.fallback_insns, 0, "case {case}: {words:08X?}");
        }
    }

    /// One `FMUL`, `FMLA` or `FMLS` (`op` 0, 1, 2) by element; `scalar` is the `S`/`D` form.
    #[derive(Clone, Copy, Debug)]
    struct ByElem {
        op: u8,
        esize: u32,
        q: bool,
        scalar: bool,
        rd: u8,
        rn: u8,
        rm: u8,
        index: u8,
    }

    /// `(esize, q, scalar)`: `.2S`, `.4S`, `.2D`, `S` and `D`.
    const BY_ELEM_FORMS: [(u32, bool, bool); 5] = [
        (32, false, false),
        (32, true, false),
        (64, true, false),
        (32, true, true),
        (64, true, true),
    ];

    /// `(+infinity, quiet bit, magnitude mask)` of an `esize`-bit float.
    fn fp_bits(esize: u32) -> (u64, u64, u64) {
        match esize {
            32 => (0x7f80_0000, 0x0040_0000, 0x7fff_ffff),
            _ => (0x7ff0_0000_0000_0000, 0x0008_0000_0000_0000, u64::MAX >> 1),
        }
    }

    /// `FPMul` (`acc` `None`) or `FPMulAdd(acc, n, m)` on one lane under the default FPCR, apart from the
    /// interpreter's soft float: the first signalling NaN of `acc, n, m`, quieted, else the first quiet one; a
    /// quiet-NaN addend with inf * 0, like any other invalid operation, gives the default NaN. The arithmetic is
    /// the host's, whose `mul_add` is fused.
    fn arm_lane(esize: u32, acc: Option<u64>, n: u64, m: u64) -> u64 {
        let (inf, quiet, abs) = fp_bits(esize);
        let is_nan = |v: u64| v & abs > inf;
        let inf_zero = (n & abs == inf && m & abs == 0) || (n & abs == 0 && m & abs == inf);
        if acc.is_some_and(|a| is_nan(a) && a & quiet != 0) && inf_zero {
            return inf | quiet;
        }
        let mut operands = acc.into_iter().chain([n, m]);
        let signalling = operands.clone().find(|&v| is_nan(v) && v & quiet == 0);
        if let Some(v) = signalling.or_else(|| operands.find(|&v| is_nan(v))) {
            return v | quiet;
        }
        let r = if esize == 32 {
            let f = |v: u64| f32::from_bits(v as u32);
            u64::from(acc.map_or(f(n) * f(m), |a| f(n).mul_add(f(m), f(a))).to_bits())
        } else {
            let f = f64::from_bits;
            acc.map_or(f(n) * f(m), |a| f(n).mul_add(f(m), f(a))).to_bits()
        };
        if is_nan(r) { inf | quiet } else { r }
    }

    /// A register with lane `i` of `esize` bits set to `lane(i)`.
    fn lanes_of(esize: u32, mut lane: impl FnMut(u32) -> u64) -> u128 {
        (0..128 / esize).fold(0, |v, i| v | u128::from(lane(i)) << (i * esize))
    }

    impl ByElem {
        fn word(self) -> u32 {
            let base = if self.scalar {
                0x5F00_0000
            } else {
                0x0F00_0000 | u32::from(self.q) << 30
            };
            let index = u32::from(self.index);
            // size, and the element index: H:L for a single, H (with L 0) for a double
            let (size, h, l) = if self.esize == 64 {
                (3, index, 0)
            } else {
                (2, index >> 1, index & 1)
            };
            let opcode = [0b1001, 0b0001, 0b0101][usize::from(self.op)];
            base | size << 22
                | l << 21
                | u32::from(self.rm) << 16
                | opcode << 12
                | h << 11
                | u32::from(self.rn) << 5
                | u32::from(self.rd)
        }

        fn lanes(self) -> u32 {
            match (self.scalar, self.q) {
                (true, _) => 1,
                (false, true) => 128 / self.esize,
                (false, false) => 64 / self.esize,
            }
        }

        /// `(addend, n, element)` of lane `i`, before `FMLS` negates `n`.
        fn operands(self, v: &[u128; 32], i: u32) -> (Option<u64>, u64, u64) {
            let lane = |r: u8, i: u32| (v[usize::from(r)] >> (i * self.esize)) as u64 & (u64::MAX >> (64 - self.esize));
            let acc = (self.op != 0).then(|| lane(self.rd, i));
            (acc, lane(self.rn, i), lane(self.rm, u32::from(self.index)))
        }

        /// The instruction lane by lane: every source is read before `Vd` is written.
        fn model(self, v: &mut [u128; 32]) {
            let mut out = 0u128;
            for i in 0..self.lanes() {
                let (acc, mut n, m) = self.operands(v, i);
                if self.op == 2 {
                    n ^= 1 << (self.esize - 1);
                }
                out |= u128::from(arm_lane(self.esize, acc, n, m)) << (i * self.esize);
            }
            v[usize::from(self.rd)] = out;
        }
    }

    /// Interpreter, Tier-3 and Tier-4 run `words` (an `SVC` is added) from the vector registers `v` and leave
    /// `want`; Tier-4 without fallback.
    fn check_fp_words(mut words: Vec<u32>, v: [u128; 32], want: [u128; 32], case: &str) {
        words.push(0xD4000001); // svc #0
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.v = v;
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100);
        assert_eq!(reference.v, want, "interpreter, {case}");
        let (c, m) = clone(&cpu, &mmu);
        assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, {case}");
        let (t4, engine) = run_tier4(cpu, mmu, 100);
        assert_eq!(t4, reference, "Tier-4, {case}");
        assert_eq!(engine.fallback_insns, 0, "{case}");
        assert!(engine.native_insns > 0, "{case}");
    }

    /// Interpreter, Tier-3 and Tier-4 run `insts` from `v` and leave the model's registers.
    fn check_by_element(insts: &[ByElem], v: [u128; 32], case: &str) {
        let mut want = v;
        for i in insts {
            i.model(&mut want);
        }
        let words = insts.iter().map(|i| i.word()).collect();
        check_fp_words(words, v, want, &format!("{case}: {insts:?}"));
    }

    #[test]
    fn fp_by_element_every_index_and_alias_runs_natively() {
        // (rd, rn, rm): distinct, rd == rn, rd == rm, rn == rm, all equal, the highest registers, rm above v15
        const REGS: [(u8, u8, u8); 7] = [
            (2, 0, 1),
            (0, 0, 1),
            (1, 0, 1),
            (2, 0, 0),
            (0, 0, 0),
            (31, 30, 29),
            (3, 4, 16),
        ];
        // Words from the GNU assembler.
        #[rustfmt::skip]
        let assembled = [
            (0x0F82_9020, (0, 32, false, false, 0, 1, 2, 0)),  // fmul v0.2s, v1.2s, v2.s[0]
            (0x4FA2_1820, (1, 32, true, false, 0, 1, 2, 3)),   // fmla v0.4s, v1.4s, v2.s[3]
            (0x4FDF_5883, (2, 64, true, false, 3, 4, 31, 1)),  // fmls v3.2d, v4.2d, v31.d[1]
            (0x5FA2_9020, (0, 32, true, true, 0, 1, 2, 1)),    // fmul s0, s1, v2.s[1]
            (0x5FD0_18C5, (1, 64, true, true, 5, 6, 16, 1)),   // fmla d5, d6, v16.d[1]
            (0x5F89_5907, (2, 32, true, true, 7, 8, 9, 2)),    // fmls s7, s8, v9.s[2]
        ];
        for (word, (op, esize, q, scalar, rd, rn, rm, index)) in assembled {
            let inst = ByElem {
                op,
                esize,
                q,
                scalar,
                rd,
                rn,
                rm,
                index,
            };
            assert_eq!(inst.word(), word, "{inst:?}");
        }
        for op in 0..3 {
            for (esize, q, scalar) in BY_ELEM_FORMS {
                for index in 0..(128 / esize) as u8 {
                    for (rd, rn, rm) in REGS {
                        let inst = ByElem {
                            op,
                            esize,
                            q,
                            scalar,
                            rd,
                            rn,
                            rm,
                            index,
                        };
                        // Inexact values, different in every lane of every register.
                        let v = std::array::from_fn(|r| {
                            lanes_of(esize, |i| {
                                let x = (r as u32 * 4 + i + 1) as f64
                                    / if (r as u32 + i).is_multiple_of(3) { -7.0 } else { 7.0 };
                                if esize == 32 {
                                    u64::from((x as f32).to_bits())
                                } else {
                                    x.to_bits()
                                }
                            })
                        });
                        check_by_element(&[inst], v, "index and alias");
                    }
                }
            }
        }
    }

    /// NaN choice and signs, inf * 0, fusion and subnormals, each with its expected bits, in every arrangement.
    #[test]
    fn fp_by_element_special_operands_match_all_tiers() {
        const MUL: u8 = 0;
        const MLA: u8 = 1;
        const MLS: u8 = 2;
        for esize in [32, 64] {
            let (inf, q, _) = fp_bits(esize);
            let neg = 1u64 << (esize - 1);
            let one = if esize == 32 {
                0x3f80_0000
            } else {
                0x3ff0_0000_0000_0000
            };
            // quiet and signalling NaNs, told apart by payload and sign
            let (qa, qb, qc) = (inf | q | 0xa, neg | inf | q | 0xb, inf | q | 0xc);
            let (sb, sc) = (inf | 0xb, neg | inf | 0xc);
            let dn = inf | q;
            // 1 + ulp(1) and 1 - ulp(1): their product rounds to 1 unless the add is fused, leaving `tiny`
            let (above, below) = (one + 1, one - 2);
            let tiny = if esize == 32 {
                0x2880_0000
            } else {
                0x3970_0000_0000_0000
            };
            let (min_normal, half) = (2 * q, one - 2 * q);
            // (op, addend, n, element, result); FMUL ignores the addend
            let rows = [
                (MLA, qa, inf, 0, dn),
                (MLA, qa, 0, inf, dn),
                (MLA, qa, neg | inf, neg, dn),
                (MLS, qa, inf, 0, dn),
                (MLS, qa, 0, neg | inf, dn),
                (MLA, sc, inf, 0, sc | q),
                (MLA, one, inf, 0, dn),
                (MLA, qa, qb, qc, qa),
                (MLA, one, qb, qc, qb),
                (MLA, qa, sb, qc, sb | q),
                (MLA, qa, qb, sc, sc | q),
                (MLA, qa, sb, sc, sb | q),
                (MLA, one, one, sc, sc | q),
                (MLS, one, qc, one, neg | qc),
                (MLS, one, sb, qc, neg | sb | q),
                (MLS, qa, qb, qc, qa),
                (MLS, one, one, qc, qc),
                (MLA, neg | one, above, below, neg | tiny),
                (MLS, one, above, below, tiny),
                (MLA, 1, 1, one, 2),
                (MUL, qa, inf, 0, dn),
                (MUL, qa, neg, inf, dn),
                (MUL, qa, qb, qc, qb),
                (MUL, qa, qb, sc, sc | q),
                (MUL, qa, sb, sc, sb | q),
                (MUL, qa, min_normal, half, q),
                (MUL, qa, 1, one, 1),
            ];
            for (op, acc, n, m, want) in rows {
                for (_, q, scalar) in BY_ELEM_FORMS.into_iter().filter(|f| f.0 == esize) {
                    for index in 0..(128 / esize) as u8 {
                        let inst = ByElem {
                            op,
                            esize,
                            q,
                            scalar,
                            rd: 2,
                            rn: 0,
                            rm: 1,
                            index,
                        };
                        let mut v = [0u128; 32];
                        v[0] = lanes_of(esize, |_| n);
                        v[1] = lanes_of(esize, |i| if i == u32::from(index) { m } else { one + 5 });
                        v[2] = lanes_of(esize, |_| acc);
                        let mut after = v;
                        inst.model(&mut after);
                        let lanes = lanes_of(esize, |i| if i < inst.lanes() { want } else { 0 });
                        let case = format!("addend {acc:#x}, n {n:#x}, element {m:#x}");
                        assert_eq!(after[2], lanes, "model, {case}: {inst:?}");
                        check_by_element(&[inst], v, &case);
                    }
                }
            }
        }
    }

    /// A lane for the random by-element test, mostly at the edges of the format.
    fn edge_lane(rng: &mut Rng, esize: u32) -> u64 {
        let (inf, quiet, abs) = fp_bits(esize);
        let one: u64 = if esize == 32 {
            0x3f80_0000
        } else {
            0x3ff0_0000_0000_0000
        };
        let exp_step = 2 * quiet;
        let sign = (rng.next() & 1) << (esize - 1);
        let payload = 1 + rng.next() % (quiet - 1);
        sign | match rng.next() % 9 {
            0 => 0,
            1 => inf,
            2 => inf | quiet | payload,
            3 => inf | payload,
            4 => 1 + rng.next() % (exp_step - 1),
            5 => [exp_step, inf - 1, 1, exp_step - 1][(rng.next() % 4) as usize],
            6 => one + rng.next() % 4,
            7 => rng.next() & abs,
            _ => one - 4 * exp_step + rng.next() % (8 * exp_step),
        }
    }

    /// Random chains of `FMUL`/`FMLA`/`FMLS` by element over edge lanes, mostly on `v0`-`v3` so that sources and
    /// destinations overlap within one block: model, interpreter, Tier-3 and Tier-4 agree bit for bit.
    #[test]
    fn random_fp_by_element_chains_match_all_tiers() {
        let mut rng = Rng(0xF1E1_E3E7_0000_0001);
        // Lanes run with: inf * 0 and a quiet-NaN addend, two NaNs, three NaNs, a signalling NaN, a subnormal.
        let mut seen = [0u32; 5];
        for case in 0..2_000 {
            let esize = if rng.next() & 1 == 0 { 32 } else { 64 };
            let forms: Vec<_> = BY_ELEM_FORMS.into_iter().filter(|f| f.0 == esize).collect();
            let len = 1 + rng.next() % 8;
            let insts: Vec<ByElem> = (0..len)
                .map(|_| {
                    let (_, q, scalar) = forms[rng.next() as usize % forms.len()];
                    let mut reg = || (rng.next() % if rng.next().is_multiple_of(4) { 32 } else { 4 }) as u8;
                    let (rd, rn, rm) = (reg(), reg(), reg());
                    ByElem {
                        op: (rng.next() % 3) as u8,
                        esize,
                        q,
                        scalar,
                        rd,
                        rn,
                        rm,
                        index: (rng.next() % u64::from(128 / esize)) as u8,
                    }
                })
                .collect();
            let mut v: [u128; 32] = std::array::from_fn(|_| lanes_of(esize, |_| edge_lane(&mut rng, esize)));
            // Half the cases start with inf * 0 under a quiet-NaN addend in one lane of the first instruction.
            if rng.next() & 1 == 0 {
                let first = insts[0];
                let (inf, quiet, _) = fp_bits(esize);
                let lane = rng.next() as u32 % first.lanes();
                let (n, m) = if rng.next() & 1 == 0 { (inf, 0) } else { (0, inf) };
                let mut plant = |r: u8, i: u32, bits: u64| {
                    let shift = i * esize;
                    let mask = u128::from(u64::MAX >> (64 - esize)) << shift;
                    v[usize::from(r)] = v[usize::from(r)] & !mask | u128::from(bits) << shift;
                };
                plant(first.rd, lane, inf | quiet | 0xbeef);
                plant(first.rn, lane, n);
                plant(first.rm, u32::from(first.index), m);
            }
            let mut state = v;
            for inst in &insts {
                let (inf, quiet, abs) = fp_bits(esize);
                let is_nan = |v: u64| v & abs > inf;
                for i in 0..inst.lanes() {
                    let (acc, n, m) = inst.operands(&state, i);
                    let ops = || acc.into_iter().chain([n, m]);
                    let nans = ops().filter(|&v| is_nan(v)).count();
                    let inf_zero = (n & abs == inf && m & abs == 0) || (n & abs == 0 && m & abs == inf);
                    seen[0] += u32::from(inf_zero && acc.is_some_and(|a| is_nan(a) && a & quiet != 0));
                    seen[1] += u32::from(nans == 2);
                    seen[2] += u32::from(nans == 3);
                    seen[3] += u32::from(ops().any(|v| is_nan(v) && v & quiet == 0));
                    seen[4] += u32::from(ops().any(|v| v & abs != 0 && v & abs < 2 * quiet));
                }
                inst.model(&mut state);
            }
            check_by_element(&insts, v, &format!("case {case}"));
        }
        eprintln!("random FP by element: edge lanes {seen:?}");
        assert!(seen.iter().all(|&n| n > 200), "{seen:?}");
    }

    /// A hot by-element loop must still see FPCR (#363's case for this family): each mode here changes a result.
    #[test]
    fn hot_fp_by_element_loop_honours_fpcr() {
        let by_elem = |op, rd, index| ByElem {
            op,
            esize: 32,
            q: true,
            scalar: false,
            rd,
            rn: 0,
            rm: 1,
            index,
        };
        let words = [
            0xd51b4408,              // msr fpcr, x8
            by_elem(1, 2, 0).word(), // loop: fmla v2.4s, v0.4s, v1.s[0]
            by_elem(0, 3, 1).word(), // fmul v3.4s, v0.4s, v1.s[1]
            0xf1000442,              // subs x2, x2, #1
            0x54ffffa1,              // b.ne loop
            0xd4000001,              // svc #0
        ];
        let quad = |lanes: [u32; 4]| lanes_of(32, |i| u64::from(lanes[i as usize]));
        let mut default = None;
        // default, RP, RM, RZ, FZ, DN
        for fpcr in [0u64, 1 << 22, 2 << 22, 3 << 22, 1 << 24, 1 << 25] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.write_x(8, fpcr);
            cpu.regs.write_x(2, 200);
            // 1.0, -1.0, a NaN with a payload, the smallest subnormal
            cpu.regs.v[0] = quad([0x3f80_0000, 0xbf80_0000, 0x7fc0_beef, 1]);
            cpu.regs.v[1] = quad([0x33c0_0000, 0x3f80_0000, 0, 0]); // 1.5 * 2^-24, 1.0
            cpu.regs.v[2] = quad([0x3f80_0000, 0xbf80_0000, 0x3f80_0000, 0x3f80_0000]);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100_000);
            let results = (reference.v[2], reference.v[3]);
            assert!(default != Some(results), "fpcr {fpcr:#x} changes nothing");
            default.get_or_insert(results);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 100_000), reference, "Tier-3, fpcr {fpcr:#x}");
            let (t4, engine) = run_tier4(cpu, mmu, 100_000);
            assert_eq!(t4, reference, "Tier-4, fpcr {fpcr:#x}");
            if fpcr == 0 {
                assert_eq!(engine.fallback_insns, 1, "all but the MSR runs natively");
            }
        }
    }

    /// Compiled FP raises no FPSR flags: once FPSR is tracked, lowering stops before these, the translations that
    /// hold them are dropped and the interpreter raises the flags.
    #[test]
    fn fp_by_element_raises_flags_once_fpsr_is_tracked() {
        let fmla = ByElem {
            op: 1,
            esize: 32,
            q: true,
            scalar: false,
            rd: 2,
            rn: 0,
            rm: 1,
            index: 0,
        };
        // add x1, x1, #1; fmla v2.4s, v0.4s, v1.s[0]; svc #0
        let (mut cpu, mut mmu) = setup(&[0x9100_0421, fmla.word(), 0xD4000001]);
        let mut e = Tier4JitEngine::with_threshold(1);
        if e.unavailable.is_some() {
            return; // no native code on this host: nothing to compare
        }
        cpu.regs.v[0] = lanes_of(32, |_| 0x7f80_0000); // inf * 0: IOC
        e.run_slice(&mut cpu, &mut mmu, 10);
        assert_eq!(
            (cpu.regs.fpsr, e.fallback_insns),
            (0, 0),
            "compiled FMLA raises no flags"
        );
        cpu.fp_flags_tracked = true;
        cpu.regs.pc = CODE;
        e.run_slice(&mut cpu, &mut mmu, 10);
        assert!(e.blocks_invalidated > 0, "the translation containing FMLA was dropped");
        assert_eq!(cpu.regs.fpsr, crate::cpu::softfp::IOC);
        assert_eq!(lower_block_with(CODE, &mmu, true, false).unwrap().insns, 3);
        assert_eq!(lower_block_with(CODE, &mmu, true, true).unwrap().insns, 1);
    }

    /// Compile time grows much faster than linearly with the by-element lanes in one host function, so a block and
    /// a region take at most 32 of them. The worst shapes, operands all over `v0`-`v31` in a straight run and in
    /// blocks with back-edges, are split, still run natively and match the interpreter.
    #[test]
    fn many_fp_by_element_lanes_are_split_into_small_regions() {
        let lanes = |word: u32| match decode(word) {
            Instruction::SimdFpByElement { esize, q, scalar, .. } => ByElem {
                op: 0,
                esize: u32::from(esize),
                q,
                scalar,
                rd: 0,
                rn: 0,
                rm: 0,
                index: 0,
            }
            .lanes(),
            _ => 0,
        };
        for (esize, q, scalar) in BY_ELEM_FORMS {
            let word = |i: u32| {
                let reg = |step, from| ((i * step + from) % 32) as u8;
                let inst = ByElem {
                    op: 1,
                    esize,
                    q,
                    scalar,
                    rd: reg(7, 0),
                    rn: reg(11, 5),
                    rm: reg(13, 9),
                    index: (i % (128 / esize)) as u8,
                };
                (inst.word(), inst.lanes())
            };
            let per_block = 32 / word(0).1;
            // a straight run
            let mut straight: Vec<u32> = (0..248).map(|i| word(i).0).collect();
            straight.push(0xD4000001); // svc #0
            // eight blocks, each ending in a `b.eq` (never taken) back to an earlier one
            let (mut loops, mut starts) = (Vec::new(), Vec::new());
            for block in 0..8 {
                starts.push(loops.len() as i64);
                loops.extend((0..31).map(|i| word(block * 31 + i).0));
                let back = starts[block as usize / 2] - loops.len() as i64;
                loops.push(0x5400_0000 | (back as u32 & 0x7_FFFF) << 5);
            }
            loops.push(0xD4000001); // svc #0
            for words in [straight, loops] {
                let (mut cpu, mmu) = setup(&words);
                for (r, v) in cpu.regs.v.iter_mut().enumerate() {
                    *v = lanes_of(esize, |i| {
                        if esize == 32 {
                            u64::from(((r as u32 + i) as f32 / 7.0).to_bits())
                        } else {
                            (f64::from(r as u32 + i) / 7.0).to_bits()
                        }
                    });
                }
                let case = format!("esize {esize}, q {q}, scalar {scalar}, {} words", words.len());
                assert_eq!(lower_block(CODE, &mmu).unwrap().insns, per_block as usize, "{case}");
                let (c, m) = clone(&cpu, &mmu);
                let reference = run_interp(c, m, 1_000);
                let (t4, e) = run_tier4(cpu, mmu, 1_000);
                assert_eq!(t4, reference, "{case}");
                assert_eq!((e.fallback_insns, e.compile_failures), (0, 0), "{case}");
                assert!(e.native_insns > 0, "{case}");
                assert!(!e.blocks.is_empty(), "{case}");
                for translation in e.blocks.values() {
                    let compiled: u32 = translation
                        .ranges
                        .iter()
                        .flat_map(|&(start, end)| (start..end).step_by(4))
                        .map(|pc| lanes(words[((pc - CODE) / 4) as usize]))
                        .sum();
                    assert!(compiled <= 32, "{compiled} lanes in one region, {case}");
                }
            }
        }
    }

    /// The lane budget is for by-element FP alone: it never stops a block before its first instruction, and other
    /// instructions neither count against it nor get a shorter block.
    #[test]
    fn the_by_element_lane_budget_leaves_other_instructions_alone() {
        const ADD: u32 = 0x9100_0421; // add x1, x1, #1
        const FMLA: u32 = 0x4F81_1002; // fmla v2.4s, v0.4s, v1.s[0]
        let insns = |words: &[u32]| lower_block(CODE, &setup(words).1).unwrap().insns;
        assert_eq!(insns(&[ADD; 70]), 64);
        let mut mixed = vec![ADD; 40];
        mixed.extend([FMLA; 8]);
        mixed.extend([ADD; 3]);
        mixed.extend([FMLA, 0xD4000001]); // the ninth FMLA starts the next block
        assert_eq!(insns(&mixed), 51);
        assert_eq!(insns(&mixed[51..]), 2);
    }

    /// The code before an FMLA compiles on every host: on an x86 host without FMA3, Cranelift would need a
    /// libcall for it and the recompiler would reject the whole block.
    #[test]
    fn fmla_by_element_never_fails_a_block() {
        // add x1, x1, #1; fmla v2.4s, v0.4s, v1.s[0]; svc #0
        let (cpu, mmu) = setup(&[0x9100_0421, 0x4F81_1002, 0xD4000001]);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 10);
        let (t4, e) = run_tier4(cpu, mmu, 10);
        assert_eq!(t4, reference);
        assert_eq!(e.compile_failures, 0);
        assert!(e.native_insns > 0, "the ADD must compile");
    }

    /// `FMULX`, half precision and `FMLAL` by element stay in the interpreter.
    #[test]
    fn other_fp_by_element_forms_are_not_lowered() {
        // fmulx v0.4s, v1.4s, v2.s[0]; fmul v0.4h, v1.4h, v2.h[0]; fmlal v0.2s, v1.2h, v2.h[0]
        for word in [0x6F82_9020, 0x0F02_9020, 0x0F82_0020] {
            assert!(
                matches!(decode(word), Instruction::SimdFpByElement { .. }),
                "{word:08X}"
            );
            let (_, mmu) = setup(&[word, 0xD4000001]);
            assert!(lower_block(CODE, &mmu).is_none(), "{word:08X}");
        }
    }

    /// One vector `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMLA` or `FMLS` (`op` 0..=5) on `esize`-bit lanes, in both halves
    /// if `q`.
    #[derive(Clone, Copy, Debug)]
    struct VecFp {
        op: u8,
        esize: u32,
        q: bool,
        rd: u8,
        rn: u8,
        rm: u8,
    }

    /// `(op, esize, q)`: every operation on `.2S`, `.4S` and `.2D`.
    const VEC_FP_FORMS: [(u8, u32, bool); 18] = [
        (0, 32, false),
        (0, 32, true),
        (0, 64, true),
        (1, 32, false),
        (1, 32, true),
        (1, 64, true),
        (2, 32, false),
        (2, 32, true),
        (2, 64, true),
        (3, 32, false),
        (3, 32, true),
        (3, 64, true),
        (4, 32, false),
        (4, 32, true),
        (4, 64, true),
        (5, 32, false),
        (5, 32, true),
        (5, 64, true),
    ];

    /// `FADD`, `FSUB`, `FMUL` or `FDIV` (`op` 0..=3) on one lane under the default FPCR, apart from the
    /// interpreter's soft float, with NaNs as in [`arm_lane`] (`FSUB` returns a NaN `m` with its sign).
    fn arm_two_operand(esize: u32, op: u8, n: u64, m: u64) -> u64 {
        if op == 2 {
            return arm_lane(esize, None, n, m);
        }
        let (inf, quiet, abs) = fp_bits(esize);
        let is_nan = |v: u64| v & abs > inf;
        let signalling = [n, m].into_iter().find(|&v| is_nan(v) && v & quiet == 0);
        if let Some(v) = signalling.or_else(|| [n, m].into_iter().find(|&v| is_nan(v))) {
            return v | quiet;
        }
        let r = if esize == 32 {
            let (n, m) = (f32::from_bits(n as u32), f32::from_bits(m as u32));
            u64::from([n + m, n - m, n * m, n / m][usize::from(op)].to_bits())
        } else {
            let (n, m) = (f64::from_bits(n), f64::from_bits(m));
            [n + m, n - m, n * m, n / m][usize::from(op)].to_bits()
        };
        if is_nan(r) { inf | quiet } else { r }
    }

    impl VecFp {
        fn word(self) -> u32 {
            // U, bit 23 and the opcode
            let (u, a, opcode) = [
                (0, 0, 0b11010),
                (0, 1, 0b11010),
                (1, 0, 0b11011),
                (1, 0, 0b11111),
                (0, 0, 0b11001),
                (0, 1, 0b11001),
            ][usize::from(self.op)];
            0x0E20_0400
                | u32::from(self.q) << 30
                | u << 29
                | a << 23
                | u32::from(self.esize == 64) << 22
                | u32::from(self.rm) << 16
                | opcode << 11
                | u32::from(self.rn) << 5
                | u32::from(self.rd)
        }

        fn lanes(self) -> u32 {
            if self.q { 128 / self.esize } else { 64 / self.esize }
        }

        /// `(addend, n, m)` of lane `i`, before `FMLS` negates `n`.
        fn operands(self, v: &[u128; 32], i: u32) -> (Option<u64>, u64, u64) {
            let lane = |r: u8| (v[usize::from(r)] >> (i * self.esize)) as u64 & (u64::MAX >> (64 - self.esize));
            ((self.op >= 4).then(|| lane(self.rd)), lane(self.rn), lane(self.rm))
        }

        /// The instruction lane by lane: every source is read before `Vd` is written.
        fn model(self, v: &mut [u128; 32]) {
            let mut out = 0u128;
            for i in 0..self.lanes() {
                let (acc, mut n, m) = self.operands(v, i);
                if self.op == 5 {
                    n ^= 1 << (self.esize - 1);
                }
                let lane = match acc {
                    Some(_) => arm_lane(self.esize, acc, n, m),
                    None => arm_two_operand(self.esize, self.op, n, m),
                };
                out |= u128::from(lane) << (i * self.esize);
            }
            v[usize::from(self.rd)] = out;
        }
    }

    fn check_vector_fp(insts: &[VecFp], v: [u128; 32], case: &str) {
        let mut want = v;
        for i in insts {
            i.model(&mut want);
        }
        let words = insts.iter().map(|i| i.word()).collect();
        check_fp_words(words, v, want, &format!("{case}: {insts:?}"));
    }

    #[test]
    fn vector_fp_every_form_and_alias_runs_natively() {
        // (rd, rn, rm): distinct, rd == rn, rd == rm, rn == rm, all equal, the highest registers, rm above v15
        const REGS: [(u8, u8, u8); 7] = [
            (2, 0, 1),
            (0, 0, 1),
            (1, 0, 1),
            (2, 0, 0),
            (0, 0, 0),
            (31, 30, 29),
            (3, 4, 16),
        ];
        // Words from the GNU assembler.
        #[rustfmt::skip]
        let assembled = [
            (0x4E23_D441, (0, 32, true, 1, 2, 3)),    // fadd v1.4s, v2.4s, v3.4s
            (0x4EBD_D7DF, (1, 32, true, 31, 30, 29)), // fsub v31.4s, v30.4s, v29.4s
            (0x6E29_DD07, (2, 32, true, 7, 8, 9)),    // fmul v7.4s, v8.4s, v9.4s
            (0x6E26_FCA4, (3, 32, true, 4, 5, 6)),    // fdiv v4.4s, v5.4s, v6.4s
            (0x4E6C_D56A, (0, 64, true, 10, 11, 12)), // fadd v10.2d, v11.2d, v12.2d
            (0x4EFF_D600, (1, 64, true, 0, 16, 31)),  // fsub v0.2d, v16.2d, v31.2d
            (0x0E23_D441, (0, 32, false, 1, 2, 3)),   // fadd v1.2s, v2.2s, v3.2s
            (0x0EBD_D7DF, (1, 32, false, 31, 30, 29)), // fsub v31.2s, v30.2s, v29.2s
            (0x2E29_DD07, (2, 32, false, 7, 8, 9)),   // fmul v7.2s, v8.2s, v9.2s
            (0x2E26_FCA4, (3, 32, false, 4, 5, 6)),   // fdiv v4.2s, v5.2s, v6.2s
            (0x6E6F_DDCD, (2, 64, true, 13, 14, 15)), // fmul v13.2d, v14.2d, v15.2d
            (0x6E73_FE51, (3, 64, true, 17, 18, 19)), // fdiv v17.2d, v18.2d, v19.2d
            (0x0E23_CC41, (4, 32, false, 1, 2, 3)),   // fmla v1.2s, v2.2s, v3.2s
            (0x4E2C_CD6A, (4, 32, true, 10, 11, 12)), // fmla v10.4s, v11.4s, v12.4s
            (0x4E76_CEB4, (4, 64, true, 20, 21, 22)), // fmla v20.2d, v21.2d, v22.2d
            (0x0EB9_CF17, (5, 32, false, 23, 24, 25)), // fmls v23.2s, v24.2s, v25.2s
            (0x4EBC_CF7A, (5, 32, true, 26, 27, 28)), // fmls v26.4s, v27.4s, v28.4s
            (0x4EFF_CE00, (5, 64, true, 0, 16, 31)),  // fmls v0.2d, v16.2d, v31.2d
        ];
        for (word, (op, esize, q, rd, rn, rm)) in assembled {
            let inst = VecFp {
                op,
                esize,
                q,
                rd,
                rn,
                rm,
            };
            assert_eq!(inst.word(), word, "{inst:?}");
        }
        for (op, esize, q) in VEC_FP_FORMS {
            for (rd, rn, rm) in REGS {
                let inst = VecFp {
                    op,
                    esize,
                    q,
                    rd,
                    rn,
                    rm,
                };
                // Inexact values, different in every lane of every register.
                let v = std::array::from_fn(|r| {
                    lanes_of(esize, |i| {
                        let x =
                            (r as u32 * 4 + i + 1) as f64 / if (r as u32 + i).is_multiple_of(3) { -7.0 } else { 7.0 };
                        if esize == 32 {
                            u64::from((x as f32).to_bits())
                        } else {
                            x.to_bits()
                        }
                    })
                });
                check_vector_fp(&[inst], v, "form and alias");
            }
        }
    }

    /// NaN choice and signs, invalid operations, signed zeros, overflow, fusion and subnormals, each with its expected
    /// bits.
    #[test]
    fn vector_fp_special_operands_match_all_tiers() {
        const ADD: u8 = 0;
        const SUB: u8 = 1;
        const MUL: u8 = 2;
        const DIV: u8 = 3;
        const MLA: u8 = 4;
        const MLS: u8 = 5;
        for esize in [32, 64] {
            let (inf, q, _) = fp_bits(esize);
            let neg = 1u64 << (esize - 1);
            let one = if esize == 32 {
                0x3f80_0000
            } else {
                0x3ff0_0000_0000_0000
            };
            // quiet and signalling NaNs, told apart by payload and sign
            let (qa, qb, qc) = (inf | q | 0xa, neg | inf | q | 0xb, inf | q | 0xc);
            let (sb, sc) = (inf | 0xb, neg | inf | 0xc);
            let dn = inf | q;
            let (min_normal, max_sub, max) = (2 * q, 2 * q - 1, inf - 1);
            let (half, two) = (one - 2 * q, one + 2 * q);
            // 1 + ulp(1) and 1 - ulp(1): their product rounds to 1 unless the add is fused, leaving `tiny`
            let (above, below) = (one + 1, one - 2);
            let tiny = if esize == 32 {
                0x2880_0000
            } else {
                0x3970_0000_0000_0000
            };
            // (op, n, m, result)
            let mut rows = Vec::new();
            for op in [ADD, SUB, MUL, DIV] {
                rows.extend([
                    (op, qa, qb, qa),
                    (op, qb, qa, qb),
                    (op, one, qb, qb),
                    (op, qa, one, qa),
                    (op, qa, sc, sc | q),
                    (op, sb, qa, sb | q),
                    (op, sb, sc, sb | q),
                    (op, sc, sb, sc | q),
                ]);
            }
            rows.extend([
                (ADD, inf, neg | inf, dn),
                (ADD, inf, inf, inf),
                (ADD, neg, 0, 0),
                (ADD, neg, neg, neg),
                (ADD, one, neg | one, 0),
                (ADD, 1, 1, 2),
                (ADD, max_sub, 1, min_normal),
                (ADD, max, max, inf),
                (SUB, inf, inf, dn),
                (SUB, neg | inf, neg | inf, dn),
                (SUB, one, one, 0),
                (SUB, neg, 0, neg),
                (SUB, 0, neg, 0),
                (SUB, min_normal, 1, max_sub),
                (SUB, neg | max, max, neg | inf),
                (MUL, inf, 0, dn),
                (MUL, neg, inf, dn),
                (MUL, neg | one, 0, neg),
                (MUL, neg | one, neg | inf, inf),
                (MUL, min_normal, half, q),
                (MUL, 1, one, 1),
                (MUL, max, max, inf),
                (DIV, 0, 0, dn),
                (DIV, neg, 0, dn),
                (DIV, inf, inf, dn),
                (DIV, neg | inf, inf, dn),
                (DIV, one, 0, inf),
                (DIV, one, neg, neg | inf),
                (DIV, neg | one, inf, neg),
                (DIV, min_normal, two, q),
                (DIV, max, half, inf),
            ]);
            // (op, addend, n, m, result); only FMLA and FMLS read the addend
            let fused = [
                (MLA, qa, inf, 0, dn),
                (MLA, qa, 0, inf, dn),
                (MLA, qa, neg | inf, neg, dn),
                (MLS, qa, inf, 0, dn),
                (MLS, qa, 0, neg | inf, dn),
                (MLA, sc, inf, 0, sc | q),
                (MLA, one, inf, 0, dn),
                (MLA, qa, qb, qc, qa),
                (MLA, one, qb, qc, qb),
                (MLA, qa, sb, qc, sb | q),
                (MLA, qa, qb, sc, sc | q),
                (MLA, qa, sb, sc, sb | q),
                (MLA, one, one, sc, sc | q),
                (MLS, one, qc, one, neg | qc),
                (MLS, one, sb, qc, neg | sb | q),
                (MLS, qa, qb, qc, qa),
                (MLS, one, one, qc, qc),
                (MLA, neg | one, above, below, neg | tiny),
                (MLS, one, above, below, tiny),
                (MLA, 1, 1, one, 2),
            ];
            let rows = rows
                .into_iter()
                .map(|(op, n, m, want)| (op, qa, n, m, want))
                .chain(fused);
            for (op, acc, n, m, want) in rows {
                for (_, _, q) in VEC_FP_FORMS.into_iter().filter(|f| f.0 == op && f.1 == esize) {
                    let inst = VecFp {
                        op,
                        esize,
                        q,
                        rd: 2,
                        rn: 0,
                        rm: 1,
                    };
                    let mut v = [0u128; 32];
                    v[0] = lanes_of(esize, |_| n);
                    v[1] = lanes_of(esize, |_| m);
                    v[2] = lanes_of(esize, |_| acc);
                    let mut after = v;
                    inst.model(&mut after);
                    let lanes = lanes_of(esize, |i| if i < inst.lanes() { want } else { 0 });
                    let case = format!("addend {acc:#x}, n {n:#x}, m {m:#x}");
                    assert_eq!(after[2], lanes, "model, {case}: {inst:?}");
                    check_vector_fp(&[inst], v, &case);
                }
            }
        }
    }

    /// Signed zeros, infinities, subnormal and normal limits, ones, and signalling and quiet NaNs of both signs with
    /// different payloads.
    fn fp_edges(esize: u32) -> Vec<u64> {
        let (inf, quiet, _) = fp_bits(esize);
        let one = if esize == 32 {
            0x3f80_0000
        } else {
            0x3ff0_0000_0000_0000
        };
        let neg = 1u64 << (esize - 1);
        // zero, infinity, the smallest and largest subnormal and normal, one
        let magnitudes = [0, inf, 1, 2 * quiet - 1, 2 * quiet, inf - 1, one];
        let nans = [inf | 1, neg | inf | 0xbeef, inf | quiet | 0xa, neg | inf | quiet | 0xb];
        magnitudes.into_iter().flat_map(|v| [v, neg | v]).chain(nans).collect()
    }

    /// Every pair of edge lanes in every two-operand form, and every `(addend, n, m)` triple for `FMLA` and `FMLS`.
    #[test]
    fn vector_fp_edge_lanes_match_all_tiers() {
        for (op, esize, q) in VEC_FP_FORMS {
            let edges = fp_edges(esize);
            // Only FMLA and FMLS read `Vd`: one filler addend for the others.
            let addends = if op >= 4 { edges.clone() } else { vec![u64::MAX] };
            let cases: Vec<(u64, u64, u64)> = addends
                .iter()
                .flat_map(|&d| edges.iter().map(move |&n| (d, n)))
                .flat_map(|(d, n)| edges.iter().map(move |&m| (d, n, m)))
                .collect();
            let lanes = VecFp {
                op,
                esize,
                q,
                rd: 0,
                rn: 0,
                rm: 0,
            }
            .lanes() as usize;
            // Ten instructions a run, each with its own three registers.
            for run in cases.chunks(10 * lanes) {
                let mut v = [0u128; 32];
                let insts: Vec<VecFp> = run
                    .chunks(lanes)
                    .enumerate()
                    .map(|(k, chunk)| {
                        let rd = 3 * k as u8;
                        let inst = VecFp {
                            op,
                            esize,
                            q,
                            rd,
                            rn: rd + 1,
                            rm: rd + 2,
                        };
                        let lane = |i: u32| chunk[i as usize % chunk.len()];
                        v[usize::from(inst.rd)] = lanes_of(esize, |i| lane(i).0 & (u64::MAX >> (64 - esize)));
                        v[usize::from(inst.rn)] = lanes_of(esize, |i| lane(i).1);
                        v[usize::from(inst.rm)] = lanes_of(esize, |i| lane(i).2);
                        inst
                    })
                    .collect();
                check_vector_fp(&insts, v, "edge lanes");
            }
        }
    }

    /// Random chains of vector FP over edge lanes, mostly on `v0`-`v3` so that sources and destinations overlap
    /// within one block: model, interpreter, Tier-3 and Tier-4 agree bit for bit.
    #[test]
    fn random_vector_fp_chains_match_all_tiers() {
        let mut rng = Rng(0x5E17_3A3E_0000_0001);
        // Lanes run with: two NaNs, a signalling NaN, a subnormal, a default NaN from no NaN, inf * 0 and a quiet-NaN
        // addend, three NaNs.
        let mut seen = [0u32; 6];
        for case in 0..2_000 {
            let esize = if rng.next() & 1 == 0 { 32 } else { 64 };
            let forms: Vec<_> = VEC_FP_FORMS.into_iter().filter(|f| f.1 == esize).collect();
            let len = 1 + rng.next() % 8;
            let insts: Vec<VecFp> = (0..len)
                .map(|_| {
                    let (op, _, q) = forms[rng.next() as usize % forms.len()];
                    let mut reg = || (rng.next() % if rng.next().is_multiple_of(4) { 32 } else { 4 }) as u8;
                    let (rd, rn, rm) = (reg(), reg(), reg());
                    VecFp {
                        op,
                        esize,
                        q,
                        rd,
                        rn,
                        rm,
                    }
                })
                .collect();
            let mut v: [u128; 32] = std::array::from_fn(|_| lanes_of(esize, |_| edge_lane(&mut rng, esize)));
            // Half the cases start with inf * 0 under a quiet-NaN addend in one lane of the first instruction.
            if rng.next() & 1 == 0 {
                let first = insts[0];
                let (inf, quiet, _) = fp_bits(esize);
                let lane = rng.next() as u32 % first.lanes();
                let (n, m) = if rng.next() & 1 == 0 { (inf, 0) } else { (0, inf) };
                let mut plant = |r: u8, bits: u64| {
                    let shift = lane * esize;
                    let mask = u128::from(u64::MAX >> (64 - esize)) << shift;
                    v[usize::from(r)] = v[usize::from(r)] & !mask | u128::from(bits) << shift;
                };
                plant(first.rd, inf | quiet | 0xbeef);
                plant(first.rn, n);
                plant(first.rm, m);
            }
            let mut state = v;
            for inst in &insts {
                let (inf, quiet, abs) = fp_bits(esize);
                let is_nan = |v: u64| v & abs > inf;
                for i in 0..inst.lanes() {
                    let (acc, n, m) = inst.operands(&state, i);
                    let ops = || acc.into_iter().chain([n, m]);
                    let nans = ops().filter(|&v| is_nan(v)).count();
                    let inf_zero = (n & abs == inf && m & abs == 0) || (n & abs == 0 && m & abs == inf);
                    seen[0] += u32::from(nans == 2);
                    seen[1] += u32::from(ops().any(|v| is_nan(v) && v & quiet == 0));
                    seen[2] += u32::from(ops().any(|v| v & abs != 0 && v & abs < 2 * quiet));
                    let invalid = acc.is_none() && nans == 0 && is_nan(arm_two_operand(esize, inst.op, n, m));
                    seen[3] += u32::from(invalid);
                    seen[4] += u32::from(inf_zero && acc.is_some_and(|a| is_nan(a) && a & quiet != 0));
                    seen[5] += u32::from(nans == 3);
                }
                inst.model(&mut state);
            }
            check_vector_fp(&insts, v, &format!("case {case}"));
        }
        eprintln!("random vector FP: edge lanes {seen:?}");
        assert!(seen.iter().all(|&n| n > 200), "{seen:?}");
    }

    /// A hot vector FP loop must still see FPCR (#363's case for this family): each mode here changes a result.
    #[test]
    fn hot_vector_fp_loop_honours_fpcr() {
        let words = [
            0xd51b4408, // msr fpcr, x8
            0x4e21d442, // loop: fadd v2.4s, v2.4s, v1.4s
            0x6e21dc03, // fmul v3.4s, v0.4s, v1.4s
            0x6e25fc04, // fdiv v4.4s, v0.4s, v5.4s
            0x4ea1d4c6, // fsub v6.4s, v6.4s, v1.4s
            0x4e68d4e7, // fadd v7.2d, v7.2d, v8.2d
            0x4e21cc0a, // fmla v10.4s, v0.4s, v1.4s
            0x4ee8cceb, // fmls v11.2d, v7.2d, v8.2d
            0x2e25dc0c, // fmul v12.2s, v0.2s, v5.2s
            0x6e69fced, // fdiv v13.2d, v7.2d, v9.2d
            0xf1000442, // subs x2, x2, #1
            0x54fffec1, // b.ne loop
            0xd4000001, // svc #0
        ];
        let quad = |lanes: [u32; 4]| lanes_of(32, |i| u64::from(lanes[i as usize]));
        let pair = |lanes: [u64; 2]| lanes_of(64, |i| lanes[i as usize]);
        let mut default = None;
        // default, RP, RM, RZ, FZ, DN
        for fpcr in [0u64, 1 << 22, 2 << 22, 3 << 22, 1 << 24, 1 << 25] {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.write_x(8, fpcr);
            cpu.regs.write_x(2, 200);
            // 1.0, -1.0, a NaN with a payload, the smallest subnormal
            cpu.regs.v[0] = quad([0x3f80_0000, 0xbf80_0000, 0x7fc0_beef, 1]);
            cpu.regs.v[1] = quad([0x33c0_0000, 0x33c0_0000, 0x3f80_0000, 0x3f80_0000]); // 1.5 * 2^-24, 1.0
            cpu.regs.v[2] = quad([0x3f80_0000, 0xbf80_0000, 0x3f80_0000, 0x3f80_0000]);
            cpu.regs.v[5] = quad([0x4040_0000; 4]); // 3.0
            cpu.regs.v[6] = quad([0x3f80_0000, 0xbf80_0000, 0, 0]);
            cpu.regs.v[7] = pair([0x3ff0_0000_0000_0000, 0x7ff8_0000_dead_beef]);
            cpu.regs.v[8] = pair([0x3cb8_0000_0000_0000, 0x3ff0_0000_0000_0000]); // 1.5 * 2^-52
            cpu.regs.v[9] = pair([0x4008_0000_0000_0000; 2]); // 3.0
            cpu.regs.v[10] = quad([0x3f80_0000, 0xbf80_0000, 0x3f80_0000, 0x3f80_0000]);
            cpu.regs.v[11] = pair([0x3ff0_0000_0000_0000, 0xbff0_0000_0000_0000]);
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 100_000);
            let results = [2, 3, 4, 6, 7, 10, 11, 12, 13].map(|r| reference.v[r]);
            assert!(default != Some(results), "fpcr {fpcr:#x} changes nothing");
            default.get_or_insert(results);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 100_000), reference, "Tier-3, fpcr {fpcr:#x}");
            let (t4, engine) = run_tier4(cpu, mmu, 100_000);
            assert_eq!(t4, reference, "Tier-4, fpcr {fpcr:#x}");
            if fpcr == 0 {
                assert_eq!(engine.fallback_insns, 1, "all but the MSR runs natively");
                assert!(engine.native_insns > 1_000, "the loop runs natively");
            }
        }
    }

    /// Compiled FP raises no FPSR flags: once FPSR is tracked, lowering stops before vector FP too.
    #[test]
    fn vector_fp_raises_flags_once_fpsr_is_tracked() {
        // (word, every lane of v1): with infinity in v0, each is invalid (IOC)
        for (word, m) in [
            (0x4E21_D402, 0xff80_0000), // fadd v2.4s, v0.4s, v1.4s: inf + -inf
            (0x0E21_D402, 0xff80_0000), // fadd v2.2s, v0.2s, v1.2s: inf + -inf
            (0x4E21_CC02, 0),           // fmla v2.4s, v0.4s, v1.4s: inf * 0
        ] {
            // add x1, x1, #1; <word>; svc #0
            let (mut cpu, mut mmu) = setup(&[0x9100_0421, word, 0xD4000001]);
            let mut e = Tier4JitEngine::with_threshold(1);
            if e.unavailable.is_some() {
                return; // no native code on this host: nothing to compare
            }
            cpu.regs.v[0] = lanes_of(32, |_| 0x7f80_0000);
            cpu.regs.v[1] = lanes_of(32, |_| m);
            e.run_slice(&mut cpu, &mut mmu, 10);
            assert_eq!(
                (cpu.regs.fpsr, e.fallback_insns),
                (0, 0),
                "{word:08X}: compiled vector FP raises no flags"
            );
            cpu.fp_flags_tracked = true;
            cpu.regs.pc = CODE;
            e.run_slice(&mut cpu, &mut mmu, 10);
            assert!(e.blocks_invalidated > 0, "{word:08X}: the translation was dropped");
            assert_eq!(cpu.regs.fpsr, crate::cpu::softfp::IOC, "{word:08X}");
            assert_eq!(lower_block_with(CODE, &mmu, true, false).unwrap().insns, 3);
            assert_eq!(lower_block_with(CODE, &mmu, true, true).unwrap().insns, 1);
        }
    }

    /// Lanes of scalarised FP the instruction `word` compiles to.
    fn compiled_fp_lanes(word: u32) -> u32 {
        match decode(word) {
            Instruction::SimdVec4S { .. } => 4,
            Instruction::SimdVec2D { .. } => 2,
            Instruction::SimdFpThreeSame { double, q, .. } => (64 << u32::from(q)) / (32 << u32::from(double)),
            Instruction::SimdFpByElement { esize, q, scalar, .. } => ByElem {
                op: 0,
                esize: u32::from(esize),
                q,
                scalar,
                rd: 0,
                rn: 0,
                rm: 0,
                index: 0,
            }
            .lanes(),
            _ => 0,
        }
    }

    /// Vector FP shares the by-element lane budget: straight runs and blocks with back-edges, of each vector form and
    /// of vector and by-element forms mixed, are split, still run natively and match the interpreter.
    #[test]
    fn many_vector_fp_lanes_are_split_into_small_regions() {
        // `None` mixes the forms.
        for form in VEC_FP_FORMS.into_iter().map(Some).chain([None]) {
            let word = |i: u32| {
                let reg = |step, from| ((i * step + from) % 32) as u8;
                if form.is_none() && i.is_multiple_of(3) {
                    let (esize, q, scalar) = BY_ELEM_FORMS[(i / 3) as usize % BY_ELEM_FORMS.len()];
                    return ByElem {
                        op: 1,
                        esize,
                        q,
                        scalar,
                        rd: reg(7, 0),
                        rn: reg(11, 5),
                        rm: reg(13, 9),
                        index: (i % (128 / esize)) as u8,
                    }
                    .word();
                }
                let (op, esize, q) = form.unwrap_or(VEC_FP_FORMS[i as usize % VEC_FP_FORMS.len()]);
                VecFp {
                    op,
                    esize,
                    q,
                    rd: reg(7, 0),
                    rn: reg(11, 5),
                    rm: reg(13, 9),
                }
                .word()
            };
            // a straight run
            let mut straight: Vec<u32> = (0..248).map(word).collect();
            straight.push(0xD4000001); // svc #0
            // eight blocks, each ending in a `b.eq` (never taken) back to an earlier one
            let (mut loops, mut starts) = (Vec::new(), Vec::new());
            for block in 0..8 {
                starts.push(loops.len() as i64);
                loops.extend((0..31).map(|i| word(block * 31 + i)));
                let back = starts[block as usize / 2] - loops.len() as i64;
                loops.push(0x5400_0000 | (back as u32 & 0x7_FFFF) << 5);
            }
            loops.push(0xD4000001); // svc #0
            for words in [straight, loops] {
                let (mut cpu, mmu) = setup(&words);
                for (r, v) in cpu.regs.v.iter_mut().enumerate() {
                    *v = lanes_of(32, |i| u64::from(((r as u32 + i) as f32 / 7.0).to_bits()));
                }
                let case = format!("{form:?}, {} words", words.len());
                let mut lanes = 0;
                let first_block = words
                    .iter()
                    .take_while(|&&w| {
                        lanes += compiled_fp_lanes(w);
                        lanes <= 32
                    })
                    .count();
                assert_eq!(lower_block(CODE, &mmu).unwrap().insns, first_block, "{case}");
                let (c, m) = clone(&cpu, &mmu);
                let reference = run_interp(c, m, 1_000);
                let (t4, e) = run_tier4(cpu, mmu, 1_000);
                assert_eq!(t4, reference, "{case}");
                assert_eq!((e.fallback_insns, e.compile_failures), (0, 0), "{case}");
                assert!(e.native_insns > 0, "{case}");
                assert!(!e.blocks.is_empty(), "{case}");
                for translation in e.blocks.values() {
                    let compiled: u32 = translation
                        .ranges
                        .iter()
                        .flat_map(|&(start, end)| (start..end).step_by(4))
                        .map(|pc| compiled_fp_lanes(words[((pc - CODE) / 4) as usize]))
                        .sum();
                    assert!(compiled <= 32, "{compiled} lanes in one region, {case}");
                }
            }
        }
    }

    /// One budget for both families: whichever comes first, the instruction that would pass 32 lanes starts the next
    /// block.
    #[test]
    fn vector_and_by_element_fp_count_against_one_budget() {
        const FADD: u32 = 0x4E21_D402; // fadd v2.4s, v0.4s, v1.4s
        const FMUL: u32 = 0x4F81_9002; // fmul v2.4s, v0.4s, v1.s[0]
        const FMLA: u32 = 0x4E21_CC02; // fmla v2.4s, v0.4s, v1.4s
        let insns = |words: &[u32]| lower_block(CODE, &setup(words).1).unwrap().insns;
        for (first, then) in [(FADD, FMUL), (FMUL, FADD), (FMLA, FMUL), (FADD, FMLA)] {
            let mut words = vec![first; 4];
            words.extend([then; 4]);
            words.extend([first, 0xD4000001]);
            assert_eq!(insns(&words), 8);
        }
    }

    /// As for the by-element form: the code before a vector `FMLA` compiles on every host.
    #[test]
    fn vector_fmla_never_fails_a_block() {
        // add x1, x1, #1; fmla v2.4s, v0.4s, v1.4s; svc #0
        let (cpu, mmu) = setup(&[0x9100_0421, 0x4E21_CC02, 0xD4000001]);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 10);
        let (t4, e) = run_tier4(cpu, mmu, 10);
        assert_eq!(t4, reference);
        assert_eq!(e.compile_failures, 0);
        assert!(e.native_insns > 0, "the ADD must compile");
    }

    /// The other FP three-same operations, half precision and `FMLAL` stay in the interpreter.
    #[test]
    fn other_vector_fp_forms_are_not_lowered() {
        // faddp v0.4s, fabd v0.2d, fmax v0.4s, fminnm v0.2s, fcmeq v0.4s, fmulx v0.2d, frecps v0.4s,
        // fadd v0.4h, fmla v0.8h, fmlal v0.2s
        for word in [
            0x6E22_D420,
            0x6EE2_D420,
            0x4E22_F420,
            0x0EA2_C420,
            0x4E22_E420,
            0x4E62_DC20,
            0x4E22_FC20,
            0x0E42_1420,
            0x4E42_0C20,
            0x0E22_EC20,
        ] {
            assert!(
                matches!(
                    decode(word),
                    Instruction::SimdFpThreeSame { .. } | Instruction::SimdFpThreeSameHalf { .. }
                ),
                "{word:08X}"
            );
            let (_, mmu) = setup(&[word, 0xD4000001]);
            assert!(lower_block(CODE, &mmu).is_none(), "{word:08X}");
        }
    }

    /// A load through the Tier-4 bus must not copy a forked page; a store copies only the page it
    /// writes. This is the read-path half of fork's copy-on-write: `query_page` materialises, so
    /// loads must go through `query_page_read`.
    #[test]
    fn tier4_loads_do_not_materialise_a_forked_page_but_stores_do() {
        let mut parent = Memory::new();
        parent.map_range(DATA, 0x2000, Permission::READ_WRITE);
        parent.write_u32(DATA, 0x1122_3344).unwrap();
        let mut child = parent.clone();
        let page = DATA >> 12;
        assert!(
            parent
                .get_page(page)
                .unwrap()
                .shares_data_with(child.get_page(page).unwrap()),
            "a forked address space shares page bytes"
        );

        {
            let mut bus = MmuBus { mmu: &mut child };
            let mapping = bus.query_page_read(page).expect("the page is mapped");
            assert_eq!(&mapping.data[..4], &[0x44, 0x33, 0x22, 0x11]);
        }
        assert!(
            parent
                .get_page(page)
                .unwrap()
                .shares_data_with(child.get_page(page).unwrap()),
            "a load must not copy the page"
        );

        {
            let mut bus = MmuBus { mmu: &mut child };
            let mapping = bus.query_page(page).expect("the page is mapped");
            mapping.data[0] = 0xAA;
        }
        assert!(
            !parent
                .get_page(page)
                .unwrap()
                .shares_data_with(child.get_page(page).unwrap()),
            "a store copies the page it writes"
        );
        assert_eq!(parent.read_u8(DATA).unwrap(), 0x44);
        assert_eq!(child.read_u8(DATA).unwrap(), 0xAA);
    }

    /// A page held for direct loads keeps its bytes: a store copies the page instead of changing what is held, and a
    /// page that may not be read is never handed out.
    #[test]
    fn tier4_holds_only_readable_pages_and_never_sees_them_change() {
        let mut mmu = Memory::new();
        mmu.map_range(DATA, 0x1000, Permission::READ_WRITE);
        mmu.map_range(DATA + 0x1000, 0x1000, Permission::NONE);
        mmu.write_u8(DATA, 1).unwrap();
        let page = DATA >> 12;
        let mut bus = MmuBus { mmu: &mut mmu };
        assert!(bus.pin_page(page + 1).is_none(), "no read permission");
        assert!(bus.pin_page(page + 2).is_none(), "not mapped");
        let held = bus.pin_page(page).expect("a readable page");
        assert_eq!(held.bytes()[0], 1);
        bus.write(DATA, 1, 2).unwrap();
        assert_eq!(held.bytes()[0], 1, "what is held does not change");
        assert_eq!(bus.read(DATA, 1), Ok(2));
    }

    /// Loads read a held page and stores to it go through the bus, on an address space that shares its pages with a
    /// fork: the results are the interpreter's, and the other fork is untouched.
    #[test]
    fn tier4_held_pages_follow_stores_on_a_forked_address_space() {
        let words = [
            0xf940_0001, // ldr x1, [x0]
            0x9100_0421, // add x1, x1, #1
            0xf900_0001, // str x1, [x0]
            0xf940_0002, // ldr x2, [x0]
            0x8b02_0063, // add x3, x3, x2
            0xf940_0805, // ldr x5, [x0, #16]
            0x8b05_0063, // add x3, x3, x5
            0xf100_0484, // subs x4, x4, #1
            0x54ff_ff01, // b.ne .-32
            0xd400_0001, // svc #0
        ];
        let start = || {
            let (mut cpu, mmu) = setup(&words);
            cpu.regs.write_x(0, DATA);
            cpu.regs.write_x(4, 200);
            (cpu, mmu)
        };
        let (_, mut parent) = start();
        parent.write_u64(DATA, 5).unwrap();
        parent.write_u64(DATA + 16, 7).unwrap();
        let want = run_interp(start().0, parent.clone(), 10_000);
        let (got, engine) = run_tier4(start().0, parent.clone(), 10_000);
        assert_eq!(got, want);
        assert!(engine.native_insns > 0, "the loop ran as compiled code");
        assert_eq!(parent.read_u64(DATA).unwrap(), 5, "the other fork keeps its bytes");
    }

    #[test]
    fn tier4_lends_only_writable_data_pages_and_takes_them_back() {
        let mut mmu = Memory::new();
        mmu.map_range(DATA, 0x1000, Permission::READ_WRITE);
        mmu.map_range(DATA + 0x1000, 0x1000, Permission::READ_ONLY);
        mmu.map_range(DATA + 0x2000, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.mark_code_range(DATA + 0x2000, DATA + 0x3000);
        mmu.write_u8(DATA, 1).unwrap();
        let fork = mmu.clone();
        let page = DATA >> 12;
        let mut bus = MmuBus { mmu: &mut mmu };
        assert!(bus.lend_page(page + 1).is_none(), "read-only");
        assert!(bus.lend_page(page + 2).is_none(), "holds code");
        assert!(bus.lend_page(page + 3).is_none(), "not mapped");
        let mut lent = bus.lend_page(page).expect("a writable page");
        let bytes = Rc::get_mut(&mut lent).expect("the only reference").bytes_mut();
        assert_eq!(bytes[0], 1);
        bytes[0] = 2;
        assert_eq!(bus.check_write(DATA, 8), Ok(()), "permissions stay with the memory");
        bus.return_page(page, lent);
        assert_eq!(bus.read(DATA, 1), Ok(2));
        assert_eq!(fork.read_u8(DATA).unwrap(), 1, "the fork keeps its bytes");
    }

    /// Stores of every width, a pair and a store across two pages, to pages shared with a fork: the guest sees what
    /// it does under the interpreter, the bytes left in memory included, and the fork sees none of it.
    #[test]
    fn tier4_stores_to_lent_pages_match_the_interpreter() {
        let words = [
            0xf900_0001, // str x1, [x0]
            0x3900_2401, // strb w1, [x0, #9]
            0x7900_1801, // strh w1, [x0, #12]
            0xb900_1001, // str w1, [x0, #16]
            0xa901_8801, // stp x1, x2, [x0, #24]
            0xf900_00a1, // str x1, [x5]
            0xf940_0006, // ldr x6, [x0]
            0xf940_00a7, // ldr x7, [x5]
            0x8b06_0063, // add x3, x3, x6
            0x8b07_0063, // add x3, x3, x7
            0x9100_0421, // add x1, x1, #1
            0xf100_0484, // subs x4, x4, #1
            0x54ff_fe81, // b.ne .-48
            0xd400_0001, // svc #0
        ];
        let start = || {
            let (mut cpu, mut mmu) = setup(&words);
            mmu.map_range(DATA + 0x1000, 0x1000, Permission::READ_WRITE);
            cpu.regs.write_x(0, DATA);
            cpu.regs.write_x(1, 0x0102_0304_0506_0708);
            cpu.regs.write_x(2, 0x1112_1314_1516_1718);
            cpu.regs.write_x(4, 200);
            cpu.regs.write_x(5, DATA + 0xffc);
            (cpu, mmu)
        };
        let (_, mut parent) = start();
        parent.write_u64(DATA, 5).unwrap();
        parent.write_u64(DATA + 0x1100, 6).unwrap();
        let want = run_interp(start().0, parent.clone(), 10_000);
        let (got, engine) = run_tier4(start().0, parent.clone(), 10_000);
        assert_eq!(got, want);
        assert!(engine.native_insns > 0, "the loop ran as compiled code");
        assert_eq!(parent.read_u64(DATA).unwrap(), 5, "the other fork keeps its bytes");
    }

    #[test]
    fn fallback_histogram_tracks_unsupported_variants_and_conserves_total() {
        // Loop 4 times over crc32b w0, w0, w1 (untranslated) so Tier-4 compiles surrounding code and falls back on Crc32.
        let words = [
            0x1ac1_4000u32, // crc32b w0, w0, w1
            0x6e22_8c20,    // cmeq v0.16b, v1.16b, v2.16b
            0x0e20_5820,    // cnt v0.8b, v1.8b
            0x2f08_a420,    // uxtl v0.8h, v1.8b
            0x7100_0442,    // subs w2, w2, #1
            0x54ff_ff61,    // b.ne -20
            0xd400_0001,    // svc #0
        ];
        let (mut cpu, mmu) = setup(&words);
        cpu.regs.x[0] = 0xdead_beef;
        cpu.regs.x[1] = 0x41;
        cpu.regs.x[2] = 8;
        let mut engine = Tier4JitEngine::with_threshold(1).with_fallback_tracking(true);
        let out = run_engine(|c, m, n| engine.run_slice(c, m, n), cpu, mmu, 100);
        assert!(matches!(out.exit, BlockExit::Svc { svc_id: 0 }));
        let hist = engine.fallback_histogram();
        let total: u64 = hist.iter().map(|&(_, _, insns)| insns).sum();
        assert_eq!(total, engine.fallback_insns, "histogram must conserve fallback_insns");
        assert!(
            hist.iter()
                .any(|&(name, events, insns)| name == "Crc32" && events > 0 && insns > 0),
            "expected Crc32 in fallback histogram: {hist:?}"
        );
        // Variants that cover many operations are keyed by op, so the ranking says which one is hot.
        for name in ["SimdThreeSame.Cmeq", "SimdTwoMisc.Cnt", "SimdShiftImm.Ushll"] {
            assert!(
                hist.iter().any(|&(n, events, _)| n == name && events > 0),
                "expected {name} in fallback histogram: {hist:?}"
            );
        }
        // DataProc1 is lowered natively today, so check its key at the source.
        assert_eq!(decode(0x5ac0_1020).variant_name(), "DataProc1.Clz"); // clz w0, w1
    }

    #[test]
    fn fallback_histogram_disabled_by_default() {
        let words = [0x1ac1_4000u32, 0xd400_0001]; // crc32b w0, w0, w1; svc #0
        let (cpu, mmu) = setup(&words);
        let mut engine = Tier4JitEngine::with_threshold(1).with_fallback_tracking(false);
        let _ = run_engine(|c, m, n| engine.run_slice(c, m, n), cpu, mmu, 20);
        assert!(engine.fallback_histogram().is_empty());
    }

    #[test]
    fn add_sub_carry_matches_interpreter() {
        let words = [
            0x1a01_0003u32, // adc w3, w0, w1
            0x3a01_0004,    // adcs w4, w0, w1
            0x5a01_0005,    // sbc w5, w0, w1
            0x7a01_0006,    // sbcs w6, w0, w1
            0x9a01_0007,    // adc x7, x0, x1
            0xba01_0008,    // adcs x8, x0, x1
            0xda01_0009,    // sbc x9, x0, x1
            0xfa01_000a,    // sbcs x10, x0, x1
            0xba01_001f,    // adcs xzr, x0, x1
            0x7a01_001f,    // sbcs wzr, w0, w1
            // Chained 128-bit add (x12:x11) = (x0:x1) + (x2:x13)
            0xab02_002b, // adds x11, x1, x2
            0xba0d_000c, // adcs x12, x0, x13
            0xd400_0001, // svc #0
        ];
        let cases = [
            (0u64, 0u64, false),
            (0, u64::MAX, true),
            (u64::MAX, 0, true),
            (u64::MAX, u64::MAX, true),
            (i32::MAX as u64, 0, true),
            (i32::MIN as u64, 1, false),
            (i64::MAX as u64, 0, true),
            (i64::MIN as u64, 0, false),
            (0xdead_beef_0000_0001, 0x1234_5678_ffff_ffff, true),
        ];
        for (x0, x1, carry) in cases {
            let engine = check_all_tiers(&words, |c| {
                c.regs.x[0] = x0;
                c.regs.x[1] = x1;
                c.regs.x[2] = x0 ^ 0xffff_ffff_0000_0001;
                c.regs.x[13] = x1 ^ 1;
                c.regs.pstate.c = carry;
                c.regs.pstate.n = !carry;
                c.regs.pstate.z = carry;
                c.regs.pstate.v = !carry;
            });
            assert_eq!(engine.fallback_insns, 0, "x0={x0:#x} x1={x1:#x} c={carry}");
        }
    }

    /// One instruction per run, so every result and every NZCV is compared.
    #[test]
    fn flag_setting_carry_matches_interpreter_per_instruction() {
        const EDGES: [u64; 8] = [
            0,
            1,
            u64::MAX,
            0x7fff_ffff,
            0x8000_0000,
            i64::MAX as u64,
            i64::MIN as u64,
            0xdead_beef_ffff_ffff,
        ];
        for op in [0x3a00_0000u32, 0x7a00_0000, 0xba00_0000, 0xfa00_0000] {
            // rd, rn, rm: plain, XZR destination, XZR first, XZR second, XZR both, all aliased.
            for (rd, rn, rm) in [(3, 0, 1), (31, 0, 1), (3, 31, 1), (3, 0, 31), (3, 31, 31), (0, 0, 0)] {
                let word = op | (rm << 16) | (rn << 5) | rd;
                for x0 in EDGES {
                    for x1 in EDGES {
                        for carry in [false, true] {
                            let engine = check_all_tiers(&[word, 0xd400_0001], |c| {
                                c.regs.x[0] = x0;
                                c.regs.x[1] = x1;
                                c.regs.x[3] = u64::MAX;
                                c.regs.pstate.c = carry;
                                c.regs.pstate.n = !carry;
                                c.regs.pstate.z = !carry;
                                c.regs.pstate.v = !carry;
                            });
                            assert_eq!(engine.fallback_insns, 0, "{word:#010x} x0={x0:#x} x1={x1:#x}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn data_proc1_matches_interpreter() {
        let words = [
            0x5ac0_0002u32, // rbit w2, w0
            0x5ac0_0403,    // rev16 w3, w0
            0x5ac0_0804,    // rev w4, w0
            0x5ac0_1005,    // clz w5, w0
            0x5ac0_1406,    // cls w6, w0
            0xdac0_0007,    // rbit x7, x0
            0xdac0_0408,    // rev16 x8, x0
            0xdac0_0809,    // rev32 x9, x0
            0xdac0_0c0a,    // rev x10, x0
            0xdac0_100b,    // clz x11, x0
            0xdac0_140c,    // cls x12, x0
            0xd400_0001,    // svc #0
        ];
        let cases = [
            0u64,
            1,
            u64::MAX,
            1u64 << 31,
            1u64 << 63,
            i64::MAX as u64,
            i64::MIN as u64,
            0x0123_4567_89ab_cdef,
            0xffff_ffff_0000_0000,
            0x0000_0000_8000_0000,
        ];
        for x0 in cases {
            let engine = check_all_tiers(&words, |c| {
                c.regs.x[0] = x0;
                for r in 2..=12 {
                    c.regs.x[r] = u64::MAX;
                }
            });
            assert_eq!(engine.fallback_insns, 0, "x0={x0:#x}");
        }
    }

    #[test]
    fn count_leading_bits_matches_interpreter() {
        let words = [
            0x5ac0_1002u32, // clz w2, w0
            0x5ac0_1403,    // cls w3, w0
            0xdac0_1004,    // clz x4, x0
            0xdac0_1405,    // cls x5, x0
            0x5ac0_13e6,    // clz w6, wzr
            0x5ac0_17e7,    // cls w7, wzr
            0xdac0_13e8,    // clz x8, xzr
            0xdac0_17e9,    // cls x9, xzr
            0x5ac0_101f,    // clz wzr, w0
            0xdac0_141f,    // cls xzr, x0
            0xdac0_1000,    // clz x0, x0
            0xd400_0001,    // svc #0
        ];
        // Every leading-run length, with and without lower bits set, and both signs.
        let mut cases = vec![0, u64::MAX];
        for bit in 0..64 {
            let one = 1u64 << bit;
            for v in [one, one | (one - 1), one | (0x5555_5555_5555_5555 & (one - 1))] {
                cases.extend([v, !v]);
            }
        }
        for x0 in cases {
            let engine = check_all_tiers(&words, |c| {
                c.regs.x[0] = x0;
                for r in 2..=9 {
                    c.regs.x[r] = u64::MAX;
                }
            });
            assert_eq!(engine.fallback_insns, 0, "x0={x0:#x}");
        }
    }

    #[test]
    fn multiply_long_and_high_match_interpreter_with_zero_fallback() {
        let words = [
            0x9b21_0804u32, // smaddl x4, w0, w1, x2
            0x9b21_8805,    // smsubl x5, w0, w1, x2
            0x9ba1_0806,    // umaddl x6, w0, w1, x2
            0x9ba1_8807,    // umsubl x7, w0, w1, x2
            0x9b41_7c08,    // smulh x8, x0, x1
            0x9bc1_7c09,    // umulh x9, x0, x1
            0xd400_0001,    // svc #0
        ];
        let cases = [
            (0u64, 0u64, 0u64),
            (u64::MAX, u64::MAX, 42),
            (
                i32::MIN as u32 as u64 | 0xdead_beef_0000_0000,
                i32::MIN as u32 as u64,
                1,
            ),
            (i64::MIN as u64, 2, 0x1234_5678_9abc_def0),
            (i64::MAX as u64, i64::MIN as u64, u64::MAX),
            (0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210, 0x55aa_55aa_55aa_55aa),
        ];
        for (x0, x1, x2) in cases {
            let engine = check_all_tiers(&words, |c| {
                c.regs.x[0] = x0;
                c.regs.x[1] = x1;
                c.regs.x[2] = x2;
            });
            assert_eq!(engine.fallback_insns, 0, "x0={x0:#x} x1={x1:#x} x2={x2:#x}");
        }
    }

    #[test]
    fn load_literal_matches_interpreter_with_zero_fallback() {
        let lit = |opc: u32, simd: u32, byte_off: i32, rt: u32| -> u32 {
            let imm19 = ((byte_off >> 2) as u32) & 0x7_ffff;
            (opc << 30) | (0b011 << 27) | (simd << 26) | (imm19 << 5) | rt
        };
        // Layout:
        //  0: b +8 (skip backward literal at +4)
        //  4: backward u32 literal 0x8000_1234
        //  8: ldr w0, [pc, -4]   -> reads +4
        // 12: ldr x1, [pc, +28]  -> reads +40 (8 bytes)
        // 16: ldrsw x2, [pc, -12]-> reads +4 (sign-extended to 0xffff_ffff_8000_1234)
        // 20: ldr s3, [pc, -16]  -> reads +4 (zero-extends upper bits of v3)
        // 24: ldr d4, [pc, +16]  -> reads +40 (8 bytes, zeros upper 64 bits of v4)
        // 28: ldr q5, [pc, +20]  -> reads +48 (16 bytes)
        // 32: svc #0
        // 36: padding
        // 40..48: u64 literal
        // 48..64: u128 literal
        let words = [
            0x1400_0002u32,    // b +8
            0x8000_1234,       // literal at +4
            lit(0, 0, -4, 0),  // ldr w0, -4
            lit(1, 0, 28, 1),  // ldr x1, +28
            lit(2, 0, -12, 2), // ldrsw x2, -12
            lit(0, 1, -16, 3), // ldr s3, -16
            lit(1, 1, 16, 4),  // ldr d4, +16
            lit(2, 1, 20, 5),  // ldr q5, +20
            0xd400_0001,       // svc #0
            0,                 // padding at +36
            0x89ab_cdef,       // lo of +40
            0x0123_4567,       // hi of +40
            0x1111_2222,       // word 0 of +48
            0x3333_4444,       // word 1 of +48
            0x5555_6666,       // word 2 of +48
            0x7777_8888,       // word 3 of +48
        ];
        let engine = check_all_tiers(&words, |c| {
            c.regs.x[0] = u64::MAX;
            c.regs.x[1] = u64::MAX;
            c.regs.x[2] = u64::MAX;
            c.regs.v[3] = u128::MAX;
            c.regs.v[4] = u128::MAX;
            c.regs.v[5] = u128::MAX;
        });
        assert_eq!(engine.fallback_insns, 0, "expected 0 fallback insns");

        // Faulting unmapped literal load preserves exact PC on Tier-4.
        let fault_words = [lit(1, 0, -0x2000, 0), 0xd400_0001];
        let (cpu, mmu) = setup(&fault_words);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 10);
        assert_eq!(reference.exit, BlockExit::Fault { pc: CODE });
        let (out, _) = run_tier4(cpu, mmu, 10);
        assert_eq!(out, reference);
    }

    fn byte_pattern(len: u32) -> Vec<u8> {
        (0..len).map(|i| (i.wrapping_mul(0x9E37_79B1) >> 24) as u8).collect()
    }

    /// [`check_all_tiers`] for guest memory accesses: the data page holds a byte pattern, every V register
    /// starts all-ones, faults are compared too, and Tier-4 must not fall back to Tier-3 at all.
    fn vector_mem_all_tiers(words: &[u32], init: impl Fn(&mut Cpu)) -> (Outcome, Tier4JitEngine) {
        let (mut cpu, mut mmu) = setup(words);
        mmu.write_bytes(DATA, &byte_pattern(0x1000)).unwrap();
        cpu.regs.v = [u128::MAX; 32];
        init(&mut cpu);
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 1_000);
        let (c, m) = clone(&cpu, &mmu);
        assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, {words:08X?}");
        let (t4, engine) = run_tier4(cpu, mmu, 1_000);
        assert_eq!(t4, reference, "Tier-4, {words:08X?}");
        assert_eq!(engine.fallback_insns, 0, "{words:08X?}");
        (reference, engine)
    }

    /// A distinct value in every V register, so a store shows which register and how many bytes it wrote.
    fn distinct_v(cpu: &mut Cpu) {
        for (i, v) in cpu.regs.v.iter_mut().enumerate() {
            *v = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210u128.rotate_left(5 * i as u32) ^ i as u128;
        }
    }

    #[test]
    fn vector_loads_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0x3C401020, // ldur b0, [x1, #1]
            0x7C401021, // ldur h1, [x1, #1]
            0xBC5FD022, // ldur s2, [x1, #-3]
            0xFC405023, // ldur d3, [x1, #5]
            0x3CC07024, // ldur q4, [x1, #7]
            0x3C401425, // ldr b5, [x1], #1
            0x7C402C26, // ldr h6, [x1, #2]!
            0xBC5FD427, // ldr s7, [x1], #-3
            0xFC408C28, // ldr d8, [x1, #8]!
            0x3CC10429, // ldr q9, [x1], #16
            0x3D400C2A, // ldr b10, [x1, #3]
            0x7D400C2B, // ldr h11, [x1, #6]
            0x3C62682C, // ldr b12, [x1, x2]
            0x7C62782D, // ldr h13, [x1, x2, lsl #1]
            0xBC64482E, // ldr s14, [x1, w4, uxtw]
            0xFC64582F, // ldr d15, [x1, w4, uxtw #3]
            0x3CE3C830, // ldr q16, [x1, w3, sxtw]
            0x7C63D831, // ldr h17, [x1, w3, sxtw #1]
            0xBC65E832, // ldr s18, [x1, x5, sxtx]
            0xFC65F833, // ldr d19, [x1, x5, sxtx #3]
            0x3CE27834, // ldr q20, [x1, x2, lsl #4]
            0x3CE45835, // ldr q21, [x1, w4, uxtw #4]
            0xFC7F6836, // ldr d22, [x1, xzr]
            0xBC627837, // ldr s23, [x1, x2, lsl #2]
            0x3CDF03F8, // ldur q24, [sp, #-16]
            0xFC4107F9, // ldr d25, [sp], #16
            0xBC5F8FFA, // ldr s26, [sp, #-8]!
            0x7D4017FB, // ldr h27, [sp, #10]
            0x3C626BFC, // ldr b28, [sp, x2]
            0x3CDE0FFD, // ldr q29, [sp, #-32]!
            0x3C64483E, // ldr b30, [x1, w4, uxtw]
            0x3C62E83F, // ldr b31, [x1, x2, sxtx]
            0xD4000001, // svc #0
        ];
        vector_mem_all_tiers(&words, |c| {
            c.regs.x[1] = DATA + 0x200;
            c.regs.x[2] = 8;
            // The upper halves must be ignored by SXTW and UXTW.
            c.regs.x[3] = 0x1234_5678_ffff_fff8;
            c.regs.x[4] = 0xabcd_0000_0000_0004;
            c.regs.x[5] = -8i64 as u64;
        });
    }

    #[test]
    fn vector_load_pairs_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0x2D400420, // ldp s0, s1, [x1]
            0x6D7F0C22, // ldp d2, d3, [x1, #-16]
            0xAD411424, // ldp q4, q5, [x1, #32]
            0x2C409C26, // ldnp s6, s7, [x1, #4]
            0x6C40A428, // ldnp d8, d9, [x1, #8]
            0xAC7F2C2A, // ldnp q10, q11, [x1, #-32]
            0x2CC1342C, // ldp s12, s13, [x1], #8
            0x6DC13C2E, // ldp d14, d15, [x1, #16]!
            0xACFF4430, // ldp q16, q17, [x1], #-32
            0x2DFF4C32, // ldp s18, s19, [x1, #-8]!
            0x6CFF5434, // ldp d20, d21, [x1], #-16
            0xADC15C36, // ldp q22, q23, [x1, #32]!
            0x2CC267F8, // ldp s24, s25, [sp], #16
            0x6DFF6FFA, // ldp d26, d27, [sp, #-16]!
            0xAD4177FC, // ldp q28, q29, [sp, #32]
            0xACC27FFE, // ldp q30, q31, [sp], #64
            0xD4000001, // svc #0
        ];
        vector_mem_all_tiers(&words, |c| c.regs.x[1] = DATA + 0x200);
    }

    #[test]
    fn vector_stores_up_to_8_bytes_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0x3C001020, // stur b0, [x1, #1]
            0x7C003021, // stur h1, [x1, #3]
            0xBC007022, // stur s2, [x1, #7]
            0xFC00D023, // stur d3, [x1, #13]
            0x3C020424, // str b4, [x1], #32
            0x7C002C25, // str h5, [x1, #2]!
            0xBC006426, // str s6, [x1], #6
            0xFC008C27, // str d7, [x1, #8]!
            0x3D008028, // str b8, [x1, #32]
            0x7D004429, // str h9, [x1, #34]
            0x3C22682A, // str b10, [x1, x2]
            0x7C22782B, // str h11, [x1, x2, lsl #1]
            0xBC24582C, // str s12, [x1, w4, uxtw #2]
            0xFC24582D, // str d13, [x1, w4, uxtw #3]
            0x7C23C82E, // str h14, [x1, w3, sxtw]
            0xBC25E82F, // str s15, [x1, x5, sxtx]
            0xFC23D830, // str d16, [x1, w3, sxtw #3]
            0x3C226BF1, // str b17, [sp, x2]
            0xFC1D83F2, // stur d18, [sp, #-40]
            0xBC0107F3, // str s19, [sp], #16
            0xFC1F0FF4, // str d20, [sp, #-16]!
            0x7D002BF5, // str h21, [sp, #20]
            0xD4000001, // svc #0
        ];
        vector_mem_all_tiers(&words, |c| {
            distinct_v(c);
            c.regs.x[1] = DATA + 0x200;
            c.regs.x[2] = 8;
            c.regs.x[3] = 0x1234_5678_ffff_fff8;
            c.regs.x[4] = 0xabcd_0000_0000_0004;
            c.regs.x[5] = -80i64 as u64;
        });
    }

    /// S and D store pairs, including the same register twice.
    #[test]
    fn vector_store_pairs_up_to_8_bytes_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0x2D000420, // stp s0, s1, [x1]
            0x6D010C22, // stp d2, d3, [x1, #16]
            0x2D041024, // stp s4, s4, [x1, #32]
            0x6D031425, // stp d5, d5, [x1, #48]
            0x2C081C26, // stnp s6, s7, [x1, #64]
            0x6C052428, // stnp d8, d9, [x1, #80]
            0x2D8C2C2A, // stp s10, s11, [x1, #96]!
            0x6C82342C, // stp d12, d13, [x1], #32
            0x2CBF3C2E, // stp s14, s15, [x1], #-8
            0x6D884430, // stp d16, d17, [x1, #128]!
            0x6DBE4FF2, // stp d18, d19, [sp, #-32]!
            0x2C8657F4, // stp s20, s21, [sp], #48
            0x6D015BF6, // stp d22, d22, [sp, #16]
            0xD4000001, // svc #0
        ];
        vector_mem_all_tiers(&words, |c| {
            distinct_v(c);
            c.regs.x[1] = DATA + 0x200;
        });
    }

    /// `movz x9, #1` then the one access `word` of `size` bytes, its first byte `short` bytes less than
    /// `size` before the end of the data page: `short == 0` is in bounds, anything else faults.
    fn access_at_page_end(word: u32, size: u64, short: u64, pre_offset: u64) -> Outcome {
        let words = [0xD2800029, word, 0xD4000001];
        let x1 = DATA + 0x1000 - size + short - pre_offset;
        let (out, _) = vector_mem_all_tiers(&words, |c| {
            distinct_v(c);
            c.regs.x[1] = x1;
            c.regs.x[2] = 0;
        });
        if short == 0 {
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{word:08X}");
        } else {
            assert_eq!(out.exit, BlockExit::Fault { pc: CODE + 4 }, "{word:08X} short {short}");
            assert_eq!(out.x[1], x1, "{word:08X}: a faulting access must not write back");
        }
        out
    }

    #[test]
    fn vector_single_access_faults_match_all_tiers() {
        // (word, bytes accessed, pre-index offset)
        #[rustfmt::skip]
        let cases = [
            (0x3C400020, 1, 0),   // ldur b0, [x1]
            (0x7C400020, 2, 0),   // ldur h0, [x1]
            (0xBC400020, 4, 0),   // ldur s0, [x1]
            (0xFC400020, 8, 0),   // ldur d0, [x1]
            (0x3CC00020, 16, 0),  // ldur q0, [x1]
            (0x3CC10420, 16, 0),  // ldr q0, [x1], #16
            (0xFC408C20, 8, 8),   // ldr d0, [x1, #8]!
            (0xBC626820, 4, 0),   // ldr s0, [x1, x2]
            (0x7D400C20, 2, 6),   // ldr h0, [x1, #6]
            (0x3C000020, 1, 0),   // stur b0, [x1]
            (0x7C000020, 2, 0),   // stur h0, [x1]
            (0xBC000020, 4, 0),   // stur s0, [x1]
            (0xFC000020, 8, 0),   // stur d0, [x1]
            (0xFC008420, 8, 0),   // str d0, [x1], #8
            (0xBC004C20, 4, 4),   // str s0, [x1, #4]!
            (0x7C226820, 2, 0),   // str h0, [x1, x2]
        ];
        for (word, size, pre) in cases {
            for short in 0..=size {
                access_at_page_end(word, size, short, pre);
            }
        }
    }

    /// Unlike integer `LDP`, a vector load pair writes its first register before it reads the second
    /// (each register all or nothing). A store pair that faults writes neither element, as on a Neoverse N2.
    #[test]
    fn vector_pair_faults_match_all_tiers() {
        // (word, bytes per register, pre-index offset)
        #[rustfmt::skip]
        let cases = [
            (0x2D400420, 4, 0),   // ldp s0, s1, [x1]
            (0x6D400420, 8, 0),   // ldp d0, d1, [x1]
            (0xAD400420, 16, 0),  // ldp q0, q1, [x1]
            (0x6CC10420, 8, 0),   // ldp d0, d1, [x1], #16
            (0xADC10420, 16, 32), // ldp q0, q1, [x1, #32]!
            (0x2D000420, 4, 0),   // stp s0, s1, [x1]
            (0x6D000420, 8, 0),   // stp d0, d1, [x1]
            (0x6C810420, 8, 0),   // stp d0, d1, [x1], #16
            (0x2D810420, 4, 8),   // stp s0, s1, [x1, #8]!
        ];
        for (word, size, pre) in cases {
            for short in 0..=2 * size {
                let out = access_at_page_end(word, 2 * size, short, pre);
                let is_load = word & (1 << 22) != 0;
                if short == 0 {
                    continue;
                }
                let first_fits = short <= size;
                if is_load {
                    let mut untouched = Cpu::new();
                    distinct_v(&mut untouched);
                    let (v0, v1) = (untouched.regs.v[0], untouched.regs.v[1]);
                    assert_eq!(out.v[0] != v0, first_fits, "{word:08X} short {short}: first register");
                    assert_eq!(out.v[1], v1, "{word:08X} short {short}: second register");
                } else {
                    let in_bounds = access_at_page_end(word, 2 * size, 0, pre);
                    let at = (0x1000 - 2 * size + short) as usize;
                    // Nothing from the store's first byte to the end of the page changed.
                    let untouched = vector_mem_all_tiers(&[0xD4000001], distinct_v).0;
                    assert_eq!(
                        out.data[at..0x1000],
                        untouched.data[at..0x1000],
                        "{word:08X} short {short}"
                    );
                    assert_ne!(
                        in_bounds.data, untouched.data,
                        "{word:08X}: the store changes memory when it fits"
                    );
                }
            }
        }
    }

    /// `rt1 == rt2` is unallocated for a load pair: it faults and loads nothing.
    #[test]
    fn vector_load_pair_into_one_register_faults_all_tiers() {
        // movz x9, #1; ldp d0, d0, [x1]; svc #0
        let (mut cpu, mmu) = setup(&[0xD2800029, 0x6D400020, 0xD4000001]);
        cpu.regs.x[1] = DATA;
        let (c, m) = clone(&cpu, &mmu);
        let reference = run_interp(c, m, 100);
        assert_eq!(reference.exit, BlockExit::Fault { pc: CODE + 4 });
        let (c, m) = clone(&cpu, &mmu);
        assert_eq!(run_tier3(c, m, 100), reference);
        assert_eq!(run_tier4(cpu, mmu, 100).0, reference);
    }

    /// A vector store over the instructions that follow it: they must run as stored, and a writeback on
    /// the storing instruction must survive leaving the translation.
    #[test]
    fn vector_store_into_translated_code_is_seen() {
        const MOV2: u128 = 0xD280_0040; // movz x0, #2
        const MOV3: u128 = 0xD280_0063; // movz x3, #3
        const SVCS: u128 = 0xD400_0001_D400_0001; // the two `svc #0`, stored back by the `stp d` cases
        const BOTH: u128 = MOV2 | MOV3 << 32;
        const ALL: u128 = BOTH | SVCS << 64;
        // (store, x2 offset before, x2 offset after, v0, v1, x3 at the end)
        #[rustfmt::skip]
        let cases: [(u32, u64, u64, u128, u128, u64); 18] = [
            (0xBC000040, 8, 8, MOV2, 0, 0),     // stur s0, [x2]
            (0xBC004440, 8, 12, MOV2, 0, 0),    // str s0, [x2], #4
            (0xBC004C40, 4, 8, MOV2, 0, 0),     // str s0, [x2, #4]!
            (0xBC3F6840, 8, 8, MOV2, 0, 0),     // str s0, [x2, xzr]
            (0x3C000040, 8, 8, 0x40, 0, 0),     // stur b0, [x2]
            (0x7C000040, 8, 8, 0x40, 0, 0),     // stur h0, [x2]
            (0xFC000040, 8, 8, BOTH, 0, 3),     // stur d0, [x2]
            (0xFC008440, 8, 16, BOTH, 0, 3),    // str d0, [x2], #8
            (0x2D000440, 8, 8, MOV2, MOV3, 3),  // stp s0, s1, [x2]
            (0x6D000440, 8, 8, BOTH, SVCS, 3),  // stp d0, d1, [x2]
            (0x6C810440, 8, 24, BOTH, SVCS, 3), // stp d0, d1, [x2], #16
            (0x3C800040, 8, 8, ALL, 0, 3),      // stur q0, [x2]
            (0x3C810440, 8, 24, ALL, 0, 3),     // str q0, [x2], #16
            (0x3C810C40, -8i64 as u64, 8, ALL, 0, 3), // str q0, [x2, #16]!
            (0x3CBF6840, 8, 8, ALL, 0, 3),      // str q0, [x2, xzr]
            (0xAD000440, 8, 8, ALL, 0, 3),      // stp q0, q1, [x2]
            (0xAC810440, 8, 40, ALL, 0, 3),     // stp q0, q1, [x2], #32
            (0xADBF0440, 40, 8, ALL, 0, 3),     // stp q0, q1, [x2, #-32]!
        ];
        for (store, before, after, v0, v1, x3) in cases {
            #[rustfmt::skip]
            let words = [
                0xD2800000, // movz x0, #0
                store,
                0xD2800020, // movz x0, #1   (patched to #2)
                0xD503201F, // nop           (patched to movz x3, #3 when 8 bytes are stored)
                0xD4000001, // svc #0
                0xD4000001, // svc #0
            ];
            let (out, engine) = vector_mem_all_tiers(&words, |c| {
                c.regs.x[2] = CODE.wrapping_add(before);
                c.regs.v[0] = v0;
                c.regs.v[1] = v1;
            });
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{store:08X}");
            assert_eq!((out.x[0], out.x[3]), (2, x3), "{store:08X}: ran the old instructions");
            assert_eq!(out.x[2], CODE + after, "{store:08X}: writeback");
            assert!(engine.blocks_invalidated >= 1, "{store:08X}");
        }
    }

    #[test]
    fn vector_q_stores_match_all_tiers() {
        #[rustfmt::skip]
        let words = [
            0x3C801020, // stur q0, [x1, #1]
            0x3C830421, // str q1, [x1], #48
            0x3C810C22, // str q2, [x1, #16]!
            0x3CA26823, // str q3, [x1, x2]
            0x3CA27824, // str q4, [x1, x2, lsl #4]
            0x3CA44825, // str q5, [x1, w4, uxtw]
            0x3CA45826, // str q6, [x1, w4, uxtw #4]
            0x3CA3C827, // str q7, [x1, w3, sxtw]
            0x3CA3D828, // str q8, [x1, w3, sxtw #4]
            0x3CA5E829, // str q9, [x1, x5, sxtx]
            0x3CA5F82A, // str q10, [x1, x5, sxtx #4]
            0x3CBF682B, // str q11, [x1, xzr]
            0x3C9F03EC, // stur q12, [sp, #-16]
            0x3C8107ED, // str q13, [sp], #16
            0x3C9E0FEE, // str q14, [sp, #-32]!
            0x3CA26BEF, // str q15, [sp, x2]
            0xAD000420, // stp q0, q1, [x1]
            0xAD021825, // stp q5, q6, [x1, #64]
            0xAC032027, // stnp q7, q8, [x1, #96]
            0xAD3F342C, // stp q12, q13, [x1, #-32]
            0xAD813C2E, // stp q14, q15, [x1, #32]!
            0xACBF4430, // stp q16, q17, [x1], #-32
            0xADBE2BE9, // stp q9, q10, [sp, #-64]!
            0xAC822FEB, // stp q11, q11, [sp], #64
            0xD4000001, // svc #0
        ];
        vector_mem_all_tiers(&words, |c| {
            distinct_v(c);
            c.regs.x[1] = DATA + 0x200;
            c.regs.x[2] = 16;
            // The upper halves must be ignored by SXTW and UXTW.
            c.regs.x[3] = 0x1234_5678_ffff_fff8;
            c.regs.x[4] = 0xabcd_0000_0000_0004;
            c.regs.x[5] = -16i64 as u64;
        });
    }

    /// The 16-byte store `word` (of `registers` registers, `v0` then `v1`) starting `k` bytes below the end of
    /// the data page, with that page and the next mapped as given (`None`: the next is unmapped). `pre` is the
    /// pre-index offset and `writeback` what a successful store adds to `x1`. All tiers must agree, Tier-4
    /// without fallback; memory changes only if every register can be written, and `x1` is only written back
    /// then.
    fn q_store_across_pages(
        (word, registers, pre, writeback): (u32, u64, u64, u64),
        k: u64,
        first: Permission,
        second: Option<Permission>,
    ) {
        let start = 0x1000 - k;
        let x1 = DATA + start - pre;
        let len = if second.is_some() { 0x2000 } else { 0x1000 };
        let make = || {
            // movz x9, #1; the store; svc #0
            let (mut cpu, mut mmu) = setup(&[0xD2800029, word, 0xD4000001]);
            if second.is_some() {
                mmu.map_range(DATA + 0x1000, 0x1000, Permission::READ_WRITE);
            }
            mmu.write_bytes(DATA, &byte_pattern(len)).unwrap();
            mmu.protect_range(DATA, 0x1000, first);
            if let Some(perm) = second {
                mmu.protect_range(DATA + 0x1000, 0x1000, perm);
            }
            distinct_v(&mut cpu);
            cpu.regs.x[1] = x1;
            cpu.regs.x[2] = 0;
            (cpu, mmu)
        };
        let what = format!("{word:08X}, {k} bytes before the page end, {first:?} then {second:?}");

        let (c, m) = make();
        let registers_before = c.regs.v;
        let reference = run_interp(c, m, 100);
        let (c, m) = make();
        assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, {what}");
        let (c, m) = make();
        let (t4, engine) = run_tier4(c, m, 100);
        assert_eq!(t4, reference, "Tier-4, {what}");
        assert_eq!(engine.fallback_insns, 0, "{what}");

        let writable = |at: u64| match at {
            ..0x1000 => first.write,
            _ => second.is_some_and(|p| p.write),
        };
        let mut expected = byte_pattern(len);
        let ok = (start..start + 16 * registers).all(writable);
        for i in 0..registers {
            if !ok {
                break;
            }
            let at = (start + 16 * i) as usize;
            expected[at..at + 16].copy_from_slice(&registers_before[i as usize].to_le_bytes());
        }
        assert_eq!(t4.data, expected, "{what}");
        assert_eq!(t4.v, registers_before, "{what}");
        let exit = if ok {
            BlockExit::Svc { svc_id: 0 }
        } else {
            BlockExit::Fault { pc: CODE + 4 }
        };
        assert_eq!(t4.exit, exit, "{what}");
        assert_eq!(t4.x[1], if ok { x1.wrapping_add(writeback) } else { x1 }, "{what}");
    }

    /// A 16-byte store checks both its pages before it writes, so a crossing one that faults writes nothing.
    /// A store pair does that one register at a time: the first stays stored if the second faults.
    #[test]
    fn vector_q_store_page_faults_match_all_tiers() {
        // (word, registers, pre-index offset, writeback)
        #[rustfmt::skip]
        let cases = [
            (0x3C800020, 1, 0, 0),   // stur q0, [x1]
            (0x3C810420, 1, 0, 16),  // str q0, [x1], #16
            (0x3C810C20, 1, 16, 16), // str q0, [x1, #16]!
            (0x3CA26820, 1, 0, 0),   // str q0, [x1, x2]
            (0xAD000420, 2, 0, 0),   // stp q0, q1, [x1]
            (0xAC810420, 2, 0, 32),  // stp q0, q1, [x1], #32
            (0xAD810420, 2, 32, 32), // stp q0, q1, [x1, #32]!
            (0xAC000420, 2, 0, 0),   // stnp q0, q1, [x1]
        ];
        let (rw, ro) = (Permission::READ_WRITE, Permission::READ_ONLY);
        for case in cases {
            // Every crossing offset of each register, and the offsets either side.
            for k in 0..=16 * case.1 {
                for (first, second) in [(rw, Some(rw)), (ro, Some(rw)), (rw, Some(ro)), (rw, None)] {
                    q_store_across_pages(case, k, first, second);
                }
            }
        }
    }

    /// Random vector load/store words (unscaled, pre/post-index, unsigned B/H, register offset, pairs) over
    /// random pointers, many at the end of the data page: all tiers agree, faults included.
    #[test]
    fn random_vector_load_stores_match_all_tiers() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        // (value, mask) of the encoding groups: pairs, imm9 and register offset, unsigned offset.
        let classes: [(u32, u32); 3] = [
            (0x2C00_0000, 0x3E00_0000),
            (0x3C00_0000, 0x3F00_0000),
            (0x3D00_0000, 0x3F00_0000),
        ];
        let (mut native, mut faults) = (0u64, 0u32);
        for case in 0..3_000 {
            let len = 1 + (rng.next() % 6) as usize;
            let mut words = Vec::with_capacity(len + 1);
            while words.len() < len {
                let (val, mask) = classes[(rng.next() % 3) as usize];
                let mut raw = ((rng.next() as u32) & !mask) | val;
                // Base from the pointer registers x0..x15 or SP, index from the small registers x16..x30 or XZR.
                let rn = if rng.next().is_multiple_of(8) {
                    31
                } else {
                    rng.next() as u32 % 16
                };
                raw = raw & !(31 << 5) | rn << 5;
                if val == 0x3D00_0000 {
                    raw &= !(0xF00 << 10); // keep the unsigned offset inside the page
                }
                if val == 0x3C00_0000 && raw & (1 << 21) != 0 {
                    raw = raw & !(31 << 16) | (16 + rng.next() as u32 % 16) << 16;
                }
                if matches!(
                    decode(raw),
                    Instruction::SimdLoadStore { .. }
                        | Instruction::SimdLoadStoreReg { .. }
                        | Instruction::SimdLoadStorePair { .. }
                ) {
                    words.push(raw);
                }
            }
            words.push(0xD4000001); // svc #0
            let (mut cpu, mut mmu) = setup(&words);
            let data: Vec<u8> = (0..0x1000).map(|_| rng.next() as u8).collect();
            mmu.write_bytes(DATA, &data).unwrap();
            for r in 0..16 {
                cpu.regs.x[r] = match rng.next() % 8 {
                    0 => DATA + 0x1000 - rng.next() % 40,
                    1 => DATA + rng.next() % 40,
                    _ => DATA + 0x400 + rng.next() % 0x800,
                };
            }
            for r in 16..31 {
                cpu.regs.x[r] = [rng.next() % 32, (rng.next() % 32).wrapping_neg()][(rng.next() % 2) as usize];
            }
            for v in cpu.regs.v.iter_mut() {
                *v = u128::from(rng.next()) << 64 | u128::from(rng.next());
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 1_000);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, case {case}: {words:08X?}");
            let (t4, e) = run_tier4(cpu, mmu, 1_000);
            assert_eq!(t4, reference, "case {case}: {words:08X?}");
            native += e.native_insns;
            faults += u32::from(matches!(reference.exit, BlockExit::Fault { .. }));
        }
        eprintln!("random vector load/store: {native} native insns, {faults}/3000 faulted");
        assert!(native > 6_000 && faults > 100 && faults < 2_000);
    }

    /// FEAT_LSE `LD<op>` and `SWP` words in B, H, W and X with `Rs`, `Rn` and `Rt` clear (`o3:opc` 0 to 7 are
    /// `LDADD` to `LDUMIN`, 8 is `SWP`), over all acquire/release bits.
    fn rmw_words() -> impl Iterator<Item = u32> {
        (0..4u32)
            .flat_map(|size| (0..9u32).map(move |op| 0x3820_0000 | size << 30 | ((size + op) % 4) << 22 | op << 12))
    }

    /// `LDAR` and `STLR` words in B, H, W and X with `Rn` and `Rt` clear.
    fn ldar_stlr_words() -> impl Iterator<Item = u32> {
        (0..4u32).flat_map(|size| [0x08DF_FC00 | size << 30, 0x089F_FC00 | size << 30])
    }

    /// Every `LD<op>`, `SWP`, `LDAR` and `STLR` at every offset of two 16-byte blocks: one that crosses a block
    /// faults before it touches memory, the rest run, on all tiers with no Tier-4 fallback.
    #[test]
    fn atomics_and_acquire_release_match_at_every_offset_on_all_tiers() {
        for op in rmw_words().map(|w| w | 2 << 16).chain(ldar_stlr_words()) {
            let word = op | 1 << 5 | 3; // [x1], Rt = x3
            let bytes = 1u64 << (word >> 30);
            for offset in 0..32 {
                // Signed and unsigned extremes, with other bits above the access size.
                for operand in [0x8080_8080_8080_8081u64, 0x7F7F_7F7F_7F7F_7F7E] {
                    let (out, _) = vector_mem_all_tiers(&[0xD280_0029, word, 0xD400_0001], |c| {
                        c.regs.x[1] = DATA + 0x200 + offset;
                        c.regs.x[2] = operand;
                        c.regs.x[3] = !operand;
                    });
                    let what = format!("{word:08X} at offset {offset}");
                    if (offset & 15) + bytes > 16 {
                        assert_eq!(out.exit, BlockExit::Fault { pc: CODE + 4 }, "{what}");
                        assert_eq!(out.x[3], !operand, "{what}");
                        assert_eq!(out.data, byte_pattern(0x1000), "{what}");
                    } else {
                        assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{what}");
                    }
                }
            }
        }
    }

    /// The same accesses to a read-only, write-only or inaccessible page and to unmapped addresses: all tiers
    /// fault on the same instruction, or run it, and leave the same memory and registers.
    #[test]
    fn atomic_and_acquire_release_page_faults_match_all_tiers() {
        let write_only = Permission {
            read: false,
            write: true,
            execute: false,
        };
        for op in rmw_words().map(|w| w | 2 << 16).chain(ldar_stlr_words()) {
            let word = op | 1 << 5 | 3;
            let atomic = matches!(decode(word), Instruction::AtomicRmw { .. });
            let load = atomic || word & 1 << 22 != 0;
            let store = atomic || word & 1 << 22 == 0;
            for (perm, x1) in [
                (Permission::READ_ONLY, DATA + 0x40),
                (write_only, DATA + 0x40),
                (Permission::NONE, DATA + 0x40),
                (Permission::READ_WRITE, DATA + 0x1000),
                (Permission::READ_WRITE, 0),
                (Permission::READ_WRITE, u64::MAX - 7),
            ] {
                let make = || {
                    let (mut cpu, mut mmu) = setup(&[0xD280_0029, word, 0xD400_0001]);
                    mmu.write_bytes(DATA, &byte_pattern(0x1000)).unwrap();
                    mmu.protect_range(DATA, 0x1000, perm);
                    cpu.regs.x[1] = x1;
                    cpu.regs.x[2] = 0x1111_2222_3333_4444;
                    cpu.regs.x[3] = 0x5555;
                    (cpu, mmu)
                };
                let what = format!("{word:08X}, {perm:?} at {x1:#x}");
                let (c, m) = make();
                let reference = run_interp(c, m, 100);
                let (c, m) = make();
                assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, {what}");
                let (c, m) = make();
                let (t4, engine) = run_tier4(c, m, 100);
                assert_eq!(t4, reference, "Tier-4, {what}");
                assert_eq!(engine.fallback_insns, 0, "{what}");
                if x1 == DATA + 0x40 && (!load || perm.read) && (!store || perm.write) {
                    assert_eq!(t4.exit, BlockExit::Svc { svc_id: 0 }, "{what}");
                } else {
                    assert_eq!(t4.exit, BlockExit::Fault { pc: CODE + 4 }, "{what}");
                    assert_eq!((t4.x[3], t4.data), (0x5555, byte_pattern(0x1000)), "{what}");
                }
            }
        }
    }

    /// `Rs`, `Rt` and `Rn` naming one register, `XZR` as operand or discarded result, and SP as the base.
    #[test]
    fn atomic_and_acquire_release_register_aliasing_matches_all_tiers() {
        let run = |word: u32| {
            let (out, _) = vector_mem_all_tiers(&[0xD280_0029, word, 0xD400_0001], |c| {
                c.regs.x[1] = DATA + 0x200;
                c.regs.x[2] = 0x8080_8080_8080_8081;
                c.regs.x[3] = 0x0123_4567_89AB_CDEF;
                c.regs.sp = DATA + 0x300;
            });
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{word:08X}");
        };
        for op in rmw_words() {
            #[rustfmt::skip]
            let fields = [(1, 3, 1), (2, 1, 1), (2, 2, 1), (1, 1, 1), (31, 3, 1), (2, 31, 1), (31, 31, 1), (2, 3, 31), (31, 31, 31)];
            for (rs, rt, rn) in fields {
                run(op | rs << 16 | rn << 5 | rt);
            }
        }
        for op in ldar_stlr_words() {
            for (rt, rn) in [(1, 1), (31, 1), (3, 31), (31, 31)] {
                run(op | rn << 5 | rt);
            }
        }
    }

    /// An atomic or `STLR` over the instructions that follow it: they must run as stored.
    #[test]
    fn atomic_and_stlr_stores_into_translated_code_are_seen() {
        const MOV1: u64 = 0xD280_0020; // movz x0, #1
        const MOV2: u64 = 0xD280_0040; // movz x0, #2
        const SVC: u64 = 0xD400_0001;
        // (store at [x2], x3, x4 at the end)
        let cases = [
            (0xB823_8044, MOV2, MOV1),                         // swp w3, w4, [x2]
            (0xF8E3_8044, MOV2 | SVC << 32, MOV1 | SVC << 32), // swpal x3, x4, [x2]
            (0xB823_0044, MOV2 - MOV1, MOV1),                  // ldadd w3, w4, [x2]
            (0x889F_FC43, MOV2, 0),                            // stlr w3, [x2]
            (0xC89F_FC43, MOV2 | SVC << 32, 0),                // stlr x3, [x2]
        ];
        for (store, x3, x4) in cases {
            #[rustfmt::skip]
            let words = [
                0xD2800000, // movz x0, #0
                store,
                MOV1 as u32, // patched to movz x0, #2
                SVC as u32,
                SVC as u32,
            ];
            let (out, engine) = vector_mem_all_tiers(&words, |c| {
                c.regs.x[2] = CODE + 8;
                c.regs.x[3] = x3;
            });
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{store:08X}");
            assert_eq!((out.x[0], out.x[4]), (2, x4), "{store:08X}: ran the old instructions");
            assert!(engine.blocks_invalidated >= 1, "{store:08X}");
        }
    }

    /// Random runs of `LD<op>`, `SWP`, `LDAR` and `STLR` with any registers over pointers that are aligned,
    /// misaligned, across a 16-byte block, at the end of the data page or unmapped: all tiers agree.
    #[test]
    fn random_atomics_and_acquire_release_match_all_tiers() {
        let mut rng = Rng(0x5EED_A70C_1089_0007);
        // (value, mask) of the encoding groups.
        let classes: [(u32, u32); 2] = [(0x3820_0000, 0x3F20_0C00), (0x0880_0000, 0x3FA0_0000)];
        let (mut native, mut faults) = (0u64, 0u32);
        for case in 0..3_000 {
            let len = 1 + (rng.next() % 6) as usize;
            let mut words = Vec::with_capacity(len + 1);
            while words.len() < len {
                let (val, mask) = classes[(rng.next() % 2) as usize];
                let mut raw = ((rng.next() as u32) & !mask) | val;
                // Base x0..x7 or SP; the result mostly away from the pointers.
                let rn = if rng.next().is_multiple_of(8) {
                    31
                } else {
                    rng.next() as u32 % 8
                };
                raw = raw & !(31 << 5) | rn << 5;
                if !rng.next().is_multiple_of(16) {
                    raw = raw & !31 | (8 + rng.next() as u32 % 24);
                }
                if matches!(
                    decode(raw),
                    Instruction::AtomicRmw { .. }
                        | Instruction::LoadStoreExclusive {
                            is_exclusive: false,
                            ..
                        }
                ) {
                    words.push(raw);
                }
            }
            words.push(0xD4000001); // svc #0
            let (mut cpu, mut mmu) = setup(&words);
            let data: Vec<u8> = (0..0x1000).map(|_| rng.next() as u8).collect();
            mmu.write_bytes(DATA, &data).unwrap();
            for r in 0..31 {
                cpu.regs.x[r] = rng.next();
            }
            for r in 0..8 {
                let block = DATA + 16 * (rng.next() % 256);
                cpu.regs.x[r] = match rng.next() % 16 {
                    0 => DATA + 0x1000 - rng.next() % 24,
                    1 | 2 => block + rng.next() % 16,
                    3 => rng.next(),
                    4..8 => block + 8,
                    _ => block,
                };
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 1_000);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, case {case}: {words:08X?}");
            let (t4, e) = run_tier4(cpu, mmu, 1_000);
            assert_eq!(t4, reference, "case {case}: {words:08X?}");
            assert_eq!(e.fallback_insns, 0, "case {case}: {words:08X?}");
            native += e.native_insns;
            faults += u32::from(matches!(reference.exit, BlockExit::Fault { .. }));
        }
        eprintln!("random atomics and LDAR/STLR: {native} native insns, {faults}/3000 faulted");
        assert!(native > 6_000 && faults > 100 && faults < 2_000);
    }

    /// `LDXR` and `LDAXR` in B, H, W and X with `Rn` and `Rt` clear.
    fn load_exclusive_words() -> impl Iterator<Item = u32> {
        (0..4u32).flat_map(|size| [0x085F_7C00 | size << 30, 0x085F_FC00 | size << 30])
    }

    /// `STXR` and `STLXR` in B, H, W and X with `Rs`, `Rn` and `Rt` clear.
    fn store_exclusive_words() -> impl Iterator<Item = u32> {
        (0..4u32).flat_map(|size| [0x0800_7C00 | size << 30, 0x0800_FC00 | size << 30])
    }

    /// `CAS`, `CASA`, `CASL` and `CASAL` in B, H, W and X with `Rs`, `Rn` and `Rt` clear.
    fn cas_words() -> impl Iterator<Item = u32> {
        (0..4u32).flat_map(|size| [0, 1 << 15, 1 << 22, 1 << 22 | 1 << 15].map(|o| 0x08A0_7C00 | size << 30 | o))
    }

    const CLREX: u32 = 0xD503_3F5F;
    const MRS_X9_TPIDR: u32 = 0xD53B_D049; // not translated

    /// A store-exclusive succeeds only for the address and size the monitor tags: every load size against every
    /// store size, at the same and at another address, with `CLREX` or an ordinary store in between.
    #[test]
    fn exclusives_track_address_and_size_natively_on_all_tiers() {
        const NOP: u32 = 0xD503_201F;
        const STR: u32 = 0xF900_0023; // str x3, [x1]
        for load in load_exclusive_words() {
            for store in store_exclusive_words() {
                for (other, between) in [(0, NOP), (8, NOP), (16, NOP), (0, CLREX), (0, STR)] {
                    let words = [
                        load | 1 << 5 | 2, // x2, [x1]
                        between,
                        store | 5 << 16 | 4 << 5 | 3, // w5, x3, [x4]
                        store | 6 << 16 | 4 << 5 | 3, // w6, x3, [x4]
                        0xD400_0001,
                    ];
                    let (out, _) = vector_mem_all_tiers(&words, |c| {
                        c.regs.x[1] = DATA + 0x200;
                        c.regs.x[3] = 0x1122_3344_5566_7788;
                        c.regs.x[4] = DATA + 0x200 + other;
                        c.regs.x[5] = 9;
                        c.regs.x[6] = 9;
                    });
                    let same = load >> 30 == store >> 30 && other == 0 && between != CLREX;
                    let what = format!("{load:08X}, {between:08X}, {store:08X} at +{other}");
                    assert_eq!((out.x[5], out.x[6]), (u64::from(!same), 1), "{what}");
                    assert_eq!(out.exclusive, None, "{what}");
                }
            }
        }
    }

    /// Every `LDXR`, `STXR` and `CAS` form at every offset of two 16-byte blocks: one that crosses a block faults
    /// before it touches memory or the monitor, the rest run, on all tiers with no Tier-4 fallback.
    #[test]
    fn exclusives_and_cas_match_at_every_offset_on_all_tiers() {
        let tagged = Some((DATA + 0x100, 8));
        for op in load_exclusive_words().chain(store_exclusive_words()).chain(cas_words()) {
            let cas = matches!(decode(op | 2 << 16 | 1 << 5 | 3), Instruction::Cas { .. });
            let load = !cas && op & 1 << 22 != 0;
            let word = op | 1 << 5 | 3 | if load { 0 } else { 2 << 16 }; // [x1], Rt = x3, Rs = w2
            let bytes = 1u64 << (op >> 30);
            for offset in 0..32 {
                let (out, _) = vector_mem_all_tiers(&[0xD280_0029, word, 0xD400_0001], |c| {
                    c.regs.x[1] = DATA + 0x200 + offset;
                    c.regs.x[2] = 0x8080_8080_8080_8081;
                    c.regs.x[3] = 0x7F7F_7F7F_7F7F_7F7E;
                    c.exclusive = tagged;
                });
                let what = format!("{word:08X} at offset {offset}");
                if (offset & 15) + bytes > 16 {
                    assert_eq!(out.exit, BlockExit::Fault { pc: CODE + 4 }, "{what}");
                    assert_eq!((out.x[2], out.x[3]), (0x8080_8080_8080_8081, 0x7F7F_7F7F_7F7F_7F7E));
                    assert_eq!((out.data, out.exclusive), (byte_pattern(0x1000), tagged), "{what}");
                } else {
                    assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{what}");
                    let expected = if cas {
                        tagged
                    } else if load {
                        Some((DATA + 0x200 + offset, bytes as u8))
                    } else {
                        None
                    };
                    assert_eq!(out.exclusive, expected, "{what}");
                }
            }
        }
    }

    /// The same on a read-only, write-only or inaccessible page and on unmapped addresses, with the monitor tagging
    /// the access or open, and with a `CAS` that compares equal or not. A failed store-exclusive still needs write
    /// permission, a failed `CAS` does not.
    #[test]
    fn exclusive_and_cas_page_faults_match_all_tiers() {
        let write_only = Permission {
            read: false,
            write: true,
            execute: false,
        };
        for op in load_exclusive_words().chain(store_exclusive_words()).chain(cas_words()) {
            let cas = matches!(decode(op | 2 << 16 | 1 << 5 | 3), Instruction::Cas { .. });
            let load = !cas && op & 1 << 22 != 0;
            let word = op | 1 << 5 | 3 | if load { 0 } else { 2 << 16 };
            let bytes = 1u8 << (op >> 30);
            for (perm, x1) in [
                (Permission::READ_WRITE, DATA + 0x40),
                (Permission::READ_ONLY, DATA + 0x40),
                (write_only, DATA + 0x40),
                (Permission::NONE, DATA + 0x40),
                (Permission::READ_WRITE, DATA + 0x1000),
                (Permission::READ_WRITE, 0),
                (Permission::READ_WRITE, u64::MAX - 7),
            ] {
                // `matched`: the monitor tags the access (exclusives), or Rs holds what memory holds (`CAS`).
                for matched in [false, true] {
                    let make = || {
                        let (mut cpu, mut mmu) = setup(&[0xD280_0029, word, 0xD400_0001]);
                        mmu.write_bytes(DATA, &byte_pattern(0x1000)).unwrap();
                        let old = mmu.read_u64(DATA + 0x40).unwrap();
                        mmu.protect_range(DATA, 0x1000, perm);
                        cpu.regs.x[1] = x1;
                        cpu.regs.x[2] = if matched { old } else { !old };
                        cpu.regs.x[3] = 0x5555;
                        cpu.exclusive = (matched && !cas).then_some((x1, bytes));
                        (cpu, mmu)
                    };
                    let what = format!("{word:08X}, {perm:?} at {x1:#x}, matched {matched}");
                    let (c, m) = make();
                    let reference = run_interp(c, m, 100);
                    let (c, m) = make();
                    assert_eq!(run_tier3(c, m, 100), reference, "Tier-3, {what}");
                    let (c, m) = make();
                    let (t4, engine) = run_tier4(c, m, 100);
                    assert_eq!(t4, reference, "Tier-4, {what}");
                    assert_eq!(engine.fallback_insns, 0, "{what}");

                    let mapped = x1 == DATA + 0x40;
                    let readable = mapped && perm.read;
                    let writable = mapped && perm.write;
                    let ok = if cas {
                        readable && (writable || !matched)
                    } else if load {
                        readable
                    } else {
                        writable
                    };
                    let exit = if ok {
                        BlockExit::Svc { svc_id: 0 }
                    } else {
                        BlockExit::Fault { pc: CODE + 4 }
                    };
                    assert_eq!(t4.exit, exit, "{what}");
                    if load {
                        // A load-exclusive tags the monitor before it reads, also when the read faults.
                        assert_eq!(t4.exclusive, Some((x1, bytes)), "{what}");
                    } else if !cas {
                        assert_eq!(t4.exclusive, None, "{what}");
                    }
                    if !ok {
                        assert_eq!(t4.data, byte_pattern(0x1000), "{what}");
                        assert_eq!(t4.x[3], 0x5555, "{what}");
                    }
                }
            }
        }
    }

    /// `Rs`, `Rt` and `Rn` naming one register, `XZR` as operand or discarded result, and SP as the base.
    #[test]
    fn exclusive_and_cas_register_aliasing_matches_all_tiers() {
        let run = |word: u32, rn: u32, tag: bool| {
            let bytes = 1u8 << (word >> 30);
            let (out, _) = vector_mem_all_tiers(&[0xD280_0029, word, 0xD400_0001], |c| {
                c.regs.x[1] = DATA + 0x200;
                c.regs.x[2] = 0x8080_8080_8080_8081;
                c.regs.x[3] = 0x0123_4567_89AB_CDEF;
                c.regs.sp = DATA + 0x300;
                let base = if rn == 31 { c.regs.sp } else { c.regs.x[rn as usize] };
                c.exclusive = tag.then_some((base, bytes));
            });
            // A base that is not a pointer into the data page faults.
            assert!(
                matches!(out.exit, BlockExit::Svc { .. } | BlockExit::Fault { .. }),
                "{word:08X}"
            );
        };
        #[rustfmt::skip]
        let fields = [(1, 3, 1), (2, 1, 1), (2, 2, 1), (1, 1, 1), (31, 3, 1), (2, 31, 1), (31, 31, 1), (2, 3, 31), (31, 31, 31), (3, 3, 31)];
        for tag in [false, true] {
            for (rs, rt, rn) in fields {
                for op in cas_words().chain(store_exclusive_words()) {
                    run(op | rs << 16 | rn << 5 | rt, rn, tag);
                }
            }
            for op in load_exclusive_words() {
                for (rt, rn) in [(1, 1), (31, 1), (3, 31), (31, 31)] {
                    run(op | rn << 5 | rt, rn, tag);
                }
            }
        }
    }

    /// One half of a pair natively and the other on Tier-3: the monitor goes to `Cpu` and back.
    #[test]
    fn exclusive_pairs_split_between_native_code_and_tier3() {
        const LDXR: u32 = 0xC85F_7C22; // ldxr x2, [x1]
        const LDXR_W: u32 = 0x885F_7C22; // ldxr w2, [x1]
        const STXR: u32 = 0xC806_7C23; // stxr w6, x3, [x1]
        const LDXP_W: u32 = 0x887F_2027; // ldxp w7, w8, [x1]
        const LDXP_X: u32 = 0xC87F_2027; // ldxp x7, x8, [x1]
        const STXP_W: u32 = 0x8826_2027; // stxp w6, w7, w8, [x1]
        const STXP_X: u32 = 0xC826_2027; // stxp w6, x7, x8, [x1]
        const MOV: u32 = 0xD280_0029; // movz x9, #1
        for (words, status) in [
            (&[LDXR, MRS_X9_TPIDR, STXR][..], 0),
            (&[LDXR, MRS_X9_TPIDR, CLREX, MRS_X9_TPIDR, STXR], 1),
            (&[LDXP_W, STXR], 0),
            (&[LDXP_X, STXR], 1), // 16 bytes tagged, 8 stored
            (&[LDXR, STXP_W], 0),
            (&[LDXR_W, STXP_W], 1),
            (&[LDXP_X, MOV, STXP_X], 0),
            (&[LDXP_X, CLREX, STXP_X], 1),
        ] {
            let mut code = words.to_vec();
            code.push(0xD400_0001);
            let engine = check_all_tiers(&code, |c| {
                c.regs.x[1] = DATA + 0x200;
                c.regs.x[6] = 9;
            });
            assert!(engine.fallback_insns > 0, "{words:08X?}");
            let (mut cpu, mmu) = setup(&code);
            cpu.regs.x[1] = DATA + 0x200;
            let (out, _) = run_tier4(cpu, mmu, 100);
            assert_eq!((out.x[6], out.exclusive), (status, None), "{words:08X?}");
        }
    }

    /// An `STXR` or `CAS` over the instructions that follow it: they must run as stored.
    #[test]
    fn exclusive_and_cas_stores_into_translated_code_are_seen() {
        const MOV1: u64 = 0xD280_0020; // movz x0, #1
        const MOV2: u64 = 0xD280_0040; // movz x0, #2
        const SVC: u64 = 0xD400_0001;
        // (load at [x2], store at [x2], x3, x4 before, x4 after)
        let cases = [
            (0x885F_7C46, 0x8805_7C43, MOV2, 0, 0),             // ldxr w6; stxr w5, w3
            (0xC85F_FC46, 0xC805_FC43, MOV2 | SVC << 32, 0, 0), // ldaxr x6; stlxr w5, x3
            (0xD503_201F, 0x88A4_7C43, MOV2, MOV1, MOV1),       // cas w4, w3
            (
                0xD503_201F,
                0xC8E4_FC43,
                MOV2 | SVC << 32,
                MOV1 | SVC << 32,
                MOV1 | SVC << 32,
            ), // casal x4, x3
        ];
        for (load, store, x3, x4, after) in cases {
            #[rustfmt::skip]
            let words = [
                load,
                store,
                MOV1 as u32, // patched to movz x0, #2
                SVC as u32,
                SVC as u32,
            ];
            let (out, engine) = vector_mem_all_tiers(&words, |c| {
                c.regs.x[2] = CODE + 8;
                c.regs.x[3] = x3;
                c.regs.x[4] = x4;
                c.regs.x[5] = 9;
            });
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{store:08X}");
            assert_eq!(
                (out.x[0], out.x[4]),
                (2, after),
                "{store:08X}: ran the old instructions"
            );
            assert!(engine.blocks_invalidated >= 1, "{store:08X}");
        }
    }

    /// Random runs of `LDXR`, `STXR`, `CLREX` and `CAS` with any sizes and registers over pointers that are aligned,
    /// misaligned, across a 16-byte block, at the end of the data page or unmapped: all tiers agree.
    #[test]
    fn random_exclusives_and_cas_match_all_tiers() {
        let mut rng = Rng(0x5EED_E8C1_1089_0008);
        let (mut native, mut faults, mut stored, mut swapped) = (0u64, 0u32, 0u32, 0u32);
        for case in 0..3_000 {
            let len = 2 + (rng.next() % 9) as usize;
            // Most accesses of one case share a size, so that pairs meet.
            let common = rng.next() as u32 % 4;
            let mut words = Vec::with_capacity(len + 1);
            while words.len() < len {
                let size = if rng.next().is_multiple_of(4) {
                    rng.next() as u32 % 4
                } else {
                    common
                };
                // Base x0, x1 or SP mostly, so that loads and stores name the same address.
                let rn = match rng.next() % 16 {
                    0 => 31,
                    1 => rng.next() as u32 % 8,
                    n => (n % 2) as u32,
                };
                let rt = 8 + rng.next() as u32 % 24;
                let rs = 8 + rng.next() as u32 % 24;
                let order = (rng.next() as u32 & 1) << 15;
                words.push(match rng.next() % 16 {
                    0 => CLREX,
                    1..6 => 0x085F_7C00 | size << 30 | order | rn << 5 | rt,
                    6..11 => 0x0800_7C00 | size << 30 | order | rs << 16 | rn << 5 | rt,
                    _ => 0x08A0_7C00 | size << 30 | order | rs << 16 | rn << 5 | rt,
                });
            }
            words.push(0xD4000001); // svc #0
            let (mut cpu, mut mmu) = setup(&words);
            // Small values, so that compares are often equal.
            let data: Vec<u8> = (0..0x1000).map(|_| u8::from(rng.next().is_multiple_of(8))).collect();
            mmu.write_bytes(DATA, &data).unwrap();
            for r in 0..31 {
                cpu.regs.x[r] = if rng.next().is_multiple_of(4) { rng.next() } else { 0 };
            }
            for r in 0..8 {
                let block = DATA + 16 * (rng.next() % 256);
                cpu.regs.x[r] = match rng.next() % 32 {
                    0 => DATA + 0x1000 - rng.next() % 24,
                    1 => block + rng.next() % 16,
                    2 => rng.next(),
                    3..8 => block + 8,
                    _ => block,
                };
            }
            // What the interpreter does with each store, to show that the cases reach the success paths.
            let (mut c, mut m) = clone(&cpu, &mmu);
            for _ in 0..len {
                let base = |c: &Cpu, rn: u8| c.regs.read_x_or_sp(rn);
                match decode(m.fetch_u32(c.regs.pc).unwrap()) {
                    Instruction::LoadStoreExclusive {
                        rn,
                        size_bytes,
                        is_load: false,
                        ..
                    } if c.exclusive == Some((base(&c, rn), size_bytes)) => stored += 1,
                    Instruction::Cas { rs, rn, size_bytes, .. } => {
                        let mut old = [0u8; 8];
                        let at = base(&c, rn);
                        let size = usize::from(size_bytes);
                        if m.read_bytes(at, &mut old[..size]).is_ok()
                            && u64::from_le_bytes(old) == c.regs.read_x(rs) & (u64::MAX >> (64 - 8 * size))
                        {
                            swapped += 1;
                        }
                    }
                    _ => {}
                }
                if c.step(&mut m).is_err() {
                    break;
                }
            }
            let (c, m) = clone(&cpu, &mmu);
            let reference = run_interp(c, m, 1_000);
            let (c, m) = clone(&cpu, &mmu);
            assert_eq!(run_tier3(c, m, 1_000), reference, "Tier-3, case {case}: {words:08X?}");
            let (t4, e) = run_tier4(cpu, mmu, 1_000);
            assert_eq!(t4, reference, "case {case}: {words:08X?}");
            assert_eq!(e.fallback_insns, 0, "case {case}: {words:08X?}");
            native += e.native_insns;
            faults += u32::from(matches!(reference.exit, BlockExit::Fault { .. }));
        }
        eprintln!(
            "random exclusives and CAS: {native} native insns, {faults}/3000 faulted, {stored} store-exclusives \
             succeeded, {swapped} compares equal"
        );
        assert!(native > 8_000 && faults > 100 && faults < 2_000 && stored > 100 && swapped > 100);
    }

    /// `LD1R {Vt.<T>}, [Xn|SP]`, or with `post` post-indexed by that register (31: by the element size). `size` is
    /// the log2 of the element's bytes.
    fn ld1r(q: u32, size: u32, post: Option<u32>, rn: u32, rt: u32) -> u32 {
        let form = match post {
            None => 0x0D40_C000,
            Some(rm) => 0x0DC0_C000 | rm << 16,
        };
        form | q << 30 | size << 10 | rn << 5 | rt
    }

    /// Every arrangement of `LD1R` in every addressing form, from `Xn` and from a misaligned `SP` (which the
    /// interpreter does not check). The expected registers are built from the data bytes here, not by an engine.
    #[test]
    fn ld1r_matches_all_tiers() {
        assert_eq!(ld1r(1, 2, None, 1, 0), 0x4D40_C820); // ld1r {v0.4s}, [x1]
        assert_eq!(ld1r(0, 1, Some(31), 1, 0), 0x0DDF_C420); // ld1r {v0.4h}, [x1], #2
        assert_eq!(ld1r(1, 2, Some(30), 31, 31), 0x4DDE_CBFF); // ld1r {v31.4s}, [sp], x30
        assert_eq!(ld1r(1, 0, Some(6), 6, 7), 0x4DC6_C0C7); // ld1r {v7.16b}, [x6], x6
        for (q, size) in (0..2u32).flat_map(|q| (0..4u32).map(move |size| (q, size))) {
            let e = 1u64 << size;
            // (word, rt, offset in the data page of the element it reads)
            let loads = [
                (ld1r(q, size, None, 1, 0), 0, 0x201),
                (ld1r(q, size, Some(31), 1, 1), 1, 0x201),
                (ld1r(q, size, Some(2), 1, 2), 2, 0x201 + e),
                (ld1r(q, size, Some(3), 1, 3), 3, 0x201 + e + 24), // a negative step
                (ld1r(q, size, None, 1, 4), 4, 0x201 + e + 19),
                (ld1r(q, size, Some(6), 6, 8), 8, 0x100), // the step register is the base
                (ld1r(q, size, None, 31, 9), 9, 0x803),
                (ld1r(q, size, Some(31), 31, 10), 10, 0x803),
                (ld1r(q, size, Some(30), 31, 31), 31, 0x803 + e),
            ];
            let mut words: Vec<u32> = loads.iter().map(|l| l.0).collect();
            words.push(0xD4000001); // svc #0
            let (out, engine) = vector_mem_all_tiers(&words, |c| {
                c.regs.x[1] = DATA + 0x201;
                c.regs.x[2] = 24;
                c.regs.x[3] = -5i64 as u64;
                c.regs.x[6] = DATA + 0x100;
                c.regs.x[30] = 32;
                c.regs.sp = DATA + 0x803;
            });
            assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "q {q} size {size}");
            assert_eq!(engine.native_insns, words.len() as u64, "q {q} size {size}");
            let mut v = [u128::MAX; 32];
            for (word, rt, at) in loads {
                let element = &out.data[at as usize..(at + e) as usize];
                let mut bytes = [0u8; 16];
                for (b, &from) in bytes[..8 << q].iter_mut().zip(element.iter().cycle()) {
                    *b = from;
                }
                v[rt] = u128::from_le_bytes(bytes);
                assert_eq!(out.v[rt], v[rt], "{word:08X}");
            }
            assert_eq!(out.v, v, "q {q} size {size}: other registers");
            assert_eq!(out.x[1], DATA + 0x201 + e + 19, "q {q} size {size}");
            assert_eq!(out.x[6], 2 * (DATA + 0x100), "q {q} size {size}");
            assert_eq!(out.sp, DATA + 0x803 + e + 32, "q {q} size {size}");
        }
    }

    /// An `LD1R` whose element is not all mapped faults and changes no register, the base included.
    #[test]
    fn ld1r_faults_match_all_tiers() {
        for (q, size) in (0..2u32).flat_map(|q| (0..4u32).map(move |size| (q, size))) {
            let e = 1u64 << size;
            // (post-index register, base register)
            for (post, rn) in [
                (None, 1),
                (Some(31), 1),
                (Some(2), 1),
                (Some(1), 1),
                (None, 31),
                (Some(31), 31),
                (Some(2), 31),
            ] {
                let word = ld1r(q, size, post, rn, 0);
                // `short` bytes of the element are past the end of the data page.
                for short in 0..=e {
                    let base = DATA + 0x1000 - e + short;
                    // movz x9, #1; ld1r; svc #0
                    let (out, engine) = vector_mem_all_tiers(&[0xD2800029, word, 0xD4000001], |c| {
                        distinct_v(c);
                        c.regs.x[2] = 16;
                        if rn == 31 {
                            c.regs.sp = base;
                        } else {
                            c.regs.x[1] = base;
                        }
                    });
                    assert!(engine.native_insns > 0, "{word:08X} short {short}");
                    let mut before = Cpu::new();
                    distinct_v(&mut before);
                    let written_back = if rn == 31 { out.sp } else { out.x[1] };
                    if short == 0 {
                        assert_eq!(out.exit, BlockExit::Svc { svc_id: 0 }, "{word:08X}");
                        let step = match post {
                            None => 0,
                            Some(31) => e,
                            Some(2) => 16,
                            Some(_) => base,
                        };
                        assert_eq!(written_back, base + step, "{word:08X}");
                        assert_ne!(out.v[0], before.regs.v[0], "{word:08X}");
                    } else {
                        assert_eq!(out.exit, BlockExit::Fault { pc: CODE + 4 }, "{word:08X} short {short}");
                        assert_eq!(written_back, base, "{word:08X} short {short}: writeback");
                        assert_eq!(out.v, before.regs.v, "{word:08X} short {short}");
                    }
                }
            }
        }
    }

    /// Of the single-structure forms only `LD1R` is lowered: a block ends before `LD2R`-`LD4R` and before the
    /// one-lane `LD1`/`ST1`.
    #[test]
    fn other_single_structure_forms_are_not_lowered() {
        for word in [
            0x4D60_C820, // ld2r {v0.4s, v1.4s}, [x1]
            0x4D40_E820, // ld3r {v0.4s, v1.4s, v2.4s}, [x1]
            0x4D60_E820, // ld4r {v0.4s, v1.4s, v2.4s, v3.4s}, [x1]
            0x0D40_9020, // ld1 {v0.s}[1], [x1]
            0x0D00_9020, // st1 {v0.s}[1], [x1]
            0x0DE2_C020, // ld2r {v0.8b, v1.8b}, [x1], x2
            0x0DDF_0C20, // ld1 {v0.b}[3], [x1], #1
            0x4D82_8420, // st1 {v0.d}[1], [x1], x2
        ] {
            assert!(
                matches!(decode(word), Instruction::SimdLoadStoreSingle { .. }),
                "{word:08X}"
            );
            let (_, mmu) = setup(&[word]);
            assert!(lower_block(CODE, &mmu).is_none(), "{word:08X}");
        }
    }
    #[test]
    fn code_put_aside_gives_back_room_that_freed_code_left() {
        let (cpu, mmu) = setup(&[0xD280_0020, 0xD400_0001]); // movz x0, #1; svc #0
        let (_, mut engine) = run_tier4(cpu, mmu, 8);
        assert_eq!(engine.usage()[0], 1);
        for pc in 0..100_000 {
            engine.hot.insert(pc, 1);
            engine.no_compile.insert(pc);
        }
        engine.blocks.reserve(100_000);
        engine.flush_translations();
        assert_eq!(engine.usage()[0], 0, "no block and no slot for one");
        let mut code = Tier4Code::default();
        engine.swap_code(&mut code);
        assert!(code.hot.capacity() <= 8192);
        assert!(code.no_compile.capacity() <= 8192);
        assert!(code.blocks.capacity() <= 8192);
    }
}
