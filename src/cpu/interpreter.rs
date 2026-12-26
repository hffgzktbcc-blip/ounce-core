// MIT License
//
// Copyright (c) 2026 hffgzktbcc-blip
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use super::instructions::{
    AtomicOp, BranchRegOp, Condition, DataProc1Op, FpOp2, Instruction, LogicalOp, MoveWideOp, PacModifier, PauthOp,
    ShiftType, SimdFpOp3, SimdImmOp, SimdOp2, SimdShiftOp,
};
use super::pauth::{self, PointerAuth};
use super::simd;
use super::softfp::{self, Env as FpEnv, Fmt as FpFmt};

/// Bytes zeroed by `DC ZVA`, as reported by `DCZID_EL0`.
pub const DC_ZVA_BLOCK: u64 = 64;
use super::jit_cache::JitBlockCache;
use super::registers::CpuRegisters;
use crate::mmu::{Memory, MemoryError};
use std::time::Instant;

#[derive(Debug, thiserror::Error)]
pub enum CpuError {
    #[error("Memory access violation: {0}")]
    Memory(#[from] MemoryError),

    #[error("Unimplemented instruction 0x{raw:08X} at PC: 0x{pc:016X}")]
    UnimplementedInstruction { raw: u32, pc: u64 },

    #[error(
        "Illegal EL0 {access} of system register S3_{op1}_C{crn}_C{crm}_{op2} (encoding {sysreg:#06x}) at PC: 0x{pc:016X}"
    )]
    IllegalSystemRegister {
        access: &'static str,
        op1: u16,
        crn: u16,
        crm: u16,
        op2: u16,
        sysreg: u16,
        pc: u64,
    },

    /// An architecturally UNDEFINED encoding (`UDF` and the rest of the reserved class). On Linux this is
    /// `SIGILL` with `ILL_ILLOPC`; it is a guest fault, unlike [`CpuError::UnimplementedInstruction`], which
    /// is a valid encoding ounce-core does not implement yet.
    #[error("Undefined instruction 0x{raw:08X} at PC: 0x{pc:016X}")]
    Undefined { raw: u32, pc: u64 },

    #[error("BRK #{imm:#x} breakpoint hit at PC: 0x{pc:016X}")]
    Breakpoint { imm: u16, pc: u64 },

    /// Branch Target exception: an indirect branch into a guarded page did not land on a valid
    /// landing pad (`BTI`, `PACIASP`/`PACIBSP`, `BRK`, `HLT`) for `btype`.
    #[error("Branch target exception at PC: 0x{pc:016X} (BTYPE {btype:02b})")]
    BranchTarget { pc: u64, btype: u8 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepResult {
    /// Normal instruction completed
    Continue,
    /// Horizon OS Supervisor Call triggered (SVC #imm)
    Svc(u16),
    /// Process exited or CPU halted
    #[allow(dead_code)] // matched by the runners, but no engine constructs it today
    Halt(String),
}

/// AArch64 Execution Engine with Basic-Block JIT Instruction Cache.
pub struct Cpu {
    pub regs: CpuRegisters,
    pub jit: JitBlockCache,
    /// Local exclusive monitor: the address and access size in bytes that the last load-exclusive tagged.
    /// A store-exclusive succeeds only while it is still set for the same address *and* size. `CLREX`, any
    /// store-exclusive (success or failure), switching threads and returning from a system call clear it, so an
    /// interrupted LDXR/STXR
    /// sequence retries as on hardware. Ordinary stores do not clear it: whether they do is IMPLEMENTATION
    /// DEFINED, and not clearing never turns a correct retry loop into a livelock (see docs/LIMITS.md).
    pub exclusive: Option<(u64, u8)>,
    /// Pointer authentication keys and EL0 controls (shared by the process's threads).
    pub pauth: PointerAuth,
    /// `CNTPCT_EL0`: the kernel moves it up to the system tick at every SVC, and each read advances it by
    /// [`COUNTER_READ_TICKS`] so a loop polling the counter always sees time pass. It depends on
    /// nothing the CPU engines differ in.
    pub counter_ticks: u64,
    pub counter_hz: u64,
    /// Whether this CPU is executing a Linux EL0 process rather than a Horizon guest.
    pub linux_user: bool,
    /// Host monotonic epoch for Linux `CNTVCT_EL0`. `None` keeps the deterministic/synthetic
    /// counter used by Horizon and by Linux `--deterministic` runs.
    pub counter_started: Option<Instant>,
    /// Set once the program touches `FPSR` (or by a harness). Tier-4 then stops compiling FP arithmetic and
    /// compares, which run in the interpreter instead, because compiled code does not accumulate the FPSR
    /// exception flags. FP operations compiled before the first access leave no flags. See `docs/verify/fp-edge`.
    pub fp_flags_tracked: bool,
    /// Most recent fault or halt reason produced by [`Self::step`] or [`Self::check_landing_pad`],
    /// so block engines that collapse step errors into `BlockExit::Fault` can still report the exact
    /// underlying instruction or memory fault.
    pub last_error: Option<String>,
}

/// Counter ticks (19.2 MHz) one `CNTPCT_EL0` read takes: about 52 microseconds.
pub const COUNTER_READ_TICKS: u64 = 1000;

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

/// A FEAT_LSE atomic (`LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) or `LDAPR`/`LDAPUR`/`STLUR`/`LDAR`/`STLR` may be misaligned, but if its bytes are not all inside one
/// aligned 16-byte block the hardware takes an alignment fault (Linux: SIGBUS, BUS_ADRALN). Apple M3 behaviour, measured
/// with the single-instruction fuzzer.
fn check_lse_block(addr: u64, bytes: u64) -> Result<(), MemoryError> {
    if (addr & 15) + bytes > 16 {
        return Err(MemoryError::Misaligned {
            addr,
            size: bytes as usize,
        });
    }
    Ok(())
}

impl Cpu {
    pub fn new() -> Self {
        Self {
            regs: CpuRegisters::new(),
            jit: JitBlockCache::new(),
            counter_ticks: 0x0123_4560,
            counter_hz: 19_200_000,
            linux_user: false,
            counter_started: None,
            exclusive: None,
            pauth: PointerAuth::default(),
            fp_flags_tracked: false,
            last_error: None,
        }
    }

    /// Selects the Linux generic-timer source. The virtual counter runs at 1 GHz, so one tick is
    /// one nanosecond. Deterministic mode advances with retired interpreter instructions; normal
    /// mode is derived from the host monotonic clock. The Linux runner synchronizes the counter
    /// after compiled blocks so every engine observes its retired-instruction count.
    pub fn set_linux_counter(&mut self, deterministic: bool) {
        self.counter_ticks = 0;
        self.counter_hz = 1_000_000_000;
        self.linux_user = true;
        // Linux user mode uses 48-bit VAs and does not advertise HWCAP_PACA (nor APA/API in
        // LINUX_ID_AA64ISAR1), so EL0 PAC keys are disabled (HINT forms like PACIASP/AUTIASP
        // behave as NOPs) and XPAC* preserves all 48-bit user VAs.
        self.pauth.va_bits = 48;
        self.pauth.enabled = [false; 4];
        self.counter_started = (!deterministic).then(Instant::now);
    }

    fn illegal_system_register(&self, sysreg: u16, is_read: bool) -> CpuError {
        CpuError::IllegalSystemRegister {
            access: if is_read { "MRS" } else { "MSR" },
            op1: (sysreg >> 11) & 7,
            crn: (sysreg >> 7) & 15,
            crm: (sysreg >> 3) & 15,
            op2: sysreg & 7,
            sysreg,
            pc: self.regs.pc,
        }
    }

    /// The BTI check for the instruction at PC after an indirect branch into a guarded page.
    /// Clears `PSTATE.BTYPE`. Block engines call it on entry; `step` calls it itself.
    pub fn check_landing_pad(&mut self, mmu: &Memory) -> Result<(), CpuError> {
        let btype = std::mem::take(&mut self.regs.pstate.btype);
        if btype == 0 {
            return Ok(());
        }
        let pc = self.regs.pc;
        if (pc & 3) != 0 {
            let err = CpuError::Memory(MemoryError::Misaligned { addr: pc, size: 4 });
            self.last_error = Some(err.to_string());
            return Err(err);
        }
        let raw = mmu.fetch_u32(pc).map_err(|e| {
            let err = CpuError::Memory(e);
            self.last_error = Some(err.to_string());
            err
        })?;
        if pauth::bti_compatible(raw, btype, self.pauth.bt0) {
            Ok(())
        } else {
            let err = CpuError::BranchTarget { pc, btype };
            self.last_error = Some(err.to_string());
            Err(err)
        }
    }

    fn pac_modifier(&self, modifier: PacModifier) -> u64 {
        match modifier {
            PacModifier::Reg(r) => self.regs.read_x_or_sp(r),
            PacModifier::Zero => 0,
        }
    }

    /// Takes an indirect branch: sets PC, the link register for BLR, and `PSTATE.BTYPE`.
    fn branch_indirect(&mut self, mmu: &Memory, pc: u64, target: u64, rn: u8, op: BranchRegOp) {
        if op == BranchRegOp::Blr {
            self.regs.write_x(30, pc.wrapping_add(4));
        }
        self.regs.pstate.btype = pauth::next_btype(
            op == BranchRegOp::Blr,
            op == BranchRegOp::Ret,
            rn,
            mmu.is_guarded(pc),
            mmu.is_guarded(target),
        );
        self.regs.pc = target;
    }

    /// Fetches, basic-block JIT-compiles/looks up, and executes a single AArch64 instruction, then folds the
    /// floating-point exception flags it raised into `FPSR`.
    pub fn step(&mut self, mmu: &mut Memory) -> Result<StepResult, CpuError> {
        self.counter_ticks = self.counter_ticks.wrapping_add(self.ticks_per_instruction());
        self.step_unticked(mmu)
    }

    /// What one instruction adds to the virtual counter: 1 where it counts instructions (`--deterministic`), 0 where
    /// it follows the host clock or a fixed frequency.
    #[inline(always)]
    pub(super) fn ticks_per_instruction(&self) -> u64 {
        u64::from(self.counter_hz == 1_000_000_000 && self.counter_started.is_none())
    }

    /// `step` for a block engine that has already ticked the counter for this instruction.
    pub(super) fn step_unticked(&mut self, mmu: &mut Memory) -> Result<StepResult, CpuError> {
        let (res, check_fp) = self.step_inner_with_fp_flag(mmu);
        self.finish_step(res, check_fp)
    }

    /// `step_unticked` for a block engine that holds the decoded instruction. The engine has checked the landing pad,
    /// and drops its copy when the code is written, as the interpreter's own cache does.
    pub(super) fn step_decoded(&mut self, inst: Instruction, mmu: &mut Memory) -> Result<StepResult, CpuError> {
        let mut check_fp = true;
        let res = self.execute_decoded(self.regs.pc, inst, mmu, &mut check_fp);
        self.finish_step(res, check_fp)
    }

    #[inline(always)]
    fn finish_step(&mut self, res: Result<StepResult, CpuError>, check_fp: bool) -> Result<StepResult, CpuError> {
        if check_fp {
            let raised = softfp::take_flags();
            if raised != 0 {
                self.regs.fpsr |= raised;
            }
        }
        match &res {
            Err(err) => self.last_error = Some(err.to_string()),
            Ok(StepResult::Halt(msg)) => self.last_error = Some(format!("CPU halted: {msg}")),
            _ => {}
        }
        res
    }

    #[inline(always)]
    fn may_raise_fp_flags(inst: &Instruction) -> bool {
        !matches!(
            inst,
            Instruction::Adr { .. }
                | Instruction::AddSubImm { .. }
                | Instruction::AddSubReg { .. }
                | Instruction::LogicalReg { .. }
                | Instruction::LogicalImm { .. }
                | Instruction::Bitfield { .. }
                | Instruction::Extract { .. }
                | Instruction::CondSelect { .. }
                | Instruction::CondCompare { .. }
                | Instruction::TestBranch { .. }
                | Instruction::LoadStoreReg { .. }
                | Instruction::MoveWide { .. }
                | Instruction::BranchImm { .. }
                | Instruction::BranchCond { .. }
                | Instruction::BranchReg { .. }
                | Instruction::BranchRegAuth { .. }
                | Instruction::Pauth { .. }
                | Instruction::Pacga { .. }
                | Instruction::LoadAuth { .. }
                | Instruction::CompareBranch { .. }
                | Instruction::LoadStoreImm { .. }
                | Instruction::LoadLiteral { .. }
                | Instruction::LoadStorePair { .. }
                | Instruction::Svc { .. }
                | Instruction::SystemReg { .. }
                | Instruction::Nop
        )
    }

    fn step_inner_with_fp_flag(&mut self, mmu: &mut Memory) -> (Result<StepResult, CpuError>, bool) {
        let mut check_fp = true;
        let res = self.step_inner_impl(mmu, &mut check_fp);
        (res, check_fp)
    }

    fn step_inner_impl(&mut self, mmu: &mut Memory, check_fp: &mut bool) -> Result<StepResult, CpuError> {
        let pc = self.regs.pc;
        if (pc & 3) != 0 {
            return Err(CpuError::Memory(MemoryError::Misaligned { addr: pc, size: 4 }));
        }
        if self.regs.pstate.btype != 0 {
            let raw_inst = mmu.fetch_u32(pc)?;
            let btype = std::mem::take(&mut self.regs.pstate.btype);
            if !pauth::bti_compatible(raw_inst, btype, self.pauth.bt0) {
                return Err(CpuError::BranchTarget { pc, btype });
            }
        }
        let inst = self.jit.fetch_or_compile_pc(pc, mmu)?;
        self.execute_decoded(pc, inst, mmu, check_fp)
    }

    /// Runs `inst`, already decoded from the instruction at `pc`, which is where the PC is.
    fn execute_decoded(
        &mut self,
        pc: u64,
        mut inst: Instruction,
        mmu: &mut Memory,
        check_fp: &mut bool,
    ) -> Result<StepResult, CpuError> {
        *check_fp = Self::may_raise_fp_flags(&inst);
        if let Instruction::LoadStoreRcpc {
            rt,
            rn,
            offset,
            size_bytes,
            is_load,
            is_signed,
            is_64_target,
        } = inst
        {
            // Like LDAR/STLR: a misaligned access runs if it stays inside one aligned 16-byte block and faults
            // (SIGBUS, BUS_ADRALN) if it crosses one. Apple M3 and Neoverse-N2.
            let addr = (self.regs.read_x_or_sp(rn) as i64).wrapping_add(offset) as u64;
            check_lse_block(addr, size_bytes as u64)?;
            inst = Instruction::LoadStoreImm {
                rt,
                rn,
                offset,
                size_bytes,
                is_load,
                is_signed,
                is_64_target,
                writeback: false,
                post_index: false,
            };
        }

        match inst {
            Instruction::LoadStoreRcpc { .. } => unreachable!("rewritten to LoadStoreImm above"),
            Instruction::Nop => {
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Svc { imm } => {
                // Return control to Horizon kernel dispatcher
                self.regs.advance_pc();
                Ok(StepResult::Svc(imm))
            }

            Instruction::LoadLiteral {
                rt,
                offset,
                size_bytes,
                is_signed,
                simd,
            } => {
                let addr = (pc as i64).wrapping_add(offset) as u64;
                let mut buf = [0u8; 16];
                mmu.read_bytes(addr, &mut buf[..usize::from(size_bytes)])?;
                let value = u128::from_le_bytes(buf);
                if simd {
                    self.regs.write_q(rt, value);
                } else if is_signed {
                    self.regs.write_x(rt, i64::from(value as u32 as i32) as u64);
                } else {
                    self.regs.write_x(rt, value as u64);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Adr { rd, imm, is_page } => {
                let base = if is_page { pc & !0xFFF } else { pc };
                let target = (base as i64).wrapping_add(imm) as u64;
                self.regs.write_x(rd, target);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::MoveWide {
                rd,
                imm,
                shift,
                op,
                is_64,
            } => {
                let shifted = (imm as u64) << shift;
                let val = match op {
                    MoveWideOp::Movz => shifted,
                    MoveWideOp::Movn => {
                        let mask = if is_64 { u64::MAX } else { u32::MAX as u64 };
                        (!shifted) & mask
                    }
                    MoveWideOp::Movk => {
                        let cur = if is_64 {
                            self.regs.read_x(rd)
                        } else {
                            self.regs.read_w(rd) as u64
                        };
                        let mask = !(0xFFFF_u64 << shift);
                        (cur & mask) | shifted
                    }
                };

                if is_64 {
                    self.regs.write_x(rd, val);
                } else {
                    self.regs.write_w(rd, val as u32);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::AddSubImm {
                rd,
                rn,
                imm,
                is_sub,
                set_flags,
                is_64,
            } => {
                // Immediate arithmetic always interprets Rn == 31 as SP, including CMP/CMN.
                let op1 = if rn == 31 { self.regs.sp } else { self.regs.read_x(rn) };

                let op2 = imm;

                if is_64 {
                    let (res, c, v) = if is_sub {
                        let (res, borrow) = op1.overflowing_sub(op2);
                        let v = ((op1 ^ op2) & (op1 ^ res) & (1 << 63)) != 0;
                        (res, !borrow, v)
                    } else {
                        let (res, carry) = op1.overflowing_add(op2);
                        let v = (!(op1 ^ op2) & (op1 ^ res) & (1 << 63)) != 0;
                        (res, carry, v)
                    };

                    if set_flags {
                        self.regs.pstate.n = (res as i64) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                        self.regs.write_x(rd, res);
                    } else {
                        self.regs.write_x_or_sp(rd, res);
                    }
                } else {
                    let op1_32 = op1 as u32;
                    let op2_32 = op2 as u32;

                    let (res, c, v) = if is_sub {
                        let (res, borrow) = op1_32.overflowing_sub(op2_32);
                        let v = ((op1_32 ^ op2_32) & (op1_32 ^ res) & (1 << 31)) != 0;
                        (res, !borrow, v)
                    } else {
                        let (res, carry) = op1_32.overflowing_add(op2_32);
                        let v = (!(op1_32 ^ op2_32) & (op1_32 ^ res) & (1 << 31)) != 0;
                        (res, carry, v)
                    };

                    if set_flags {
                        self.regs.pstate.n = (res as i32) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                        self.regs.write_w(rd, res);
                    } else {
                        self.regs.write_x_or_sp(rd, res as u64);
                    }
                }

                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let op1 = if is_extended && rn == 31 {
                    self.regs.sp
                } else {
                    self.regs.read_x(rn)
                };
                let raw_rm = self.regs.read_x(rm);
                let op2 = if is_extended {
                    let ext: u64 = match extend_option {
                        0b000 => (raw_rm as u8) as u64,           // UXTB
                        0b001 => (raw_rm as u16) as u64,          // UXTH
                        0b010 => (raw_rm as u32) as u64,          // UXTW
                        0b011 => raw_rm,                          // UXTX
                        0b100 => ((raw_rm as i8) as i64) as u64,  // SXTB
                        0b101 => ((raw_rm as i16) as i64) as u64, // SXTH
                        0b110 => ((raw_rm as i32) as i64) as u64, // SXTW
                        _ => raw_rm,                              // SXTX
                    };
                    ext.wrapping_shl((shift_amount & 7) as u32)
                } else if shift_amount == 0 {
                    raw_rm
                } else if is_64 {
                    let sh = (shift_amount & 63) as u32;
                    match shift_type {
                        ShiftType::Lsl => raw_rm.wrapping_shl(sh),
                        ShiftType::Lsr => raw_rm.wrapping_shr(sh),
                        ShiftType::Asr => ((raw_rm as i64).wrapping_shr(sh)) as u64,
                        // Decoder returns Undefined for ADD/SUB shifted-register shift type 11.
                        ShiftType::Ror => {
                            unreachable!("ADD/SUB shifted-register has no ROR form (decoder reserves shift 11)")
                        }
                    }
                } else {
                    let sh = (shift_amount & 31) as u32;
                    let rm32 = raw_rm as u32;
                    let shifted32 = match shift_type {
                        ShiftType::Lsl => rm32.wrapping_shl(sh),
                        ShiftType::Lsr => rm32.wrapping_shr(sh),
                        ShiftType::Asr => ((rm32 as i32).wrapping_shr(sh)) as u32,
                        // Decoder returns Undefined for ADD/SUB shifted-register shift type 11.
                        ShiftType::Ror => {
                            unreachable!("ADD/SUB shifted-register has no ROR form (decoder reserves shift 11)")
                        }
                    };
                    shifted32 as u64
                };

                if is_64 {
                    let (res, c, v) = if is_sub {
                        let (res, borrow) = op1.overflowing_sub(op2);
                        let v = ((op1 ^ op2) & (op1 ^ res) & (1 << 63)) != 0;
                        (res, !borrow, v)
                    } else {
                        let (res, carry) = op1.overflowing_add(op2);
                        let v = (!(op1 ^ op2) & (op1 ^ res) & (1 << 63)) != 0;
                        (res, carry, v)
                    };

                    if set_flags {
                        self.regs.pstate.n = (res as i64) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                    }
                    // Extended-register ADD/SUB (not ADDS/SUBS) writes SP for Rd = 31, e.g. `sub sp, sp, x12`.
                    if is_extended && !set_flags && rd == 31 {
                        self.regs.sp = res;
                    } else {
                        self.regs.write_x(rd, res);
                    }
                } else {
                    let op1_32 = op1 as u32;
                    let op2_32 = op2 as u32;

                    let (res, c, v) = if is_sub {
                        let (res, borrow) = op1_32.overflowing_sub(op2_32);
                        let v = ((op1_32 ^ op2_32) & (op1_32 ^ res) & (1 << 31)) != 0;
                        (res, !borrow, v)
                    } else {
                        let (res, carry) = op1_32.overflowing_add(op2_32);
                        let v = (!(op1_32 ^ op2_32) & (op1_32 ^ res) & (1 << 31)) != 0;
                        (res, carry, v)
                    };

                    if set_flags {
                        self.regs.pstate.n = (res as i32) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                    }
                    // WSP for Rd = 31 in the extended form, zero-extended like any W write.
                    if is_extended && !set_flags && rd == 31 {
                        self.regs.sp = res as u64;
                    } else {
                        self.regs.write_w(rd, res);
                    }
                }

                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let op1 = self.regs.read_x(rn);
                let raw_rm = self.regs.read_x(rm);
                let shifted = if shift_amount == 0 {
                    raw_rm
                } else if is_64 {
                    let sh = (shift_amount & 63) as u32;
                    match shift_type {
                        ShiftType::Lsl => raw_rm.wrapping_shl(sh),
                        ShiftType::Lsr => raw_rm.wrapping_shr(sh),
                        ShiftType::Asr => ((raw_rm as i64).wrapping_shr(sh)) as u64,
                        ShiftType::Ror => raw_rm.rotate_right(sh),
                    }
                } else {
                    let sh = (shift_amount & 31) as u32;
                    let rm32 = raw_rm as u32;
                    let shifted32 = match shift_type {
                        ShiftType::Lsl => rm32.wrapping_shl(sh),
                        ShiftType::Lsr => rm32.wrapping_shr(sh),
                        ShiftType::Asr => ((rm32 as i32).wrapping_shr(sh)) as u32,
                        ShiftType::Ror => rm32.rotate_right(sh),
                    };
                    shifted32 as u64
                };
                let op2 = if invert_rm { !shifted } else { shifted };

                let res = match op {
                    LogicalOp::And | LogicalOp::Ands => op1 & op2,
                    LogicalOp::Orr => op1 | op2,
                    LogicalOp::Eor => op1 ^ op2,
                };

                if is_64 {
                    self.regs.write_x(rd, res);
                    if set_flags {
                        self.regs.pstate.n = (res as i64) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = false;
                        self.regs.pstate.v = false;
                    }
                } else {
                    let res32 = res as u32;
                    self.regs.write_w(rd, res32);
                    if set_flags {
                        self.regs.pstate.n = (res32 as i32) < 0;
                        self.regs.pstate.z = res32 == 0;
                        self.regs.pstate.c = false;
                        self.regs.pstate.v = false;
                    }
                }

                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::LogicalImm {
                rd,
                rn,
                imm,
                op,
                set_flags,
                is_64,
            } => {
                let op1 = self.regs.read_x(rn);
                let res = match op {
                    LogicalOp::And | LogicalOp::Ands => op1 & imm,
                    LogicalOp::Orr => op1 | imm,
                    LogicalOp::Eor => op1 ^ imm,
                };
                if is_64 {
                    if set_flags {
                        self.regs.pstate.n = (res as i64) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = false;
                        self.regs.pstate.v = false;
                        self.regs.write_x(rd, res);
                    } else {
                        self.regs.write_x_or_sp(rd, res);
                    }
                } else {
                    let res32 = res as u32;
                    if set_flags {
                        self.regs.pstate.n = (res32 as i32) < 0;
                        self.regs.pstate.z = res32 == 0;
                        self.regs.pstate.c = false;
                        self.regs.pstate.v = false;
                        self.regs.write_w(rd, res32);
                    } else {
                        self.regs.write_x_or_sp(rd, res32 as u64);
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bitfield {
                rd,
                rn,
                immr,
                imms,
                opc,
                is_64,
            } => {
                let src = if is_64 {
                    self.regs.read_x(rn)
                } else {
                    self.regs.read_w(rn) as u64
                };
                let dst = if is_64 {
                    self.regs.read_x(rd)
                } else {
                    self.regs.read_w(rd) as u64
                };
                let bits: u8 = if is_64 { 64 } else { 32 };
                let r = immr % bits;
                let s = imms % bits;

                let res = if s >= r {
                    // Extract bits [s:r] -> [s-r:0]
                    let width = (s - r + 1) as u32;
                    let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
                    let extracted = (src >> r) & mask;
                    match opc {
                        0 => {
                            // SBFM: sign-extend from bit (width - 1)
                            let shift = 64 - width;
                            (((extracted << shift) as i64) >> shift) as u64
                        }
                        1 => {
                            // BFM: bitfield extract and insert into low bits of Rd
                            (dst & !mask) | extracted
                        }
                        _ => extracted, // UBFM
                    }
                } else {
                    // Left shift / insert: shift left by (bits - r), width = s + 1
                    let lshift = (bits - r) as u32;
                    let width = (s + 1) as u32;
                    let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
                    let extracted = src & mask;
                    let positioned = extracted.wrapping_shl(lshift);
                    match opc {
                        0 => {
                            // SBFIZ
                            let sign_bit = (extracted >> s) & 1;
                            if sign_bit != 0 {
                                let top_shift = lshift + width;
                                let top_mask = if top_shift >= 64 { 0 } else { u64::MAX << top_shift };
                                positioned | top_mask
                            } else {
                                positioned
                            }
                        }
                        1 => {
                            // BFI: insert into dst at [lshift + width - 1 : lshift]
                            let dst_mask = mask.wrapping_shl(lshift);
                            (dst & !dst_mask) | positioned
                        }
                        _ => positioned, // UBFIZ / LSL #imm
                    }
                };

                if is_64 {
                    self.regs.write_x(rd, res);
                } else {
                    self.regs.write_w(rd, res as u32);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Extract { rd, rn, rm, lsb, is_64 } => {
                if is_64 {
                    let hi = self.regs.read_x(rn) as u128;
                    let lo = self.regs.read_x(rm) as u128;
                    let combined = (hi << 64) | lo;
                    let res = ((combined >> (lsb & 63)) & 0xFFFF_FFFF_FFFF_FFFF) as u64;
                    self.regs.write_x(rd, res);
                } else {
                    let hi = (self.regs.read_w(rn) as u64) << 32;
                    let lo = self.regs.read_w(rm) as u64;
                    let res = ((hi | lo) >> (lsb & 31)) as u32;
                    self.regs.write_w(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::CondSelect {
                rd,
                rn,
                rm,
                cond,
                op,
                is_64,
            } => {
                let res = if self.check_condition(cond) {
                    self.regs.read_x(rn)
                } else {
                    let m = self.regs.read_x(rm);
                    match op {
                        0 => m,                 // CSEL
                        1 => m.wrapping_add(1), // CSINC
                        2 => !m,                // CSINV
                        _ => m.wrapping_neg(),  // CSNEG
                    }
                };
                if is_64 {
                    self.regs.write_x(rd, res);
                } else {
                    self.regs.write_w(rd, res as u32);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                if self.check_condition(cond) {
                    let op1 = self.regs.read_x(rn);
                    let op2 = if is_imm {
                        rm_or_imm as u64
                    } else {
                        self.regs.read_x(rm_or_imm)
                    };
                    if is_64 {
                        let (res, c, v) = if is_sub {
                            let (r, borrow) = op1.overflowing_sub(op2);
                            let v = ((op1 ^ op2) & (op1 ^ r) & (1 << 63)) != 0;
                            (r, !borrow, v)
                        } else {
                            let (r, carry) = op1.overflowing_add(op2);
                            let v = (!(op1 ^ op2) & (op1 ^ r) & (1 << 63)) != 0;
                            (r, carry, v)
                        };
                        self.regs.pstate.n = (res as i64) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                    } else {
                        let op1_32 = op1 as u32;
                        let op2_32 = op2 as u32;
                        let (res, c, v) = if is_sub {
                            let (r, borrow) = op1_32.overflowing_sub(op2_32);
                            let v = ((op1_32 ^ op2_32) & (op1_32 ^ r) & (1 << 31)) != 0;
                            (r, !borrow, v)
                        } else {
                            let (r, carry) = op1_32.overflowing_add(op2_32);
                            let v = (!(op1_32 ^ op2_32) & (op1_32 ^ r) & (1 << 31)) != 0;
                            (r, carry, v)
                        };
                        self.regs.pstate.n = (res as i32) < 0;
                        self.regs.pstate.z = res == 0;
                        self.regs.pstate.c = c;
                        self.regs.pstate.v = v;
                    }
                } else {
                    self.regs.pstate.n = (nzcv & 0b1000) != 0;
                    self.regs.pstate.z = (nzcv & 0b0100) != 0;
                    self.regs.pstate.c = (nzcv & 0b0010) != 0;
                    self.regs.pstate.v = (nzcv & 0b0001) != 0;
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::TestBranch {
                rt,
                bit,
                offset,
                is_tbnz,
            } => {
                let val = self.regs.read_x(rt);
                let bit_set = ((val >> (bit & 63)) & 1) != 0;
                if bit_set == is_tbnz {
                    self.regs.pc = (pc as i64).wrapping_add(offset) as u64;
                } else {
                    self.regs.advance_pc();
                }
                Ok(StepResult::Continue)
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
                let base = self.regs.read_x_or_sp(rn);
                let raw_m = self.regs.read_x(rm);
                let index: u64 = match option {
                    0b010 => (raw_m as u32) as u64,          // UXTW
                    0b110 => ((raw_m as i32) as i64) as u64, // SXTW
                    0b111 => raw_m,                          // SXTX
                    _ => raw_m,                              // LSL / UXTX
                };
                let eff_addr = base.wrapping_add(index.wrapping_shl(shift as u32));

                if is_load {
                    let val = match (size_bytes, is_signed) {
                        (1, false) => mmu.read_u8(eff_addr)? as u64,
                        (1, true) => ((mmu.read_u8(eff_addr)? as i8) as i64) as u64,
                        (2, false) => mmu.read_u16(eff_addr)? as u64,
                        (2, true) => ((mmu.read_u16(eff_addr)? as i16) as i64) as u64,
                        (4, false) => mmu.read_u32(eff_addr)? as u64,
                        (4, true) => ((mmu.read_u32(eff_addr)? as i32) as i64) as u64,
                        (8, _) => mmu.read_u64(eff_addr)?,
                        _ => unreachable!(),
                    };
                    if is_64_target || size_bytes == 8 {
                        self.regs.write_x(rt, val);
                    } else {
                        self.regs.write_w(rt, val as u32);
                    }
                } else {
                    match size_bytes {
                        1 => mmu.write_u8(eff_addr, self.regs.read_w(rt) as u8)?,
                        2 => mmu.write_u16(eff_addr, self.regs.read_w(rt) as u16)?,
                        4 => mmu.write_u32(eff_addr, self.regs.read_w(rt))?,
                        8 => mmu.write_u64(eff_addr, self.regs.read_x(rt))?,
                        _ => unreachable!(),
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::BranchImm { offset, link } => {
                if link {
                    self.regs.write_x(30, pc.wrapping_add(4));
                }
                self.regs.pc = (pc as i64).wrapping_add(offset) as u64;
                Ok(StepResult::Continue)
            }

            Instruction::BranchCond { offset, cond } => {
                if self.check_condition(cond) {
                    self.regs.pc = (pc as i64).wrapping_add(offset) as u64;
                } else {
                    self.regs.advance_pc();
                }
                Ok(StepResult::Continue)
            }

            Instruction::BranchReg { rn, op } => {
                let target = self.regs.read_x(rn);
                self.branch_indirect(mmu, pc, target, rn, op);
                Ok(StepResult::Continue)
            }

            Instruction::BranchRegAuth { rn, op, key, modifier } => {
                let modifier = self.pac_modifier(modifier);
                let target = self.pauth.auth(self.regs.read_x(rn), modifier, key);
                self.branch_indirect(mmu, pc, target, rn, op);
                Ok(StepResult::Continue)
            }

            Instruction::Pauth { rd, op, key, modifier } => {
                let modifier = self.pac_modifier(modifier);
                let ptr = self.regs.read_x(rd);
                let val = match op {
                    PauthOp::Sign => self.pauth.sign(ptr, modifier, key),
                    PauthOp::Auth => self.pauth.auth(ptr, modifier, key),
                    PauthOp::Strip => self.pauth.strip(ptr),
                };
                self.regs.write_x(rd, val);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Pacga { rd, rn, rm } => {
                let val = self.pauth.pacga(self.regs.read_x(rn), self.regs.read_x_or_sp(rm));
                self.regs.write_x(rd, val);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::LoadAuth {
                rt,
                rn,
                offset,
                key,
                writeback,
            } => {
                let base = self.pauth.auth(self.regs.read_x_or_sp(rn), 0, key);
                let addr = base.wrapping_add(offset as u64);
                let val = mmu.read_u64(addr)?;
                if writeback {
                    self.regs.write_x_or_sp(rn, addr);
                }
                self.regs.write_x(rt, val);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::CompareBranch {
                rt,
                offset,
                is_cbnz,
                is_64,
            } => {
                let val = if is_64 {
                    self.regs.read_x(rt)
                } else {
                    self.regs.read_w(rt) as u64
                };

                let condition_met = if is_cbnz { val != 0 } else { val == 0 };

                if condition_met {
                    self.regs.pc = (pc as i64).wrapping_add(offset) as u64;
                } else {
                    self.regs.advance_pc();
                }
                Ok(StepResult::Continue)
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
                let base = self.regs.read_x_or_sp(rn);
                let eff_addr = if post_index {
                    base
                } else {
                    (base as i64).wrapping_add(offset) as u64
                };

                if is_load {
                    match (size_bytes, is_signed) {
                        (1, false) => self.regs.write_x(rt, mmu.read_u8(eff_addr)? as u64),
                        (1, true) => self.regs.write_x(rt, (mmu.read_u8(eff_addr)? as i8 as i64) as u64),
                        (2, false) => self.regs.write_x(rt, mmu.read_u16(eff_addr)? as u64),
                        (2, true) => self.regs.write_x(rt, (mmu.read_u16(eff_addr)? as i16 as i64) as u64),
                        (4, false) => self.regs.write_w(rt, mmu.read_u32(eff_addr)?),
                        (4, true) => self.regs.write_x(rt, (mmu.read_u32(eff_addr)? as i32 as i64) as u64),
                        (8, _) => self.regs.write_x(rt, mmu.read_u64(eff_addr)?),
                        _ => unreachable!(),
                    }
                    if !is_64_target {
                        self.regs.write_w(rt, self.regs.read_w(rt));
                    }
                } else {
                    match size_bytes {
                        1 => mmu.write_u8(eff_addr, self.regs.read_w(rt) as u8)?,
                        2 => mmu.write_u16(eff_addr, self.regs.read_w(rt) as u16)?,
                        4 => mmu.write_u32(eff_addr, self.regs.read_w(rt))?,
                        8 => mmu.write_u64(eff_addr, self.regs.read_x(rt))?,
                        _ => unreachable!(),
                    }
                }

                if writeback || post_index {
                    let updated = (base as i64).wrapping_add(offset) as u64;
                    self.regs.write_x_or_sp(rn, updated);
                }

                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let base = self.regs.read_x_or_sp(rn);
                let stride = if is_64 { 8 } else { 4 };
                let eff_addr = if post_index {
                    base
                } else {
                    (base as i64).wrapping_add(offset) as u64
                };

                if is_load {
                    if is_64 {
                        let v1 = mmu.read_u64(eff_addr)?;
                        let v2 = mmu.read_u64(eff_addr.wrapping_add(stride))?;
                        self.regs.write_x(rt1, v1);
                        self.regs.write_x(rt2, v2);
                    } else {
                        let v1 = mmu.read_u32(eff_addr)?;
                        let v2 = mmu.read_u32(eff_addr.wrapping_add(stride))?;
                        if signed_word {
                            self.regs.write_x(rt1, v1 as i32 as i64 as u64);
                            self.regs.write_x(rt2, v2 as i32 as i64 as u64);
                        } else {
                            self.regs.write_w(rt1, v1);
                            self.regs.write_w(rt2, v2);
                        }
                    }
                } else {
                    mmu.check_write_span(eff_addr, 2 * stride as usize)?;
                    if is_64 {
                        mmu.write_u64(eff_addr, self.regs.read_x(rt1))?;
                        mmu.write_u64(eff_addr.wrapping_add(stride), self.regs.read_x(rt2))?;
                    } else {
                        mmu.write_u32(eff_addr, self.regs.read_w(rt1))?;
                        mmu.write_u32(eff_addr.wrapping_add(stride), self.regs.read_w(rt2))?;
                    }
                }

                if writeback || post_index {
                    let updated = (base as i64).wrapping_add(offset) as u64;
                    self.regs.write_x_or_sp(rn, updated);
                }

                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SystemReg { rt, sysreg, is_read } => {
                // System registers:
                // 0x5E82 = TPIDR_EL0   (S3_3_C13_C0_2)
                // 0x5E83 = TPIDRRO_EL0 (S3_3_C13_C0_3) - Horizon TLS Pointer
                // 0x5A10 = NZCV        (S3_3_C4_C2_0)
                // 0x5801 = CTR_EL0     (64-byte I/D cache lines)
                // 0x5F00 = CNTFRQ_EL0  (1 GHz for Linux; 19.2 MHz Horizon default)
                // 0x5F01 = CNTPCT_EL0  (Switch 2 physical timer counter)
                // 0x5F02 = CNTVCT_EL0  (Linux virtual timer counter)
                // 0x5807 = DCZID_EL0   (S3_3_C0_C0_7)
                // 0x5A20 = FPCR        (S3_3_C4_C4_0), stored only
                // 0x5A21 = FPSR        (S3_3_C4_C4_1), QC and the cumulative exception flags modelled
                if sysreg == 0x5A21 {
                    self.fp_flags_tracked = true;
                }
                if is_read {
                    let val = match sysreg {
                        0x5E82 => self.regs.tpidr_el0,
                        0x5E83 => self.regs.tpidrro_el0,
                        0x5A10 => self.regs.pstate.to_bits() as u64,
                        0x5A20 => self.regs.fpcr as u64,
                        0x5A21 => self.regs.fpsr as u64,
                        0x5801 => 0x8444_c004,
                        0x5F00 => self.counter_hz,
                        // DCZID_EL0: DC ZVA permitted, block = 2^4 words = DC_ZVA_BLOCK bytes
                        0x5807 => DC_ZVA_BLOCK.trailing_zeros() as u64 - 2,
                        // Horizon exposes its PAC/BTI discovery registers.
                        0x4031 if !self.linux_user => 1 << 8 | 1 << 28,
                        0x4021 if !self.linux_user => 1,
                        // Linux advertises HWCAP_CPUID and emulates EL0 reads of the ID space.
                        _ if self.linux_user && linux_id_register(sysreg).is_some() => {
                            linux_id_register(sysreg).unwrap_or(0)
                        }
                        0x5F01 => {
                            let now = self.counter_ticks;
                            self.counter_ticks = now.wrapping_add(COUNTER_READ_TICKS);
                            now
                        }
                        0x5F02 => match self.counter_started {
                            Some(started) => started.elapsed().as_nanos().min(u64::MAX as u128) as u64,
                            None => self.counter_ticks,
                        },
                        _ => return Err(self.illegal_system_register(sysreg, true)),
                    };
                    self.regs.write_x(rt, val);
                } else {
                    let val = self.regs.read_x(rt);
                    match sysreg {
                        0x5E82 => self.regs.tpidr_el0 = val,
                        0x5E83 => self.regs.tpidrro_el0 = val,
                        0x5A10 => self.regs.pstate.set_bits(val as u32),
                        0x5A20 => self.regs.fpcr = val as u32,
                        0x5A21 => self.regs.fpsr = val as u32 & super::registers::FPSR_MASK,
                        _ => return Err(self.illegal_system_register(sysreg, false)),
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpData2 { rd, rn, rm, op, esize } => {
                if esize == 16 {
                    let f = softfp::F16;
                    let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                    let a = (self.regs.v[rn as usize] & 0xFFFF) as u64;
                    let b = (self.regs.v[rm as usize] & 0xFFFF) as u64;
                    let r = match op {
                        FpOp2::Fadd => softfp::binop(f, env, softfp::BinOp::Add, a, b),
                        FpOp2::Fsub => softfp::binop(f, env, softfp::BinOp::Sub, a, b),
                        FpOp2::Fmul => softfp::binop(f, env, softfp::BinOp::Mul, a, b),
                        FpOp2::Fdiv => softfp::binop(f, env, softfp::BinOp::Div, a, b),
                        FpOp2::Fnmul => f.neg(softfp::binop(f, env, softfp::BinOp::Mul, a, b)),
                        _ => unreachable!("FMAX/FMIN H decoded as FpHalfMinMax"),
                    };
                    self.regs.v[rd as usize] = r as u128;
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                let is_double = esize == 64;
                if matches!(op, FpOp2::Fadd | FpOp2::Fsub | FpOp2::Fmul | FpOp2::Fdiv | FpOp2::Fnmul) {
                    let (f, env) = self.fp_env(is_double);
                    let (a, b) = (self.fp_bits(rn, is_double), self.fp_bits(rm, is_double));
                    let r = match op {
                        FpOp2::Fadd => softfp::binop(f, env, softfp::BinOp::Add, a, b),
                        FpOp2::Fsub => softfp::binop(f, env, softfp::BinOp::Sub, a, b),
                        FpOp2::Fmul => softfp::binop(f, env, softfp::BinOp::Mul, a, b),
                        FpOp2::Fdiv => softfp::binop(f, env, softfp::BinOp::Div, a, b),
                        _ => f.neg(softfp::binop(f, env, softfp::BinOp::Mul, a, b)),
                    };
                    self.set_fp_bits(rd, is_double, r);
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                // FMAX/FMIN/FMAXNM/FMINNM: only the NaN rules and FZ differ from the host, so only the flags are soft
                {
                    let (f, env) = self.fp_env(is_double);
                    softfp::raise_minmax(f, env, self.fp_bits(rn, is_double), self.fp_bits(rm, is_double));
                }
                if is_double {
                    let (mut n, mut m) = (self.regs.read_d(rn), self.regs.read_d(rm));
                    let minmax = matches!(op, FpOp2::Fmax | FpOp2::Fmin | FpOp2::Fmaxnm | FpOp2::Fminnm);
                    if minmax && self.regs.fpcr & (1 << 24) != 0 {
                        // FPCR.FZ: denormal inputs read as signed zero
                        if n != 0.0 && n.is_subnormal() {
                            n = 0.0f64.copysign(n);
                        }
                        if m != 0.0 && m.is_subnormal() {
                            m = 0.0f64.copysign(m);
                        }
                    }
                    let res = match op {
                        FpOp2::Fadd | FpOp2::Fsub | FpOp2::Fmul | FpOp2::Fdiv | FpOp2::Fnmul => {
                            unreachable!("arithmetic takes the soft-float path")
                        }
                        FpOp2::Fmax => {
                            if n.is_nan() || m.is_nan() {
                                FpNum::process_nans(&[n, m]).unwrap_or(n)
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_positive() || m.is_sign_positive() {
                                    0.0
                                } else {
                                    -0.0
                                }
                            } else {
                                n.max(m)
                            }
                        }
                        FpOp2::Fmin => {
                            if n.is_nan() || m.is_nan() {
                                FpNum::process_nans(&[n, m]).unwrap_or(n)
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_negative() || m.is_sign_negative() {
                                    -0.0
                                } else {
                                    0.0
                                }
                            } else {
                                n.min(m)
                            }
                        }
                        FpOp2::Fmaxnm => {
                            if let Some(r) = FpNum::nm_nan(n, m) {
                                r
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_positive() || m.is_sign_positive() {
                                    0.0
                                } else {
                                    -0.0
                                }
                            } else {
                                n.max(m)
                            }
                        }
                        FpOp2::Fminnm => {
                            if let Some(r) = FpNum::nm_nan(n, m) {
                                r
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_negative() || m.is_sign_negative() {
                                    -0.0
                                } else {
                                    0.0
                                }
                            } else {
                                n.min(m)
                            }
                        }
                    };
                    let res = if minmax && self.regs.fpcr & (1 << 25) != 0 && res.is_nan() {
                        f64::from_bits(0x7ff8_0000_0000_0000)
                    } else {
                        res
                    };
                    self.regs.write_d(rd, res);
                } else {
                    let (mut n, mut m) = (self.regs.read_s(rn), self.regs.read_s(rm));
                    let minmax = matches!(op, FpOp2::Fmax | FpOp2::Fmin | FpOp2::Fmaxnm | FpOp2::Fminnm);
                    if minmax && self.regs.fpcr & (1 << 24) != 0 {
                        if n != 0.0 && n.is_subnormal() {
                            n = 0.0f32.copysign(n);
                        }
                        if m != 0.0 && m.is_subnormal() {
                            m = 0.0f32.copysign(m);
                        }
                    }
                    let res = match op {
                        FpOp2::Fadd | FpOp2::Fsub | FpOp2::Fmul | FpOp2::Fdiv | FpOp2::Fnmul => {
                            unreachable!("arithmetic takes the soft-float path")
                        }
                        FpOp2::Fmax => {
                            if n.is_nan() || m.is_nan() {
                                FpNum::process_nans(&[n, m]).unwrap_or(n)
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_positive() || m.is_sign_positive() {
                                    0.0
                                } else {
                                    -0.0
                                }
                            } else {
                                n.max(m)
                            }
                        }
                        FpOp2::Fmin => {
                            if n.is_nan() || m.is_nan() {
                                FpNum::process_nans(&[n, m]).unwrap_or(n)
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_negative() || m.is_sign_negative() {
                                    -0.0
                                } else {
                                    0.0
                                }
                            } else {
                                n.min(m)
                            }
                        }
                        FpOp2::Fmaxnm => {
                            if let Some(r) = FpNum::nm_nan(n, m) {
                                r
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_positive() || m.is_sign_positive() {
                                    0.0
                                } else {
                                    -0.0
                                }
                            } else {
                                n.max(m)
                            }
                        }
                        FpOp2::Fminnm => {
                            if let Some(r) = FpNum::nm_nan(n, m) {
                                r
                            } else if n == 0.0 && m == 0.0 {
                                if n.is_sign_negative() || m.is_sign_negative() {
                                    -0.0
                                } else {
                                    0.0
                                }
                            } else {
                                n.min(m)
                            }
                        }
                    };
                    let res = if minmax && self.regs.fpcr & (1 << 25) != 0 && res.is_nan() {
                        f32::from_bits(0x7fc0_0000)
                    } else {
                        res
                    };
                    self.regs.write_s(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpData1 { rd, rn, op, esize } => {
                if op == 3 {
                    if esize == 16 {
                        let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                        let a = (self.regs.v[rn as usize] & 0xFFFF) as u64;
                        self.regs.v[rd as usize] = softfp::sqrt(softfp::F16, env, a) as u128;
                    } else {
                        let is_double = esize == 64;
                        let (f, env) = self.fp_env(is_double);
                        let a = self.fp_bits(rn, is_double);
                        self.set_fp_bits(rd, is_double, softfp::sqrt(f, env, a));
                    }
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                if matches!(op, 4 | 5 | 7) {
                    let env = softfp::Env::from_fpcr(self.regs.fpcr);
                    let (src_fmt, src_bits) = match esize {
                        16 => (softfp::F16, (self.regs.v[rn as usize] & 0xFFFF) as u64),
                        32 => (softfp::F32, self.fp_bits(rn, false)),
                        _ => (softfp::F64, self.fp_bits(rn, true)),
                    };
                    match op {
                        4 => self.set_fp_bits(rd, false, softfp::convert(src_fmt, softfp::F32, env, src_bits)),
                        5 => self.set_fp_bits(rd, true, softfp::convert(src_fmt, softfp::F64, env, src_bits)),
                        _ => {
                            self.regs.v[rd as usize] = softfp::convert(src_fmt, softfp::F16, env, src_bits) as u128;
                        }
                    }
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                match (op, esize) {
                    (0, 16) => self.regs.v[rd as usize] = self.regs.v[rn as usize] & 0xFFFF,
                    (1, 16) => self.regs.v[rd as usize] = self.regs.v[rn as usize] & 0x7FFF,
                    (2, 16) => self.regs.v[rd as usize] = (self.regs.v[rn as usize] & 0xFFFF) ^ 0x8000,
                    (0, 32) => self.regs.write_s(rd, self.regs.read_s(rn)),
                    (0, 64) => self.regs.write_d(rd, self.regs.read_d(rn)),
                    (1, 32) => self.regs.write_s(rd, self.regs.read_s(rn).abs()),
                    (1, 64) => self.regs.write_d(rd, self.regs.read_d(rn).abs()),
                    (2, 32) => self.regs.write_s(rd, -self.regs.read_s(rn)),
                    (2, 64) => self.regs.write_d(rd, -self.regs.read_d(rn)),
                    _ => {
                        return Err(CpuError::UnimplementedInstruction {
                            raw: 0,
                            pc: self.regs.pc,
                        });
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                if esize == 16 {
                    let f = softfp::F16;
                    let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                    let n = (self.regs.v[rn as usize] & 0xFFFF) as u64;
                    let m = (self.regs.v[rm as usize] & 0xFFFF) as u64;
                    let a = (self.regs.v[ra as usize] & 0xFFFF) as u64;
                    let n = if o0 != o1 { f.neg(n) } else { n };
                    let a = if o1 { f.neg(a) } else { a };
                    self.regs.v[rd as usize] = softfp::fma(f, env, n, m, a) as u128;
                } else {
                    let is_double = esize == 64;
                    let (f, env) = self.fp_env(is_double);
                    let (n, m, a) = (
                        self.fp_bits(rn, is_double),
                        self.fp_bits(rm, is_double),
                        self.fp_bits(ra, is_double),
                    );
                    let n = if o0 != o1 { f.neg(n) } else { n };
                    let a = if o1 { f.neg(a) } else { a };
                    self.set_fp_bits(rd, is_double, softfp::fma(f, env, n, m, a));
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpRound { rd, rn, op, is_double } => {
                // FRINTX/FRINTI (op 6, 7) round with FPCR.RMode; with FPCR.FZ a denormal input reads as zero
                let (f, env) = self.fp_env(is_double);
                let inexact_flag = op == 6; // FRINTX raises IXC, FRINTI does not
                let op = if op >= 6 {
                    match env.round {
                        softfp::Round::Nearest => 0,
                        softfp::Round::Up => 1,
                        softfp::Round::Down => 2,
                        softfp::Round::Zero => 3,
                        softfp::Round::Odd => unreachable!("round-to-odd is not an FPCR mode"),
                    }
                } else {
                    op
                };
                let flushed = softfp::flush_input(f, env, self.fp_bits(rn, is_double));
                if is_double {
                    let v = f64::from_bits(flushed);
                    // Arm FPRoundInt: a NaN operand is returned quieted (a signalling NaN gets its quiet bit set)
                    let r = if v.is_nan() {
                        if env.dn {
                            FpNum::default_nan_if_nan(v)
                        } else {
                            v.quieted()
                        }
                    } else {
                        match op {
                            1 => v.ceil(),
                            2 => v.floor(),
                            3 => v.trunc(),
                            4 => v.round(),
                            _ => v.round_ties_even(),
                        }
                    };
                    softfp::raise_round_int(f, flushed, v, r, inexact_flag);
                    self.regs.write_d(rd, r);
                } else {
                    let v = f32::from_bits(flushed as u32);
                    // Arm FPRoundInt: a NaN operand is returned quieted (a signalling NaN gets its quiet bit set)
                    let r = if v.is_nan() {
                        if env.dn {
                            FpNum::default_nan_if_nan(v)
                        } else {
                            v.quieted()
                        }
                    } else {
                        match op {
                            1 => v.ceil(),
                            2 => v.floor(),
                            3 => v.trunc(),
                            4 => v.round(),
                            _ => v.round_ties_even(),
                        }
                    };
                    softfp::raise_round_int(f, flushed, v as f64, r as f64, inexact_flag);
                    self.regs.write_s(rd, r);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpIntConv {
                rd,
                rn,
                opcode,
                rmode,
                is_64,
                is_double,
            } => {
                if opcode == 2 || opcode == 3 {
                    // SCVTF / UCVTF: integer register to float
                    let signed = opcode == 2;
                    let x = if is_64 {
                        self.regs.read_x(rn)
                    } else {
                        self.regs.read_w(rn) as u64
                    };
                    let x = if signed && !is_64 {
                        x as u32 as i32 as i64 as u64
                    } else {
                        x
                    };
                    let (f, env) = self.fp_env(is_double);
                    let neg = signed && (x as i64) < 0;
                    let mag = if neg { (x as i64).unsigned_abs() } else { x };
                    self.set_fp_bits(rd, is_double, softfp::int_to_fp(f, env, neg, mag, 0));
                } else {
                    // float to integer with the rounding mode in rmode (opcodes 4/5 are ties-away)
                    let (f, env) = self.fp_env(is_double);
                    let src = softfp::flush_input(f, env, self.fp_bits(rn, is_double));
                    let v = if is_double {
                        f64::from_bits(src)
                    } else {
                        f32::from_bits(src as u32) as f64
                    };
                    let rounded = if opcode >= 4 {
                        v.round()
                    } else {
                        match rmode {
                            0 => v.round_ties_even(),
                            1 => v.ceil(),
                            2 => v.floor(),
                            _ => v.trunc(),
                        }
                    };
                    let signed = opcode == 0 || opcode == 4;
                    softfp::raise_to_int(f, src, v, rounded, signed, is_64);
                    let out: u64 = match (signed, is_64) {
                        (true, true) => rounded as i64 as u64,
                        (true, false) => rounded as i32 as u32 as u64,
                        (false, true) => rounded as u64,
                        (false, false) => rounded as u32 as u64,
                    };
                    self.regs.write_x(rd, out);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpFixedConv {
                rd,
                rn,
                opcode,
                fbits,
                is_64,
                is_double,
            } => {
                let scale = 2f64.powi(fbits as i32);
                if opcode >= 2 {
                    // SCVTF / UCVTF: fixed-point integer register to float
                    let x = if is_64 {
                        self.regs.read_x(rn)
                    } else {
                        self.regs.read_w(rn) as u64
                    };
                    let (f, env) = self.fp_env(is_double);
                    let sx = if is_64 { x as i64 } else { x as u32 as i32 as i64 };
                    let neg = opcode == 2 && sx < 0;
                    let mag = if opcode == 2 {
                        sx.unsigned_abs()
                    } else if is_64 {
                        x
                    } else {
                        x as u32 as u64
                    };
                    self.set_fp_bits(rd, is_double, softfp::int_to_fp(f, env, neg, mag, fbits as u32));
                } else {
                    // FCVTZS / FCVTZU: scale, then truncate toward zero with saturation
                    let (f, env) = self.fp_env(is_double);
                    let src = softfp::flush_input(f, env, self.fp_bits(rn, is_double));
                    let v = if is_double {
                        f64::from_bits(src)
                    } else {
                        f32::from_bits(src as u32) as f64
                    };
                    let t = (v * scale).trunc();
                    softfp::raise_to_int(f, src, v * scale, t, opcode == 0, is_64);
                    let out: u64 = match (opcode == 0, is_64) {
                        (true, true) => t as i64 as u64,
                        (true, false) => t as i32 as u32 as u64,
                        (false, true) => t as u64,
                        (false, false) => t as u32 as u64,
                    };
                    self.regs.write_x(rd, out);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpCondSelect {
                rd,
                rn,
                rm,
                cond,
                esize,
            } => {
                let src = if self.check_condition(cond) { rn } else { rm };
                let mask: u128 = match esize {
                    16 => u16::MAX as u128,
                    32 => u32::MAX as u128,
                    _ => u64::MAX as u128,
                };
                self.regs.write_q(rd, self.regs.read_q(src) & mask);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpCompare {
                rn,
                rm,
                is_zero,
                esize,
                signalling,
            } => {
                let (n_f, z_f, c_f, v_f) = if esize == 16 {
                    let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                    let a = softfp::flush_input(softfp::F16, env, (self.regs.v[rn as usize] & 0xFFFF) as u64);
                    let b = if is_zero {
                        0
                    } else {
                        softfp::flush_input(softfp::F16, env, (self.regs.v[rm as usize] & 0xFFFF) as u64)
                    };
                    softfp::raise_compare(softfp::F16, a, b, signalling);
                    softfp::compare_f16_nzcv(a, b)
                } else {
                    let is_double = esize == 64;
                    let (f, _) = self.fp_env(is_double);
                    let b_bits = if is_zero { 0 } else { self.fp_bits(rm, is_double) };
                    softfp::raise_compare(f, self.fp_bits(rn, is_double), b_bits, signalling);
                    let (n, m) = if is_zero {
                        (self.fp_cmp_operand(rn, is_double), 0.0)
                    } else {
                        (self.fp_cmp_operand(rn, is_double), self.fp_cmp_operand(rm, is_double))
                    };
                    if n.is_nan() || m.is_nan() {
                        (false, false, true, true)
                    } else if n == m {
                        (false, true, true, false)
                    } else if n < m {
                        (true, false, false, false)
                    } else {
                        (false, false, true, false)
                    }
                };
                self.regs.pstate.n = n_f;
                self.regs.pstate.z = z_f;
                self.regs.pstate.c = c_f;
                self.regs.pstate.v = v_f;

                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::AddSubCarry {
                rd,
                rn,
                rm,
                is_sub,
                set_flags,
                is_64,
            } => {
                let bits = if is_64 { 64 } else { 32 };
                let mask = if is_64 { u64::MAX } else { u32::MAX as u64 };
                let a = self.regs.read_x(rn) & mask;
                let b = self.regs.read_x(rm) & mask;
                let b = if is_sub { !b & mask } else { b };
                let carry_in = self.regs.pstate.c as u128;
                let wide = a as u128 + b as u128 + carry_in;
                let res = (wide as u64) & mask;
                if set_flags {
                    let sign = 1u64 << (bits - 1);
                    self.regs.pstate.n = res & sign != 0;
                    self.regs.pstate.z = res == 0;
                    self.regs.pstate.c = wide >> bits != 0;
                    self.regs.pstate.v = (!(a ^ b) & (a ^ res) & sign) != 0;
                }
                self.regs.write_x(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpCondCompare {
                rn,
                rm,
                nzcv,
                cond,
                esize,
                signalling,
            } => {
                let (n, z, c, v) = if self.check_condition(cond) {
                    if esize == 16 {
                        let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                        let a = softfp::flush_input(softfp::F16, env, (self.regs.v[rn as usize] & 0xFFFF) as u64);
                        let b = softfp::flush_input(softfp::F16, env, (self.regs.v[rm as usize] & 0xFFFF) as u64);
                        softfp::raise_compare(softfp::F16, a, b, signalling);
                        softfp::compare_f16_nzcv(a, b)
                    } else {
                        let is_double = esize == 64;
                        let (f, _) = self.fp_env(is_double);
                        softfp::raise_compare(f, self.fp_bits(rn, is_double), self.fp_bits(rm, is_double), signalling);
                        let (a, b) = (self.fp_cmp_operand(rn, is_double), self.fp_cmp_operand(rm, is_double));
                        if a.is_nan() || b.is_nan() {
                            (false, false, true, true)
                        } else if a == b {
                            (false, true, true, false)
                        } else if a < b {
                            (true, false, false, false)
                        } else {
                            (false, false, true, false)
                        }
                    }
                } else {
                    (nzcv & 8 != 0, nzcv & 4 != 0, nzcv & 2 != 0, nzcv & 1 != 0)
                };
                self.regs.pstate.n = n;
                self.regs.pstate.z = z;
                self.regs.pstate.c = c;
                self.regs.pstate.v = v;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpMovGen { rd, rn, to_fp, is_64 } => {
                if to_fp {
                    if is_64 {
                        self.regs.write_d(rd, f64::from_bits(self.regs.read_x(rn)));
                    } else {
                        self.regs.write_s(rd, f32::from_bits(self.regs.read_w(rn)));
                    }
                } else if is_64 {
                    self.regs.write_x(rd, self.regs.read_d(rn).to_bits());
                } else {
                    self.regs.write_w(rd, self.regs.read_s(rn).to_bits());
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpMovTopHalf { rd, rn, to_fp } => {
                if to_fp {
                    let low = self.regs.read_q(rd) & u128::from(u64::MAX);
                    self.regs.write_q(rd, low | (u128::from(self.regs.read_x(rn)) << 64));
                } else {
                    self.regs.write_x(rd, (self.regs.read_q(rn) >> 64) as u64);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpMovGenHalf { rd, rn, to_fp, is_64 } => {
                // a bit-pattern move of the low 16 bits; everything above them in the destination is zero
                if to_fp {
                    let bits = self.regs.read_x(rn) & 0xFFFF;
                    self.regs.write_q(rd, bits as u128);
                } else {
                    let bits = (self.regs.read_q(rn) & 0xFFFF) as u64;
                    if is_64 {
                        self.regs.write_x(rd, bits);
                    } else {
                        self.regs.write_w(rd, bits as u32);
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bfcvt { rd, rn } => {
                let env = softfp::Env::from_fpcr(self.regs.fpcr);
                let r = softfp::convert(
                    softfp::F32,
                    softfp::BF16,
                    env,
                    self.regs.read_q(rn) as u64 & 0xFFFF_FFFF,
                );
                self.regs.write_q(rd, r as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bfcvtn { rd, rn, q } => {
                let env = softfp::Env::from_fpcr(self.regs.fpcr);
                let n = self.regs.read_q(rn);
                let mut half = 0u128;
                for i in 0..4 {
                    let b = softfp::convert(softfp::F32, softfp::BF16, env, simd::lane(n, 32, i));
                    half |= (b as u128) << (16 * i);
                }
                let r = if q {
                    (self.regs.read_q(rd) & u64::MAX as u128) | half << 64
                } else {
                    half
                };
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bfmlal { rd, rn, rm, top, index } => {
                let env = softfp::Env::from_fpcr(self.regs.fpcr);
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let mut out = 0u128;
                for e in 0..4 {
                    let sel = 2 * e + top as usize;
                    let a = simd::lane(n, 16, sel) << 16;
                    let b = simd::lane(m, 16, index.map_or(sel, usize::from)) << 16;
                    let r = softfp::fma(softfp::F32, env, a, b, simd::lane(d, 32, e));
                    out |= (r as u128) << (32 * e);
                }
                self.regs.write_q(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bfdot { rd, rn, rm, q, index } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let mut out = 0u128;
                for e in 0..if q { 4 } else { 2 } {
                    let p = index.map_or(e, usize::from);
                    let ns = [simd::lane(n, 16, 2 * e), simd::lane(n, 16, 2 * e + 1)];
                    let ms = [simd::lane(m, 16, 2 * p), simd::lane(m, 16, 2 * p + 1)];
                    out |= (simd::bf_dot_add(simd::lane(d, 32, e), ns, ms) as u128) << (32 * e);
                }
                self.regs.write_q(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Bfmmla { rd, rn, rm } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let mut out = 0u128;
                for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let mut sum = simd::lane(d, 32, 2 * i + j);
                    for k in 0..2 {
                        let ns = [simd::lane(n, 16, 4 * i + 2 * k), simd::lane(n, 16, 4 * i + 2 * k + 1)];
                        let ms = [simd::lane(m, 16, 4 * j + 2 * k), simd::lane(m, 16, 4 * j + 2 * k + 1)];
                        sum = simd::bf_dot_add(sum, ns, ms);
                    }
                    out |= (sum as u128) << (32 * (2 * i + j));
                }
                self.regs.write_q(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdMmla {
                rd,
                rn,
                rm,
                n_signed,
                m_signed,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let byte = |v: u128, i: usize, signed: bool| {
                    let x = simd::lane(v, 8, i);
                    if signed { x as u8 as i8 as i32 } else { x as i32 }
                };
                let mut out = 0u128;
                for (i, j) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let mut acc = simd::lane(d, 32, 2 * i + j) as u32;
                    for k in 0..8 {
                        let prod = byte(n, 8 * i + k, n_signed).wrapping_mul(byte(m, 8 * j + k, m_signed));
                        acc = acc.wrapping_add(prod as u32);
                    }
                    out |= (acc as u128) << (32 * (2 * i + j));
                }
                self.regs.write_q(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpRoundHalf { rd, rn, op } => {
                // op: 0 N, 1 P, 2 M, 3 Z, 4 A, 6 X, 7 I; FRINTX/FRINTI round with FPCR.RMode, FRINTX raises IXC
                let fpcr = self.regs.fpcr;
                let rm = match op {
                    0 => simd::Rm::Ne,
                    1 => simd::Rm::Up,
                    2 => simd::Rm::Down,
                    3 => simd::Rm::Zero,
                    4 => simd::Rm::Away,
                    _ => simd::fpcr_rm(fpcr),
                };
                let src = self.regs.read_q(rn) as u64 & 0xFFFF;
                self.regs
                    .write_q(rd, simd::fp16_round_int(src, rm, op == 6, fpcr) as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpIntConvHalf {
                rd,
                rn,
                opcode,
                rmode,
                is_64,
            } => {
                let f = softfp::F16;
                let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                if opcode == 2 || opcode == 3 {
                    // SCVTF / UCVTF: integer register to half, rounded under FPCR.RMode
                    let signed = opcode == 2;
                    let x = if is_64 {
                        self.regs.read_x(rn)
                    } else {
                        self.regs.read_w(rn) as u64
                    };
                    let x = if signed && !is_64 {
                        x as u32 as i32 as i64 as u64
                    } else {
                        x
                    };
                    let neg = signed && (x as i64) < 0;
                    let mag = if neg { (x as i64).unsigned_abs() } else { x };
                    self.regs.write_q(rd, softfp::int_to_fp(f, env, neg, mag, 0) as u128);
                } else {
                    // half to integer with the rounding mode in rmode (opcodes 4/5 are ties-away)
                    let rm = match (opcode >= 4, rmode) {
                        (true, _) => simd::Rm::Away,
                        (_, 0) => simd::Rm::Ne,
                        (_, 1) => simd::Rm::Up,
                        (_, 2) => simd::Rm::Down,
                        _ => simd::Rm::Zero,
                    };
                    let signed = opcode == 0 || opcode == 4;
                    let src = self.regs.read_q(rn) as u64 & 0xFFFF;
                    let out = simd::fp16_to_int(src, rm, signed, 0, if is_64 { 64 } else { 32 }, self.regs.fpcr);
                    self.regs.write_x(rd, out);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpFixedConvHalf {
                rd,
                rn,
                opcode,
                fbits,
                is_64,
            } => {
                let f = softfp::F16;
                let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                if opcode >= 2 {
                    // SCVTF / UCVTF: fixed-point integer register to half
                    let x = if is_64 {
                        self.regs.read_x(rn)
                    } else {
                        self.regs.read_w(rn) as u64
                    };
                    let sx = if is_64 { x as i64 } else { x as u32 as i32 as i64 };
                    let neg = opcode == 2 && sx < 0;
                    let mag = if opcode == 2 {
                        sx.unsigned_abs()
                    } else if is_64 {
                        x
                    } else {
                        x as u32 as u64
                    };
                    self.regs
                        .write_q(rd, softfp::int_to_fp(f, env, neg, mag, fbits as u32) as u128);
                } else {
                    // FCVTZS / FCVTZU: scale, then truncate toward zero with saturation
                    let src = self.regs.read_q(rn) as u64 & 0xFFFF;
                    let bits = if is_64 { 64 } else { 32 };
                    let out = simd::fp16_to_int(src, simd::Rm::Zero, opcode == 0, fbits as u32, bits, self.regs.fpcr);
                    self.regs.write_x(rd, out);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpLoadStoreImm {
                rt,
                rn,
                offset,
                is_load,
                is_double,
            } => {
                let base = self.regs.read_x_or_sp(rn);
                let eff_addr = (base as i64).wrapping_add(offset) as u64;
                if is_load {
                    if is_double {
                        let bits = mmu.read_u64(eff_addr)?;
                        self.regs.write_d(rt, f64::from_bits(bits));
                    } else {
                        let bits = mmu.read_u32(eff_addr)?;
                        self.regs.write_s(rt, f32::from_bits(bits));
                    }
                } else if is_double {
                    mmu.write_u64(eff_addr, self.regs.read_d(rt).to_bits())?;
                } else {
                    mmu.write_u32(eff_addr, self.regs.read_s(rt).to_bits())?;
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::MultiplyAddSub {
                rd,
                rn,
                rm,
                ra,
                is_sub,
                is_64,
            } => {
                if is_64 {
                    let n = self.regs.read_x(rn);
                    let m = self.regs.read_x(rm);
                    let a = self.regs.read_x(ra);
                    let prod = n.wrapping_mul(m);
                    let res = if is_sub {
                        a.wrapping_sub(prod)
                    } else {
                        a.wrapping_add(prod)
                    };
                    self.regs.write_x(rd, res);
                } else {
                    let n = self.regs.read_w(rn);
                    let m = self.regs.read_w(rm);
                    let a = self.regs.read_w(ra);
                    let prod = n.wrapping_mul(m);
                    let res = if is_sub {
                        a.wrapping_sub(prod)
                    } else {
                        a.wrapping_add(prod)
                    };
                    self.regs.write_w(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Divide {
                rd,
                rn,
                rm,
                is_signed,
                is_64,
            } => {
                if is_64 {
                    let n = self.regs.read_x(rn);
                    let m = self.regs.read_x(rm);
                    let res = if m == 0 {
                        0
                    } else if is_signed {
                        (n as i64).wrapping_div(m as i64) as u64
                    } else {
                        n / m
                    };
                    self.regs.write_x(rd, res);
                } else {
                    let n = self.regs.read_w(rn);
                    let m = self.regs.read_w(rm);
                    let res = if m == 0 {
                        0
                    } else if is_signed {
                        (n as i32).wrapping_div(m as i32) as u32
                    } else {
                        n / m
                    };
                    self.regs.write_w(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::ShiftReg {
                rd,
                rn,
                rm,
                shift_type,
                is_64,
            } => {
                if is_64 {
                    let n = self.regs.read_x(rn);
                    let shift = (self.regs.read_x(rm) & 63) as u32;
                    let res = match shift_type {
                        ShiftType::Lsl => n.wrapping_shl(shift),
                        ShiftType::Lsr => n.wrapping_shr(shift),
                        ShiftType::Asr => ((n as i64).wrapping_shr(shift)) as u64,
                        ShiftType::Ror => n.rotate_right(shift),
                    };
                    self.regs.write_x(rd, res);
                } else {
                    let n = self.regs.read_w(rn);
                    let shift = self.regs.read_w(rm) & 31;
                    let res = match shift_type {
                        ShiftType::Lsl => n.wrapping_shl(shift),
                        ShiftType::Lsr => n.wrapping_shr(shift),
                        ShiftType::Asr => ((n as i32).wrapping_shr(shift)) as u32,
                        ShiftType::Ror => n.rotate_right(shift),
                    };
                    self.regs.write_w(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdLoadStoreQ {
                rt,
                rn,
                offset,
                is_load,
            } => {
                let base = self.regs.read_x_or_sp(rn);
                let addr = (base as i64).wrapping_add(offset) as u64;
                if is_load {
                    let lo = mmu.read_u64(addr)? as u128;
                    let hi = mmu.read_u64(addr + 8)? as u128;
                    self.regs.write_q(rt, lo | (hi << 64));
                } else {
                    let q = self.regs.read_q(rt);
                    // One register, so it is written whole or not at all, like the other `Q` stores.
                    mmu.write_bytes(addr, &q.to_le_bytes())?;
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdVec2D { rd, rn, rm, op } => {
                let a = self.regs.read_q(rn);
                let b = self.regs.read_q(rm);
                // FADD/FSUB/FMUL/FDIV share the lane code with the generic FP three-same arm so NaN selection
                // (signalling first, then operand order) and the default NaN match Arm instead of the host.
                let shared = match op {
                    FpOp2::Fadd => Some(crate::cpu::instructions::SimdFpOp3::Fadd),
                    FpOp2::Fsub => Some(crate::cpu::instructions::SimdFpOp3::Fsub),
                    FpOp2::Fmul => Some(crate::cpu::instructions::SimdFpOp3::Fmul),
                    FpOp2::Fdiv => Some(crate::cpu::instructions::SimdFpOp3::Fdiv),
                    _ => None,
                };
                let mut out = 0u128;
                if let Some(s) = shared {
                    out = simd::fp_three_same_fpcr(s, 0, a, b, true, true, self.regs.fpcr);
                } else {
                    for lane in 0..2 {
                        let n = f64::from_bits((a >> (lane * 64)) as u64);
                        let m = f64::from_bits((b >> (lane * 64)) as u64);
                        let value = match op {
                            FpOp2::Fnmul => -(n * m),
                            FpOp2::Fmax => {
                                if n.is_nan() || m.is_nan() {
                                    n + m
                                } else {
                                    n.max(m)
                                }
                            }
                            FpOp2::Fmin => {
                                if n.is_nan() || m.is_nan() {
                                    n + m
                                } else {
                                    n.min(m)
                                }
                            }
                            FpOp2::Fmaxnm => {
                                if let Some(r) = FpNum::nm_nan(n, m) {
                                    r
                                } else if n == 0.0 && m == 0.0 {
                                    if n.is_sign_positive() || m.is_sign_positive() {
                                        0.0
                                    } else {
                                        -0.0
                                    }
                                } else {
                                    n.max(m)
                                }
                            }
                            _ => {
                                if let Some(r) = FpNum::nm_nan(n, m) {
                                    r
                                } else if n == 0.0 && m == 0.0 {
                                    if n.is_sign_negative() || m.is_sign_negative() {
                                        -0.0
                                    } else {
                                        0.0
                                    }
                                } else {
                                    n.min(m)
                                }
                            }
                        };
                        out |= (value.to_bits() as u128) << (lane * 64);
                    }
                }
                self.regs.write_q(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdVec4S { rd, rn, rm, op } => {
                let shared = match op {
                    FpOp2::Fadd => Some(crate::cpu::instructions::SimdFpOp3::Fadd),
                    FpOp2::Fsub => Some(crate::cpu::instructions::SimdFpOp3::Fsub),
                    FpOp2::Fmul => Some(crate::cpu::instructions::SimdFpOp3::Fmul),
                    FpOp2::Fdiv => Some(crate::cpu::instructions::SimdFpOp3::Fdiv),
                    _ => None,
                };
                if let Some(s) = shared {
                    let (a, b) = (self.regs.read_q(rn), self.regs.read_q(rm));
                    self.regs
                        .write_q(rd, simd::fp_three_same_fpcr(s, 0, a, b, false, true, self.regs.fpcr));
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                let a = self.regs.read_v4s(rn);
                let b = self.regs.read_v4s(rm);
                let mut out = [0.0f32; 4];
                for i in 0..4 {
                    out[i] = match op {
                        FpOp2::Fnmul => -(a[i] * b[i]),
                        FpOp2::Fmax | FpOp2::Fmaxnm => a[i].max(b[i]),
                        _ => a[i].min(b[i]),
                    };
                }
                self.regs.write_v4s(rd, out);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::LoadStoreExclusive {
                rt,
                rn,
                rs,
                size_bytes,
                is_load,
                is_exclusive,
            } => {
                let addr = self.regs.read_x_or_sp(rn);
                // Exclusives, like plain LDAR/STLR, may be misaligned inside one 16-byte block (measured); crossing it
                // is an alignment fault (Linux: SIGBUS, BUS_ADRALN). The check comes first, so a crossing STXR
                // faults whatever the monitor holds.
                check_lse_block(addr, size_bytes as u64)?;
                let key = Some((addr, size_bytes));
                if !is_load && is_exclusive && self.exclusive.take() != key {
                    // The monitor was lost (CLREX, another thread ran, or it tags another address or size):
                    // fail, no store. A page that cannot be written still faults (Apple M3 and Neoverse-V3).
                    mmu.check_write(addr, size_bytes as usize)?;
                    self.regs.write_w(rs, 1);
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                if is_load && is_exclusive {
                    self.exclusive = key;
                }
                if is_load {
                    let val = match size_bytes {
                        1 => mmu.read_u8(addr)? as u64,
                        2 => mmu.read_u16(addr)? as u64,
                        4 => mmu.read_u32(addr)? as u64,
                        8 => mmu.read_u64(addr)?,
                        _ => unreachable!(),
                    };
                    if size_bytes == 8 {
                        self.regs.write_x(rt, val);
                    } else {
                        self.regs.write_w(rt, val as u32);
                    }
                } else {
                    match size_bytes {
                        1 => mmu.write_u8(addr, self.regs.read_w(rt) as u8)?,
                        2 => mmu.write_u16(addr, self.regs.read_w(rt) as u16)?,
                        4 => mmu.write_u32(addr, self.regs.read_w(rt))?,
                        8 => mmu.write_u64(addr, self.regs.read_x(rt))?,
                        _ => unreachable!(),
                    }
                    if is_exclusive {
                        // Store-exclusive succeeded -> status register Ws = 0
                        self.regs.write_w(rs, 0);
                    }
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::LoadStoreExclusivePair {
                rt,
                rt2,
                rn,
                rs,
                is_64,
                is_load,
            } => {
                let addr = self.regs.read_x_or_sp(rn);
                let elem: u64 = if is_64 { 8 } else { 4 };
                // The pair is one access of 8 (W) or 16 (X) bytes under the same 16-byte block rule.
                check_lse_block(addr, elem * 2)?;
                if is_load {
                    let (lo, hi) = if is_64 {
                        (mmu.read_u64(addr)?, mmu.read_u64(addr.wrapping_add(8))?)
                    } else {
                        (mmu.read_u32(addr)? as u64, mmu.read_u32(addr.wrapping_add(4))? as u64)
                    };
                    self.exclusive = Some((addr, (elem * 2) as u8));
                    self.regs.write_x(rt, lo);
                    self.regs.write_x(rt2, hi);
                } else if self.exclusive.take() != Some((addr, (elem * 2) as u8)) {
                    mmu.check_write(addr, (elem * 2) as usize)?;
                    self.regs.write_w(rs, 1);
                } else {
                    let (lo, hi) = (self.regs.read_x(rt), self.regs.read_x(rt2));
                    if is_64 {
                        mmu.write_u64(addr, lo)?;
                        mmu.write_u64(addr.wrapping_add(8), hi)?;
                    } else {
                        mmu.write_u32(addr, lo as u32)?;
                        mmu.write_u32(addr.wrapping_add(4), hi as u32)?;
                    }
                    self.regs.write_w(rs, 0);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::AtomicRmw {
                rs,
                rt,
                rn,
                size_bytes,
                op,
            } => {
                let addr = self.regs.read_x_or_sp(rn);
                check_lse_block(addr, size_bytes as u64)?;
                let mask = if size_bytes == 8 {
                    u64::MAX
                } else {
                    (1u64 << (size_bytes * 8)) - 1
                };
                let old = match size_bytes {
                    1 => mmu.read_u8(addr)? as u64,
                    2 => mmu.read_u16(addr)? as u64,
                    4 => mmu.read_u32(addr)? as u64,
                    _ => mmu.read_u64(addr)?,
                };
                let operand = self.regs.read_x(rs) & mask;
                let bits = size_bytes as u32 * 8;
                let sext = |v: u64| ((v << (64 - bits)) as i64) >> (64 - bits);
                let new = match op {
                    AtomicOp::Add => old.wrapping_add(operand),
                    AtomicOp::Clr => old & !operand,
                    AtomicOp::Eor => old ^ operand,
                    AtomicOp::Set => old | operand,
                    AtomicOp::Smax => sext(old).max(sext(operand)) as u64,
                    AtomicOp::Smin => sext(old).min(sext(operand)) as u64,
                    AtomicOp::Umax => old.max(operand),
                    AtomicOp::Umin => old.min(operand),
                    AtomicOp::Swp => operand,
                } & mask;
                match size_bytes {
                    1 => mmu.write_u8(addr, new as u8)?,
                    2 => mmu.write_u16(addr, new as u16)?,
                    4 => mmu.write_u32(addr, new as u32)?,
                    _ => mmu.write_u64(addr, new)?,
                }
                self.regs.write_x(rt, old);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Cas { rs, rt, rn, size_bytes } => {
                let addr = self.regs.read_x_or_sp(rn);
                check_lse_block(addr, size_bytes as u64)?;
                let mask = if size_bytes == 8 {
                    u64::MAX
                } else {
                    (1u64 << (size_bytes * 8)) - 1
                };
                let old = match size_bytes {
                    1 => mmu.read_u8(addr)? as u64,
                    2 => mmu.read_u16(addr)? as u64,
                    4 => mmu.read_u32(addr)? as u64,
                    _ => mmu.read_u64(addr)?,
                };
                if old == self.regs.read_x(rs) & mask {
                    let new = self.regs.read_x(rt);
                    match size_bytes {
                        1 => mmu.write_u8(addr, new as u8)?,
                        2 => mmu.write_u16(addr, new as u16)?,
                        4 => mmu.write_u32(addr, new as u32)?,
                        _ => mmu.write_u64(addr, new)?,
                    }
                }
                self.regs.write_x(rs, old);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Casp { rs, rt, rn, is_64 } => {
                let addr = self.regs.read_x_or_sp(rn);
                check_lse_block(addr, if is_64 { 16 } else { 8 })?;
                let (cmp, new) = (
                    [self.regs.read_x(rs), self.regs.read_x(rs + 1)],
                    [self.regs.read_x(rt), self.regs.read_x(rt + 1)],
                );
                let (old, hit) = if is_64 {
                    let old = [mmu.read_u64(addr)?, mmu.read_u64(addr.wrapping_add(8))?];
                    (old, old == cmp)
                } else {
                    let old = [mmu.read_u32(addr)? as u64, mmu.read_u32(addr.wrapping_add(4))? as u64];
                    (old, old[0] == cmp[0] & 0xFFFF_FFFF && old[1] == cmp[1] & 0xFFFF_FFFF)
                };
                if hit {
                    if is_64 {
                        mmu.write_u64(addr, new[0])?;
                        mmu.write_u64(addr.wrapping_add(8), new[1])?;
                    } else {
                        mmu.write_u32(addr, new[0] as u32)?;
                        mmu.write_u32(addr.wrapping_add(4), new[1] as u32)?;
                    }
                }
                self.regs.write_x(rs, old[0]);
                self.regs.write_x(rs + 1, old[1]);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let base = self.regs.read_x_or_sp(rn);
                let updated = (base as i64).wrapping_add(offset) as u64;
                let addr = if post_index { base } else { updated };
                let n = size_bytes as usize;
                if !is_load {
                    mmu.check_write_span(addr, 2 * n)?;
                }
                for (i, rt) in [rt1, rt2].into_iter().enumerate() {
                    let at = addr.wrapping_add((i * n) as u64);
                    if is_load {
                        let mut buf = [0u8; 16];
                        mmu.read_bytes(at, &mut buf[..n])?;
                        self.regs.write_q(rt, u128::from_le_bytes(buf));
                    } else {
                        mmu.write_bytes(at, &self.regs.read_q(rt).to_le_bytes()[..n])?;
                    }
                }
                if writeback {
                    self.regs.write_x_or_sp(rn, updated);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::DcZva { rt } => {
                let addr = self.regs.read_x(rt) & !(DC_ZVA_BLOCK - 1);
                mmu.write_bytes(addr, &[0u8; DC_ZVA_BLOCK as usize])?;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdModImm { rd, imm, op, q } => {
                let pattern = if q {
                    imm as u128 | (imm as u128) << 64
                } else {
                    imm as u128
                };
                let width = if q { u128::MAX } else { u64::MAX as u128 };
                let d = self.regs.read_q(rd);
                let res = match op {
                    SimdImmOp::Mov => pattern,
                    SimdImmOp::Orr => (d | pattern) & width,
                    SimdImmOp::Bic => (d & !pattern) & width,
                };
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdDupScalar { rd, rn, esize, index } => {
                let v = simd::lane(self.regs.read_q(rn), esize as u32, index as usize);
                self.regs.write_q(rd, v as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdDupElement {
                rd,
                rn,
                esize,
                index,
                q,
            } => {
                let v = simd::lane(self.regs.read_q(rn), esize as u32, index as usize);
                self.regs.write_q(rd, simd::dup(v, esize as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdInsGeneral { rd, rn, esize, index } => {
                let mut d = self.regs.read_q(rd);
                simd::set_lane(&mut d, esize as u32, index as usize, self.regs.read_x(rn));
                self.regs.write_q(rd, d);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdInsElement {
                rd,
                rn,
                esize,
                dst_index,
                src_index,
            } => {
                let v = simd::lane(self.regs.read_q(rn), esize as u32, src_index as usize);
                let mut d = self.regs.read_q(rd);
                simd::set_lane(&mut d, esize as u32, dst_index as usize, v);
                self.regs.write_q(rd, d);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdLoadStoreSingle {
                rt,
                rn,
                rm,
                esize,
                index,
                replicate,
                q,
                is_load,
                post_index,
                nregs,
            } => {
                let base = self.regs.read_x_or_sp(rn);
                let n = esize as usize / 8;
                // The elements of one structure are consecutive in memory; register (rt + i) mod 32 takes element i.
                // Load and store all of them before writing any register or the base, so a fault changes nothing.
                let mut vals = [0u64; 4];
                if is_load {
                    for (i, val) in vals.iter_mut().enumerate().take(nregs as usize) {
                        let mut buf = [0u8; 8];
                        mmu.read_bytes(base.wrapping_add((i * n) as u64), &mut buf[..n])?;
                        *val = u64::from_le_bytes(buf);
                    }
                    for (i, &v) in vals.iter().enumerate().take(nregs as usize) {
                        let r = ((rt as usize + i) % 32) as u8;
                        let res = if replicate {
                            simd::dup(v, esize as u32, q)
                        } else {
                            let mut d = self.regs.read_q(r);
                            simd::set_lane(&mut d, esize as u32, index as usize, v);
                            d
                        };
                        self.regs.write_q(r, res);
                    }
                } else {
                    for (i, val) in vals.iter_mut().enumerate().take(nregs as usize) {
                        let r = ((rt as usize + i) % 32) as u8;
                        *val = simd::lane(self.regs.read_q(r), esize as u32, index as usize);
                    }
                    mmu.check_write_span(base, n * nregs as usize)?;
                    for (i, v) in vals.iter().enumerate().take(nregs as usize) {
                        mmu.write_bytes(base.wrapping_add((i * n) as u64), &v.to_le_bytes()[..n])?;
                    }
                }
                if post_index {
                    let step = if rm == 31 {
                        (n * nregs as usize) as u64
                    } else {
                        self.regs.read_x(rm)
                    };
                    self.regs.write_x_or_sp(rn, base.wrapping_add(step));
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdPermute {
                rd,
                rn,
                rm,
                op,
                esize,
                q,
            } => {
                let (n, m) = (self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs.write_q(rd, simd::permute(op, n, m, esize as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Fcmla {
                rd,
                rn,
                rm,
                esize,
                q,
                rot,
                index,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let index = index.map(usize::from);
                let r = simd::fcmla(d, n, m, esize as u32, q, rot, index, self.regs.fpcr);
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Fcadd {
                rd,
                rn,
                rm,
                esize,
                q,
                rot90,
            } => {
                let (n, m) = (self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs
                    .write_q(rd, simd::fcadd(n, m, esize as u32, q, rot90, self.regs.fpcr));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFpThreeSame {
                rd,
                rn,
                rm,
                op,
                double,
                q,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs
                    .write_q(rd, simd::fp_three_same_fpcr(op, d, n, m, double, q, self.regs.fpcr));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFpTwoMisc {
                rd,
                rn,
                op,
                double,
                q,
                scalar,
            } => {
                let (d, n) = (self.regs.read_q(rd), self.regs.read_q(rn));
                let res = if scalar {
                    simd::fcvtxn_f32(simd::lane(n, 64, 0), self.regs.fpcr) as u128
                } else {
                    simd::fp_two_misc_fpcr(op, d, n, double, q, self.regs.fpcr)
                };
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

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
                let (mut d, mut n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let e = esize as u32;
                if scalar {
                    // a scalar op reads lane 0 only: replicate it so the unread lanes cannot raise exception flags
                    n = simd::dup(simd::lane(n, e, 0), e, true);
                    d = simd::dup(simd::lane(d, e, 0), e, true);
                }
                let mut res = simd::fp_by_element_fpcr(op, d, n, m, index as usize, e, q, self.regs.fpcr);
                if scalar {
                    res &= simd::lane_mask(e);
                }
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdByElement {
                rd,
                rn,
                rm,
                index,
                op,
                esize,
                q,
                scalar,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let (r, qc) = simd::by_element(op, d, n, m, index, esize as u32, q, scalar);
                if qc {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdExt { rd, rn, rm, index, q } => {
                let (n, m) = (self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs.write_q(rd, simd::extract(n, m, index as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdTbl {
                rd,
                rn,
                rm,
                regs,
                is_tbx,
                q,
            } => {
                let mut table = [0u128; 4];
                for (i, t) in table.iter_mut().take(regs as usize).enumerate() {
                    *t = self.regs.read_q(rn.wrapping_add(i as u8) & 0x1F);
                }
                let res = simd::table_lookup(
                    &table[..regs as usize],
                    self.regs.read_q(rm),
                    self.regs.read_q(rd),
                    is_tbx,
                    q,
                );
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::DataProc1 { rd, rn, op, is_64 } => {
                if is_64 {
                    let x = self.regs.read_x(rn);
                    let res = match op {
                        DataProc1Op::Rbit => x.reverse_bits(),
                        DataProc1Op::Rev16 => ((x & 0x00FF_00FF_00FF_00FF) << 8) | ((x >> 8) & 0x00FF_00FF_00FF_00FF),
                        DataProc1Op::Rev32 => {
                            (((x >> 32) as u32).swap_bytes() as u64) << 32 | (x as u32).swap_bytes() as u64
                        }
                        DataProc1Op::Rev64 => x.swap_bytes(),
                        DataProc1Op::Clz => x.leading_zeros() as u64,
                        DataProc1Op::Cls => ((x as i64 ^ ((x as i64) >> 1)) as u64).leading_zeros() as u64 - 1,
                    };
                    self.regs.write_x(rd, res);
                } else {
                    let w = self.regs.read_w(rn);
                    let res = match op {
                        DataProc1Op::Rbit => w.reverse_bits(),
                        DataProc1Op::Rev16 => ((w & 0x00FF_00FF) << 8) | ((w >> 8) & 0x00FF_00FF),
                        DataProc1Op::Rev32 | DataProc1Op::Rev64 => w.swap_bytes(),
                        DataProc1Op::Clz => w.leading_zeros(),
                        DataProc1Op::Cls => ((w as i32 ^ ((w as i32) >> 1)) as u32).leading_zeros() - 1,
                    };
                    self.regs.write_w(rd, res);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Crc32 {
                rd,
                rn,
                rm,
                size,
                castagnoli,
            } => {
                let poly: u32 = if castagnoli { 0x82F6_3B78 } else { 0xEDB8_8320 };
                let mut crc = self.regs.read_w(rn);
                let data = self.regs.read_x(rm);
                for i in 0..(1u32 << size) {
                    crc ^= ((data >> (8 * i)) & 0xFF) as u32;
                    for _ in 0..8 {
                        crc = if crc & 1 != 0 { (crc >> 1) ^ poly } else { crc >> 1 };
                    }
                }
                self.regs.write_w(rd, crc);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::MultiplyHigh { rd, rn, rm, is_signed } => {
                let (n, m) = (self.regs.read_x(rn), self.regs.read_x(rm));
                let hi = if is_signed {
                    ((n as i64 as i128 * m as i64 as i128) >> 64) as u64
                } else {
                    ((n as u128 * m as u128) >> 64) as u64
                };
                self.regs.write_x(rd, hi);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::MultiplyLong {
                rd,
                rn,
                rm,
                ra,
                is_signed,
                is_sub,
            } => {
                let (n, m) = (self.regs.read_w(rn), self.regs.read_w(rm));
                let prod = if is_signed {
                    (n as i32 as i64).wrapping_mul(m as i32 as i64) as u64
                } else {
                    (n as u64).wrapping_mul(m as u64)
                };
                let a = self.regs.read_x(ra);
                self.regs.write_x(
                    rd,
                    if is_sub {
                        a.wrapping_sub(prod)
                    } else {
                        a.wrapping_add(prod)
                    },
                );
                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let base = self.regs.read_x_or_sp(rn);
                let updated = (base as i64).wrapping_add(offset) as u64;
                let addr = if post_index { base } else { updated };
                let n = size_bytes as usize;
                if is_load {
                    let mut buf = [0u8; 16];
                    mmu.read_bytes(addr, &mut buf[..n])?;
                    // Loads into B/H/S/D/Q zero the rest of the vector register.
                    self.regs.write_q(rt, u128::from_le_bytes(buf));
                } else {
                    mmu.write_bytes(addr, &self.regs.read_q(rt).to_le_bytes()[..n])?;
                }
                if writeback {
                    self.regs.write_x_or_sp(rn, updated);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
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
                let raw_m = self.regs.read_x(rm);
                let index: u64 = match option {
                    0b010 => (raw_m as u32) as u64,          // UXTW
                    0b110 => ((raw_m as i32) as i64) as u64, // SXTW
                    _ => raw_m,                              // LSL / SXTX
                };
                let addr = self
                    .regs
                    .read_x_or_sp(rn)
                    .wrapping_add(index.wrapping_shl(shift as u32));
                let n = size_bytes as usize;
                if is_load {
                    let mut buf = [0u8; 16];
                    mmu.read_bytes(addr, &mut buf[..n])?;
                    self.regs.write_q(rt, u128::from_le_bytes(buf));
                } else {
                    mmu.write_bytes(addr, &self.regs.read_q(rt).to_le_bytes()[..n])?;
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdLoadStoreMulti {
                rt,
                rn,
                rm,
                regs,
                q,
                is_load,
                post_index,
            } => {
                let base = self.regs.read_x_or_sp(rn);
                let per_reg = if q { 16 } else { 8 };
                if !is_load {
                    mmu.check_write_span(base, regs as usize * per_reg)?;
                }
                for r in 0..regs as u64 {
                    let addr = base.wrapping_add(r * per_reg as u64);
                    let reg = (rt + r as u8) % 32;
                    if is_load {
                        let mut buf = [0u8; 16];
                        mmu.read_bytes(addr, &mut buf[..per_reg])?;
                        self.regs.write_q(reg, u128::from_le_bytes(buf));
                    } else {
                        mmu.write_bytes(addr, &self.regs.read_q(reg).to_le_bytes()[..per_reg])?;
                    }
                }
                if post_index {
                    let step = if rm == 31 {
                        regs as u64 * per_reg as u64
                    } else {
                        self.regs.read_x(rm)
                    };
                    self.regs.write_x_or_sp(rn, base.wrapping_add(step));
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdLoadStoreStruct {
                rt,
                rn,
                rm,
                selem,
                esize,
                q,
                is_load,
                post_index,
            } => {
                let base = self.regs.read_x_or_sp(rn);
                let ebytes = esize as usize / 8;
                let elements = if q { 16 } else { 8 } / ebytes;
                let regs: Vec<u8> = (0..selem).map(|s| (rt + s) % 32).collect();
                let mut vals: Vec<u128> = if is_load {
                    vec![0; regs.len()]
                } else {
                    regs.iter().map(|&r| self.regs.read_q(r)).collect()
                };
                if !is_load {
                    mmu.check_write_span(base, selem as usize * elements * ebytes)?;
                }
                for e in 0..elements {
                    for (s, val) in vals.iter_mut().enumerate() {
                        let addr = base.wrapping_add(((e * selem as usize + s) * ebytes) as u64);
                        if is_load {
                            let mut buf = [0u8; 8];
                            mmu.read_bytes(addr, &mut buf[..ebytes])?;
                            simd::set_lane(val, esize as u32, e, u64::from_le_bytes(buf));
                        } else {
                            let v = simd::lane(*val, esize as u32, e);
                            mmu.write_bytes(addr, &v.to_le_bytes()[..ebytes])?;
                        }
                    }
                }
                if is_load {
                    for (&r, &v) in regs.iter().zip(&vals) {
                        self.regs.write_q(r, v);
                    }
                }
                if post_index {
                    let step = if rm == 31 {
                        (selem as usize * elements * ebytes) as u64
                    } else {
                        self.regs.read_x(rm)
                    };
                    self.regs.write_x_or_sp(rn, base.wrapping_add(step));
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdDupGeneral { rd, rn, esize, q } => {
                self.regs.write_q(rd, simd::dup(self.regs.read_x(rn), esize as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdMovToGeneral { rd, rn, esize, index } => {
                let val = simd::lane(self.regs.read_q(rn), esize as u32, index as usize);
                if esize == 64 {
                    self.regs.write_x(rd, val);
                } else {
                    self.regs.write_w(rd, val as u32);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdSmov {
                rd,
                rn,
                esize,
                index,
                x,
            } => {
                let val = simd::lane(self.regs.read_q(rn), esize as u32, index as usize);
                let ext = (((val << (64 - esize as u32)) as i64) >> (64 - esize as u32)) as u64;
                if x {
                    self.regs.write_x(rd, ext);
                } else {
                    self.regs.write_w(rd, ext as u32);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Sha3 { rd, rn, rm, ra, op } => {
                use super::instructions::Sha3Op;
                let (n, m, a) = (self.regs.read_q(rn), self.regs.read_q(rm), self.regs.read_q(ra));
                let r = match op {
                    Sha3Op::Eor3 => n ^ m ^ a,
                    Sha3Op::Bcax => n ^ (m & !a),
                    Sha3Op::Rax1 | Sha3Op::Xar(_) => {
                        let mut r = 0u128;
                        for shift in [0, 64] {
                            let (n, m) = ((n >> shift) as u64, (m >> shift) as u64);
                            let lane = match op {
                                Sha3Op::Rax1 => n ^ m.rotate_left(1),
                                Sha3Op::Xar(imm) => (n ^ m).rotate_right(u32::from(imm)),
                                _ => unreachable!(),
                            };
                            r |= u128::from(lane) << shift;
                        }
                        r
                    }
                };
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Sm3 { rd, rn, rm, ra, op } => {
                let r = super::simd_crypto::sm3(
                    op,
                    self.regs.read_q(rd),
                    self.regs.read_q(rn),
                    self.regs.read_q(rm),
                    self.regs.read_q(ra),
                );
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Crypto { rd, rn, rm, op } => {
                let r =
                    super::simd_crypto::execute(op, self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Sve(op) => {
                super::sve::exec(self, mmu, op)?;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdThreeSame {
                rd,
                rn,
                rm,
                op,
                esize,
                q,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let (r, qc) = simd::three_same_qc(op, d, n, m, esize as u32, q);
                if qc {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdScalarThreeSame { rd, rn, rm, op, esize } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let (r, qc) = simd::scalar_three_same(op, d, n, m, esize as u32);
                if qc {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdNarrow {
                rd,
                rn,
                rm,
                op,
                esize,
                q,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs.write_q(rd, simd::narrow_high(op, d, n, m, esize as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdSatLong {
                rd,
                rn,
                rm,
                op,
                esize,
                q,
                scalar,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                let e = esize as u32;
                let (r, sat) = if scalar {
                    // one lane in, one double-width lane out; the unread lanes cannot saturate
                    let (keep, wide) = (simd::lane_mask(e), simd::lane_mask(2 * e));
                    let (r, sat) = simd::sat_doubling_mul_long(op, d & wide, n & keep, m & keep, e, false);
                    (r & wide, sat)
                } else {
                    simd::sat_doubling_mul_long(op, d, n, m, e, q)
                };
                if sat {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdLong {
                rd,
                rn,
                rm,
                op,
                signed,
                esize,
                q,
            } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs
                    .write_q(rd, simd::mul_long(op, d, n, m, esize as u32, q, signed));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Pmull { rd, rn, rm, wide, q } => {
                let (n, m) = (self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs.write_q(rd, simd::pmull(n, m, wide, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFpThreeSameHalf { rd, rn, rm, op, q } => {
                let (d, n, m) = (self.regs.read_q(rd), self.regs.read_q(rn), self.regs.read_q(rm));
                self.regs
                    .write_q(rd, simd::fp16_three_same_fpcr(op, d, n, m, q, self.regs.fpcr));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFpTwoMiscHalf { rd, rn, op, q } => {
                let r = simd::fp16_two_misc_fpcr(op, self.regs.read_q(rn), q, self.regs.fpcr);
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpHalfMinMax { rd, rn, rm, op } => {
                let (n, m) = (
                    self.regs.read_q(rn) as u64 & 0xffff,
                    self.regs.read_q(rm) as u64 & 0xffff,
                );
                let lane_op = match op {
                    FpOp2::Fmax => crate::cpu::instructions::SimdFpOp3::Fmax,
                    FpOp2::Fmin => crate::cpu::instructions::SimdFpOp3::Fmin,
                    FpOp2::Fmaxnm => crate::cpu::instructions::SimdFpOp3::Fmaxnm,
                    _ => crate::cpu::instructions::SimdFpOp3::Fminnm,
                };
                let r = simd::fp_reduce_fpcr(lane_op, (n | m << 16) as u128, 16, 2, self.regs.fpcr);
                self.regs.write_q(rd, r as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFpReduce {
                rd,
                rn,
                op,
                esize,
                lanes,
            } => {
                let r = simd::fp_reduce_fpcr(op, self.regs.read_q(rn), esize as u32, lanes as usize, self.regs.fpcr);
                self.regs.write_q(rd, r as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdAcross { rd, rn, op, esize, q } => {
                self.regs
                    .write_q(rd, simd::across(op, self.regs.read_q(rn), esize as u32, q));
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpAbd { rd, rn, rm, esize } => {
                let r = if esize == 16 {
                    let f = softfp::F16;
                    let env = softfp::Env::from_fpcr_f16(self.regs.fpcr);
                    let a = (self.regs.read_q(rn) & 0xFFFF) as u64;
                    let b = (self.regs.read_q(rm) & 0xFFFF) as u64;
                    f.abs(softfp::binop(f, env, softfp::BinOp::Sub, a, b)) & 0xFFFF
                } else {
                    let is_double = esize == 64;
                    let (f, env) = self.fp_env(is_double);
                    let (a, b) = (self.fp_bits(rn, is_double), self.fp_bits(rm, is_double));
                    f.abs(softfp::binop(f, env, softfp::BinOp::Sub, a, b))
                };
                self.regs.write_q(rd, r as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpMulx { rd, rn, rm, is_double } => {
                let esize = if is_double { 64 } else { 32 };
                let keep = simd::lane_mask(esize);
                // `q == false` still evaluates two 32-bit lanes. Mask the sources so leftover
                // upper bits cannot raise flags, then keep only lane 0.
                let raw = simd::fp_three_same_fpcr(
                    SimdFpOp3::Fmulx,
                    0,
                    self.regs.read_q(rn) & keep,
                    self.regs.read_q(rm) & keep,
                    is_double,
                    false,
                    self.regs.fpcr,
                );
                self.regs.write_q(rd, raw & keep);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpScalarThreeSame { rd, rn, rm, op, esize } => {
                if esize == 16 {
                    let a = (self.regs.read_q(rn) & 0xFFFF) as u64;
                    let b = (self.regs.read_q(rm) & 0xFFFF) as u64;
                    let r = (simd::fp16_op3_fpcr(op, 0, a, b, self.regs.fpcr) & 0xFFFF) as u128;
                    self.regs.write_q(rd, r);
                } else {
                    let is_double = esize == 64;
                    let e = if is_double { 64 } else { 32 };
                    let keep = simd::lane_mask(e);
                    // a scalar op reads lane 0 only: replicate it so the unread lane cannot raise exception flags
                    let n = simd::dup(simd::lane(self.regs.read_q(rn), e, 0), e, true);
                    let m = simd::dup(simd::lane(self.regs.read_q(rm), e, 0), e, true);
                    let raw = simd::fp_three_same_fpcr(op, 0, n, m, is_double, false, self.regs.fpcr);
                    self.regs.write_q(rd, raw & keep);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::FpScalarTwoMisc { rd, rn, op, esize } => {
                if esize == 16 {
                    let a = (self.regs.read_q(rn) & 0xFFFF) as u64;
                    let r = (simd::fp16_two_misc_lane(op, a, self.regs.fpcr) & 0xFFFF) as u128;
                    self.regs.write_q(rd, r);
                } else {
                    let is_double = esize == 64;
                    let e = if is_double { 64 } else { 32 };
                    let keep = simd::lane_mask(e);
                    // replicate lane 0 so the unread lane (zero would be a divide-by-zero for FRECPE) raises no flags
                    let n = simd::dup(simd::lane(self.regs.read_q(rn), e, 0), e, true);
                    let raw = simd::fp_two_misc_fpcr(op, 0, n, is_double, false, self.regs.fpcr);
                    self.regs.write_q(rd, raw & keep);
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdScalarTwoMisc { rd, rn, op, esize } => {
                let e = esize as u32;
                // only lane 0 of the sources is read, so upper lanes cannot set QC
                let keep = simd::lane_mask(e);
                if matches!(
                    op,
                    SimdOp2::Scvtf
                        | SimdOp2::Ucvtf
                        | SimdOp2::Fcvtzs
                        | SimdOp2::Fcvtzu
                        | SimdOp2::Fcvtns
                        | SimdOp2::Fcvtnu
                        | SimdOp2::Fcvtms
                        | SimdOp2::Fcvtmu
                        | SimdOp2::Fcvtas
                        | SimdOp2::Fcvtau
                        | SimdOp2::Fcvtps
                        | SimdOp2::Fcvtpu
                ) {
                    // SCVTF/UCVTF round under FPCR.RMode, FCVT* flush inputs under FZ (lane 0 only)
                    let r = simd::int_fp_convert_fpcr(op, self.regs.read_q(rn) & keep, e, false, self.regs.fpcr);
                    self.regs.write_q(rd, simd::lane(r, e, 0) as u128);
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                let (r, qc) = simd::two_misc_sat(op, self.regs.read_q(rd) & keep, self.regs.read_q(rn) & keep, e, true);
                if qc {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                let lane0 = simd::lane(r, e, 0);
                self.regs.write_q(rd, lane0 as u128);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdTwoMisc { rd, rn, op, esize, q } => {
                if matches!(
                    op,
                    SimdOp2::Scvtf
                        | SimdOp2::Ucvtf
                        | SimdOp2::Fcvtzs
                        | SimdOp2::Fcvtzu
                        | SimdOp2::Fcvtns
                        | SimdOp2::Fcvtnu
                        | SimdOp2::Fcvtms
                        | SimdOp2::Fcvtmu
                        | SimdOp2::Fcvtas
                        | SimdOp2::Fcvtau
                        | SimdOp2::Fcvtps
                        | SimdOp2::Fcvtpu
                ) {
                    let r = simd::int_fp_convert_fpcr(op, self.regs.read_q(rn), esize as u32, q, self.regs.fpcr);
                    self.regs.write_q(rd, r);
                    self.regs.advance_pc();
                    return Ok(StepResult::Continue);
                }
                let (r, qc) = simd::two_misc_sat(op, self.regs.read_q(rd), self.regs.read_q(rn), esize as u32, q);
                if qc {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdShiftImm {
                rd,
                rn,
                op,
                esize,
                shift,
                q,
            } => {
                let (n, e, sh) = (self.regs.read_q(rn), esize as u32, shift as u32);
                let res = match op {
                    SimdShiftOp::Sshr => simd::shift_imm(n, e, sh, q, true, false),
                    SimdShiftOp::Ushr => simd::shift_imm(n, e, sh, q, false, false),
                    SimdShiftOp::Shl => simd::shift_imm(n, e, sh, q, false, true),
                    SimdShiftOp::Shrn => simd::shrn(self.regs.read_q(rd), n, e, sh, q),
                    SimdShiftOp::Sshll => simd::shll(n, e, sh, q, true),
                    SimdShiftOp::Ushll => simd::shll(n, e, sh, q, false),
                };
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Brk { imm } => Err(CpuError::Breakpoint { imm, pc }),

            Instruction::SimdShiftExt {
                rd,
                rn,
                op,
                esize,
                shift,
                q,
                scalar,
            } => {
                let (n, e) = (self.regs.read_q(rn), esize as u32);
                // a scalar form only reads lane 0 (twice the width for narrowing), so mask the rest out of QC
                let src = if scalar { n & simd::scalar_source_mask(op, e) } else { n };
                let (res, sat) = simd::shift_ext_flag(op, self.regs.read_q(rd), src, e, shift as u32, q && !scalar);
                if sat {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs
                    .write_q(rd, if scalar { simd::lane(res, e, 0) as u128 } else { res });
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdPairwiseLong {
                rd,
                rn,
                signed,
                acc,
                esize,
                q,
            } => {
                let res = simd::pairwise_long(self.regs.read_q(rd), self.regs.read_q(rn), esize as u32, q, signed, acc);
                self.regs.write_q(rd, res);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdQNarrow {
                rd,
                rn,
                op,
                esize,
                q,
                scalar,
            } => {
                let e = esize as u32;
                let n = self.regs.read_q(rn);
                let src = if scalar { n & simd::scalar_source_mask(op, e) } else { n }; // scalar: only the source lane counts
                let (res, sat) = simd::shift_ext_flag(op, self.regs.read_q(rd), src, e, 0, q && !scalar);
                if sat {
                    self.regs.fpsr |= super::registers::FPSR_QC;
                }
                self.regs
                    .write_q(rd, if scalar { simd::lane(res, e, 0) as u128 } else { res });
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::SimdFixedConv {
                rd,
                rn,
                op,
                esize,
                fbits,
                q,
            } => {
                let r =
                    simd::fixed_convert_fpcr(op, self.regs.read_q(rn), esize as u32, q, fbits as u32, self.regs.fpcr);
                self.regs.write_q(rd, r);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::ScalarFixedConv {
                rd,
                rn,
                op,
                esize,
                fbits,
            } => {
                // One lane: convert it with the vector arithmetic (the other lane is zero and converts to zero with no flags)
                // and keep only lane 0, as the scalar form zeroes the rest of Vd.
                let e = esize as u32;
                let mask = (1u128 << e) - 1;
                let src = self.regs.read_q(rn) & mask;
                let r = simd::fixed_convert_fpcr(op, src, e, e == 64, fbits as u32, self.regs.fpcr);
                self.regs.write_q(rd, r & mask);
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Fjcvtzs { rd, rn } => {
                let (res, z) = softfp::double_to_int32_js(self.fp_env(true).1, self.fp_bits(rn, true));
                self.regs.write_x(rd, res as u64);
                // NZCV = 0 Z 0 0
                self.regs.pstate.n = false;
                self.regs.pstate.z = z;
                self.regs.pstate.c = false;
                self.regs.pstate.v = false;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Clrex => {
                self.exclusive = None;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Cfinv => {
                self.regs.pstate.c = !self.regs.pstate.c;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Xaflag => {
                let z_in = self.regs.pstate.z;
                let c_in = self.regs.pstate.c;
                self.regs.pstate.n = !c_in && !z_in;
                self.regs.pstate.z = z_in && c_in;
                self.regs.pstate.c = c_in || z_in;
                self.regs.pstate.v = !c_in && z_in;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Axflag => {
                let z_in = self.regs.pstate.z;
                let c_in = self.regs.pstate.c;
                let v_in = self.regs.pstate.v;
                self.regs.pstate.n = false;
                self.regs.pstate.z = z_in || v_in;
                self.regs.pstate.c = c_in && !v_in;
                self.regs.pstate.v = false;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Setf { rn, is_16 } => {
                let val = self.regs.read_w(rn);
                let msb = if is_16 { 15 } else { 7 };
                let low_mask = (1u32 << (msb + 1)) - 1;
                self.regs.pstate.n = ((val >> msb) & 1) != 0;
                self.regs.pstate.z = (val & low_mask) == 0;
                self.regs.pstate.v = (((val >> (msb + 1)) ^ (val >> msb)) & 1) != 0;
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            Instruction::Rmif { rn, shift, mask } => {
                let val = self.regs.read_x(rn).rotate_right(shift as u32);
                if (mask & 0b1000) != 0 {
                    self.regs.pstate.n = ((val >> 3) & 1) != 0;
                }
                if (mask & 0b0100) != 0 {
                    self.regs.pstate.z = ((val >> 2) & 1) != 0;
                }
                if (mask & 0b0010) != 0 {
                    self.regs.pstate.c = ((val >> 1) & 1) != 0;
                }
                if (mask & 0b0001) != 0 {
                    self.regs.pstate.v = (val & 1) != 0;
                }
                self.regs.advance_pc();
                Ok(StepResult::Continue)
            }

            // Top-level decode "Reserved" (bit 31 = 0, bits 28:25 = 0000: UDF and its unallocated
            // neighbours) is permanently UNDEFINED, so Linux raises SIGILL. Every other word the decoder
            // does not know is a valid encoding ounce-core has not implemented. Only Linux guests get the
            // signal; a Horizon guest keeps the unimplemented-instruction stop.
            Instruction::Unimplemented { raw } if self.linux_user && raw & 0x9E00_0000 == 0 => {
                Err(CpuError::Undefined { raw, pc })
            }
            Instruction::Undefined { raw } => Err(CpuError::Undefined { raw, pc }),
            Instruction::Unimplemented { raw } => Err(CpuError::UnimplementedInstruction { raw, pc }),
        }
    }

    /// Evaluates AArch64 condition codes against PSTATE.
    pub fn check_condition(&self, cond: Condition) -> bool {
        let pstate = &self.regs.pstate;
        match cond {
            Condition::Eq => pstate.z,
            Condition::Ne => !pstate.z,
            Condition::Cs => pstate.c,
            Condition::Cc => !pstate.c,
            Condition::Mi => pstate.n,
            Condition::Pl => !pstate.n,
            Condition::Vs => pstate.v,
            Condition::Vc => !pstate.v,
            Condition::Hi => pstate.c && !pstate.z,
            Condition::Ls => !pstate.c || pstate.z,
            Condition::Ge => pstate.n == pstate.v,
            Condition::Lt => pstate.n != pstate.v,
            Condition::Gt => !pstate.z && (pstate.n == pstate.v),
            Condition::Le => pstate.z || (pstate.n != pstate.v),
            Condition::Al | Condition::Nv => true,
        }
    }
}

#[cfg(test)]
mod tests {
    //! Encodings below were produced by the devkitA64 assembler from the mnemonic in each comment.
    use super::*;
    use crate::mmu::Permission;

    const CODE: u64 = 0x1000;
    const DATA: u64 = 0x8000;

    /// Runs `words` from `CODE` with `setup` applied first. `DATA..DATA+0x1000` is mapped read/write.
    fn run(words: &[u32], setup: impl FnOnce(&mut Cpu, &mut Memory)) -> (Cpu, Memory) {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.map_range(DATA, 0x1000, Permission::READ_WRITE);
        for (i, w) in words.iter().enumerate() {
            mmu.write_u32(CODE + i as u64 * 4, *w).unwrap();
        }
        cpu.regs.pc = CODE;
        setup(&mut cpu, &mut mmu);
        for _ in words {
            assert!(
                matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)),
                "step failed at 0x{:X}",
                cpu.regs.pc
            );
        }
        (cpu, mmu)
    }

    /// `LDR`/`LDRSW` (literal), W, X, S, D and Q, forward and backward. The expected registers were read from the
    /// same instructions run on an Apple M3: W and S/D loads clear the rest of the register.
    #[test]
    fn load_literal_matches_apple_m3() {
        let words: [u32; 29] = [
            0x14000005, 0xccddeeff, 0x8899aabb, 0x89abcdef, 0x01234567, 0x92800009, 0x9280000a, 0x18ffff49, 0x98ffff2a,
            0xd503201f, 0x9280000b, 0x5800020b, 0x980001cc, 0xd503201f, 0x4f07e7e1, 0x4f07e7e2, 0x1cfffe21, 0x5c000102,
            0xd503201f, 0xd503201f, 0x9cfffda3, 0xd503201f, 0xd4000001, 0xd503201f, 0xd503201f, 0x87654321, 0x7fedcba9,
            0x76543210, 0xfedcba98,
        ];
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        for (i, w) in words.iter().enumerate() {
            mmu.write_u32(CODE + i as u64 * 4, *w).unwrap();
        }
        cpu.regs.pc = CODE;
        loop {
            match cpu.step(&mut mmu).unwrap() {
                StepResult::Continue => {}
                StepResult::Svc(_) => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(cpu.regs.read_x(9), 0x0000_0000_ccdd_eeff, "ldr w9");
        assert_eq!(cpu.regs.read_x(10), 0xffff_ffff_ccdd_eeff, "ldrsw x10");
        assert_eq!(cpu.regs.read_x(11), 0xfedc_ba98_7654_3210, "ldr x11");
        assert_eq!(cpu.regs.read_x(12), 0x0000_0000_7fed_cba9, "ldrsw x12");
        assert_eq!(cpu.regs.read_q(1), 0x0000_0000_ccdd_eeff, "ldr s1");
        assert_eq!(cpu.regs.read_q(2), 0x7fed_cba9_8765_4321, "ldr d2");
        assert_eq!(cpu.regs.read_q(3), 0x0123_4567_89ab_cdef_8899_aabb_ccdd_eeff, "ldr q3");
    }

    #[test]
    fn load_literal_reserved_and_prefetch_encodings() {
        // opc 11 with V = 1 is unallocated; opc 11 with V = 0 is PRFM (literal), a hint.
        assert!(!matches!(
            crate::cpu::decoder::decode(0xDC00_0000),
            Instruction::LoadLiteral { .. }
        ));
        assert_eq!(crate::cpu::decoder::decode(0xD800_0000), Instruction::Nop);
    }

    #[test]
    fn libnx_ops_decode() {
        let table: &[(u32, &str)] = &[
            (0xdac00043, "DataProc1"),           // rbit x3, x2
            (0xdac00c84, "DataProc1"),           // rev x4, x4
            (0x5ac008a4, "DataProc1"),           // rev w4, w5
            (0x5ac00441, "DataProc1"),           // rev16 w1, w2
            (0xdac00841, "DataProc1"),           // rev32 x1, x2
            (0xdac01063, "DataProc1"),           // clz x3, x3
            (0xdac014c5, "DataProc1"),           // cls x5, x6
            (0x9bc17c00, "MultiplyHigh"),        // umulh x0, x0, x1
            (0x9b447c62, "MultiplyHigh"),        // smulh x2, x3, x4
            (0x9ba20c20, "MultiplyLong"),        // umaddl x0, w1, w2, x3
            (0x9b228c20, "MultiplyLong"),        // smsubl x0, w1, w2, x3
            (0x3cc0827f, "SimdLoadStore"),       // ldur q31, [x19, #8]
            (0x3c9f0080, "SimdLoadStore"),       // stur q0, [x4, #-16]
            (0xfc408441, "SimdLoadStore"),       // ldr d1, [x2], #8
            (0xbc004c83, "SimdLoadStore"),       // str s3, [x4, #4]!
            (0x3ce1681f, "SimdLoadStoreReg"),    // ldr q31, [x0, x1]
            (0xfc24d862, "SimdLoadStoreReg"),    // str d2, [x3, w4, sxtw #3]
            (0x4c40a021, "SimdLoadStoreMulti"),  // ld1 {v1.16b-v2.16b}, [x1]
            (0x4cdf7020, "SimdLoadStoreMulti"),  // ld1 {v0.16b}, [x1], #16
            (0x0c836044, "SimdLoadStoreMulti"),  // st1 {v4.8b-v6.8b}, [x2], x3
            (0x4e010c20, "SimdDupGeneral"),      // dup v0.16b, w1
            (0x4e080c83, "SimdDupGeneral"),      // dup v3.2d, x4
            (0x4e083c01, "SimdMovToGeneral"),    // mov x1, v0.d[0]
            (0x0e0b3c22, "SimdMovToGeneral"),    // umov w2, v1.b[5]
            (0x6e22ac20, "SimdThreeSame"),       // uminp v0.16b, v1.16b, v2.16b
            (0x4e22bc20, "SimdThreeSame"),       // addp v0.16b, v1.16b, v2.16b
            (0x4e201c21, "SimdThreeSame"),       // and v1.16b, v1.16b, v0.16b
            (0x4ea41c83, "SimdThreeSame"),       // mov v3.16b, v4.16b
            (0x6e621c20, "SimdThreeSame"),       // bsl v0.16b, v1.16b, v2.16b
            (0x4ea28420, "SimdThreeSame"),       // add v0.4s, v1.4s, v2.4s
            (0x6e623420, "SimdThreeSame"),       // cmhi v0.8h, v1.8h, v2.8h
            (0x0e209800, "SimdTwoMisc"),         // cmeq v0.8b, v0.8b, #0
            (0x0e31b800, "SimdAcross"),          // addv b0, v0.8b
            (0x0e205820, "SimdTwoMisc"),         // cnt v0.8b, v1.8b
            (0x6e205820, "SimdTwoMisc"),         // mvn v0.16b, v1.16b
            (0x0f0c8400, "SimdShiftImm"),        // shrn v0.8b, v0.8h, #4
            (0x4f088420, "SimdShiftImm"),        // shrn2 v0.16b, v1.8h, #8
            (0x6f3d0420, "SimdShiftImm"),        // ushr v0.4s, v1.4s, #3
            (0x7f6007fe, "SimdShiftImm"),        // ushr d30, d31, #32
            (0x4f4c5420, "SimdShiftImm"),        // shl v0.2d, v1.2d, #12
            (0xad3e0080, "SimdLoadStorePair"),   // stp q0, q0, [x4, #-64]
            (0x6cc107e0, "SimdLoadStorePair"),   // ldp d0, d1, [sp], #16
            (0xac0008a1, "SimdLoadStorePair"),   // stnp q1, q2, [x5]
            (0xd50b7423, "DcZva"),               // dc zva, x3
            (0x4f00e41f, "SimdModImm"),          // movi v31.16b, #0
            (0x1a010001, "AddSubCarry"),         // adc w1, w0, w1
            (0x1e6105e1, "FpCondCompare"),       // fccmp d15, d1, #1, eq
            (0x1e756bff, "FpData2"),             // fmaxnm d31, d31, d21
            (0x4f9f939f, "SimdFpByElement"),     // fmul v31.4s, v28.4s, v31.s[0]
            (0x6e1f43ff, "SimdExt"),             // ext v31.16b, v31.16b, v31.16b, #8
            (0x4e1d3bde, "SimdPermute"),         // zip1 v30.16b, v30.16b, v29.16b
            (0x0e095907, "SimdPermute"),         // uzp2 v7.8b, v8.8b, v9.8b
            (0x4e1f0549, "SimdDupElement"),      // dup v9.16b, v10.b[15]
            (0x6e1c2441, "SimdInsElement"),      // mov v1.s[3], v2.s[1]
            (0x4e181cc5, "SimdInsGeneral"),      // mov v5.d[1], x6
            (0x4d0048a4, "SimdLoadStoreSingle"), // st1 {v4.h}[5], [x5]
            (0x3d4a001d, "SimdLoadStore"),       // ldr b29, [x0, #640]
            (0x1e2e101f, "SimdModImm"),          // fmov s31, #1.0
            (0x1e22c042, "FpData1"),             // fcvt d2, s2
            (0x1e19e027, "FpFixedConv"),         // fcvtzu w7, s1, #8
            (0x1f5effbf, "FpData3"),             // fmsub d31, d29, d30, d31
            (0x4ebc9f5a, "SimdThreeSame"),       // mul v26.4s, v26.4s, v28.4s
            (0x0e21db9c, "SimdTwoMisc"),         // scvtf v28.2s, v28.2s
            (0x7efcd7de, "FpAbd"),               // fabd d30, d30, d28
            (0x5e21dc03, "FpMulx"),              // fmulx s3, s0, s1
            (0x5e61dc03, "FpMulx"),              // fmulx d3, d0, d1
            (0x7e21dbee, "SimdScalarTwoMisc"),   // ucvtf s14, s31
            (0x6e22e420, "SimdFpThreeSame"),     // fcmge v0.4s, v1.4s, v2.4s
            (0x4e62e420, "SimdFpThreeSame"),     // fcmeq v0.2d, v1.2d, v2.2d
            (0x6ea2e420, "SimdFpThreeSame"),     // fcmgt v0.4s, v1.4s, v2.4s
            (0x6e22dc20, "SimdVec4S"),           // fmul v0.4s, v1.4s, v2.4s (older dedicated arm)
            (0x6e62dc20, "SimdFpThreeSame"),     // fmul v0.2d, v1.2d, v2.2d
            (0x4e22cc20, "SimdFpThreeSame"),     // fmla v0.4s, v1.4s, v2.4s
            (0x6e62fc20, "SimdFpThreeSame"),     // fdiv v0.2d, v1.2d, v2.2d
            (0x4ea0f820, "SimdFpTwoMisc"),       // fabs v0.4s, v1.4s
            (0x4ea0c820, "SimdFpTwoMisc"),       // fcmgt v0.4s, v1.4s, #0.0
            (0x0e616820, "SimdFpTwoMisc"),       // fcvtn v0.2s, v1.2d
            (0x4ea1b820, "SimdTwoMisc"),         // fcvtzs v0.4s, v1.4s
            (0x7ea1b800, "SimdScalarTwoMisc"),   // fcvtzu s0, s0
            (0x0e612800, "SimdShiftImm"),        // xtn v0.4h, v0.4s
            (0x2f10a400, "SimdShiftImm"),        // uxtl v0.4s, v0.4h
            (0x4c400844, "SimdLoadStoreStruct"), // ld4 {v4.4s-v7.4s}, [x2]
            (0x4c9f4836, "SimdLoadStoreStruct"), // st3 {v22.4s-v24.4s}, [x1], #48
        ];
        for &(raw, name) in table {
            let got = format!("{:?}", super::super::decoder::decode(raw));
            assert!(got.starts_with(name), "0x{raw:08X}: expected {name}, got {got}");
        }
    }

    #[test]
    fn fabd_scalar_absolute_difference() {
        // fabd d30, d30, d28 ; fabd s0, s1, s2 (found by the cJSON differential test)
        let (cpu, _) = run(&[0x7efcd7de, 0x7ea2d420], |c, _| {
            c.regs.write_q(30, u128::MAX);
            c.regs.write_d(30, 1.0);
            c.regs.write_d(28, 3.5);
            c.regs.write_q(0, u128::MAX);
            c.regs.write_s(1, -2.0);
            c.regs.write_s(2, 5.0);
        });
        assert_eq!(cpu.regs.read_q(30), 2.5f64.to_bits() as u128); // |1.0 - 3.5|, upper bits zeroed
        assert_eq!(cpu.regs.read_q(0), 7.0f32.to_bits() as u128); // |-2 - 5|
        let (cpu, _) = run(&[0x7efcd7de], |c, _| {
            c.regs.write_d(30, f64::NAN);
            c.regs.write_d(28, 1.0);
        });
        assert!(cpu.regs.read_d(30).is_nan());
        let (cpu, _) = run(&[0x7efcd7de], |c, _| {
            c.regs.write_d(30, f64::INFINITY);
            c.regs.write_d(28, f64::INFINITY);
        });
        assert!(cpu.regs.read_d(30).is_nan()); // inf - inf
    }

    #[test]
    fn tbl_tbx_instructions() {
        // tbl v0.16b, {v0.16b}, v3.16b ; tbl v4.16b, {v30.16b, v31.16b}, v3.16b ; tbx v5.8b, {v1.16b}, v3.8b
        let words = [0x4E03_0000u32, 0x4E03_23C4, 0x0E03_1025];
        let names = ["SimdTbl"; 3];
        for (w, n) in words.iter().zip(names) {
            assert!(
                format!("{:?}", super::super::decoder::decode(*w)).starts_with(n),
                "0x{w:08X}"
            );
        }
        let (cpu, _) = run(&words, |c, _| {
            // v0 = bytes 0x00..0x0F reversed index source, v3 = indices 15..0
            c.regs
                .write_q(0, (0..16u128).fold(0, |a, i| a | ((0x40 + i) << (8 * i))));
            c.regs.write_q(3, (0..16u128).fold(0, |a, i| a | ((15 - i) << (8 * i))));
            c.regs
                .write_q(30, (0..16u128).fold(0, |a, i| a | ((0x50 + i) << (8 * i))));
            c.regs
                .write_q(31, (0..16u128).fold(0, |a, i| a | ((0x60 + i) << (8 * i))));
            c.regs
                .write_q(1, (0..16u128).fold(0, |a, i| a | ((0x70 + i) << (8 * i))));
            c.regs.write_q(5, u128::MAX);
        });
        // tbl reverses the byte order of v0
        assert_eq!(
            cpu.regs.read_q(0),
            (0..16u128).fold(0, |a, i| a | ((0x40 + 15 - i) << (8 * i)))
        );
        // two-register table: indices 0..15 only touch v30
        assert_eq!(
            cpu.regs.read_q(4),
            (0..16u128).fold(0, |a, i| a | ((0x50 + 15 - i) << (8 * i)))
        );
        // tbx 64-bit: low 8 bytes looked up from v1 with indices 15..8, upper half zeroed
        assert_eq!(
            cpu.regs.read_q(5),
            (0..8u128).fold(0, |a, i| a | ((0x70 + 15 - i) << (8 * i)))
        );
    }

    #[test]
    fn crc32_instructions() {
        // crc32b w1,w1,w0 ; crc32cb w3,w3,w0 ; crc32x w5,w5,x0 ; crc32w w6,w6,w0 ; crc32h w7,w7,w0 ; crc32cx w8,w8,x0
        let words = [
            0x1AC0_4021u32,
            0x1AC0_5063,
            0x9AC0_4CA5,
            0x1AC0_48C6,
            0x1AC0_44E7,
            0x9AC0_5D08,
        ];
        for w in words {
            assert!(
                format!("{:?}", super::super::decoder::decode(w)).starts_with("Crc32"),
                "0x{w:08X}"
            );
        }
        // sf=1 with a byte size is not a valid encoding
        assert!(format!("{:?}", super::super::decoder::decode(0x9AC0_4021)).starts_with("Unimplemented"));
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_x(0, 0x3132_3334_3536_3738);
            for r in [1, 3, 5, 6, 7, 8] {
                c.regs.write_x(r, 0xFFFF_FFFF);
            }
        });
        // reference values from a bitwise software CRC (no pre/post inversion, reflected)
        let crc = |init: u32, data: u64, bytes: u32, poly: u32| {
            let mut c = init;
            for i in 0..bytes {
                c ^= ((data >> (8 * i)) & 0xFF) as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { (c >> 1) ^ poly } else { c >> 1 };
                }
            }
            c
        };
        let d = 0x3132_3334_3536_3738u64;
        assert_eq!(cpu.regs.read_w(1), crc(0xFFFF_FFFF, d, 1, 0xEDB8_8320));
        assert_eq!(cpu.regs.read_w(3), crc(0xFFFF_FFFF, d, 1, 0x82F6_3B78));
        assert_eq!(cpu.regs.read_w(5), crc(0xFFFF_FFFF, d, 8, 0xEDB8_8320));
        assert_eq!(cpu.regs.read_w(6), crc(0xFFFF_FFFF, d, 4, 0xEDB8_8320));
        assert_eq!(cpu.regs.read_w(7), crc(0xFFFF_FFFF, d, 2, 0xEDB8_8320));
        assert_eq!(cpu.regs.read_w(8), crc(0xFFFF_FFFF, d, 8, 0x82F6_3B78));
        // known answer: CRC-32 of "123456789" is 0xCBF43926 with init/xorout 0xFFFFFFFF
        let mut c = 0xFFFF_FFFFu32;
        for b in b"123456789" {
            c = crc(c, *b as u64, 1, 0xEDB8_8320);
        }
        assert_eq!(!c, 0xCBF4_3926);
    }

    #[test]
    fn corpus_fp_and_simd_forms() {
        // Forms first met in the step 3 corpus programs (sixaxis, deko-console, nx-hbmenu).
        let (cpu, _) = run(&[0x1e22c042, 0x1e19e027, 0x1f5effbf], |c, _| {
            c.regs.write_s(2, 1.5); // fcvt d2, s2
            c.regs.write_s(1, -1.5); // fcvtzu w7, s1, #8 saturates negatives to 0
            c.regs.write_d(29, 2.0);
            c.regs.write_d(30, 3.0);
            c.regs.write_d(31, 10.0);
        });
        assert_eq!(cpu.regs.read_d(2), 1.5);
        assert_eq!(cpu.regs.read_x(7), 0);
        assert_eq!(cpu.regs.read_d(31), 4.0); // fmsub: 10 - 2 * 3
        // all four fused 3-source forms, d29 = 2, d30 = 3, d31 = 10 (regression: FNMADD/FNMSUB had the product sign wrong)
        for (word, want) in [
            (0x1F5E7FBFu32, 16.0),
            (0x1F5EFFBF, 4.0),
            (0x1F7E7FBF, -16.0),
            (0x1F7EFFBF, -4.0),
        ] {
            let (cpu, _) = run(&[word], |c, _| {
                c.regs.write_d(29, 2.0);
                c.regs.write_d(30, 3.0);
                c.regs.write_d(31, 10.0);
            });
            assert_eq!(cpu.regs.read_d(31), want, "{word:#x}"); // fmadd, fmsub, fnmadd, fnmsub
        }
        let (cpu, _) = run(&[0x1e19e027, 0x1f020020], |c, _| {
            c.regs.write_s(1, 1.5);
            c.regs.write_s(2, 3.0);
            c.regs.write_s(0, 0.5);
        });
        assert_eq!(cpu.regs.read_x(7), 384);
        assert_eq!(cpu.regs.read_s(0), 5.0); // fmadd s0, s1, s2, s0

        let lanes = |v: [u32; 4]| v.iter().rev().fold(0u128, |a, &x| a << 32 | x as u128);
        let (cpu, _) = run(&[0x4ebc9f5a, 0x0e612800, 0x2f10a40a, 0x7e21dbee], |c, _| {
            c.regs.write_q(26, lanes([2, 3, 0xFFFF_FFFF, 7]));
            c.regs.write_q(28, lanes([5, 6, 2, 0]));
            c.regs.write_q(0, lanes([0x1_0002, 0x3_0004, 0x5_0006, 0x7_0008]));
            c.regs.write_q(31, 9);
        });
        assert_eq!(cpu.regs.read_q(26), lanes([10, 18, 0xFFFF_FFFE, 0]));
        assert_eq!(cpu.regs.read_q(0), 0x0008_0006_0004_0002); // xtn v0.4h, v0.4s
        assert_eq!(cpu.regs.read_q(10), lanes([2, 4, 6, 8])); // uxtl v10.4s, v0.4h
        assert_eq!(cpu.regs.read_q(14), 9.0f32.to_bits() as u128); // ucvtf s14, s31

        // st3 {v22.4s-v24.4s}, [x1], #48 then ld4 {v4.4s-v7.4s}, [x2] reads the same words back 4 apart
        let (cpu, mmu) = run(&[0x4c9f4836, 0x4c400844], |c, _| {
            c.regs.write_x(1, DATA);
            c.regs.write_x(2, DATA);
            c.regs.write_q(22, lanes([0, 3, 6, 9]));
            c.regs.write_q(23, lanes([1, 4, 7, 10]));
            c.regs.write_q(24, lanes([2, 5, 8, 11]));
        });
        assert_eq!(cpu.regs.read_x(1), DATA + 48);
        assert_eq!(mmu.read_u32(DATA + 4 * 5).unwrap(), 5);
        assert_eq!(cpu.regs.read_q(4), lanes([0, 4, 8, 0]));
        assert_eq!(cpu.regs.read_q(7), lanes([3, 7, 11, 0]));
    }

    #[test]
    fn extended_register_sub_writes_sp() {
        // mov x12, #0x40b0; sub sp, sp, x12 (large stack frames in GCC output)
        let (cpu, _) = run(&[0xd288160c, 0xcb2c63ff], |c, _| c.regs.sp = 0x10_0000);
        assert_eq!(cpu.regs.sp, 0x10_0000 - 0x40b0);
    }

    #[test]
    fn scalar_bit_ops() {
        let (cpu, _) = run(&[0xdac00043, 0xdac01063, 0xdac014c5, 0x5ac00441, 0xdac00841], |c, _| {
            c.regs.write_x(2, 0x10); // rbit -> bit 59 set, clz -> 4
            c.regs.write_x(6, 0xFFFF_0000_0000_0000); // cls -> 15
        });
        assert_eq!(cpu.regs.read_x(3), 4); // clz(rbit(0x10)) = clz(1 << 59)
        assert_eq!(cpu.regs.read_x(5), 15);
        // rev16 w1, w2 then rev32 x1, x2 overwrites x1: rev32 of 0x10 = 0x1000_0000
        assert_eq!(cpu.regs.read_x(1), 0x1000_0000);
        let (cpu, _) = run(&[0xdac00c84, 0x5ac008a4], |c, _| {
            c.regs.write_x(4, 0x0102_0304_0506_0708);
            c.regs.write_x(5, 0x1122_3344);
        });
        assert_eq!(cpu.regs.read_x(4), 0x4433_2211); // rev w4, w5 runs last
        let (cpu, _) = run(&[0x5ac00441], |c, _| c.regs.write_x(2, 0xAABB_CCDD));
        assert_eq!(cpu.regs.read_x(1), 0xBBAA_DDCC);
    }

    #[test]
    fn multiply_high_and_long() {
        let (cpu, _) = run(&[0x9bc17c00, 0x9b447c62], |c, _| {
            c.regs.write_x(0, u64::MAX);
            c.regs.write_x(1, 3);
            c.regs.write_x(3, (-2i64) as u64);
            c.regs.write_x(4, 5);
        });
        assert_eq!(cpu.regs.read_x(0), 2); // (2^64 - 1) * 3 >> 64
        assert_eq!(cpu.regs.read_x(2), u64::MAX); // -10 >> 64 = -1
        let (cpu, _) = run(&[0x9ba20c20], |c, _| {
            c.regs.write_x(1, 0xFFFF_FFFF);
            c.regs.write_x(2, 2);
            c.regs.write_x(3, 1);
        });
        assert_eq!(cpu.regs.read_x(0), 0x1_FFFF_FFFF);
        let (cpu, _) = run(&[0x9b228c20], |c, _| {
            c.regs.write_x(1, 0xFFFF_FFFF); // -1 as a signed word
            c.regs.write_x(2, 2);
            c.regs.write_x(3, 1);
        });
        assert_eq!(cpu.regs.read_x(0), 3); // 1 - (-1 * 2)
    }

    #[test]
    fn simd_loads_and_stores() {
        let (cpu, mmu) = run(&[0x3cc0827f, 0x3c9f0080, 0xfc408441], |c, m| {
            for i in 0..32u64 {
                m.write_u8(DATA + i, i as u8).unwrap();
            }
            c.regs.write_x(19, DATA);
            c.regs.write_q(0, 0xA5A5_A5A5_A5A5_A5A5_A5A5_A5A5_A5A5_A5A5);
            c.regs.write_x(4, DATA + 0x100);
            c.regs.write_x(2, DATA);
        });
        assert_eq!(
            cpu.regs.read_q(31),
            u128::from_le_bytes(core::array::from_fn(|i| i as u8 + 8))
        );
        assert_eq!(mmu.read_u64(DATA + 0xF0).unwrap(), 0xA5A5_A5A5_A5A5_A5A5);
        assert_eq!(cpu.regs.read_q(1), 0x0706_0504_0302_0100); // D load zeroes the upper bits
        assert_eq!(cpu.regs.read_x(2), DATA + 8); // post-index writeback
        assert_eq!(cpu.regs.read_x(4), DATA + 0x100); // stur does not write back

        let (cpu, mmu) = run(&[0x4c40a021, 0x0c836044], |c, m| {
            for i in 0..32u64 {
                m.write_u8(DATA + i, 0x40 + i as u8).unwrap();
            }
            c.regs.write_x(1, DATA);
            c.regs.write_x(2, DATA + 0x200);
            c.regs.write_x(3, 0x30);
            c.regs.write_q(4, 0x1111);
            c.regs.write_q(5, 0x2222);
            c.regs.write_q(6, 0x3333);
        });
        assert_eq!(cpu.regs.read_q(2) & 0xFF, 0x50);
        assert_eq!(mmu.read_u64(DATA + 0x208).unwrap(), 0x2222);
        assert_eq!(mmu.read_u64(DATA + 0x210).unwrap(), 0x3333);
        assert_eq!(cpu.regs.read_x(2), DATA + 0x230);

        let (cpu, _) = run(&[0x3ce1681f], |c, m| {
            m.write_u64(DATA + 0x40, 0xDEAD).unwrap();
            c.regs.write_x(0, DATA);
            c.regs.write_x(1, 0x40);
        });
        assert_eq!(cpu.regs.read_q(31), 0xDEAD);
    }

    #[test]
    fn scalar_fp_by_element() {
        // fmul d2, d0, v1.d[1]; fmul s3, s4, v1.s[3] (found by running QuickJS as a Linux ELF)
        let (cpu, _) = run(&[0x5FC19802, 0x5FA19883], |c, _| {
            c.regs.write_q(0, (3.0f64.to_bits() as u128) | (u128::MAX << 64));
            c.regs
                .write_q(1, (1.0f64.to_bits() as u128) | ((0.5f64.to_bits() as u128) << 64));
            c.regs.write_q(2, u128::MAX);
            c.regs.write_q(3, u128::MAX);
            c.regs.write_q(4, 2.0f32.to_bits() as u128 | (u128::MAX << 32));
        });
        assert_eq!(cpu.regs.read_q(2), 1.5f64.to_bits() as u128);
        // v1.s[3] is the high word of 0.5f64 (0x3FE00000 = 1.75f32): 2.0 * 1.75
        assert_eq!(cpu.regs.read_q(3), 3.5f32.to_bits() as u128);
    }

    #[test]
    fn fp16_and_fhm_by_element_forms() {
        // #469: half-precision FMUL/FMLA/FMULX/FMLS and FEAT_FHM FMLAL/FMLSL2 by element (words from llvm-mc 18)
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let s = |lanes: &[f32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, x)| v | (x.to_bits() as u128) << (32 * i))
        };
        let words = [
            0x4F32_9820, // fmul v0.8h, v1.8h, v2.h[7]
            0x5F25_1083, // fmla h3, h4, v5.h[2]
            0x2F1F_90E6, // fmulx v6.4h, v7.4h, v15.h[1]
            0x4F0A_5128, // fmls v8.8h, v9.8h, v10.h[0]
            0x4F9D_098B, // fmlal v11.4s, v12.4h, v13.h[5]
            0x2FBF_C20E, // fmlsl2 v14.2s, v16.2h, v15.h[3]
        ];
        let (cpu, _) = run(&words, |c, _| {
            // 1, 2, 3, 4, 0.5, -1, 1.5, 2 times lane 7 (2.0); the other lanes of v2 are NaN
            c.regs
                .write_q(1, h(&[0x3C00, 0x4000, 0x4200, 0x4400, 0x3800, 0xBC00, 0x3E00, 0x4000]));
            c.regs.write_q(2, h(&[0x7E00; 7]) | (0x4000u128 << 112));
            c.regs
                .write_q(3, h(&[0x3C00, 0xFFFF, 0xFFFF, 0xFFFF]) | (u128::MAX << 64));
            c.regs.write_q(4, h(&[0x3E00, 0x7C01, 0x7C01, 0x7C01])); // only lane 0 is read: no IOC from the sNaNs
            c.regs.write_q(5, h(&[0, 0, 0x4000]));
            // FMULX: inf * -0 is -2, 0 * -0 is -0, -0 * -0 is +0, 3 * -0 is -0
            c.regs.write_q(7, h(&[0x7C00, 0x0000, 0x8000, 0x4200]));
            c.regs.write_q(15, h(&[0, 0x8000, 0, 0x4000]));
            c.regs.write_q(8, h(&[0x4400; 8]));
            c.regs.write_q(9, h(&[0x3E00; 8]));
            c.regs.write_q(10, h(&[0x4000]));
            c.regs.write_q(11, s(&[1.0; 4]));
            c.regs.write_q(12, h(&[0x3C00, 0x4000, 0x4200, 0x3800]));
            c.regs.write_q(13, h(&[0, 0, 0, 0, 0, 0x4000]));
            c.regs.write_q(14, s(&[10.0, 10.0, -1.0, -1.0]));
            c.regs.write_q(16, h(&[0x7E00, 0x7E00, 0x3E00, 0x4400]));
        });
        assert_eq!(
            cpu.regs.read_q(0),
            h(&[0x4000, 0x4400, 0x4600, 0x4800, 0x3C00, 0xC000, 0x4200, 0x4400])
        );
        assert_eq!(cpu.regs.read_q(3), 0x4400, "1 + 1.5 * 2, rest of the register zeroed");
        assert_eq!(
            cpu.regs.read_q(6),
            h(&[0xC000, 0x8000, 0x0000, 0x8000]),
            "4H: upper half zeroed"
        );
        assert_eq!(cpu.regs.read_q(8), h(&[0x3C00; 8]), "4 - 1.5 * 2");
        assert_eq!(
            cpu.regs.read_q(11),
            s(&[3.0, 5.0, 7.0, 2.0]),
            "1 + n * 2 widened to single"
        );
        assert_eq!(
            cpu.regs.read_q(14),
            s(&[7.0, 2.0]),
            "10 - upper halves (1.5, 4) * 2; 2S zeroes the top"
        );
        assert_eq!(cpu.regs.fpsr, 0, "exact results raise no flags");

        // FZ16 flushes a half-precision denormal input without raising IDC (as qemu -cpu max does); FZ alone keeps it
        for (fpcr, want) in [(1u32 << 19, 0u16), (1 << 24, 0x0002)] {
            let (cpu, _) = run(&[0x4F32_9820], |c, _| {
                c.regs.fpcr = fpcr;
                c.regs.write_q(1, 0x0001);
                c.regs.write_q(2, 0x4000u128 << 112);
            });
            assert_eq!(cpu.regs.read_q(0), want as u128, "fpcr {fpcr:#x}");
            assert_eq!(cpu.regs.fpsr, 0, "fpcr {fpcr:#x}");
        }
    }

    #[test]
    fn fp16_vector_three_same_and_scalar_fmulx_faddp() {
        // #469: FEAT_FP16 three-same on .4H/.8H, scalar FMULX H and FADDP Hd, Vn.2H (words from llvm-mc 18)
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let words = [
            0x4E42_1420, // fadd v0.8h, v1.8h, v2.8h
            0x0EC2_1423, // fsub v3.4h, v1.4h, v2.4h
            0x6E42_1C24, // fmul v4.8h, v1.8h, v2.8h
            0x2E42_3C25, // fdiv v5.4h, v1.4h, v2.4h
            0x4E42_0C26, // fmla v6.8h, v1.8h, v2.8h
            0x2EC1_1447, // fabd v7.4h, v2.4h, v1.4h
            0x0E42_3C28, // frecps v8.4h, v1.4h, v2.4h
            0x6E42_1429, // faddp v9.8h, v1.8h, v2.8h
            0x2E42_242A, // fcmge v10.4h, v1.4h, v2.4h
            0x2EC2_2C2B, // facgt v11.4h, v1.4h, v2.4h
            0x5E4E_1DAC, // fmulx h12, h13, h14
            0x5E30_D82F, // faddp h15, v1.2h
        ];
        let (cpu, _) = run(&words, |c, _| {
            // v1 = 1, 2, 3, 4, 0.5, -1, 1.5, 2 and v2 = 2, 2, 0.5, -4, 1, 1, 2, 2
            c.regs
                .write_q(1, h(&[0x3C00, 0x4000, 0x4200, 0x4400, 0x3800, 0xBC00, 0x3E00, 0x4000]));
            c.regs
                .write_q(2, h(&[0x4000, 0x4000, 0x3800, 0xC400, 0x3C00, 0x3C00, 0x4000, 0x4000]));
            c.regs.write_q(6, h(&[0x3C00; 8]));
            c.regs.write_q(12, u128::MAX);
            c.regs.write_q(13, h(&[0x7C00, 0x7C01]));
            c.regs.write_q(14, h(&[0x8000, 0x7C01]));
            c.regs.write_q(15, u128::MAX);
        });
        assert_eq!(
            cpu.regs.read_q(0),
            h(&[0x4200, 0x4400, 0x4300, 0, 0x3E00, 0, 0x4300, 0x4400])
        );
        assert_eq!(
            cpu.regs.read_q(3),
            h(&[0xBC00, 0, 0x4100, 0x4800]),
            "4H zeroes the top half"
        );
        assert_eq!(
            cpu.regs.read_q(4),
            h(&[0x4000, 0x4400, 0x3E00, 0xCC00, 0x3800, 0xBC00, 0x4200, 0x4400])
        );
        assert_eq!(cpu.regs.read_q(5), h(&[0x3800, 0x3C00, 0x4600, 0xBC00]));
        assert_eq!(
            cpu.regs.read_q(6),
            h(&[0x4200, 0x4500, 0x4100, 0xCB80, 0x3E00, 0, 0x4400, 0x4500]),
            "1 + n * m"
        );
        assert_eq!(cpu.regs.read_q(7), h(&[0x3C00, 0, 0x4100, 0x4800]));
        assert_eq!(cpu.regs.read_q(8), h(&[0, 0xC000, 0x3800, 0x4C80]), "FRECPS: 2 - n * m");
        assert_eq!(
            cpu.regs.read_q(9),
            h(&[0x4200, 0x4700, 0xB800, 0x4300, 0x4400, 0xC300, 0x4000, 0x4400])
        );
        assert_eq!(cpu.regs.read_q(10), h(&[0, 0xFFFF, 0xFFFF, 0xFFFF]));
        assert_eq!(cpu.regs.read_q(11), h(&[0, 0, 0xFFFF, 0]), "|3| > |0.5| only");
        assert_eq!(
            cpu.regs.read_q(12),
            0xC000,
            "FMULX inf * -0 = -2, lane 1 sNaNs not read"
        );
        assert_eq!(cpu.regs.read_q(15), 0x4200, "1 + 2, rest zeroed");
        assert_eq!(cpu.regs.fpsr, 0, "exact results raise no flags");

        // FCMGE is a signalling compare: a quiet NaN lane is false and raises IOC
        let (cpu, _) = run(&[0x2E42_242A], |c, _| {
            c.regs.write_q(1, h(&[0x7E00, 0x3C00]));
            c.regs.write_q(2, h(&[0x3C00, 0x3C00]));
        });
        assert_eq!(
            (cpu.regs.read_q(10), cpu.regs.fpsr),
            (h(&[0, 0xFFFF, 0xFFFF, 0xFFFF]), 1)
        );
    }

    #[test]
    fn fp16_two_misc_conversions_fixed_point_and_frecpx() {
        // #469: FEAT_FP16 two-register misc (vector and scalar), half fixed-point converts and FRECPX (llvm-mc 18 words)
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let words = [
            0x4E79_8A00, // frintn v0.8h, v16.8h
            0x2E79_8A01, // frinta v1.4h, v16.4h
            0x0EF9_BA22, // fcvtzs v2.4h, v17.4h
            0x0E79_DA43, // scvtf v3.4h, v18.4h
            0x2EF9_FA64, // fsqrt v4.4h, v19.4h
            0x0EF8_EA85, // fcmlt v5.4h, v20.4h, #0.0
            0x5EF9_B8E6, // fcvtzs h6, h7
            0x5F1D_E528, // scvtf h8, h9, #3
            0x5EF9_F96A, // frecpx h10, h11
            0x5EA1_F9AC, // frecpx s12, s13
            0x6F1E_FDEE, // fcvtzu v14.8h, v15.8h, #2
        ];
        let (cpu, _) = run(&words, |c, _| {
            // 2.5, -1.5, 0.5, 3.5, -2.5, 0, 7, -0.5
            c.regs
                .write_q(16, h(&[0x4100, 0xBE00, 0x3800, 0x4300, 0xC100, 0, 0x4700, 0xB800]));
            c.regs.write_q(17, h(&[0xC380, 0x78E2, 0x3C00, 0xF8E2])); // -3.75, 40000, 1, -40000
            c.regs.write_q(18, h(&[0xFFFB, 0x7FFF, 0, 0x0800])); // -5, 32767, 0, 2048
            c.regs.write_q(19, h(&[0x4400, 0x4080, 0, 0x3C00])); // 4, 2.25, 0, 1
            c.regs.write_q(20, h(&[0xBC00, 0, 0x3C00, 0x8000])); // -1, 0, 1, -0
            c.regs.write_q(6, u128::MAX);
            c.regs.write_q(7, 0xC100); // -2.5
            c.regs.write_q(9, 12);
            c.regs.write_q(11, 0x4200); // 3.0
            c.regs.write_q(13, 3.0f32.to_bits() as u128);
            c.regs.write_q(15, h(&[0x3F00, 0xBC00, 0x3400, 0x5640])); // 1.75, -1, 0.25, 100
        });
        assert_eq!(
            cpu.regs.read_q(0),
            h(&[0x4000, 0xC000, 0, 0x4400, 0xC000, 0, 0x4700, 0x8000]),
            "ties to even"
        );
        assert_eq!(
            cpu.regs.read_q(1),
            h(&[0x4200, 0xC000, 0x3C00, 0x4400]),
            "ties away from zero"
        );
        assert_eq!(
            cpu.regs.read_q(2),
            h(&[0xFFFD, 0x7FFF, 1, 0x8000]),
            "toward zero, saturating at 16 bits"
        );
        assert_eq!(
            cpu.regs.read_q(3),
            h(&[0xC500, 0x7800, 0, 0x6800]),
            "32767 rounds to 32768"
        );
        assert_eq!(cpu.regs.read_q(4), h(&[0x4000, 0x3E00, 0, 0x3C00]));
        assert_eq!(cpu.regs.read_q(5), h(&[0xFFFF, 0, 0, 0]), "-0 is not below zero");
        assert_eq!(
            cpu.regs.read_q(6),
            0xFFFE,
            "-2 as a 16-bit integer, rest of the register zeroed"
        );
        assert_eq!(cpu.regs.read_q(8), 0x3E00, "12 / 2^3");
        assert_eq!(
            cpu.regs.read_q(10),
            0x3C00,
            "FRECPX: exponent inverted, fraction cleared"
        );
        assert_eq!(cpu.regs.read_q(12), 1.0f32.to_bits() as u128);
        assert_eq!(
            cpu.regs.read_q(14),
            h(&[7, 0, 1, 400]),
            "times 2^2, negative saturates to 0"
        );
        assert_eq!(
            cpu.regs.fpsr, 0x11,
            "IOC from the saturations, IXC from the inexact conversions"
        );
    }

    #[test]
    fn rdm_sqrdmlah_sqrdmlsh_by_element_and_scalar() {
        // #469: FEAT_RDM by element (vector and scalar) and the scalar three-same-extra form (words from llvm-mc 18).
        // Expected values follow the Arm pseudocode: sat((acc << esize) +/- 2 * n * m + 2^(esize - 1)) >> esize.
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let s = |lanes: &[u32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (32 * i))
        };
        let words = [
            0x6F72_D820, // sqrdmlah v0.8h, v1.8h, v2.h[7]
            0x6FA5_F883, // sqrdmlsh v3.4s, v4.4s, v5.s[3]
            0x7F58_D0E6, // sqrdmlah h6, h7, v8.h[1]
            0x7F8B_F149, // sqrdmlsh s9, s10, v11.s[0]
            0x7E8E_85AC, // sqrdmlah s12, s13, s14
            0x7E51_8E0F, // sqrdmlsh h15, h16, h17
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(0, h(&[0x1000, 0, 0x7000, 5, 0, 0x7FFF, 0x8000, 0]));
            c.regs
                .write_q(1, h(&[0x4000, 0x8000, 0x7FFF, 1, 0xC000, 0, 0x2000, 0x1234]));
            c.regs.write_q(2, 0x4000u128 << 112);
            c.regs.write_q(3, s(&[0x1000_0000, 0x8000_0000, 0, 1]));
            c.regs
                .write_q(4, s(&[0x4000_0000, 0x8000_0000, 0x0001_0000, 0x7FFF_FFFF]));
            c.regs.write_q(5, 0x8000_0000u128 << 96);
            c.regs.write_q(6, h(&[0x0100, 0xFFFF]));
            c.regs.write_q(7, 0x6000);
            c.regs.write_q(8, h(&[0, 0x6000]));
            c.regs.write_q(9, u128::MAX << 32);
            c.regs.write_q(10, 0x8000_0000);
            c.regs.write_q(11, 0x8000_0000);
            c.regs.write_q(12, 0x7FFF_FFFF);
            c.regs.write_q(13, 0x7FFF_FFFF);
            c.regs.write_q(14, 0x7FFF_FFFF);
            c.regs.write_q(16, 0x1000);
            c.regs.write_q(17, 0x2000);
        });
        assert_eq!(
            cpu.regs.read_q(0),
            h(&[0x3000, 0xC000, 0x7FFF, 6, 0xE000, 0x7FFF, 0x9000, 0x091A])
        );
        assert_eq!(
            cpu.regs.read_q(3),
            s(&[0x5000_0000, 0x8000_0000, 0x0001_0000, 0x7FFF_FFFF])
        );
        assert_eq!(cpu.regs.read_q(6), 0x4900, "scalar by element zeroes the rest of Vd");
        assert_eq!(
            cpu.regs.read_q(9),
            0x8000_0000,
            "0 - 2 * (-1 * -1) rounds to -1 without saturating"
        );
        assert_eq!(cpu.regs.read_q(12), 0x7FFF_FFFF);
        assert_eq!(cpu.regs.read_q(15), 0xFC00);
        assert_eq!(
            cpu.regs.fpsr,
            super::super::registers::FPSR_QC,
            "lanes 2 (8H), 1 and 3 (4S) and s12 saturate"
        );
    }

    #[test]
    fn fcma_fcmla_vector_by_element_and_fcadd_half() {
        // #469: FEAT_FCMA FCMLA (every rotation, vector and by element) and FCADD on .4H (words from llvm-mc 18).
        // Pairs are (real, imaginary); rot 0 + rot 90 together are one complex multiply-accumulate.
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let s = |lanes: &[f32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, x)| v | (x.to_bits() as u128) << (32 * i))
        };
        let d = |a: f64, b: f64| a.to_bits() as u128 | (b.to_bits() as u128) << 64;
        let words = [
            0x6E82_C420, // fcmla v0.4s, v1.4s, v2.4s, #0
            0x6E82_CC23, // fcmla v3.4s, v1.4s, v2.4s, #90
            0x6E82_D424, // fcmla v4.4s, v1.4s, v2.4s, #180
            0x6EC7_DCC5, // fcmla v5.2d, v6.2d, v7.2d, #270
            0x6F6A_3928, // fcmla v8.8h, v9.8h, v10.h[3], #90
            0x6F8C_182B, // fcmla v11.4s, v1.4s, v12.s[1], #0
            0x2E4A_E52D, // fcadd v13.4h, v9.4h, v10.4h, #90
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(1, s(&[1.0, 2.0, 3.0, -1.0])); // 1+2i, 3-i
            c.regs.write_q(2, s(&[4.0, 5.0, 0.5, 2.0])); // 4+5i, 0.5+2i
            c.regs.write_q(5, d(1.0, 1.0));
            c.regs.write_q(6, d(2.0, 3.0));
            c.regs.write_q(7, d(5.0, 7.0));
            // v9 = 1+2i, 3+4i, 0+0.5i, 1+1i; v10 = 1+0.5i, 2+1i, -, 2+0.5i (pair 3)
            c.regs
                .write_q(9, h(&[0x3C00, 0x4000, 0x4200, 0x4400, 0, 0x3800, 0x3C00, 0x3C00]));
            c.regs
                .write_q(10, h(&[0x3C00, 0x3800, 0x4000, 0x3C00, 0x7E00, 0x7E00, 0x4000, 0x3800]));
            c.regs.write_q(12, s(&[f32::NAN, f32::NAN, 0.5, -1.0]));
            c.regs.write_q(13, u128::MAX);
        });
        assert_eq!(
            cpu.regs.read_q(0),
            s(&[4.0, 5.0, 1.5, 6.0]),
            "re += nre * mre, im += nre * mim"
        );
        assert_eq!(
            cpu.regs.read_q(3),
            s(&[-10.0, 8.0, 2.0, -0.5]),
            "re -= nim * mim, im += nim * mre"
        );
        assert_eq!(cpu.regs.read_q(4), s(&[-4.0, -5.0, -1.5, -6.0]));
        assert_eq!(cpu.regs.read_q(5), d(22.0, -14.0), "1 + 3 * 7 and 1 - 3 * 5");
        assert_eq!(
            cpu.regs.read_q(8),
            h(&[0xBC00, 0x4400, 0xC000, 0x4800, 0xB400, 0x3C00, 0xB800, 0x4000])
        );
        assert_eq!(
            cpu.regs.read_q(11),
            s(&[0.5, -1.0, 1.5, -3.0]),
            "pair 1 of v12 for every pair"
        );
        assert_eq!(
            cpu.regs.read_q(13),
            h(&[0x3800, 0x4200, 0x4000, 0x4600]),
            "FCADD #90: (nre - mim, nim + mre)"
        );
        assert_eq!(cpu.regs.fpsr, 0, "exact results raise no flags");
    }

    #[test]
    fn scalar_sat_long_fp_compares_fcvt_and_integer_d_forms() {
        // #469: scalar SQDMULL/SQDMLAL/SQDMLSL, scalar FCM*/FAC* (register), FCVT{N,M,A,P}{S,U} and the integer D
        // forms CMGE/CMLT #0, NEG and ABS (words from llvm-mc 18)
        let words = [
            0x5E62_D020, // sqdmull s0, h1, h2
            0x5EA5_9083, // sqdmlal d3, s4, s5
            0x5E62_B026, // sqdmlsl s6, h1, h2
            0x7E69_E507, // fcmge d7, d8, d9
            0x7EAC_ED6A, // facgt s10, s11, s12
            0x5E21_A9CD, // fcvtns s13, s14
            0x7E61_BA0F, // fcvtmu d15, d16
            0x5E21_CA51, // fcvtas s17, s18
            0x5EE1_AA93, // fcvtps d19, d20
            0x7EE0_8AD5, // cmge d21, d22, #0
            0x5EE0_AAD7, // cmlt d23, d22, #0
            0x7EE0_BAD8, // neg d24, d22
            0x5EE0_BAD9, // abs d25, d22
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(0, u128::MAX);
            c.regs.write_q(1, 0xFFFF_8000); // h1 = -32768 (the upper lanes are not read)
            c.regs.write_q(2, 0x8000);
            c.regs.write_q(3, 10);
            c.regs.write_q(4, 3);
            c.regs.write_q(5, (-4i32) as u32 as u128);
            c.regs.write_q(6, u128::MAX << 32);
            c.regs.write_q(8, 2.0f64.to_bits() as u128);
            c.regs.write_q(9, 2.0f64.to_bits() as u128);
            c.regs.write_q(11, (-3.0f32).to_bits() as u128);
            c.regs.write_q(12, 2.0f32.to_bits() as u128);
            c.regs.write_q(14, 2.5f32.to_bits() as u128);
            c.regs.write_q(16, 3.7f64.to_bits() as u128);
            c.regs.write_q(18, (-2.5f32).to_bits() as u128);
            c.regs.write_q(20, (-1.5f64).to_bits() as u128);
            c.regs.write_q(22, (-5i64) as u64 as u128);
        });
        assert_eq!(
            cpu.regs.read_q(0),
            0x7FFF_FFFF,
            "2 * -32768 * -32768 saturates; rest of Vd zeroed"
        );
        assert_eq!(cpu.regs.read_q(3), (-14i64) as u64 as u128, "10 + 2 * 3 * -4");
        assert_eq!(
            cpu.regs.read_q(6),
            0x8000_0001,
            "0 - saturated product; only the low 32 bits are the accumulator"
        );
        assert_eq!(cpu.regs.read_q(7), u64::MAX as u128);
        assert_eq!(cpu.regs.read_q(10), u32::MAX as u128, "|-3| > |2|");
        assert_eq!(cpu.regs.read_q(13), 2, "2.5 to nearest even");
        assert_eq!(cpu.regs.read_q(15), 3, "3.7 toward minus infinity");
        assert_eq!(cpu.regs.read_q(17), (-3i32) as u32 as u128, "-2.5 away from zero");
        assert_eq!(cpu.regs.read_q(19), u64::MAX as u128, "-1.5 toward plus infinity is -1");
        assert_eq!(cpu.regs.read_q(21), 0);
        assert_eq!(cpu.regs.read_q(23), u64::MAX as u128);
        assert_eq!(cpu.regs.read_q(24), 5);
        assert_eq!(cpu.regs.read_q(25), 5);
        assert_eq!(
            cpu.regs.fpsr,
            super::super::registers::FPSR_QC | 0x10,
            "QC from the saturations, IXC from FCVT*"
        );
    }

    #[test]
    fn bf16_bfcvt_rounds_a_single_to_bfloat16() {
        // #469 FEAT_BF16: bfcvt h0, s1 (llvm-mc 18). BFloat16 is the top half of a single: round to nearest even under
        // the default FPCR, IXC when bits are lost, and the rest of Vd zeroed.
        for (single, want, fpsr) in [
            (0x3F80_0000u32, 0x3F80u128, 0u32), // 1.0 is exact
            (0x3F80_8000, 0x3F80, 0x10),        // a tie rounds to the even 0x3F80
            (0x3F81_8000, 0x3F82, 0x10),        // a tie rounds to the even 0x3F82
            (0x3F80_8001, 0x3F81, 0x10),        // just above the tie rounds up
            (0xC2F7_0000, 0xC2F7, 0),           // -123.5 is exact
        ] {
            let (cpu, _) = run(&[0x1E63_4020], |c, _| {
                c.regs.write_q(0, u128::MAX);
                c.regs.write_q(1, single as u128 | (u128::MAX << 32));
            });
            assert_eq!((cpu.regs.read_q(0), cpu.regs.fpsr), (want, fpsr), "{single:#010x}");
        }
        // Non-default FPCR: SNaN quieting (+IOC), DN forcing default NaN, RMode=RP, and FZ flushing denormal input (+IDC)
        let (cpu, _) = run(&[0x1E63_4020], |c, _| {
            c.regs.write_q(1, 0x7F80_0001u128);
        });
        assert_eq!(
            (cpu.regs.read_q(0), cpu.regs.fpsr),
            (0x7FC0, 0x01),
            "sNaN quieted + IOC"
        );
        let (cpu, _) = run(&[0x1E63_4020], |c, _| {
            c.regs.fpcr = 1 << 25; // DN
            c.regs.write_q(1, 0xFFC1_0000u128);
        });
        assert_eq!((cpu.regs.read_q(0), cpu.regs.fpsr), (0x7FC0, 0), "DN -> default NaN");
        let (cpu, _) = run(&[0x1E63_4020], |c, _| {
            c.regs.fpcr = 1 << 22; // RMode = RP (+inf)
            c.regs.write_q(1, 0x3F80_0001u128);
        });
        assert_eq!(
            (cpu.regs.read_q(0), cpu.regs.fpsr),
            (0x3F81, 0x10),
            "RP rounds up + IXC"
        );
        let (cpu, _) = run(&[0x1E63_4020], |c, _| {
            c.regs.fpcr = 1 << 24; // FZ
            c.regs.write_q(1, 0x0040_0000u128); // f32 subnormal
        });
        assert_eq!(
            (cpu.regs.read_q(0), cpu.regs.fpsr),
            (0x0000, 0x80),
            "FZ flushes denormal + IDC"
        );
    }

    #[test]
    fn bf16_bfcvtn_narrows_four_singles_into_either_half() {
        // bfcvtn v2.4h, v3.4s (lower half, upper zeroed) and bfcvtn2 v4.8h, v3.4s (upper half, lower kept)
        let s = |lanes: &[u32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (32 * i))
        };
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let (cpu, _) = run(&[0x0EA1_6862, 0x4EA1_6864], |c, _| {
            // 1.0, a tie (to even 0x3F80), -2.0, pi (0x40490FDB, rounds down to 0x4049)
            c.regs
                .write_q(3, s(&[0x3F80_0000, 0x3F80_8000, 0xC000_0000, 0x4049_0FDB]));
            c.regs.write_q(2, u128::MAX);
            c.regs.write_q(4, 0x1111_2222_3333_4444 | (u128::MAX << 64));
        });
        let narrow = h(&[0x3F80, 0x3F80, 0xC000, 0x4049]);
        assert_eq!(cpu.regs.read_q(2), narrow);
        assert_eq!(cpu.regs.read_q(4), 0x1111_2222_3333_4444 | narrow << 64);
        assert_eq!(cpu.regs.fpsr, 0x10, "the tie and pi are inexact");
    }

    #[test]
    fn bf16_bfmlalb_bfmlalt_widen_even_or_odd_lanes_and_fuse() {
        // d.s[e] += n.h[2e (+1 for T)] * m.h[same, or the indexed element], BFloat16 widened to single
        let s = |lanes: &[f32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, x)| v | (x.to_bits() as u128) << (32 * i))
        };
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let words = [
            0x2EC7_FCC5, // bfmlalb v5.4s, v6.8h, v7.8h
            0x6EC7_FCC8, // bfmlalt v8.4s, v6.8h, v7.8h
            0x0FD7_F8C9, // bfmlalb v9.4s, v6.8h, v7.h[5]
            0x4FFF_F8CA, // bfmlalt v10.4s, v6.8h, v15.h[7]
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(5, s(&[1.0, 2.0, 3.0, 4.0]));
            // v6 = 1, 2, 3, -1, 0.5, 4, 2, 8 and v7 = 2, 3, 4, 5, 6, 7, 0.25, 1 (BFloat16)
            c.regs
                .write_q(6, h(&[0x3F80, 0x4000, 0x4040, 0xBF80, 0x3F00, 0x4080, 0x4000, 0x4100]));
            c.regs
                .write_q(7, h(&[0x4000, 0x4040, 0x4080, 0x40A0, 0x40C0, 0x40E0, 0x3E80, 0x3F80]));
            c.regs.write_q(15, h(&[0, 0, 0, 0, 0, 0, 0, 0x3F00]));
        });
        assert_eq!(cpu.regs.read_q(5), s(&[3.0, 14.0, 6.0, 4.5]), "even lanes");
        assert_eq!(cpu.regs.read_q(8), s(&[6.0, -5.0, 28.0, 8.0]), "odd lanes");
        assert_eq!(
            cpu.regs.read_q(9),
            s(&[7.0, 21.0, 3.5, 14.0]),
            "even lanes times v7.h[5] = 7"
        );
        assert_eq!(
            cpu.regs.read_q(10),
            s(&[1.0, -0.5, 2.0, 4.0]),
            "odd lanes times v15.h[7] = 0.5"
        );
        assert_eq!(cpu.regs.fpsr, 0);
    }

    #[test]
    fn bf16_bfdot_sums_pairs_with_bfround() {
        // d.s[e] += n.h[2e] * m.h[2e] + n.h[2e+1] * m.h[2e+1] (Arm BFDotAdd without FEAT_EBF16)
        let s = |lanes: &[f32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, x)| v | (x.to_bits() as u128) << (32 * i))
        };
        let w = |lanes: &[u32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (32 * i))
        };
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let words = [
            0x6E47_FCCB, // bfdot v11.4s, v6.8h, v7.8h
            0x0F67_F8CC, // bfdot v12.2s, v6.4h, v7.2h[3]
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(11, s(&[1.0; 4]));
            c.regs.write_q(12, u128::MAX << 64); // zero accumulators, garbage above the 2S result
            // v6 = 1, 2, 3, -1, 0.5, 4, 2, 8 and v7 = 2, 3, 4, 5, 6, 7, 0.25, 1 (BFloat16)
            c.regs
                .write_q(6, h(&[0x3F80, 0x4000, 0x4040, 0xBF80, 0x3F00, 0x4080, 0x4000, 0x4100]));
            c.regs
                .write_q(7, h(&[0x4000, 0x4040, 0x4080, 0x40A0, 0x40C0, 0x40E0, 0x3E80, 0x3F80]));
        });
        assert_eq!(
            cpu.regs.read_q(11),
            s(&[9.0, 8.0, 32.0, 9.5]),
            "1 + (2 + 6), 1 + (12 - 5), 1 + (3 + 28), 1 + (0.5 + 8)"
        );
        assert_eq!(
            cpu.regs.read_q(12),
            s(&[2.25, -0.25]),
            "pair 3 of v7 = (0.25, 1); 2S zeroes the top"
        );
        assert_eq!(cpu.regs.fpsr, 0);

        // BFRound: round to odd, overflow to infinity, denormal inputs flushed, default NaN, and never any FPSR flag
        let (cpu, _) = run(&[0x6E47_FCCB], |c, _| {
            c.regs.write_q(11, w(&[0, 0x7F7F_FFFF, 0, 0x3F80_0000]));
            // e0: 2^24 * 1 + 1 * 1 = 2^24 + 1, odd: 0x4B800001; e1: max + 2^127 overflows; e2: a denormal times 2^127
            // e3: a signalling NaN
            c.regs.write_q(6, h(&[0x4B80, 0x3F80, 0x7F00, 0, 0x0001, 0, 0x7F81, 0]));
            c.regs.write_q(7, h(&[0x3F80, 0x3F80, 0x3F80, 0, 0x7F00, 0, 0x3F80, 0]));
        });
        assert_eq!(cpu.regs.read_q(11), w(&[0x4B80_0001, 0x7F80_0000, 0, 0x7FC0_0000]));
        assert_eq!(cpu.regs.fpsr, 0, "BFDOT does not update the FPSR exception flags");
    }

    #[test]
    fn bf16_bfmmla_multiplies_two_by_four_matrices() {
        // bfmmla v13.4s, v6.8h, v7.8h: d[i][j] += sum over k of n[i][k] * m[j][k], two BFDotAdd steps per element
        let s = |lanes: &[f32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, x)| v | (x.to_bits() as u128) << (32 * i))
        };
        let h = |lanes: &[u16]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (16 * i))
        };
        let (cpu, _) = run(&[0x6E47_ECCD], |c, _| {
            c.regs.write_q(13, s(&[1.0; 4]));
            // n rows (1, 2, 3, 4) and (0.5, -1, 2, 8); m rows (2, 3, 4, 5) and (1, 1, 0.25, 1)
            c.regs
                .write_q(6, h(&[0x3F80, 0x4000, 0x4040, 0x4080, 0x3F00, 0xBF80, 0x4000, 0x4100]));
            c.regs
                .write_q(7, h(&[0x4000, 0x4040, 0x4080, 0x40A0, 0x3F80, 0x3F80, 0x3E80, 0x3F80]));
        });
        assert_eq!(
            cpu.regs.read_q(13),
            s(&[41.0, 8.75, 47.0, 9.0]),
            "1 + 40, 1 + 7.75, 1 + 46, 1 + 8"
        );
        assert_eq!(cpu.regs.fpsr, 0);

        // Two non-associative/overflow vectors verified on Apple M3 (FEAT_BF16=1, FEAT_EBF16=0):
        // BFMMLA chains two BFDotAdd steps ((acc + s0) + s1) rather than acc + (s0 + s1).
        let w = |lanes: &[u32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (32 * i))
        };
        let (cpu, _) = run(&[0x6E47_ECCD], |c, _| {
            // lane 0: acc=2^24, s0=+1, s1=-1 -> 0x4B80_0001
            c.regs.write_q(13, w(&[0x4B80_0000, 0, 0, 0]));
            c.regs.write_q(6, h(&[0x3F80, 0, 0xBF80, 0, 0, 0, 0, 0]));
            c.regs.write_q(7, h(&[0x3F80, 0, 0x3F80, 0, 0, 0, 0, 0]));
        });
        assert_eq!(
            cpu.regs.read_q(13) as u32,
            0x4B80_0001,
            "M3 V1 rounding: ((2^24 + 1) - 1)"
        );
        let (cpu, _) = run(&[0x6E47_ECCD], |c, _| {
            c.regs.write_q(13, w(&[0xFF00_0000, 0, 0, 0]));
            c.regs.write_q(6, h(&[0x5F80, 0, 0x5F80, 0, 0, 0, 0, 0]));
            c.regs.write_q(7, h(&[0x5F00, 0, 0x5F00, 0, 0, 0, 0, 0]));
        });
        assert_eq!(
            cpu.regs.read_q(13) as u32,
            0x7F00_0000,
            "M3 V2 overflow: ((-2^127 + 2^127) + 2^127)"
        );
        assert_eq!(cpu.regs.fpsr, 0);
    }

    #[test]
    fn i8mm_usdot_and_sudot_mix_unsigned_and_signed_bytes() {
        // #469 FEAT_I8MM: USDOT (unsigned Vn bytes, signed Vm bytes) vector and by element, SUDOT (the reverse) by element
        let b = |bytes: &[u8]| {
            bytes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (8 * i))
        };
        let w = |lanes: &[i32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u32 as u128) << (32 * i))
        };
        let words = [
            0x4E87_9CCE, // usdot v14.4s, v6.16b, v7.16b
            0x0FA7_F8D0, // usdot v16.2s, v6.8b, v7.4b[3]
            0x4F27_F0D1, // sudot v17.4s, v6.16b, v7.4b[1]
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs
                .write_q(6, b(&[255, 1, 2, 3, 128, 0, 0, 0, 10, 20, 30, 40, 1, 1, 1, 1]));
            c.regs.write_q(
                7,
                b(&[0xFF, 2, 3, 4, 0x80, 0, 0, 0, 1, 0xFF, 1, 0xFF, 127, 127, 127, 127]),
            );
            c.regs.write_q(14, w(&[0, 5, -3, 100]));
            c.regs.write_q(16, u128::MAX << 64);
        });
        // 255 * -1 + 2 + 6 + 12; 5 + 128 * -128; -3 + 10 - 20 + 30 - 40; 100 + 4 * 127
        assert_eq!(cpu.regs.read_q(14), w(&[-235, -16379, -23, 608]));
        assert_eq!(
            cpu.regs.read_q(16),
            w(&[261 * 127, 128 * 127]),
            "group 3 of v7 is 127 x 4; 2S zeroes the top"
        );
        // signed n times the unsigned group 1 of v7 = (128, 0, 0, 0): 255 is -1 and 128 is -128
        assert_eq!(cpu.regs.read_q(17), w(&[-128, -16384, 1280, 128]));

        // Verify 5-bit M:Rm indexing (Vm >= 16, M=1) for USDOT, SUDOT, and BFDOT by element:
        // usdot v2.2s, v6.8b, v20.4b[2] (0x0F94_F8C2), sudot v3.4s, v6.16b, v20.4b[2] (0x4F14_F8C3)
        let (cpu, _) = run(&[0x0F94_F8C2, 0x4F14_F8C3], |c, _| {
            c.regs
                .write_q(6, b(&[1, 1, 1, 1, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
            c.regs
                .write_q(20, b(&[0, 0, 0, 0, 0, 0, 0, 0, 0xFE, 1, 1, 1, 0, 0, 0, 0])); // group 2 = [0xFE (-2 or 254), 1, 1, 1]
            c.regs.write_q(2, 0);
            c.regs.write_q(3, 0);
        });
        assert_eq!(
            cpu.regs.read_q(2),
            w(&[1, -510]),
            "USDOT v20.4b[2]: 1*(-2+1+1+1)=1, 255*(-2)=-510"
        );
        assert_eq!(
            cpu.regs.read_q(3),
            w(&[257, -254, 0, 0]),
            "SUDOT v20.4b[2]: 1*(254+1+1+1)=257, (-1)*254=-254"
        );
        // bfdot v1.2s, v6.4h, v23.2h[2] (0x0F57_F8C1): (1,2).(1,2)=5.0, (3,4).(1,2)=11.0
        let (cpu, _) = run(&[0x0F57_F8C1], |c, _| {
            c.regs.write_q(
                6,
                0x3F80u128 | (0x4000u128 << 16) | (0x4040u128 << 32) | (0x4080u128 << 48),
            );
            c.regs.write_q(23, (0x3F80u128 << 64) | (0x4000u128 << 80)); // pair 2 = (1.0, 2.0)
            c.regs.write_q(1, u128::MAX << 64);
        });
        assert_eq!(
            cpu.regs.read_q(1),
            (5.0f32.to_bits() as u128) | ((11.0f32.to_bits() as u128) << 32),
            "BFDOT v23.2h[2] exact result with M=1 and upper 64 bits zeroed"
        );
    }

    #[test]
    fn i8mm_smmla_ummla_usmmla_multiply_two_by_eight_byte_matrices() {
        // d[i][j] += sum over k < 8 of n[8i + k] * m[8j + k]: signed x signed, unsigned x unsigned, unsigned x signed
        let b = |bytes: &[u8]| {
            bytes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u128) << (8 * i))
        };
        let w = |lanes: &[i32]| {
            lanes
                .iter()
                .enumerate()
                .fold(0u128, |v, (i, &x)| v | (x as u32 as u128) << (32 * i))
        };
        let words = [
            0x4E87_A4D2, // smmla v18.4s, v6.16b, v7.16b
            0x6E87_A4D3, // ummla v19.4s, v6.16b, v7.16b
            0x4E87_ACD4, // usmmla v20.4s, v6.16b, v7.16b
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs
                .write_q(6, b(&[255, 1, 2, 3, 128, 0, 0, 0, 10, 20, 30, 40, 1, 1, 1, 1]));
            c.regs.write_q(
                7,
                b(&[0xFF, 2, 3, 4, 0x80, 0, 0, 0, 1, 0xFF, 1, 0xFF, 127, 127, 127, 127]),
            );
            c.regs.write_q(18, w(&[0, 1, 2, 3]));
        });
        // smmla [0][0]: (-1)(-1) + 2 + 6 + 12 + (-128)(-128) = 16405
        assert_eq!(cpu.regs.read_q(18), w(&[16405, -16258, 154, 491]));
        assert_eq!(cpu.regs.read_q(19), w(&[81429, 17533, 2968, 15848]));
        assert_eq!(cpu.regs.read_q(20), w(&[-16619, 16509, 152, 488]));
    }

    #[test]
    fn scalar_faddp_sums_two_lanes() {
        // faddp d0, v1.2d and faddp s2, v3.2s (found by running Lua as a Linux ELF)
        let (cpu, _) = run(&[0x7E70D820, 0x7E30D862], |c, _| {
            c.regs
                .write_q(1, (2.5f64.to_bits() as u128) | ((4.0f64.to_bits() as u128) << 64));
            c.regs.write_q(
                3,
                (1.5f32.to_bits() as u128) | ((0.25f32.to_bits() as u128) << 32) | (u128::MAX << 64),
            );
        });
        assert_eq!(cpu.regs.read_q(0), 6.5f64.to_bits() as u128);
        assert_eq!(cpu.regs.read_q(2), 1.75f32.to_bits() as u128);
    }

    #[test]
    fn ldpsw_sign_extends_both_words() {
        // ldpsw x0, x1, [x2]  (found by running Monocypher X25519 as a Linux ELF against qemu-user)
        let (cpu, _) = run(&[0x69400440], |c, m| {
            c.regs.write_x(2, DATA);
            m.write_u32(DATA, 0xFFFF_FFFB).unwrap(); // -5
            m.write_u32(DATA + 4, 0x7FFF_FFFF).unwrap();
        });
        assert_eq!(cpu.regs.read_x(0), (-5i64) as u64);
        assert_eq!(cpu.regs.read_x(1), 0x7FFF_FFFF);
        // ldpsw x0, x1, [x2, #8]!: pre-index writeback, negative high word
        let (cpu, _) = run(&[0x69c10440], |c, m| {
            c.regs.write_x(2, DATA);
            m.write_u32(DATA + 8, 0x8000_0000).unwrap();
            m.write_u32(DATA + 12, 1).unwrap();
        });
        assert_eq!(cpu.regs.read_x(0), 0xFFFF_FFFF_8000_0000);
        assert_eq!(cpu.regs.read_x(2), DATA + 8);
    }

    #[test]
    fn simd_pairs_and_dc_zva() {
        // stp q0, q0, [x3, #64]!
        let (cpu, mmu) = run(&[0xad820060], |c, _| {
            c.regs.write_x(3, DATA);
            c.regs.write_q(0, u128::MAX);
        });
        assert_eq!(cpu.regs.read_x(3), DATA + 64); // pre-index writeback
        assert_eq!(mmu.read_u64(DATA + 64).unwrap(), u64::MAX);
        assert_eq!(mmu.read_u64(DATA + 64 + 24).unwrap(), u64::MAX);
        // dc zva, x3 zeroes the aligned 64-byte block containing x3.
        let (_, mmu2) = run(&[0xd50b7423], |c, m| {
            for i in 0..0x100u64 {
                m.write_u8(DATA + i, 0xEE).unwrap();
            }
            c.regs.write_x(3, DATA + 0x47);
        });
        assert_eq!(mmu2.read_u64(DATA + 0x40).unwrap(), 0);
        assert_eq!(mmu2.read_u64(DATA + 0x78).unwrap(), 0);
        assert_eq!(mmu2.read_u64(DATA + 0x80).unwrap(), 0xEEEE_EEEE_EEEE_EEEE);
        assert_eq!(mmu2.read_u64(DATA + 0x38).unwrap(), 0xEEEE_EEEE_EEEE_EEEE);

        let (cpu, _) = run(&[0xd53b00e0], |_, _| {});
        assert_eq!(1u64 << (cpu.regs.read_x(0) + 2), DC_ZVA_BLOCK); // mrs x0, dczid_el0
    }

    #[test]
    fn saturating_narrows_and_shifts_set_qc() {
        use super::super::decoder::decode;
        // sqxtun v0.8b, v1.8h: a negative lane saturates to 0 and sets QC; in-range lanes do not
        assert!(
            matches!(decode(0x2E212820), Instruction::SimdQNarrow { scalar: false, .. }),
            "decode"
        );
        let (cpu, _) = run(&[0x2E212820], |c, _| c.regs.write_q(1, 0xFFFF));
        assert_ne!(cpu.regs.fpsr & super::super::registers::FPSR_QC, 0);
        let (cpu, _) = run(&[0x2E212820], |c, _| c.regs.write_q(1, 5));
        assert_eq!(cpu.regs.fpsr & super::super::registers::FPSR_QC, 0);
        // scalar sqxtun b0, h1 reads only lane 0: a saturating value in lane 1 must not set QC
        assert!(
            matches!(decode(0x7E212820), Instruction::SimdQNarrow { scalar: true, .. }),
            "decode scalar"
        );
        let (cpu, _) = run(&[0x7E212820], |c, _| c.regs.write_q(1, 0xFFFF_0005));
        assert_eq!(cpu.regs.fpsr & super::super::registers::FPSR_QC, 0);
        assert_eq!(cpu.regs.read_q(0), 5);
        let (cpu, _) = run(&[0x7E212820], |c, _| c.regs.write_q(1, 0x0005_FFFF));
        assert_ne!(cpu.regs.fpsr & super::super::registers::FPSR_QC, 0);
    }

    #[test]
    fn fpsr_exception_flags_accumulate_and_clear() {
        const IOC: u64 = 1;
        const DZC: u64 = 2;
        const IXC: u64 = 0x10;
        let init = |c: &mut Cpu, _: &mut Memory| {
            c.regs.write_q(0, 0x3f80_0000); // 1.0f
            c.regs.write_q(1, 0); // 0.0f
            c.regs.write_q(2, 0x7f80_0000); // +inf
            c.regs.write_q(3, 0xff80_0000); // -inf
            c.regs.write_q(4, 0x3380_0000); // 2^-24
            c.regs.write_q(5, 0x7fa0_0000); // signalling NaN
            c.regs.write_q(6, 0x7fc0_0000); // quiet NaN
        };
        // msr fpsr, xzr; fdiv s8, s0, s1; mrs x0, fpsr
        let (cpu, _) = run(&[0xd51b443f, 0x1e211808, 0xd53b4420], init);
        assert_eq!(cpu.regs.read_x(0), DZC);
        assert!(
            cpu.fp_flags_tracked,
            "touching FPSR switches Tier-4 to the interpreter's FP"
        );
        // fadd s8, s2, s3 (inf + -inf); fadd s9, s0, s4 (inexact); mrs x0; msr fpsr, xzr; mrs x1: sticky, then cleared
        let (cpu, _) = run(&[0x1e232848, 0x1e242809, 0xd53b4420, 0xd51b443f, 0xd53b4421], init);
        assert_eq!(cpu.regs.read_x(0), IOC | IXC);
        assert_eq!(cpu.regs.read_x(1), 0);
        // fcmp s5, s0 (signalling NaN: IOC); fcmp s6, s0 (quiet NaN: nothing); fcmpe s6, s0 (IOC)
        let (cpu, _) = run(&[0xd51b443f, 0x1e2020a0, 0xd53b4420], init); // fcmp s5, s0
        assert_eq!(cpu.regs.read_x(0), IOC);
        let (cpu, _) = run(&[0xd51b443f, 0x1e2020c0, 0xd53b4420], init); // fcmp s6, s0
        assert_eq!(cpu.regs.read_x(0), 0);
        let (cpu, _) = run(&[0xd51b443f, 0x1e2020d0, 0xd53b4420], init); // fcmpe s6, s0
        assert_eq!(cpu.regs.read_x(0), IOC);
        // fcvtzs w1, s0 is exact; fcvtzs w1, s4 (2^-24) is inexact; fcvtzs w1, s2 (inf) is invalid
        let (cpu, _) = run(&[0xd51b443f, 0x1e380001, 0xd53b4420], init);
        assert_eq!(cpu.regs.read_x(0), 0);
        let (cpu, _) = run(&[0xd51b443f, 0x1e380081, 0xd53b4420], init);
        assert_eq!(cpu.regs.read_x(0), IXC);
        let (cpu, _) = run(&[0xd51b443f, 0x1e380041, 0xd53b4420], init);
        assert_eq!(cpu.regs.read_x(0), IOC);
        assert_eq!(cpu.regs.read_x(1), 0x7fff_ffff);
    }

    #[test]
    fn fpsr_qc_sticky_and_fpcr_round_trip() {
        const QC: u64 = 1 << 27;
        // v0 = v1 = {0x8000, 0x0002, ..}: SQDMULL lane 0 is min * min (saturates), lane 1 is 2*2*2 = 8.
        let sat_ops = |c: &mut Cpu, _: &mut Memory| {
            c.regs.write_q(0, 0x0002_8000);
            c.regs.write_q(1, 0x0002_8000);
        };
        // msr fpsr, xzr; sqdmull v2.4s, v0.4h, v1.4h; mrs x0, fpsr
        let (cpu, _) = run(&[0xd51b443f, 0x0e61d002, 0xd53b4420], sat_ops);
        assert_eq!(cpu.regs.read_x(0), QC);
        assert_eq!(cpu.regs.read_q(2) & 0xFFFF_FFFF, 0x7FFF_FFFF);
        // No lane saturates: QC stays clear. 0x4000 * 0x4000 * 2 = 0x2000_0000.
        let (cpu, _) = run(&[0xd51b443f, 0x0e61d002, 0xd53b4420], |c, _| {
            c.regs.write_q(0, 0x4000);
            c.regs.write_q(1, 0x4000);
        });
        assert_eq!(cpu.regs.read_x(0), 0);
        // SQDMLAL accumulate saturation alone sets QC: acc 0x7FFFFFF0 + 2*3*5.
        let (cpu, _) = run(&[0xd51b443f, 0x0e619002, 0xd53b4420], |c, _| {
            c.regs.write_q(2, 0x7FFF_FFF0);
            c.regs.write_q(0, 3);
            c.regs.write_q(1, 5);
        });
        assert_eq!(cpu.regs.read_x(0), QC);
        // Sticky: a later non-saturating op leaves QC set; msr fpsr, xzr clears it.
        // sqdmull (sat); sqdmull v3.4s, v4.4h, v5.4h (zeros, no sat); mrs x0; msr fpsr, xzr; mrs x1
        let (cpu, _) = run(&[0x0e61d002, 0x0e65d083, 0xd53b4420, 0xd51b443f, 0xd53b4421], sat_ops);
        assert_eq!(cpu.regs.read_x(0), QC);
        assert_eq!(cpu.regs.read_x(1), 0);
        // mrs/msr round trip. FPSR keeps only defined bits; FPCR is stored verbatim.
        let (cpu, _) = run(&[0xd51b4421, 0xd53b4420, 0xd51b4422, 0xd53b4423], |c, _| {
            c.regs.write_x(1, 0xFFFF_FFFF);
            c.regs.write_x(2, 0x0140_0000); // no defined bits
        });
        assert_eq!(cpu.regs.read_x(0), 0x0800_009F);
        assert_eq!(cpu.regs.read_x(3), 0);
        // msr fpcr, x1; mrs x0, fpcr; msr fpsr, x2; mrs x3, fpsr
        let (cpu, _) = run(&[0xd51b4401, 0xd53b4400, 0xd51b4422, 0xd53b4423], |c, _| {
            c.regs.write_x(1, 0x0300_0000);
            c.regs.write_x(2, 0);
        });
        assert_eq!(cpu.regs.read_x(0), 0x0300_0000);
        assert_eq!(cpu.regs.fpcr, 0x0300_0000);
        assert_eq!(cpu.regs.read_x(3), 0); // fpsr untouched by fpcr writes
    }

    #[test]
    fn simd_lane_moves_and_single_structure() {
        let (cpu, mmu) = run(
            &[
                0x7d400444, // ldr h4, [x2, #2]
                0x6e0307be, // mov v30.b[1], v29.b[0]
                0x4e0c1c83, // mov v3.s[1], w4
                0x4e140507, // dup v7.4s, v8.s[2]
                0x0d40183d, // ld1 {v29.b}[6], [x1]
                0x4ddf9062, // ld1 {v2.s}[3], [x3], #4
                0x4d8884e6, // st1 {v6.d}[1], [x7], x8
                0x4d40c949, // ld1r {v9.4s}, [x10]
                0x3d000065, // str b5, [x3]
            ],
            |c, m| {
                m.write_u64(DATA, 0x1122_3344_5566_7788).unwrap();
                c.regs.write_x(2, DATA);
                c.regs.write_q(29, 0xAB);
                c.regs.write_x(4, 0xCAFE_F00D);
                c.regs
                    .write_q(8, 0x0000_0002_0000_0001u128 << 64 | 0xDEAD_BEEF_0000_0000);
                c.regs.write_x(1, DATA + 1);
                c.regs.write_x(3, DATA + 4);
                c.regs.write_q(6, 0x0102_0304_0506_0708u128 << 64);
                c.regs.write_x(7, DATA + 0x100);
                c.regs.write_x(8, 0x20);
                c.regs.write_x(10, DATA);
                c.regs.write_q(5, 0x99);
            },
        );
        assert_eq!(cpu.regs.read_q(4), 0x5566);
        assert_eq!(cpu.regs.read_q(30) >> 8 & 0xFF, 0xAB);
        assert_eq!(cpu.regs.read_q(3) >> 32 & 0xFFFF_FFFF, 0xCAFE_F00D);
        assert_eq!(cpu.regs.read_q(7), super::simd::dup(1, 32, true));
        assert_eq!(cpu.regs.read_q(29) >> 48 & 0xFF, 0x77);
        assert_eq!(cpu.regs.read_q(2) >> 96, 0x1122_3344);
        assert_eq!(cpu.regs.read_x(3), DATA + 8);
        assert_eq!(mmu.read_u64(DATA + 0x100).unwrap(), 0x0102_0304_0506_0708);
        assert_eq!(cpu.regs.read_x(7), DATA + 0x120);
        assert_eq!(cpu.regs.read_q(9), super::simd::dup(0x5566_7788, 32, true));
        assert_eq!(mmu.read_u8(DATA + 8).unwrap(), 0x99); // x3 was advanced to DATA + 8
    }

    /// libpng's NEON row filters (`vst4_lane_u32`, `vld3_lane_u32`, ...) hit `LD2`-`LD4`/`ST2`-`ST4` single-structure
    /// and `LD2R`-`LD4R` words, which were undecoded. Element `i` of a structure goes to register `rt + i` (mod 32)
    /// and sits at `base + i * element size`; an immediate post-index is `registers * element size`.
    /// Expected values are worked out by hand from that definition.
    #[test]
    fn libpng_neon_ld2_ld3_ld4_st2_st3_st4_single_structure_and_replicate() {
        // st4 {v0.s-v3.s}[0], [x1], #16: only lane 0 of each register is stored, four words in a row
        let (cpu, mmu) = run(&[0x0dbf_a020], |c, _| {
            c.regs.write_q(0, 0x1111_1111);
            c.regs.write_q(1, 0xFFFF_FFFFu128 << 32 | 0x2222_2222);
            c.regs.write_q(2, 0x3333_3333);
            c.regs.write_q(3, 0x4444_4444);
            c.regs.write_x(1, DATA + 0x40);
        });
        for (i, want) in [0x1111_1111u32, 0x2222_2222, 0x3333_3333, 0x4444_4444, 0]
            .into_iter()
            .enumerate()
        {
            assert_eq!(mmu.read_u32(DATA + 0x40 + 4 * i as u64).unwrap(), want, "st4 word {i}");
        }
        assert_eq!(cpu.regs.read_x(1), DATA + 0x50);
        // ld3 {v0.s-v2.s}[1], [x1]: lane 1 replaced, other lanes kept, no write-back
        let (cpu, _) = run(&[0x0d40_b020], |c, m| {
            m.write_u32(DATA + 0x20, 0xA0A1_A2A3).unwrap();
            m.write_u32(DATA + 0x24, 0xB0B1_B2B3).unwrap();
            m.write_u32(DATA + 0x28, 0xC0C1_C2C3).unwrap();
            for r in 0..3 {
                c.regs.write_q(r, u128::MAX);
            }
            c.regs.write_x(1, DATA + 0x20);
        });
        let with_lane1 = |w: u128| u128::MAX & !(0xFFFF_FFFFu128 << 32) | w << 32;
        assert_eq!(cpu.regs.read_q(0), with_lane1(0xA0A1_A2A3));
        assert_eq!(cpu.regs.read_q(1), with_lane1(0xB0B1_B2B3));
        assert_eq!(cpu.regs.read_q(2), with_lane1(0xC0C1_C2C3));
        assert_eq!(cpu.regs.read_x(1), DATA + 0x20);
        // ld2 {v4.h, v5.h}[5], [x1], x2: halfword lane 5 is bits 80..95; the base moves by the register
        let (cpu, _) = run(&[0x4de2_4824], |c, m| {
            m.write_u16(DATA + 0x30, 0x1234).unwrap();
            m.write_u16(DATA + 0x32, 0x5678).unwrap();
            c.regs.write_x(1, DATA + 0x30);
            c.regs.write_x(2, 0x100);
        });
        assert_eq!(cpu.regs.read_q(4), 0x1234u128 << 80);
        assert_eq!(cpu.regs.read_q(5), 0x5678u128 << 80);
        assert_eq!(cpu.regs.read_x(1), DATA + 0x130);
        // st2 {v6.d, v7.d}[1], [x1]
        let (_, mmu) = run(&[0x4d20_8426], |c, _| {
            c.regs.write_q(6, 0x0102_0304_0506_0708u128 << 64 | 0xFFFF);
            c.regs.write_q(7, 0x1112_1314_1516_1718u128 << 64);
            c.regs.write_x(1, DATA + 0x80);
        });
        assert_eq!(mmu.read_u64(DATA + 0x80).unwrap(), 0x0102_0304_0506_0708);
        assert_eq!(mmu.read_u64(DATA + 0x88).unwrap(), 0x1112_1314_1516_1718);
        // ld4r {v8.4s-v11.4s}, [x1]: each register gets its own word in every lane
        let words = [0x1020_3040u32, 0x5060_7080, 0x90A0_B0C0, 0xD0E0_F000];
        let (cpu, _) = run(&[0x4d60_e828], |c, m| {
            for (i, w) in words.iter().enumerate() {
                m.write_u32(DATA + 0x40 + 4 * i as u64, *w).unwrap();
            }
            c.regs.write_x(1, DATA + 0x40);
        });
        for (i, w) in words.iter().enumerate() {
            assert_eq!(
                cpu.regs.read_q(8 + i as u8),
                super::simd::dup(*w as u64, 32, true),
                "ld4r v{}",
                8 + i
            );
        }
        // ld2r {v12.8b, v13.8b}, [x1], #2: Q = 0 leaves the upper half zero
        let (cpu, _) = run(&[0x0dff_c02c], |c, m| {
            m.write_u8(DATA + 0x60, 0xAB).unwrap();
            m.write_u8(DATA + 0x61, 0xCD).unwrap();
            c.regs.write_x(1, DATA + 0x60);
            c.regs.write_q(12, u128::MAX);
            c.regs.write_q(13, u128::MAX);
        });
        assert_eq!(cpu.regs.read_q(12), 0xABAB_ABAB_ABAB_ABAB);
        assert_eq!(cpu.regs.read_q(13), 0xCDCD_CDCD_CDCD_CDCD);
        assert_eq!(cpu.regs.read_x(1), DATA + 0x62);
        // st3 {v30.b, v31.b, v0.b}[3], [x1]: the register list wraps from v31 to v0
        let (_, mmu) = run(&[0x0d00_2c3e], |c, _| {
            c.regs.write_q(30, 0x31u128 << 24);
            c.regs.write_q(31, 0x32u128 << 24);
            c.regs.write_q(0, 0x33u128 << 24);
            c.regs.write_x(1, DATA + 0x90);
        });
        assert_eq!(
            (0..4)
                .map(|i| mmu.read_u8(DATA + 0x90 + i).unwrap())
                .collect::<Vec<_>>(),
            [0x31, 0x32, 0x33, 0]
        );
        // ld3r {v16.2d-v18.2d}, [x1], #24
        let (cpu, _) = run(&[0x4ddf_ec30], |c, m| {
            for (i, w) in [0x1111_2222_3333_4444u64, 0x5555_6666_7777_8888, 0x9999_AAAA_BBBB_CCCC]
                .iter()
                .enumerate()
            {
                m.write_u64(DATA + 0xA0 + 8 * i as u64, *w).unwrap();
            }
            c.regs.write_x(1, DATA + 0xA0);
        });
        assert_eq!(cpu.regs.read_q(16), super::simd::dup(0x1111_2222_3333_4444, 64, true));
        assert_eq!(cpu.regs.read_q(17), super::simd::dup(0x5555_6666_7777_8888, 64, true));
        assert_eq!(cpu.regs.read_q(18), super::simd::dup(0x9999_AAAA_BBBB_CCCC, 64, true));
        assert_eq!(cpu.regs.read_x(1), DATA + 0xB8);
        // ld4 {v20.b-v23.b}[15], [x1], #4: byte lane 15 is the top byte
        let (cpu, _) = run(&[0x4dff_3c34], |c, m| {
            for i in 0..4u64 {
                m.write_u8(DATA + 0xC0 + i, 0x41 + i as u8).unwrap();
            }
            c.regs.write_x(1, DATA + 0xC0);
        });
        for i in 0..4u8 {
            assert_eq!(
                cpu.regs.read_q(20 + i),
                (0x41u128 + i as u128) << 120,
                "ld4 v{}",
                20 + i
            );
        }
        assert_eq!(cpu.regs.read_x(1), DATA + 0xC4);
        // a replicate form cannot store: the L = 0 twin of ld1r still has no decode
        assert!(format!("{:?}", super::super::decoder::decode(0x4d00_c949)).starts_with("Unimplemented"));
    }

    /// Scalar half precision (FEAT_FP16): `FMOV` between a half register and a general register, `FMOV #imm`,
    /// `FRINT*` and the integer / fixed-point conversions. Compilers emit `FMOV Hd, Wn` for every `_Float16` that
    /// arrives in a general register, and TestFloat's half-precision groups stopped on the others. Expected values
    /// are worked out by hand from the Arm ARM definitions (VFPExpandImm, FPRoundInt, FPToFixed, FixedToFP).
    #[test]
    fn scalar_fp16_fmov_frint_and_integer_conversions() {
        const IOC: u32 = 1;
        const OFC: u32 = 1 << 2;
        const IXC: u32 = 1 << 4;
        const FZ16: u32 = 1 << 19;
        const DN: u32 = 1 << 25;
        const RP: u32 = 1 << 22;
        const RM: u32 = 2 << 22;
        const RZ: u32 = 3 << 22;
        // one instruction with v1 = h, x1 = x, FPCR = fpcr; returns the CPU to look at
        let one = |word: u32, h: u16, x: u64, fpcr: u32| {
            let (cpu, _) = run(&[word], |c, _| {
                c.regs.write_q(0, u128::MAX); // a dirty destination shows any bits left unwritten
                c.regs.write_q(1, (u128::MAX << 16) | h as u128);
                c.regs.write_x(0, u64::MAX);
                c.regs.write_x(1, x);
                c.regs.fpcr = fpcr;
            });
            cpu
        };
        // FMOV Hd, Wn/Xn: the low 16 bits, everything above them zero. FMOV Wd/Xd, Hn: zero-extended.
        assert_eq!(one(0x1ee7_0020, 0, 0xDEAD_3C00, 0).regs.read_q(0), 0x3C00); // fmov h0, w1
        assert_eq!(one(0x9ee7_0020, 0, 0x1234_5678_9ABC_DEF0, 0).regs.read_q(0), 0xDEF0); // fmov h0, x1
        let c = one(0x1ee6_0020, 0xABCD, 0, 0); // fmov w0, h1: the high half of x0 is cleared
        assert_eq!((c.regs.read_x(0), c.regs.fpsr), (0xABCD, 0));
        assert_eq!(one(0x9ee6_0020, 0x7C01, 0, 0).regs.read_x(0), 0x7C01); // fmov x0, h1: a signalling NaN moves untouched
        assert_eq!(one(0x9ee6_0020, 0x7C01, 0, 0).regs.fpsr, 0);
        // FMOV Hd, #imm: 1.0, -2.0, 0.5, 31.0, -0.125
        for (word, want) in [
            (0x1eee_1000u32, 0x3C00u128),
            (0x1ef0_1000, 0xC000),
            (0x1eec_1000, 0x3800),
            (0x1ee7_f000, 0x4FC0),
            (0x1ef8_1000, 0xB000),
        ] {
            assert_eq!(one(word, 0, 0, 0).regs.read_q(0), want, "{word:#010x}");
        }
        // FRINT*: (word, input, FPCR, result, FPSR)
        let cases: &[(u32, u16, u32, u16, u32)] = &[
            (0x1ee4_4020, 0x4100, 0, 0x4000, 0),    // frintn 2.5 -> 2.0 (ties to even)
            (0x1ee4_4020, 0x4300, 0, 0x4400, 0),    // frintn 3.5 -> 4.0
            (0x1ee6_4020, 0x4100, 0, 0x4200, 0),    // frinta 2.5 -> 3.0 (ties away)
            (0x1ee4_c020, 0xB800, 0, 0x8000, 0),    // frintp -0.5 -> -0.0
            (0x1ee5_4020, 0xB800, 0, 0xBC00, 0),    // frintm -0.5 -> -1.0
            (0x1ee5_c020, 0x41CD, 0, 0x4000, 0),    // frintz 2.8984375 -> 2.0
            (0x1ee7_4020, 0x4100, 0, 0x4000, IXC),  // frintx 2.5 -> 2.0, inexact
            (0x1ee7_4020, 0x4000, 0, 0x4000, 0),    // frintx 2.0 is exact
            (0x1ee7_c020, 0x4100, RP, 0x4200, 0),   // frinti follows RMode: toward +inf, no inexact
            (0x1ee7_c020, 0x41CD, RZ, 0x4000, 0),   // frinti toward zero
            (0x1ee7_4020, 0xB800, RM, 0xBC00, IXC), // frintx toward -inf: -0.5 -> -1.0, inexact
            (0x1ee4_4020, 0x7C01, 0, 0x7E01, IOC),  // a signalling NaN comes back quieted, invalid
            (0x1ee4_4020, 0x7E05, 0, 0x7E05, 0),    // a quiet NaN keeps its payload
            (0x1ee4_4020, 0x7C01, DN, 0x7E00, IOC), // DN: the default NaN
            (0x1ee4_4020, 0x7C00, 0, 0x7C00, 0),    // +inf
            (0x1ee4_4020, 0xFC00, 0, 0xFC00, 0),    // -inf
            (0x1ee4_4020, 0x7BFF, 0, 0x7BFF, 0),    // the largest finite half is already integral
        ];
        for &(word, h, fpcr, want, flags) in cases {
            let c = one(word, h, 0, fpcr);
            assert_eq!(
                (c.regs.read_q(0), c.regs.fpsr),
                (want as u128, flags),
                "{word:#010x} in={h:#06x} fpcr={fpcr:#x}"
            );
        }
        // FZ16 reads a denormal input as zero: ceil(2^-24) is 1.0 without it, 0.0 with it
        assert_eq!(one(0x1ee4_c020, 0x0001, 0, 0).regs.read_q(0), 0x3C00);
        assert_eq!(one(0x1ee4_c020, 0x0001, 0, FZ16).regs.read_q(0), 0);
        // SCVTF / UCVTF to half: (word, x, FPCR, result, FPSR)
        let cases: &[(u32, u64, u32, u16, u32)] = &[
            (0x1ee2_0020, 0xFFFF_FFFB, 0, 0xC500, 0),         // scvtf h0, w1: -5 -> -5.0
            (0x9ee2_0020, 65519, 0, 0x7BFF, IXC),             // scvtf h0, x1: rounds to the largest finite half
            (0x9ee2_0020, 65520, 0, 0x7C00, OFC | IXC),       // the first value that rounds to infinity
            (0x9ee2_0020, 65520, RZ, 0x7BFF, IXC),            // toward zero it stays at the largest finite half
            (0x1ee3_0020, 0xFFFF_FFFF, 0, 0x7C00, OFC | IXC), // ucvtf h0, w1: 4294967295 overflows
            // toward zero it still overflows before rounding: FPRound raises OFC and returns the largest finite half
            (0x1ee3_0020, 0xFFFF_FFFF, RZ, 0x7BFF, OFC | IXC),
        ];
        for &(word, x, fpcr, want, flags) in cases {
            let c = one(word, 0, x, fpcr);
            assert_eq!(
                (c.regs.read_q(0), c.regs.fpsr),
                (want as u128, flags),
                "{word:#010x} x={x:#x} fpcr={fpcr:#x}"
            );
        }
        // half to integer: (word, input, result, FPSR)
        let cases: &[(u32, u16, u64, u32)] = &[
            (0x1ef8_0020, 0xC500, 0xFFFF_FFFB, 0),   // fcvtzs w0, h1: -5.0
            (0x1ef8_0020, 0x41CD, 2, IXC),           // 2.8984375 -> 2, inexact
            (0x1ef8_0020, 0x7E00, 0, IOC),           // NaN -> 0, invalid
            (0x1ef8_0020, 0x7C00, 0x7FFF_FFFF, IOC), // +inf saturates
            (0x1ef8_0020, 0xFC00, 0x8000_0000, IOC), // -inf saturates
            (0x1ef9_0020, 0xBC00, 0, IOC),           // fcvtzu w0, h1: -1.0 is out of range
            (0x1ef9_0020, 0x7BFF, 65504, 0),         // 65504 is exact
            (0x1ee0_0020, 0x4100, 2, IXC),           // fcvtns: 2.5 -> 2 (ties to even)
            (0x1ee0_0020, 0x4300, 4, IXC),           // fcvtns: 3.5 -> 4
            (0x1ee4_0020, 0x4100, 3, IXC),           // fcvtas: 2.5 -> 3 (ties away)
            (0x1ee8_0020, 0x41CD, 3, IXC),           // fcvtps: 2.8984375 -> 3
            (0x1ef0_0020, 0xB800, 0xFFFF_FFFF, IXC), // fcvtms: -0.5 -> -1
            (0x9ef8_0020, 0x7BFF, 65504, 0),         // fcvtzs x0, h1
        ];
        for &(word, h, want, flags) in cases {
            let c = one(word, h, 0, 0);
            assert_eq!(
                (c.regs.read_x(0), c.regs.fpsr),
                (want, flags),
                "{word:#010x} in={h:#06x}"
            );
        }
        // fixed point: scvtf h0, w1, #8 and fcvtzs w0, h1, #4
        assert_eq!(one(0x1ec2_e020, 0, 384, 0).regs.read_q(0), 0x3E00); // 384 / 256 = 1.5
        assert_eq!(one(0x1ec2_e020, 0, (-384i32) as u32 as u64, 0).regs.read_q(0), 0xBE00);
        let c = one(0x1ed8_f020, 0x3E00, 0, 0); // 1.5 * 16 = 24
        assert_eq!((c.regs.read_x(0), c.regs.fpsr), (24, 0));
        let c = one(0x1ed8_f020, 0x41CD, 0, 0); // 2.8984375 * 16 = 46.375 -> 46, inexact
        assert_eq!((c.regs.read_x(0), c.regs.fpsr), (46, IXC));
        // reserved encodings stay undecoded: FCVTAS with rmode 1
        assert!(format!("{:?}", super::super::decoder::decode(0x1eec_0020)).starts_with("Unimplemented"));
    }

    #[test]
    fn simd_modified_immediate() {
        let words = [
            0x4f00e41f, 0x4f052561, 0x6f008642, 0x6f05e4a3, 0x2f00e424, 0x4f005425, 0x6f0797e6, 0x4f03f607, 0x6f04f488,
            0x4f02c749,
        ];
        let (cpu, _) = run(&words, |c, _| {
            c.regs.write_q(31, u128::MAX);
            c.regs.write_q(4, u128::MAX);
            c.regs.write_q(5, 0x10);
            c.regs.write_q(6, u128::MAX);
        });
        let rep = |v: u64| v as u128 | (v as u128) << 64;
        assert_eq!(cpu.regs.read_q(31), 0); // movi v31.16b, #0
        assert_eq!(cpu.regs.read_q(1), rep(0x0000_AB00_0000_AB00)); // movi v1.4s, #0xab, lsl #8
        assert_eq!(cpu.regs.read_q(2), rep(0xFFED_FFED_FFED_FFED)); // mvni v2.8h, #0x12
        assert_eq!(cpu.regs.read_q(3), rep(0xFF00_FF00_00FF_00FF)); // movi v3.2d
        assert_eq!(cpu.regs.read_q(4), 0xFF); // movi d4, #0xff clears the upper half
        assert_eq!(cpu.regs.read_q(5), rep(0x0001_0000_0001_0000) | 0x10); // orr v5.4s, #1, lsl #16
        assert_eq!(cpu.regs.read_q(6), rep(0xFF00_FF00_FF00_FF00)); // bic v6.8h, #0xff
        assert_eq!(cpu.regs.read_q(7), rep(0x3F80_0000_3F80_0000)); // fmov v7.4s, #1.0
        assert_eq!(cpu.regs.read_q(8), rep((-2.5f64).to_bits())); // fmov v8.2d, #-2.5
        assert_eq!(cpu.regs.read_q(9), rep(0x0000_5AFF_0000_5AFF)); // movi v9.4s, #0x5a, msl #8

        // fmov s31, #1.0 / fmov d0, #-2.5 (scalar): low bits only, rest zeroed.
        let (cpu, _) = run(&[0x1e2e101f, 0x1e709000], |c, _| {
            c.regs.write_q(31, u128::MAX);
            c.regs.write_q(0, u128::MAX);
        });
        assert_eq!(cpu.regs.read_q(31), 1.0f32.to_bits() as u128);
        assert_eq!(cpu.regs.read_q(0), (-2.5f64).to_bits() as u128);
    }

    #[test]
    fn simd_vector_ops() {
        // dup v0.16b, w1; cmeq v0.16b, v1.16b, #0; mov x1, v0.d[0]
        let (cpu, _) = run(&[0x4e010c20, 0x4e209820, 0x4e083c01], |c, _| {
            c.regs.write_x(1, 0x1AB);
            c.regs.write_q(1, 0xFF00);
        });
        assert_eq!(cpu.regs.read_x(1), 0xFFFF_FFFF_FFFF_00FF);
        // shrn v0.8b, v0.8h, #4 on 0x0AB0 halfwords
        let (cpu, _) = run(&[0x0f0c8400], |c, _| {
            c.regs.write_q(0, super::simd::dup(0x0AB0, 16, true))
        });
        assert_eq!(cpu.regs.read_q(0), 0xABAB_ABAB_ABAB_ABAB);
        // umov w2, v1.b[5]
        let (cpu, _) = run(&[0x0e0b3c22], |c, _| c.regs.write_q(1, 0x7700_0000_0000));
        assert_eq!(cpu.regs.read_x(2), 0x77);
        // mov v3.16b, v4.16b
        let (cpu, _) = run(&[0x4ea41c83], |c, _| c.regs.write_q(4, u128::MAX - 5));
        assert_eq!(cpu.regs.read_q(3), u128::MAX - 5);
        // add v0.4s, v1.4s, v2.4s wraps per lane
        let (cpu, _) = run(&[0x4ea28420], |c, _| {
            c.regs.write_q(1, super::simd::dup(0xFFFF_FFFF, 32, true));
            c.regs.write_q(2, super::simd::dup(2, 32, true));
        });
        assert_eq!(cpu.regs.read_q(0), super::simd::dup(1, 32, true));
    }
}

#[cfg(test)]
mod intvec_tests {
    //! Integer vector narrowing/shift forms and BRK. Encodings from the devkitA64 assembler; expected values
    //! computed by hand from the architecture pseudocode.
    use super::*;
    use crate::mmu::Permission;

    const CODE: u64 = 0x1000;

    fn lanes(esize: u32, vals: &[u64]) -> u128 {
        let mut v = 0u128;
        for (i, x) in vals.iter().enumerate() {
            simd::set_lane(&mut v, esize, i, *x);
        }
        v
    }

    /// Runs one word with v0 = `d` and v1 = `n`; returns v0.
    fn one(word: u32, d: u128, n: u128) -> u128 {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(CODE, word).unwrap();
        cpu.regs.pc = CODE;
        cpu.regs.write_q(0, d);
        cpu.regs.write_q(1, n);
        assert!(matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)), "{word:#x}");
        cpu.regs.read_q(0)
    }

    #[test]
    fn saturating_narrow() {
        let n16 = lanes(16, &[0x0100, 0xFFFF, 5, 0x8000, 0x7FFF, 0xFF, 0, 1]);
        // sqxtun v0.8b, v1.8h: negatives to 0, above 255 to 255
        assert_eq!(one(0x2e212820, u128::MAX, n16), 0x0100_ffff_0005_00ff);
        // sqxtun2 v0.16b, v1.8h keeps the low half of v0
        assert_eq!(
            one(0x6e212820, 0x1111_2222_3333_4444, n16),
            0x0100_ffff_0005_00ffu128 << 64 | 0x1111_2222_3333_4444
        );
        // sqxtn v0.4h, v1.4s
        let n32 = lanes(32, &[0x8000_0000, 0x7FFF_FFFF, 0xFFFF_FFFE, 0x0001_0000]);
        assert_eq!(one(0x0e614820, u128::MAX, n32), 0x7FFF_FFFE_7FFF_8000);
        // uqxtn v0.8b, v1.8h: unsigned source, so 0xFFFF saturates to 0xFF
        let n16 = lanes(16, &[0x100, 0xFFFF, 5, 0, 0xFE, 0xFF, 1, 2]);
        assert_eq!(one(0x2e214820, u128::MAX, n16), 0x0201_fffe_0005_ffff);
        // sqxtn b0, h1: scalar, upper bits zero
        assert_eq!(one(0x5e214820, u128::MAX, 0x0100), 0x7F);
    }

    #[test]
    fn narrowing_shifts() {
        // rshrn v0.8b, v1.8h, #4: (0xAB8 + 8) >> 4 = 0xAC; (0xFFFF + 8) >> 4 = 0x1000 -> low byte 0
        let n = lanes(16, &[0xFFFF, 0xAB8, 0xAB8, 0xAB8, 0xAB8, 0xAB8, 0xAB8, 0xAB8]);
        assert_eq!(one(0x0f0c8c20, 0, n), 0xACAC_ACAC_ACAC_AC00);
        // rshrn2 v0.8h, v1.4s, #3 keeps the low half: (0x1_0004 + 4) >> 3 = 0x2001
        let n = lanes(32, &[0x1_0004, 0, 0xF, 0xC]);
        assert_eq!(one(0x4f1d8c20, 0xAA, n), lanes(16, &[0x2001, 0, 2, 2]) << 64 | 0xAA);
        // sqshrn v0.4h, v1.4s, #5
        let n = lanes(32, &[0x7FFF_FFFF, 0xFFFF_FFFF, 0x8000_0000, 0x640]);
        assert_eq!(one(0x0f1b9420, 0, n), 0x0032_8000_FFFF_7FFF);
        // uqrshrn v0.8b, v1.8h, #3: (0xFFFF + 4) >> 3 saturates; (0x14 + 4) >> 3 = 3
        let n = lanes(16, &[0xFFFF, 0x14, 0, 0, 0, 0, 0, 0]);
        assert_eq!(one(0x2f0d9c20, 0, n), 0x0000_0000_0000_03ff);
        // sqshrun v0.2s, v1.2d, #7: -5000 >> 7 < 0 -> 0; huge -> 0xFFFFFFFF
        let n = lanes(64, &[(-5000i64) as u64, i64::MAX as u64]);
        assert_eq!(one(0x2f398420, 0, n), 0xFFFF_FFFF_0000_0000);
    }

    #[test]
    fn accumulate_round_insert() {
        let dup = |e, v| simd::dup(v, e, true);
        // usra v0.4s, v1.4s, #3: 10 + (0x80000000 >> 3)
        assert_eq!(one(0x6f3d1420, dup(32, 10), dup(32, 0x8000_0000)), dup(32, 0x1000_000A));
        // ssra v0.8h, v1.8h, #2: 1 + (-32768 >> 2) = 0xE001
        assert_eq!(one(0x4f1e1420, dup(16, 1), dup(16, 0x8000)), dup(16, 0xE001));
        // srshr v0.4s, v1.4s, #4: -24 -> (-24 + 8) >> 4 = -1; 24 -> 2; 7 -> 0; -8 -> 0
        let n = lanes(32, &[(-24i32) as u32 as u64, 24, 7, (-8i32) as u32 as u64]);
        assert_eq!(one(0x4f3c2420, 0, n), lanes(32, &[0xFFFF_FFFF, 2, 0, 0]));
        // urshr v0.4s, v1.4s, #1: 0xFFFFFFFF -> 0x80000000 (no 32-bit overflow); 1 -> 1; 3 -> 2
        let n = lanes(32, &[0xFFFF_FFFF, 1, 0, 3]);
        assert_eq!(one(0x6f3f2420, 0, n), lanes(32, &[0x8000_0000, 1, 0, 2]));
        // srsra v0.8h, v1.8h, #3: 5 + ((-9 + 4) >> 3) = 5 + -1 = 4
        assert_eq!(one(0x4f1d3420, dup(16, 5), dup(16, (-9i16) as u16 as u64)), dup(16, 4));
        // ursra v0.2d, v1.2d, #5: 1 + ((0xFFFF_FFFF_FFFF_FFFF + 16) >> 5) = 1 + 0x0800_0000_0000_0000
        assert_eq!(
            one(0x6f7b3420, dup(64, 1), dup(64, u64::MAX)),
            dup(64, 0x0800_0000_0000_0001)
        );
        // usra d0, d1, #7: scalar, 5 + (1 << 63 >> 7), upper half zeroed
        assert_eq!(one(0x7f791420, 5, 1u128 << 63 | 1u128 << 100), 0x0100_0000_0000_0005);
        // sri v0.4s, v1.4s, #8: top byte of d kept, n >> 8 below
        assert_eq!(
            one(0x6f384420, dup(32, 0xAABB_CCDD), dup(32, 0x1122_3344)),
            dup(32, 0xAA11_2233)
        );
        // sli v0.4s, v1.4s, #8: low byte of d kept, n << 8 above
        assert_eq!(
            one(0x6f285420, dup(32, 0xAABB_CCDD), dup(32, 0x1122_3344)),
            dup(32, 0x2233_44DD)
        );
    }

    #[test]
    fn saturating_shift_left() {
        let n = lanes(32, &[0x1000_0000, 0xF000_0000, 0xE000_0000, 5]);
        // sqshl v0.4s, v1.4s, #3: 2^31 overflows, -2^31 fits exactly, below saturates to INT_MIN
        assert_eq!(
            one(0x4f237420, 0, n),
            lanes(32, &[0x7FFF_FFFF, 0x8000_0000, 0x8000_0000, 40])
        );
        // uqshl v0.16b, v1.16b, #2: bytes 40 3f 01 80 -> ff fc 04 ff
        assert_eq!(
            one(0x6f0a7420, 0, simd::dup(0x8001_3F40, 32, true)),
            simd::dup(0xFF04_FCFF, 32, true)
        );
        // sqshlu v0.8h, v1.8h, #4: signed source, unsigned result
        let n = lanes(16, &[0xFFFF, 0x07FF, 0x0800, 0x1000, 0, 0, 0, 0]);
        assert_eq!(
            one(0x6f146420, 0, n),
            lanes(16, &[0, 0x7FF0, 0x8000, 0xFFFF, 0, 0, 0, 0])
        );
    }

    #[test]
    fn pairwise_long() {
        // uaddlp v0.1d, v1.2s (0x2ea02820): 0xFFFFFFFF + 0xFFFFFFFF = 0x1_FFFF_FFFE
        assert_eq!(
            one(0x2ea02820, u128::MAX, lanes(32, &[0xFFFF_FFFF, 0xFFFF_FFFF])),
            0x1_FFFF_FFFE
        );
        // saddlp v0.8h, v1.16b (0x4e202820): -1 + -1 = -2 ; 127 + 127 = 254
        let n = lanes(8, &[0xFF, 0xFF, 127, 127, 0x80, 0x80, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(one(0x4e202820, 0, n), lanes(16, &[0xFFFE, 254, 0xFF00, 3, 0, 0, 0, 0]));
        // uadalp v0.4s, v1.8h (0x6e606820): 10 + (0xFFFF + 1)
        let n = lanes(16, &[0xFFFF, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            one(0x6e606820, lanes(32, &[10, 20, 30, 40]), n),
            lanes(32, &[10 + 0x10000, 20, 30, 40])
        );
    }

    #[test]
    fn addp_scalar_d() {
        // addp d0, v1.2d (0x5ef1b820): 1 + 2^64-1 wraps to 0; upper half zeroed
        assert_eq!(one(0x5ef1b820, u128::MAX, 1u128 | (u64::MAX as u128) << 64), 0);
        assert_eq!(one(0x5ef1b820, u128::MAX, 7u128 | 9u128 << 64), 16);
    }

    #[test]
    fn saturate_helper_reports_saturation() {
        assert_eq!(simd::saturate(300, 8, false), (255, true));
        assert_eq!(simd::saturate(-1, 8, false), (0, true));
        assert_eq!(simd::saturate(-129, 8, true), (0x80, true));
        assert_eq!(simd::saturate(127, 8, true), (127, false));
    }

    #[test]
    fn brk_stops_the_guest() {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(CODE, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(CODE, 0xd4207d00).unwrap(); // brk #0x3e8
        cpu.regs.pc = CODE;
        let err = cpu.step(&mut mmu).unwrap_err();
        assert!(matches!(err, CpuError::Breakpoint { imm: 0x3e8, pc: CODE }), "{err:?}");
        assert_eq!(err.to_string(), "BRK #0x3e8 breakpoint hit at PC: 0x0000000000001000");
        assert_eq!(cpu.regs.pc, CODE);
    }
}

impl Cpu {
    fn fp_env(&self, double: bool) -> (FpFmt, FpEnv) {
        (
            if double { softfp::F64 } else { softfp::F32 },
            FpEnv::from_fpcr(self.regs.fpcr),
        )
    }
    fn fp_bits(&self, r: u8, double: bool) -> u64 {
        let v = self.regs.read_q(r);
        if double { v as u64 } else { v as u32 as u64 }
    }
    /// Scalar result write: the upper bits of the register are zeroed.
    fn set_fp_bits(&mut self, r: u8, double: bool, bits: u64) {
        let _ = double;
        self.regs.write_q(r, bits as u128);
    }
    /// A compare operand widened to f64; with FPCR.FZ a denormal reads as zero.
    fn fp_cmp_operand(&self, r: u8, double: bool) -> f64 {
        let (f, env) = self.fp_env(double);
        let b = softfp::flush_input(f, env, self.fp_bits(r, double));
        if double {
            f64::from_bits(b)
        } else {
            f32::from_bits(b as u32) as f64
        }
    }
}

/// NaN handling shared by scalar `FMAXNM`/`FMINNM`: a quiet NaN against a number returns the number;
/// any other NaN combination (a signalling NaN involved, or two NaNs) propagates like `FADD`
/// (signalling first, quieted), which is what Arm hardware returns.
trait FpNum: Copy + std::ops::Add<Output = Self> + std::ops::Neg<Output = Self> {
    fn is_qnan(self) -> bool;
    fn is_any_nan(self) -> bool;
    /// `self` with its quiet bit set.
    fn quieted(self) -> Self;
    /// Arm `FPDefaultNaN()` when `self` is a NaN made by an invalid operation (no NaN input): always the positive
    /// quiet NaN. x86 hosts return the negative one, so the result must not depend on the host CPU.
    fn default_nan_if_nan(self) -> Self;
    /// Arm `FPProcessNaNs`: the first signalling NaN (quieted), else the first quiet NaN, else `None`.
    /// Spelled out because `a + b` / `a * b` may be commuted by the compiler, picking the other NaN.
    fn process_nans(ops: &[Self]) -> Option<Self> {
        if let Some(x) = ops.iter().find(|x| x.is_any_nan() && !x.is_qnan()) {
            return Some(x.quieted());
        }
        ops.iter().find(|x| x.is_any_nan()).copied()
    }
    fn nm_nan(n: Self, m: Self) -> Option<Self> {
        if n.is_any_nan() || m.is_any_nan() {
            Some(if n.is_qnan() && !m.is_any_nan() {
                m
            } else if m.is_qnan() && !n.is_any_nan() {
                n
            } else {
                Self::process_nans(&[n, m]).unwrap_or(n + m)
            })
        } else {
            None
        }
    }
}
impl FpNum for f32 {
    fn quieted(self) -> Self {
        f32::from_bits(self.to_bits() | 1 << 22)
    }
    fn default_nan_if_nan(self) -> Self {
        if self.is_nan() {
            f32::from_bits(0x7fc0_0000)
        } else {
            self
        }
    }
    fn is_qnan(self) -> bool {
        self.is_nan() && self.to_bits() & (1 << 22) != 0
    }
    fn is_any_nan(self) -> bool {
        self.is_nan()
    }
}
impl FpNum for f64 {
    fn quieted(self) -> Self {
        f64::from_bits(self.to_bits() | 1 << 51)
    }
    fn default_nan_if_nan(self) -> Self {
        if self.is_nan() {
            f64::from_bits(0x7ff8_0000_0000_0000)
        } else {
            self
        }
    }
    fn is_qnan(self) -> bool {
        self.is_nan() && self.to_bits() & (1 << 51) != 0
    }
    fn is_any_nan(self) -> bool {
        self.is_nan()
    }
}

#[cfg(test)]
mod fuzz_scalar_nan {
    use super::*;
    use crate::mmu::Permission;

    fn run1(word: u32, set: &[(usize, u128)]) -> Cpu {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(0x1000, word).unwrap();
        cpu.regs.pc = 0x1000;
        for &(r, v) in set {
            cpu.regs.v[r] = v;
        }
        assert!(matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)));
        cpu
    }

    /// Found by the instruction fuzzer; the expected values are what Apple Silicon returned for these
    /// exact inputs: the first operand's NaN propagates (signalling first, quieted), then FNMUL negates.
    #[test]
    fn fnmul_propagates_first_nan_then_negates() {
        // fnmul s28, s1, s19: both quiet, n first
        let c = run1(0x1e33_883c, &[(1, 0xffff_ffff), (19, 0xffc0_0000)]);
        assert_eq!(c.regs.v[28], 0x7fff_ffff);
        // fnmul s22, s5, s12
        let c = run1(0x1e2c_88b6, &[(5, 0x7fff_ffff), (12, 0xffff_ffff)]);
        assert_eq!(c.regs.v[22], 0xffff_ffff);
        // fnmul d10, d22, d28: both signalling, n first; quieted then negated
        let c = run1(0x1e7c_8aca, &[(22, 0xfff4_0000_0000_0000), (28, 0x7ff0_0000_0000_0001)]);
        assert_eq!(c.regs.v[10], 0x7ffc_0000_0000_0000);
    }

    #[test]
    fn scalar_fadd_fmul_nan_order_and_fmadd_addend_first() {
        // fadd s0, s1, s2 and fmul s0, s1, s2: n's NaN wins when both are quiet
        for w in [0x1e22_2820u32, 0x1e22_0820] {
            let c = run1(w, &[(1, 0x7fc0_0001), (2, 0x7fc0_0002)]);
            assert_eq!(c.regs.v[0], 0x7fc0_0001);
        }
        // a signalling NaN in m beats a quiet NaN in n
        let c = run1(0x1e22_2820, &[(1, 0x7fc0_0001), (2, 0x7f80_0002)]);
        assert_eq!(c.regs.v[0], 0x7fc0_0002);
        // fmadd s0, s1, s2, s3: the addend's NaN first
        let c = run1(0x1f02_0c20, &[(1, 0x7fc0_0001), (2, 0x7fc0_0002), (3, 0x7fc0_0003)]);
        assert_eq!(c.regs.v[0], 0x7fc0_0003);
        // a quiet-NaN addend with 0 * inf is the default NaN
        let c = run1(0x1f02_0c20, &[(1, 0), (2, 0x7f80_0000), (3, 0x7fc0_0003)]);
        assert_eq!(c.regs.v[0], 0x7fc0_0000);
    }

    fn run_fpcr(word: u32, fpcr: u32, set: &[(usize, u128)]) -> Cpu {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(0x1000, word).unwrap();
        cpu.regs.pc = 0x1000;
        cpu.regs.fpcr = fpcr;
        for &(r, v) in set {
            cpu.regs.v[r] = v;
        }
        assert!(matches!(cpu.step(&mut mmu), Ok(StepResult::Continue)));
        cpu
    }

    /// The three repros of #363, each taken from a corpus mismatch against an AArch64 reference.
    #[test]
    fn fpcr_fz_dn_and_rounding_mode_apply_to_arithmetic() {
        // FMUL S3,S0,S1 with FZ: 1.0 * denormal reads the denormal as zero
        assert_eq!(
            run_fpcr(0x1e21_0803, 0x100_0000, &[(0, 0x3f80_0000), (1, 1)]).regs.v[3],
            0
        );
        assert_eq!(run_fpcr(0x1e21_0803, 0, &[(0, 0x3f80_0000), (1, 1)]).regs.v[3], 1);
        // FADD S3,S0,S1 with DN: a quiet NaN with payload becomes the default NaN
        assert_eq!(
            run_fpcr(0x1e21_2803, 0x200_0000, &[(0, 0), (1, 0xffc0_0001)]).regs.v[3],
            0x7fc0_0000
        );
        assert_eq!(
            run_fpcr(0x1e21_2803, 0, &[(0, 0), (1, 0xffc0_0001)]).regs.v[3],
            0xffc0_0001
        );
        // FADD S3,S0,S1 with RMode: 1.0 + 2^-149 rounds up for RP, stays for RN/RM/RZ
        for (rmode, want) in [
            (0u32, 0x3f80_0000u128),
            (1, 0x3f80_0001),
            (2, 0x3f80_0000),
            (3, 0x3f80_0000),
        ] {
            assert_eq!(
                run_fpcr(0x1e21_2803, rmode << 22, &[(0, 0x3f80_0000), (1, 1)]).regs.v[3],
                want,
                "rmode {rmode}"
            );
        }
        // FMADD D3,D0,D1,D2 (fused) under RM: 1 + 2^-60 * 2^-60 rounds down to 1.0; RP gives the next double up
        let (a, b) = (0x3c30_0000_0000_0000u128, 0x3c30_0000_0000_0000u128); // 2^-60
        assert_eq!(
            run_fpcr(0x1f41_0803, 2 << 22, &[(0, a), (1, b), (2, 0x3ff0_0000_0000_0000)])
                .regs
                .v[3],
            0x3ff0_0000_0000_0000
        );
        assert_eq!(
            run_fpcr(0x1f41_0803, 1 << 22, &[(0, a), (1, b), (2, 0x3ff0_0000_0000_0000)])
                .regs
                .v[3],
            0x3ff0_0000_0000_0001
        );
        // scalar FADDP S0, V1.2S under RP: 1.0 + 2^-149 rounds up
        assert_eq!(
            run_fpcr(0x7e30_d820, 1 << 22, &[(1, 0x3f80_0000 | 1u128 << 32)]).regs.v[0],
            0x3f80_0001
        );
        assert_eq!(
            run_fpcr(0x7e30_d820, 0, &[(1, 0x3f80_0000 | 1u128 << 32)]).regs.v[0],
            0x3f80_0000
        );
        // vector FADD V.4S under FZ+DN: lane 0 denormal + denormal flushes to +0
        let c = run_fpcr(0x4e22_d420, 0x300_0000, &[(1, 0x0000_0001), (2, 0x0000_0002)]);
        assert_eq!(c.regs.v[0] as u32, 0);
    }

    /// Found by the FP edge-case corpus (docs/verify/fp-edge): results that must not depend on the host CPU.
    /// The expected values follow the Arm pseudocode (FPDefaultNaN, FPProcessNaNs, FPRoundInt, FPSqrt) and agree
    /// with what an AArch64 reference returned for these inputs; x86 hosts used to give the negative default NaN.
    #[test]
    fn invalid_operations_return_positive_default_nan_and_unary_ops_quiet_snan() {
        let (inf, ninf) = (0x7f80_0000u128, 0xff80_0000u128);
        // fadd s0,s1,s2: inf + -inf; fdiv s0,s1,s2: 0 / 0
        assert_eq!(run1(0x1e22_2820, &[(1, inf), (2, ninf)]).regs.v[0], 0x7fc0_0000);
        assert_eq!(run1(0x1e22_1820, &[(1, 0), (2, 0)]).regs.v[0], 0x7fc0_0000);
        // fnmul s0,s1,s2: 0 * inf is the default NaN, then negated
        assert_eq!(run1(0x1e22_8820, &[(1, 0), (2, inf)]).regs.v[0], 0xffc0_0000);
        // fmadd s0,s1,s2,s3: 0 * inf + 1.0
        assert_eq!(
            run1(0x1f02_0c20, &[(1, 0), (2, inf), (3, 0x3f80_0000)]).regs.v[0],
            0x7fc0_0000
        );
        // fsqrt s0,s1: sqrt(-1) is the default NaN, a signalling NaN comes back quieted
        assert_eq!(run1(0x1e21_c020, &[(1, 0xbf80_0000)]).regs.v[0], 0x7fc0_0000);
        assert_eq!(run1(0x1e21_c020, &[(1, 0x7f80_0001)]).regs.v[0], 0x7fc0_0001);
        // frintn s0,s1 / frintn d0,d1 on a signalling NaN
        assert_eq!(run1(0x1e24_4020, &[(1, 0x7f80_0001)]).regs.v[0], 0x7fc0_0001);
        assert_eq!(
            run1(0x1e64_4020, &[(1, 0x7ff0_0000_0000_0001)]).regs.v[0],
            0x7ff8_0000_0000_0001
        );
        // fadd v0.4s,v1.4s,v2.4s: lane 0 quiet NaN + signalling NaN returns the signalling one quieted;
        // lane 1 is inf + -inf (default NaN); fdiv v0.2d: lane 0 is 0 / 0
        let c = run1(
            0x4e22_d420,
            &[(1, 0x7fc0_0000 | inf << 32), (2, 0x7f80_0001 | ninf << 32)],
        );
        assert_eq!(c.regs.v[0] & 0xffff_ffff_ffff_ffff, 0x7fc0_0000_7fc0_0001);
        let c = run1(0x6e62_fc20, &[(1, 0), (2, 0)]);
        assert_eq!(c.regs.v[0], 0x7ff8_0000_0000_0000_7ff8_0000_0000_0000);
    }

    #[test]
    fn scalar_fp16_arithmetic_unary_sqrt_and_fcvt() {
        let fz16 = 1 << 19;
        let fz = 1 << 24;
        // 1.5 (0x3e00) + 2.0 (0x4000) = 3.5 (0x4300); - 2.0 = -0.5 (0xb800); * 2.0 = 3.0 (0x4200)
        assert_eq!(run1(0x1ee2_2820, &[(1, 0x3e00), (2, 0x4000)]).regs.v[0], 0x4300);
        assert_eq!(run1(0x1ee2_3820, &[(1, 0x3e00), (2, 0x4000)]).regs.v[0], 0xb800);
        assert_eq!(run1(0x1ee2_0820, &[(1, 0x3e00), (2, 0x4000)]).regs.v[0], 0x4200);
        // 3.0 (0x4200) / 2.0 (0x4000) = 1.5 (0x3e00); fnmul(1.5, 2.0) = -3.0 (0xc200)
        assert_eq!(run1(0x1ee2_1820, &[(1, 0x4200), (2, 0x4000)]).regs.v[0], 0x3e00);
        assert_eq!(run1(0x1ee2_8820, &[(1, 0x3e00), (2, 0x4000)]).regs.v[0], 0xc200);
        // fnmul h0, h1, h2 on qNaN flips the sign bit even without touching payload
        assert_eq!(run1(0x1ee2_8820, &[(1, 0x7e01), (2, 0x3c00)]).regs.v[0], 0xfe01);
        // FADD H honours FZ16 (flushes denormal without IDC), ignores FZ
        let c = run_fpcr(0x1ee2_2820, fz16, &[(1, 0x0001), (2, 0x0000)]);
        assert_eq!((c.regs.v[0], c.regs.fpsr), (0, 0));
        let c = run_fpcr(0x1ee2_2820, fz, &[(1, 0x0001), (2, 0x0000)]);
        assert_eq!((c.regs.v[0], c.regs.fpsr), (0x0001, 0));
        // FMOV / FABS / FNEG H zero upper 112 bits and leave sNaN unquieted without IOC
        let dirty_snan = (0xdead_beefu128 << 64) | 0xfd01;
        let c = run1(0x1ee0_4020, &[(1, dirty_snan)]);
        assert_eq!((c.regs.v[0], c.regs.fpsr), (0xfd01, 0));
        let c = run1(0x1ee0_c020, &[(1, dirty_snan)]);
        assert_eq!((c.regs.v[0], c.regs.fpsr), (0x7d01, 0));
        let c = run1(0x1ee1_4020, &[(1, dirty_snan)]);
        assert_eq!((c.regs.v[0], c.regs.fpsr), (0x7d01, 0));
        // FSQRT H: sqrt(4.0 = 0x4400) = 2.0 (0x4000)
        assert_eq!(run1(0x1ee1_c020, &[(1, 0x4400)]).regs.v[0], 0x4000);
        // FCVT S<-H (0x1ee2_4020), D<-H (0x1ee2_c020), H<-S (0x1e23_c020), H<-D (0x1e63_c020)
        assert_eq!(run1(0x1ee2_4020, &[(1, 0x3e00)]).regs.v[0], 0x3fc0_0000);
        assert_eq!(run1(0x1ee2_c020, &[(1, 0x3e00)]).regs.v[0], 0x3ff8_0000_0000_0000);
        assert_eq!(run1(0x1e23_c020, &[(1, 0x3fc0_0000)]).regs.v[0], 0x3e00);
        assert_eq!(run1(0x1e63_c020, &[(1, 0x3ff8_0000_0000_0000)]).regs.v[0], 0x3e00);
    }

    #[test]
    fn test_scalar_fp16_edge_forms() {
        assert_eq!(run1(0x5ef9d820, &[(1, 0x3c00)]).regs.v[0], 0x3bfc); // frecpe h0, h1
        assert_eq!(run1(0x7ef9d820, &[(1, 0x3c00)]).regs.v[0], 0x3bfc); // frsqrte h0, h1
        assert_eq!(run1(0x5e423c20, &[(1, 0x3c00), (2, 0x4000)]).regs.v[0], 0); // frecps h0, h1, h2
        assert_eq!(run1(0x5ec23c20, &[(1, 0x3c00), (2, 0x3c00)]).regs.v[0], 0x3c00); // frsqrts h0, h1, h2
        assert_eq!(run1(0x7ec21420, &[(1, 0x3c00), (2, 0x4000)]).regs.v[0], 0x3c00); // fabd h0, h1, h2
        assert_eq!(run1(0x5ef8d820, &[(1, 0x0000)]).regs.v[0], 0xffff); // fcmeq h0, h1, #0.0
        // M3: frecpe of a tiny negative under RP overflows to -max, not -inf
        let mut c = Cpu::new();
        c.regs.fpcr = 1 << 22;
        c.regs.v[1] = 0x8001;
        let mut mmu = Memory::new();
        mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(0x1000, 0x5ef9d820).unwrap();
        c.regs.pc = 0x1000;
        c.step(&mut mmu).unwrap();
        assert_eq!((c.regs.v[0], c.regs.fpsr & 0x9f), (0xfbff, 0x14));
    }

    /// FEAT_LSE atomics were decoded as plain loads/stores; expected values are from Apple M3 (op.c: swp/ldadd/cas on bytes).
    #[test]
    fn lse_byte_atomics_match_m3() {
        let run = |word: u32, mem: u8, x2: u64, x4: u64| {
            let mut mmu = Memory::new();
            let mut cpu = Cpu::new();
            mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(0x1000, word).unwrap();
            mmu.write_u8(0x1800, mem).unwrap();
            cpu.regs.pc = 0x1000;
            (cpu.regs.x[0], cpu.regs.x[2], cpu.regs.x[4]) = (0x1800, x2, x4);
            cpu.step(&mut mmu).unwrap();
            (mmu.read_u8(0x1800).unwrap(), cpu.regs.x[2], cpu.regs.x[4])
        };
        assert_eq!(run(0x3822_0004, 1, 0xff, 0), (0, 0xff, 1)); // ldaddb w2, w4, [x0]
        assert_eq!(run(0x3822_8004, 1, 2, 0), (2, 2, 1)); // swpb w2, w4, [x0]
        assert_eq!(run(0x08e2_fc04, 5, 5, 9), (9, 5, 9)); // casalb hit
        assert_eq!(run(0x08e2_fc04, 5, 7, 9), (5, 5, 9)); // casalb miss: w2 gets the old value
        assert_eq!(run(0x38bf_c004, 0x81, 2, 7), (0x81, 2, 0x81)); // ldaprb w4, [x0] (FEAT_LRCPC): zero-extended load
    }

    /// A real chip (Apple M3, 100,000 random LSE words per seed, two seeds) runs a misaligned atomic that stays inside one
    /// 16-byte block and takes an alignment fault when it crosses one; the interpreter used to run both.
    #[test]
    fn lse_atomics_fault_when_they_cross_a_16_byte_block() {
        let run = |word: u32, addr: u64| {
            let mut mmu = Memory::new();
            let mut cpu = Cpu::new();
            mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(0x1000, word).unwrap();
            cpu.regs.pc = 0x1000;
            (cpu.regs.x[0], cpu.regs.x[2], cpu.regs.x[4]) = (addr, 1, 2);
            cpu.step(&mut mmu).map(|_| ()).map_err(|e| e.to_string())
        };
        // ldadd w2, w4, [x0]; swp w2, w4, [x0]; cas w2, w4, [x0]; casp x2, x3, x4, x5, [x0]
        for (word, name) in [
            (0xb822_0004u32, "ldadd"),
            (0xb822_8004, "swp"),
            (0x88a2_7c04, "cas"),
            (0x4822_7c04, "casp"),
        ] {
            assert!(run(word, 0x1800).is_ok(), "{name} aligned");
            assert!(run(word, 0x180e).is_err(), "{name} word at offset 14 crosses the block");
        }
        assert!(
            run(0xb822_0004, 0x1801).is_ok(),
            "ldadd misaligned but inside one block runs, like the M3"
        );
        assert!(
            run(0xb822_0004, 0x180d).is_err(),
            "ldadd at offset 13 crosses the block"
        );
        assert!(
            run(0x4822_7c04, 0x1808).is_err(),
            "casp x (16 bytes) at offset 8 crosses the block"
        );
        assert!(run(0x4822_7c04, 0x1810).is_ok(), "casp x (16 bytes) aligned to 16");
    }

    /// Same rule for `LDAPR`, `LDAPUR`, `STLUR`, `LDAR` and `STLR`: on the Apple M3 (native and Linux in Docker) a
    /// misaligned access inside one 16-byte block runs and one that crosses a block faults (15 forms x 16 offsets).
    /// The interpreter used to fault on every misaligned one.
    #[test]
    fn acquire_release_accesses_fault_only_when_they_cross_a_16_byte_block() {
        let run = |word: u32, addr: u64| {
            let mut mmu = Memory::new();
            let mut cpu = Cpu::new();
            mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(0x1000, word).unwrap();
            cpu.regs.pc = 0x1000;
            (cpu.regs.x[0], cpu.regs.x[4]) = (addr, 2);
            cpu.step(&mut mmu).map(|_| ()).map_err(|e| e.to_string())
        };
        // ldapr w4,[x0]; ldapur w4,[x0]; stlur w4,[x0]; ldar w4,[x0]; stlr w4,[x0]
        for (word, name) in [
            (0xb8bf_c004u32, "ldapr"),
            (0x9940_0004, "ldapur"),
            (0x9900_0004, "stlur"),
            (0x88df_fc04, "ldar"),
            (0x889f_fc04, "stlr"),
        ] {
            assert!(run(word, 0x1800).is_ok(), "{name} aligned");
            assert!(
                run(word, 0x1801).is_ok(),
                "{name} word at offset 1 stays inside the block"
            );
            assert!(
                run(word, 0x180c).is_ok(),
                "{name} word at offset 12 ends at the block edge"
            );
            assert!(run(word, 0x180d).is_err(), "{name} word at offset 13 crosses the block");
            assert!(run(word, 0x180f).is_err(), "{name} word at offset 15 crosses the block");
        }
        // ldarh w4,[x0] at offset 15 crosses; ldapr x4,[x0] at offset 8 is aligned, at offset 9 crosses
        assert!(run(0x48df_fc04, 0x180e).is_ok(), "ldarh at offset 14");
        assert!(run(0x48df_fc04, 0x180f).is_err(), "ldarh at offset 15 crosses");
        assert!(run(0xf8bf_c004, 0x1808).is_ok(), "ldapr x aligned at offset 8");
        assert!(run(0xf8bf_c004, 0x1809).is_err(), "ldapr x at offset 9 crosses");
    }

    /// Load- and store-exclusives follow the same 16-byte block rule on the Apple M3, native and Linux in Docker
    /// (`docs/verify/sigill-sigbus/exclusive_probe.c`, 20 forms x 16 offsets).
    #[test]
    fn exclusive_accesses_fault_only_when_they_cross_a_16_byte_block() {
        let forms: [(u32, u64, &str); 20] = [
            (0x485f_7c04, 2, "ldxrh"),
            (0x885f_7c04, 4, "ldxr w"),
            (0xc85f_7c04, 8, "ldxr x"),
            (0x485f_fc04, 2, "ldaxrh"),
            (0x885f_fc04, 4, "ldaxr w"),
            (0xc85f_fc04, 8, "ldaxr x"),
            (0x887f_1404, 8, "ldxp w"),
            (0xc87f_1404, 16, "ldxp x"),
            (0x887f_9404, 8, "ldaxp w"),
            (0xc87f_9404, 16, "ldaxp x"),
            (0x4801_7c04, 2, "stxrh"),
            (0x8801_7c04, 4, "stxr w"),
            (0xc801_7c04, 8, "stxr x"),
            (0x4801_fc04, 2, "stlxrh"),
            (0x8801_fc04, 4, "stlxr w"),
            (0xc801_fc04, 8, "stlxr x"),
            (0x8821_1404, 8, "stxp w"),
            (0xc821_1404, 16, "stxp x"),
            (0x8821_9404, 8, "stlxp w"),
            (0xc821_9404, 16, "stlxp x"),
        ];
        for (word, bytes, name) in forms {
            for off in 0..16u64 {
                let mut mmu = Memory::new();
                let mut cpu = Cpu::new();
                mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
                mmu.write_u32(0x1000, word).unwrap();
                cpu.regs.pc = 0x1000;
                cpu.regs.x[0] = 0x1800 + off;
                assert_eq!(cpu.step(&mut mmu).is_ok(), off + bytes <= 16, "{name} at offset {off}");
            }
        }
    }

    /// A store-exclusive that fails (monitor open) stores nothing, but still faults on a page the guest cannot
    /// write, as the Apple M3 and Neoverse-V3 do (`docs/verify/insn-fuzzer/excl_fault_probe.c`).
    #[test]
    fn failing_store_exclusive_faults_on_a_page_it_cannot_write() {
        for word in [0xc801_7c04, 0xc821_1404] {
            // stxr w1,x4,[x0] and stxp w1,x4,x5,[x0]
            for (perm, ok) in [
                (Some(Permission::READ_WRITE), true),
                (Some(Permission::READ_ONLY), false),
                (None, false),
            ] {
                let mut mmu = Memory::new();
                let mut cpu = Cpu::new();
                mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
                mmu.write_u32(0x1000, word).unwrap();
                if let Some(perm) = perm {
                    mmu.map_range(0x2000, 0x1000, perm);
                }
                cpu.regs.pc = 0x1000;
                (cpu.regs.x[0], cpu.regs.x[1], cpu.regs.x[4]) = (0x2000, 9, 7);
                assert_eq!(cpu.step(&mut mmu).is_ok(), ok, "{word:#x} {perm:?}");
                assert_eq!(
                    cpu.regs.x[1],
                    if ok { 1 } else { 9 },
                    "status is written only without a fault"
                );
                if perm.is_some() {
                    assert_eq!(
                        mmu.read_u64(0x2000).unwrap(),
                        0,
                        "a failing store-exclusive stores nothing"
                    );
                }
            }
        }
    }

    /// A misaligned `LDXR`/`STXR` pair inside one block arms the monitor and stores.
    #[test]
    fn misaligned_exclusive_pair_inside_a_block_stores() {
        let mut mmu = Memory::new();
        let mut cpu = Cpu::new();
        mmu.map_range(0x1000, 0x1000, Permission::READ_WRITE_EXECUTE);
        mmu.write_u32(0x1000, 0x885f_7c04).unwrap(); // ldxr w4,[x0]
        mmu.write_u32(0x1004, 0x8801_7c02).unwrap(); // stxr w1,w2,[x0]
        cpu.regs.pc = 0x1000;
        (cpu.regs.x[0], cpu.regs.x[1], cpu.regs.x[2]) = (0x1801, 9, 0x1122_3344);
        cpu.step(&mut mmu).unwrap();
        cpu.step(&mut mmu).unwrap();
        assert_eq!(cpu.regs.x[1], 0, "store-exclusive status");
        assert_eq!(mmu.read_u32(0x1801).unwrap(), 0x1122_3344);
    }
}

/// ID_AA64ISAR0_EL1 as Linux shows it at EL0: AES+PMULL (2), SHA1 (1), SHA2+SHA512 (2), CRC32 (1),
/// LSE atomics (2), RDM (1), SHA3 (1), SM3 (1), SM4 (1), TS/FlagM2 (2). Matches `AT_HWCAP`/`AT_HWCAP2`.
pub const LINUX_ID_AA64ISAR0: u64 =
    2 << 4 | 1 << 8 | 2 << 12 | 1 << 16 | 2 << 20 | 1 << 28 | 1 << 32 | 1 << 36 | 1 << 40 | 2 << 52;
/// ID_AA64ISAR1_EL1: FCMA (1), BF16 (1), I8MM (1). Matches `AT_HWCAP`/`AT_HWCAP2`.
pub const LINUX_ID_AA64ISAR1: u64 = 1 << 16 | 1 << 44 | 1 << 52;
/// ID_AA64MMFR0_EL1: Linux `emulate_id_reg` fixed-field view (`0x0000_0111_ff00_0000`).
pub const LINUX_ID_AA64MMFR0: u64 = 0x0000_0111_ff00_0000;
/// ID_AA64PFR0_EL1: EL0 and EL1 AArch64-only (1), FP with FP16 (1), AdvSIMD with FP16 (1).
pub const LINUX_ID_AA64PFR0: u64 = 1 | 1 << 4 | 1 << 16 | 1 << 20;
/// MIDR_EL1: implementer 0x00 (reserved for software use), architecture 0xF, part 0, revision 0.
/// ounce-core does not pretend to be a specific commercial CPU.
pub const LINUX_MIDR: u64 = 0xF << 16;
/// MPIDR_EL1 as Linux emulates it at EL0: only RES1 bit 31.
pub const LINUX_MPIDR: u64 = 1 << 31;

/// Linux `emulate_id_reg` view (`arch/arm64/kernel/cpufeature.c`): `MIDR_EL1`, `MPIDR_EL1`,
/// `REVIDR_EL1`, and every register with op0=3, op1=0, CRn=0, CRm=4..7 (`ID_AA64*`), whose
/// hidden fields read 0. AArch32 `CRm=1..3` and reserved `CRm=8..15` are not emulated (`None` = SIGILL).
fn linux_id_register(sysreg: u16) -> Option<u64> {
    if sysreg & 0x7F80 != 0x4000 {
        return None;
    }
    let crm = (sysreg >> 3) & 15;
    let op2 = sysreg & 7;
    match (crm, op2) {
        (0, 0) => Some(LINUX_MIDR),
        (0, 5) => Some(LINUX_MPIDR),
        (0, 6) => Some(0), // REVIDR_EL1
        (4, 0) => Some(LINUX_ID_AA64PFR0),
        (6, 0) => Some(LINUX_ID_AA64ISAR0),
        (6, 1) => Some(LINUX_ID_AA64ISAR1),
        (7, 0) => Some(LINUX_ID_AA64MMFR0),
        (4..=7, _) => Some(0),
        _ => None,
    }
}
