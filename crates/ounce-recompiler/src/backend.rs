//! IR -> host machine code with Cranelift (design section 4). Safe code only: the bytes go into
//! an `exec::BlockCode`, which owns the executable memory.
//!
//! Generated function: `fn(state: *mut GuestState, ctx: *mut CallCtx) -> u64` with Cranelift's
//! `tail` convention; Rust enters through one `extern "C"` trampoline per `Recompiler`
//! (`compile_trampoline`). A linked exit (`ExitTo::link`) tail-calls the next block when the link
//! table has it and the budget allows (docs/design/m4-native-linking.md); otherwise it returns.
//! Guest registers live in Cranelift variables within a block: the ones the block uses are loaded
//! from `state` on entry, and the ones it sets are written back only on the way out (every return
//! and every linked tail call), with the values the IR has reached at that exit. The memory
//! callbacks never read `state`, so faults stay precise (section 5). A linked exit back to the
//! block's own `entry_pc` loops inside the function and keeps the registers in host registers.
//! The return value is `code | insns << 32`; the exit `pc` is stored in `state.pc`.

use crate::exec::{
    self, BlockCode, CallCtx, LINK_MASK, LinkEntry, MEM_CODE_WRITTEN, MEM_FAULT, MEM_OK, Stub, Stubs, TLB_MASK,
    TlbEntry, Trampoline,
};
use crate::ir::{BinOp, Block, ExitTo, FaultSite, FpBinOp, FpWidth, Op, Reg, Terminator, Value, Width};
use crate::{CompileError, EXIT_CODE_WRITTEN, EXIT_FAULT, GuestState};
use cranelift_codegen::Context;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    self as clif, AbiParam, Endianness, InstBuilder, MemFlagsData, StackSlotData, StackSlotKind, types,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::offset_of;
use std::rc::Rc;

pub(crate) fn host_isa() -> Result<OwnedTargetIsa, CompileError> {
    let mut flags = settings::builder();
    flags
        .set("opt_level", "speed")
        .map_err(|e| CompileError::Backend(e.to_string()))?;
    // Cranelift's x86_64 `return_call_indirect` needs frame pointers (it panics while emitting
    // otherwise); linked exits use it.
    flags
        .set("preserve_frame_pointers", "true")
        .map_err(|e| CompileError::Backend(e.to_string()))?;
    let isa = cranelift_native::builder().map_err(|e| CompileError::Backend(e.to_string()))?;
    let isa = isa
        .finish(settings::Flags::new(flags))
        .map_err(|e| CompileError::Backend(e.to_string()))?;
    if isa.pointer_bits() != 64 {
        return Err(CompileError::Backend("64-bit host required".into()));
    }
    Ok(isa)
}

fn reg_offset(reg: Reg) -> i32 {
    (match reg {
        Reg::X(n) => offset_of!(GuestState, x) + 8 * n as usize,
        Reg::Sp => offset_of!(GuestState, sp),
        Reg::Nzcv => offset_of!(GuestState, nzcv),
        Reg::VLo(n) => offset_of!(GuestState, v) + 16 * n as usize,
        Reg::VHi(n) => offset_of!(GuestState, v) + 16 * n as usize + 8,
        Reg::ExclusiveAddr => offset_of!(GuestState, exclusive_addr),
        Reg::ExclusiveSize => offset_of!(GuestState, exclusive_size),
    }) as i32
}

const PC_OFFSET: i32 = offset_of!(GuestState, pc) as i32;

/// The signature every block has: `(state, ctx) -> exit word`, `tail` convention.
fn block_sig() -> clif::Signature {
    let mut sig = clif::Signature::new(CallConv::Tail);
    sig.params.push(AbiParam::new(types::I64));
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    sig
}

fn finish(isa: &dyn TargetIsa, ctx: &mut Context) -> Result<Vec<u8>, CompileError> {
    let compiled = ctx
        .compile(isa, &mut ControlPlane::default())
        .map_err(|e| CompileError::Backend(format!("{:?}", e.inner)))?;
    if !compiled.buffer.relocs().is_empty() {
        return Err(CompileError::Backend("generated code needs relocations".into()));
    }
    Ok(compiled.code_buffer().to_vec())
}

/// `extern "C" fn(entry, state, ctx) -> u64` that calls the block at `entry` and returns its word.
pub(crate) fn compile_trampoline(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    fctx: &mut FunctionBuilderContext,
) -> Result<Trampoline, CompileError> {
    let mut sig = clif::Signature::new(isa.default_call_conv());
    for _ in 0..3 {
        sig.params.push(AbiParam::new(types::I64));
    }
    sig.returns.push(AbiParam::new(types::I64));
    ctx.clear();
    ctx.func.signature = sig;
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let p = b.block_params(entry).to_vec();
        let block_sig = b.import_signature(block_sig());
        let call = b.ins().call_indirect(block_sig, p[0], &[p[1], p[2]]);
        let word = b.inst_results(call)[0];
        b.ins().return_(&[word]);
        b.seal_all_blocks();
        b.finalize(isa.frontend_config());
    }
    Trampoline::new(&finish(isa, ctx)?).map_err(CompileError::Exec)
}

/// Looks `addr` up in the table of held pages ([`exec::Held`]): whether all `size` bytes are in a held page, the
/// address of its slot, and the offset in the page.
fn probe(
    b: &mut FunctionBuilder<'_>,
    call_ctx: clif::Value,
    size: u8,
    addr: clif::Value,
) -> (clif::Value, clif::Value, clif::Value) {
    let flags = MemFlagsData::trusted();
    let page = b.ins().ushr_imm_u(addr, 12);
    let slot = b.ins().band_imm_u(page, TLB_MASK as i64);
    let slot = b.ins().imul_imm_u(slot, size_of::<TlbEntry>() as i64);
    let table = b
        .ins()
        .load(types::I64, flags, call_ctx, offset_of!(CallCtx, table) as i32);
    let entry = b.ins().iadd(table, slot);
    let tag = b
        .ins()
        .load(types::I64, flags, entry, offset_of!(TlbEntry, page_tag) as i32);
    let offset = b.ins().band_imm_u(addr, 0xfff);
    let held = b.ins().icmp(IntCC::Equal, tag, page);
    let inside = b
        .ins()
        .icmp_imm_u(IntCC::UnsignedLessThanOrEqual, offset, 4096 - i64::from(size));
    (b.ins().band(held, inside), entry, offset)
}

/// The host address of the guest bytes of a [`probe`] that hit, and how to access them.
fn held_bytes(b: &mut FunctionBuilder<'_>, entry: clif::Value, offset: clif::Value) -> (clif::Value, MemFlagsData) {
    let base = b.ins().load(
        types::I64,
        MemFlagsData::trusted(),
        entry,
        offset_of!(TlbEntry, host_base) as i32,
    );
    // the guest's address need not be aligned
    let flags = MemFlagsData::new().with_notrap().with_endianness(Endianness::Little);
    (b.ins().iadd(base, offset), flags)
}

/// The signature of the memory trampolines and of the routines block code calls in their place.
fn mem_signature(isa: &dyn TargetIsa) -> clif::Signature {
    let mut sig = clif::Signature::new(isa.default_call_conv());
    for t in [types::I64, types::I64, types::I32, types::I64] {
        sig.params.push(AbiParam::new(t));
    }
    sig.returns.push(AbiParam::new(types::I32));
    sig
}

/// A routine with [`mem_signature`] for one access size, which block code calls for a store (`write`) or for
/// [`Op::CheckWrite`]. On a page the bus lent it does the work itself; anything else it passes to the trampoline.
/// Compiled once, so that the lookup costs nothing to compile at each store.
fn compile_stub(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    fctx: &mut FunctionBuilderContext,
    size: u8,
    write: bool,
) -> Result<Stub, CompileError> {
    ctx.clear();
    ctx.func.signature = mem_signature(isa);
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fctx);
        let start = b.create_block();
        b.append_block_params_for_function_params(start);
        b.switch_to_block(start);
        let p = b.block_params(start).to_vec();
        let (call_ctx, addr, value) = (p[0], p[1], p[3]);

        let (hit, entry, offset) = probe(&mut b, call_ctx, size, addr);
        let slot_flags = b.ins().load(
            types::I32,
            MemFlagsData::trusted(),
            entry,
            offset_of!(TlbEntry, flags) as i32,
        );
        let lent = b.ins().icmp_imm_u(IntCC::Equal, slot_flags, i64::from(exec::LENT));
        let hit = b.ins().band(hit, lent);
        let direct = b.create_block();
        let call = b.create_block();
        b.ins().brif(hit, direct, &[], call, &[]);

        b.switch_to_block(direct);
        if write {
            let (at, flags) = held_bytes(&mut b, entry, offset);
            match size {
                1 => b.ins().istore8(flags, value, at, 0),
                2 => b.ins().istore16(flags, value, at, 0),
                4 => b.ins().istore32(flags, value, at, 0),
                _ => b.ins().store(flags, value, at, 0),
            };
        }
        let ok = b.ins().iconst(types::I32, i64::from(MEM_OK));
        b.ins().return_(&[ok]);

        b.switch_to_block(call);
        let trampoline = if write {
            exec::mem_write_addr()
        } else {
            exec::mem_check_write_addr()
        };
        let sig = b.import_signature(mem_signature(isa));
        let callee = b.ins().iconst(types::I64, trampoline as i64);
        let passed = b.ins().call_indirect(sig, callee, &p);
        let status = b.inst_results(passed)[0];
        b.ins().return_(&[status]);
        b.seal_all_blocks();
        b.finalize(isa.frontend_config());
    }
    Stub::new(&finish(isa, ctx)?).map_err(CompileError::Exec)
}

/// The routines block code stores through ([`compile_stub`]).
pub(crate) fn compile_stubs(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    fctx: &mut FunctionBuilderContext,
) -> Result<Stubs, CompileError> {
    let mut one = |size, write| compile_stub(isa, ctx, fctx, size, write);
    Ok(Stubs {
        store: [one(1, true)?, one(2, true)?, one(4, true)?, one(8, true)?],
        check: [
            one(1, false)?,
            one(2, false)?,
            one(4, false)?,
            one(8, false)?,
            one(16, false)?,
        ],
    })
}

pub(crate) fn compile(
    isa: &dyn TargetIsa,
    ctx: &mut Context,
    fctx: &mut FunctionBuilderContext,
    blocks: &[Block],
    stubs: &Rc<Stubs>,
) -> Result<BlockCode, CompileError> {
    // A region: the first block is the entry; the others are guest blocks its direct links may
    // reach, each with its `entry_pc`, compiled into the same function (loops across blocks stay
    // in host registers).
    if blocks.is_empty() {
        return Err(CompileError::InvalidIr("empty region".into()));
    }
    for block in blocks {
        block.validate().map_err(CompileError::InvalidIr)?;
        if blocks.len() > 1 && block.entry_pc.is_none() {
            return Err(CompileError::InvalidIr(
                "every block of a region needs an entry pc".into(),
            ));
        }
    }
    let pcs: BTreeSet<u64> = blocks.iter().filter_map(|bl| bl.entry_pc).collect();
    if blocks.len() > 1 && pcs.len() != blocks.len() {
        return Err(CompileError::InvalidIr(
            "two blocks of a region share an entry pc".into(),
        ));
    }

    ctx.clear();
    ctx.func.signature = block_sig();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, fctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let state = b.block_params(entry)[0];
        let call_ctx = b.block_params(entry)[1];

        let mem_sig = b.import_signature(mem_signature(isa));
        let tail_sig = b.import_signature(block_sig());

        let slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
        let stop = b.declare_var(types::I64);
        let zero = b.ins().iconst(types::I64, 0);
        b.def_var(stop, zero);

        // One variable per guest register the region touches, loaded on entry.
        let mut regs = BTreeMap::new();
        let mut written = BTreeSet::new();
        for op in blocks.iter().flat_map(|bl| &bl.ops) {
            let (Op::GetReg(r) | Op::SetReg(r, _)) = *op else {
                continue;
            };
            let off = reg_offset(r);
            if matches!(op, Op::SetReg(..)) {
                written.insert(off);
            }
            regs.entry(off).or_insert_with(|| {
                let var = b.declare_var(types::I64);
                let v = b.ins().load(types::I64, MemFlagsData::trusted(), state, off);
                b.def_var(var, v);
                var
            });
        }
        // Link accounting lives in variables while the function runs and goes back to `ctx` at
        // every exit, so loops inside the function touch no memory for it.
        let chained = b.declare_var(types::I64);
        let v = b.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            call_ctx,
            offset_of!(CallCtx, chained_insns) as i32,
        );
        b.def_var(chained, v);
        let links = b.declare_var(types::I64);
        let v = b.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            call_ctx,
            offset_of!(CallCtx, links_taken) as i32,
        );
        b.def_var(links, v);
        let budget = b.ins().load(
            types::I64,
            MemFlagsData::trusted(),
            call_ctx,
            offset_of!(CallCtx, budget) as i32,
        );

        // One Cranelift block per guest block with a known pc: linked exits to it jump there.
        let mut heads = BTreeMap::new();
        let mut order = Vec::with_capacity(blocks.len());
        for bl in blocks {
            let head = bl
                .entry_pc
                .map(|pc| *heads.entry(pc).or_insert_with(|| b.create_block()));
            order.push(head);
        }
        if let Some(first) = order[0] {
            b.ins().jump(first, &[]);
        }

        let mut lw = Lowering {
            b,
            state,
            call_ctx,
            mem_sig,
            stubs,
            tail_sig,
            slot,
            stop,
            vals: Vec::new(),
            regs,
            written,
            heads,
            chained,
            links,
            budget,
        };
        for (block, head) in blocks.iter().zip(order) {
            if let Some(head) = head {
                lw.b.switch_to_block(head);
            }
            // How a linked exit finds its table slot: fixed for a constant pc, computed otherwise.
            let link_pc = |e: &ExitTo| match block.ops[e.pc.0 as usize] {
                _ if !e.link => None,
                Op::Const(pc) => Some(LinkTarget::Const(pc)),
                _ => Some(LinkTarget::Dynamic),
            };
            lw.vals.clear();
            for op in &block.ops {
                let v = lw.op(op);
                lw.vals.push(v);
            }
            match block.term {
                Terminator::Exit(e) => lw.exit(e, link_pc(&e)),
                Terminator::Branch { cond, taken, not_taken } => {
                    let c = lw.v(cond);
                    let t = lw.b.create_block();
                    let n = lw.b.create_block();
                    lw.b.ins().brif(c, t, &[], n, &[]);
                    lw.b.switch_to_block(t);
                    lw.exit(taken, link_pc(&taken));
                    lw.b.switch_to_block(n);
                    lw.exit(not_taken, link_pc(&not_taken));
                }
            }
        }
        lw.b.seal_all_blocks();
        lw.b.finalize(isa.frontend_config());
    }

    BlockCode::new(&finish(isa, ctx)?, Rc::clone(stubs)).map_err(CompileError::Exec)
}

/// Where a linked exit goes.
#[derive(Clone, Copy)]
enum LinkTarget {
    /// Direct branch: the slot is a compile-time constant.
    Const(u64),
    /// Indirect branch or return: the slot is computed from the exit pc at run time.
    Dynamic,
}

struct Lowering<'a> {
    b: FunctionBuilder<'a>,
    state: clif::Value,
    call_ctx: clif::Value,
    mem_sig: clif::SigRef,
    stubs: &'a Stubs,
    /// Block signature, for linked tail calls.
    tail_sig: clif::SigRef,
    slot: clif::StackSlot,
    stop: Variable,
    /// Cranelift value per IR op; `None` for ops without a result.
    vals: Vec<Option<clif::Value>>,
    /// Variable per guest register the block touches, by `state` offset.
    regs: BTreeMap<i32, Variable>,
    /// Offsets of the registers the block sets; written back at every exit.
    written: BTreeSet<i32>,
    /// Guest pc -> Cranelift block, for every block of the region with a known pc.
    heads: BTreeMap<u64, clif::Block>,
    /// `CallCtx::chained_insns` and `CallCtx::links_taken`, written back at exits.
    chained: Variable,
    links: Variable,
    /// `CallCtx::budget`, read once on entry.
    budget: clif::Value,
}

/// The magnitude mask and the +infinity bits of an F32 (`I32`) or F64 (`I64`) bit pattern.
fn abs_mask_and_inf(ty: cranelift_codegen::ir::Type) -> (i64, i64) {
    if ty == types::I32 {
        (0x7fff_ffff, 0x7f80_0000)
    } else {
        (0x7fff_ffff_ffff_ffff, 0x7ff0_0000_0000_0000)
    }
}

/// Arm `FPProcessNaNs` / `FPDefaultNaN` on the integer bit patterns `a`, `b` of the operands and the host result `r`:
/// a signalling NaN operand wins (quieted), then a quiet NaN operand (`a` first); with no NaN operand an invalid
/// operation gives the positive default NaN.
fn arm_nan_slice(
    builder: &mut FunctionBuilder<'_>,
    inputs: &[cranelift_codegen::ir::Value],
    r: cranelift_codegen::ir::Value,
    ty: cranelift_codegen::ir::Type,
    quiet: u64,
    default_nan: u64,
) -> cranelift_codegen::ir::Value {
    let q = builder.ins().iconst(ty, quiet as i64);
    let zero = builder.ins().iconst(ty, 0);
    let (abs_mask, inf) = abs_mask_and_inf(ty);
    let m = builder.ins().iconst(ty, abs_mask);
    let ic = builder.ins().iconst(ty, inf);
    let is_nan = |builder: &mut FunctionBuilder<'_>, x: cranelift_codegen::ir::Value| {
        let ax = builder.ins().band(x, m);
        builder.ins().icmp(IntCC::UnsignedGreaterThan, ax, ic)
    };
    let mut nans = Vec::with_capacity(inputs.len());
    let mut snans = Vec::with_capacity(inputs.len());
    let mut quieted = Vec::with_capacity(inputs.len());
    let mut any_in = builder.ins().icmp(IntCC::NotEqual, zero, zero);
    for &x in inputs {
        let nx = is_nan(builder, x);
        let qx = builder.ins().band(x, q);
        let is_q = builder.ins().icmp(IntCC::NotEqual, qx, zero);
        let not_q = builder.ins().bnot(is_q);
        let sx = builder.ins().band(nx, not_q);
        let xq = builder.ins().bor(x, q);
        any_in = builder.ins().bor(any_in, nx);
        nans.push(nx);
        snans.push(sx);
        quieted.push(xq);
    }
    let dn = builder.ins().iconst(ty, default_nan as i64);
    let r_nan = is_nan(builder, r);
    let not_in = builder.ins().bnot(any_in);
    let invalid = builder.ins().band(r_nan, not_in);
    let mut v = builder.ins().select(invalid, dn, r);
    for (&nx, &x) in nans.iter().zip(inputs.iter()).rev() {
        v = builder.ins().select(nx, x, v);
    }
    for (&sx, &xq) in snans.iter().zip(quieted.iter()).rev() {
        v = builder.ins().select(sx, xq, v);
    }
    v
}

fn arm_nan(
    builder: &mut FunctionBuilder<'_>,
    a: cranelift_codegen::ir::Value,
    b: cranelift_codegen::ir::Value,
    r: cranelift_codegen::ir::Value,
    ty: cranelift_codegen::ir::Type,
    quiet: u64,
    default_nan: u64,
) -> cranelift_codegen::ir::Value {
    arm_nan_slice(builder, &[a, b], r, ty, quiet, default_nan)
}

/// Arm `FPMulAdd(a, n, m)` NaN results: [`arm_nan_slice`] in the order `a`, `n`, `m`, except that a quiet-NaN addend
/// with inf * 0 gives the default NaN. (A signalling addend is still quieted and returned.)
fn arm_nan_fma(
    builder: &mut FunctionBuilder<'_>,
    [a, n, m]: [cranelift_codegen::ir::Value; 3],
    r: cranelift_codegen::ir::Value,
    ty: cranelift_codegen::ir::Type,
    quiet: u64,
    default_nan: u64,
) -> cranelift_codegen::ir::Value {
    let v = arm_nan_slice(builder, &[a, n, m], r, ty, quiet, default_nan);
    let (abs_mask, inf) = abs_mask_and_inf(ty);
    let abs_n = builder.ins().band_imm_s(n, abs_mask);
    let abs_m = builder.ins().band_imm_s(m, abs_mask);
    let n_inf = builder.ins().icmp_imm_s(IntCC::Equal, abs_n, inf);
    let n_zero = builder.ins().icmp_imm_s(IntCC::Equal, abs_n, 0);
    let m_inf = builder.ins().icmp_imm_s(IntCC::Equal, abs_m, inf);
    let m_zero = builder.ins().icmp_imm_s(IntCC::Equal, abs_m, 0);
    let inf_zero = builder.ins().band(n_inf, m_zero);
    let zero_inf = builder.ins().band(n_zero, m_inf);
    let invalid_product = builder.ins().bor(inf_zero, zero_inf);
    // The quiet NaNs are the magnitudes from the default NaN (exponent all ones, quiet bit set) up.
    let abs_a = builder.ins().band_imm_s(a, abs_mask);
    let a_qnan = builder
        .ins()
        .icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, abs_a, default_nan as i64);
    let force = builder.ins().band(a_qnan, invalid_product);
    let dn = builder.ins().iconst(ty, default_nan as i64);
    builder.ins().select(force, dn, v)
}

impl Lowering<'_> {
    fn v(&self, v: Value) -> clif::Value {
        self.vals[v.0 as usize].expect("validated IR")
    }

    fn flags() -> MemFlagsData {
        MemFlagsData::trusted()
    }

    /// On AArch64 the native FP instruction already gives Arm's NaN results; other hosts (x86) pick a different NaN
    /// operand and a negative default NaN, so their results are rewritten to the Arm rule.
    fn host_nan_needs_fixup(op: FpBinOp) -> bool {
        !cfg!(target_arch = "aarch64") && !matches!(op, FpBinOp::Fmax | FpBinOp::Fmin)
    }

    fn bitcast_flags() -> MemFlagsData {
        MemFlagsData::new().with_endianness(Endianness::Little)
    }

    fn narrow(&mut self, w: Width, v: clif::Value) -> clif::Value {
        match w {
            Width::W64 => v,
            Width::W32 => self.b.ins().ireduce(types::I32, v),
        }
    }

    fn widen(&mut self, w: Width, v: clif::Value) -> clif::Value {
        match w {
            Width::W64 => v,
            Width::W32 => self.b.ins().uextend(types::I64, v),
        }
    }

    /// 0/1 as i64 from an icmp result.
    fn bool64(&mut self, v: clif::Value) -> clif::Value {
        self.b.ins().uextend(types::I64, v)
    }

    fn pack_nzcv(&mut self, n: clif::Value, z: clif::Value, c: clif::Value, v: clif::Value) -> clif::Value {
        let mut acc = None;
        for (bit, flag) in [(31, n), (30, z), (29, c), (28, v)] {
            let f = self.bool64(flag);
            let f = self.b.ins().ishl_imm_u(f, bit);
            acc = Some(match acc {
                None => f,
                Some(a) => self.b.ins().bor(a, f),
            });
        }
        acc.unwrap()
    }

    fn nz(&mut self, r: clif::Value) -> (clif::Value, clif::Value) {
        let n = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, r, 0);
        let z = self.b.ins().icmp_imm_u(IntCC::Equal, r, 0);
        (n, z)
    }

    /// Writes back every register the block sets (unchanged ones store their entry value).
    fn flush_regs(&mut self) {
        let ctx = self.call_ctx;
        let chained = self.b.use_var(self.chained);
        self.b
            .ins()
            .store(Self::flags(), chained, ctx, offset_of!(CallCtx, chained_insns) as i32);
        let links = self.b.use_var(self.links);
        self.b
            .ins()
            .store(Self::flags(), links, ctx, offset_of!(CallCtx, links_taken) as i32);
        for off in self.written.clone() {
            let v = self.b.use_var(self.regs[&off]);
            self.b.ins().store(Self::flags(), v, self.state, off);
        }
    }

    fn ret(&mut self, code: u32, insns: u32) {
        self.flush_regs();
        let word = self
            .b
            .ins()
            .iconst(types::I64, (code as u64 | (insns as u64) << 32) as i64);
        self.b.ins().return_(&[word]);
    }

    fn exit(&mut self, e: ExitTo, link: Option<LinkTarget>) {
        let pc = self.v(e.pc);
        if let Some(target) = link {
            self.try_link(target, pc, e.insns);
        }
        self.b.ins().store(Self::flags(), pc, self.state, PC_OFFSET);
        self.ret(e.code, e.insns);
    }

    /// Jumps straight to the block linked for guest `pc` when the link table has one, no store in
    /// this block hit code, and `chained_insns + insns < budget`. Falls through to the normal
    /// return otherwise. For a direct branch the table slot is a compile-time constant; for an
    /// indirect branch or return it is `(pc >> 2) & LINK_MASK` at run time (an indirect-target
    /// cache shared with direct links). A misaligned `pc` never matches: blocks start aligned.
    fn try_link(&mut self, target: LinkTarget, pc: clif::Value, insns: u32) {
        let ctx = self.call_ctx;
        let ret = self.b.create_block();
        let probe = self.b.create_block();
        let go = self.b.create_block();

        let chained = self.b.use_var(self.chained);
        let chained = self.b.ins().iadd_imm_u(chained, insns as i64);
        let in_budget = self.b.ins().icmp(IntCC::UnsignedLessThan, chained, self.budget);
        let stop = self.b.use_var(self.stop);
        let clean = self.b.ins().icmp_imm_u(IntCC::Equal, stop, 0);
        let ok = self.b.ins().band(in_budget, clean);
        if let LinkTarget::Const(t) = target
            && let Some(&head) = self.heads.get(&t)
        {
            // A block of this region: jump without leaving the function or touching `state`.
            let go = self.b.create_block();
            self.b.ins().brif(ok, go, &[], ret, &[]);
            self.b.switch_to_block(go);
            self.count_link(chained);
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(ret);
            return;
        }
        self.b.ins().brif(ok, probe, &[], ret, &[]);

        self.b.switch_to_block(probe);
        if let LinkTarget::Dynamic = target {
            // A return or indirect branch to a block of this region (typically the return site
            // of a call made inside it) stays in the function: compare against each head first.
            for (hpc, head) in self.heads.clone() {
                let hit = self.b.ins().icmp_imm_u(IntCC::Equal, pc, hpc as i64);
                let take = self.b.create_block();
                let next = self.b.create_block();
                self.b.ins().brif(hit, take, &[], next, &[]);
                self.b.switch_to_block(take);
                self.count_link(chained);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(next);
            }
        }
        let table = self
            .b
            .ins()
            .load(types::I64, Self::flags(), ctx, offset_of!(CallCtx, links) as i32);
        let (table, slot) = match target {
            LinkTarget::Const(t) => (table, (((t >> 2) & LINK_MASK) as usize * size_of::<LinkEntry>()) as i32),
            LinkTarget::Dynamic => {
                // (pc >> 2) & MASK, times 16 bytes per entry.
                const _: () = assert!(size_of::<LinkEntry>() == 16);
                let idx = self.b.ins().ushr_imm_u(pc, 2);
                let idx = self.b.ins().band_imm_u(idx, LINK_MASK as i64);
                let off = self.b.ins().ishl_imm_u(idx, 4);
                (self.b.ins().iadd(table, off), 0)
            }
        };
        let entry_pc = self.b.ins().load(
            types::I64,
            Self::flags(),
            table,
            slot + offset_of!(LinkEntry, guest_pc) as i32,
        );
        let entry = self.b.ins().load(
            types::I64,
            Self::flags(),
            table,
            slot + offset_of!(LinkEntry, host_entry) as i32,
        );
        let hit = self.b.ins().icmp(IntCC::Equal, entry_pc, pc);
        // u64::MAX is both a possible guest branch target and the empty-slot tag.
        // A matching tag alone must never turn an empty entry into a null host call.
        let populated = self.b.ins().icmp_imm_u(IntCC::NotEqual, entry, 0);
        let hit = self.b.ins().band(hit, populated);
        self.b.ins().brif(hit, go, &[], ret, &[]);

        self.b.switch_to_block(go);
        self.count_link(chained);
        self.flush_regs();
        self.b
            .ins()
            .return_call_indirect(self.tail_sig, entry, &[self.state, ctx]);

        self.b.switch_to_block(ret);
    }

    /// Records a link: `chained_insns = chained`, `links_taken += 1` (in variables).
    fn count_link(&mut self, chained: clif::Value) {
        self.b.def_var(self.chained, chained);
        let taken = self.b.use_var(self.links);
        let taken = self.b.ins().iadd_imm_u(taken, 1);
        self.b.def_var(self.links, taken);
    }

    /// Branches to a cold block that stores the faulting `pc` and returns `EXIT_FAULT` when
    /// `status == MEM_FAULT`.
    fn fault_check(&mut self, status: clif::Value, site: FaultSite) {
        let is_fault = self.b.ins().icmp_imm_u(IntCC::Equal, status, MEM_FAULT as i64);
        let fault = self.b.create_block();
        let cont = self.b.create_block();
        self.b.set_cold_block(fault);
        self.b.ins().brif(is_fault, fault, &[], cont, &[]);
        self.b.switch_to_block(fault);
        let pc = self.b.ins().iconst(types::I64, site.pc as i64);
        self.b.ins().store(Self::flags(), pc, self.state, PC_OFFSET);
        self.ret(EXIT_FAULT, site.insns);
        self.b.switch_to_block(cont);
    }

    fn mem_call(&mut self, target: u64, va: clif::Value, size: u8, last: clif::Value) -> clif::Value {
        let callee = self.b.ins().iconst(types::I64, target as i64);
        let size = self.b.ins().iconst(types::I32, size as i64);
        let call = self
            .b
            .ins()
            .call_indirect(self.mem_sig, callee, &[self.call_ctx, va, size, last]);
        self.b.inst_results(call)[0]
    }

    /// [`Op::Load`]: reads a held page directly; anything else goes through the bus.
    fn load(&mut self, size: u8, addr: clif::Value, site: FaultSite) -> clif::Value {
        let (hit, entry, offset) = probe(&mut self.b, self.call_ctx, size, addr);
        let direct = self.b.create_block();
        let call = self.b.create_block();
        let done = self.b.create_block();
        let value = self.b.append_block_param(done, types::I64);
        self.b.ins().brif(hit, direct, &[], call, &[]);

        self.b.switch_to_block(direct);
        let (at, flags) = held_bytes(&mut self.b, entry, offset);
        let read = match size {
            1 => self.b.ins().uload8(types::I64, flags, at, 0),
            2 => self.b.ins().uload16(types::I64, flags, at, 0),
            4 => self.b.ins().uload32(flags, at, 0),
            _ => self.b.ins().load(types::I64, flags, at, 0),
        };
        self.b.ins().jump(done, &[read.into()]);

        self.b.switch_to_block(call);
        let out = self.b.ins().stack_addr(types::I64, self.slot, 0);
        let status = self.mem_call(exec::mem_read_addr(), addr, size, out);
        self.fault_check(status, site);
        let read = self.b.ins().load(types::I64, Self::flags(), out, 0);
        self.b.ins().jump(done, &[read.into()]);

        self.b.switch_to_block(done);
        value
    }

    /// [`Op::Store`]: the write ([`compile_stub`]), the fault exit, and the note that it hit translated code.
    fn store(&mut self, size: u8, addr: clif::Value, value: clif::Value, site: FaultSite) {
        let status = self.mem_call(self.stubs.store(size), addr, size, value);
        self.fault_check(status, site);
        let written = self.b.ins().icmp_imm_u(IntCC::Equal, status, MEM_CODE_WRITTEN as i64);
        let written = self.bool64(written);
        let stop = self.b.use_var(self.stop);
        let stop = self.b.ins().bor(stop, written);
        self.b.def_var(self.stop, stop);
    }

    /// [`Op::CheckWrite`].
    fn check_write(&mut self, size: u8, addr: clif::Value, site: FaultSite) {
        // Same signature as a write; the value is unused.
        let unused = self.b.ins().iconst(types::I64, 0);
        let status = self.mem_call(self.stubs.check(size), addr, size, unused);
        self.fault_check(status, site);
    }

    fn binop(&mut self, op: BinOp, w: Width, a: clif::Value, bv: clif::Value) -> clif::Value {
        let a = self.narrow(w, a);
        let bv = self.narrow(w, bv);
        let ty = match w {
            Width::W32 => types::I32,
            Width::W64 => types::I64,
        };
        let r = match op {
            BinOp::Add => self.b.ins().iadd(a, bv),
            BinOp::Sub => self.b.ins().isub(a, bv),
            BinOp::Mul => self.b.ins().imul(a, bv),
            BinOp::And => self.b.ins().band(a, bv),
            BinOp::Or => self.b.ins().bor(a, bv),
            BinOp::Xor => self.b.ins().bxor(a, bv),
            // Cranelift masks shift amounts to the type width, which is the IR rule.
            BinOp::Shl => self.b.ins().ishl(a, bv),
            BinOp::Lshr => self.b.ins().ushr(a, bv),
            BinOp::Ashr => self.b.ins().sshr(a, bv),
            BinOp::Rotr => self.b.ins().rotr(a, bv),
            BinOp::Udiv => {
                let is0 = self.b.ins().icmp_imm_u(IntCC::Equal, bv, 0);
                let one = self.b.ins().iconst(ty, 1);
                let zero = self.b.ins().iconst(ty, 0);
                let safe = self.b.ins().select(is0, one, bv);
                let q = self.b.ins().udiv(a, safe);
                self.b.ins().select(is0, zero, q)
            }
            BinOp::Sdiv => {
                let is0 = self.b.ins().icmp_imm_u(IntCC::Equal, bv, 0);
                let is_m1 = self.b.ins().icmp_imm_s(IntCC::Equal, bv, -1);
                let special = self.b.ins().bor(is0, is_m1);
                let one = self.b.ins().iconst(ty, 1);
                let zero = self.b.ins().iconst(ty, 0);
                let safe = self.b.ins().select(special, one, bv);
                let q = self.b.ins().sdiv(a, safe);
                let neg = self.b.ins().ineg(a);
                let q = self.b.ins().select(is_m1, neg, q);
                self.b.ins().select(is0, zero, q)
            }
        };
        self.widen(w, r)
    }

    fn cond(&mut self, cc: u8, nzcv: clif::Value) -> clif::Value {
        let bit = |l: &mut Self, sh: i64| {
            let s = l.b.ins().ushr_imm_u(nzcv, sh);
            l.b.ins().band_imm_u(s, 1)
        };
        let not = |l: &mut Self, v: clif::Value| l.b.ins().bxor_imm_u(v, 1);
        let r = match cc >> 1 {
            0 => bit(self, 30), // EQ: Z
            1 => bit(self, 29), // CS: C
            2 => bit(self, 31), // MI: N
            3 => bit(self, 28), // VS: V
            4 => {
                // HI: C && !Z
                let c = bit(self, 29);
                let z = bit(self, 30);
                let nz = not(self, z);
                self.b.ins().band(c, nz)
            }
            5 => {
                // GE: N == V
                let n = bit(self, 31);
                let v = bit(self, 28);
                let x = self.b.ins().bxor(n, v);
                not(self, x)
            }
            6 => {
                // GT: !Z && N == V
                let n = bit(self, 31);
                let v = bit(self, 28);
                let z = bit(self, 30);
                let x = self.b.ins().bxor(n, v);
                let nx = self.b.ins().bor(x, z);
                not(self, nx)
            }
            _ => return self.b.ins().iconst(types::I64, 1), // AL, NV
        };
        // Odd codes are the negation, except AL/NV handled above.
        if cc & 1 == 1 { not(self, r) } else { r }
    }

    fn op(&mut self, op: &Op) -> Option<clif::Value> {
        Some(match *op {
            Op::Const(c) => self.b.ins().iconst(types::I64, c as i64),
            Op::GetReg(r) => self.b.use_var(self.regs[&reg_offset(r)]),
            Op::SetReg(r, v) => {
                let v = self.v(v);
                self.b.def_var(self.regs[&reg_offset(r)], v);
                return None;
            }
            Op::Bin(op, w, a, bv) => {
                let (a, bv) = (self.v(a), self.v(bv));
                self.binop(op, w, a, bv)
            }
            Op::Not(w, v) => {
                let v = self.v(v);
                let v = self.narrow(w, v);
                let r = self.b.ins().bnot(v);
                self.widen(w, r)
            }
            Op::Sext(bits, v) | Op::Zext(bits, v) => {
                let v = self.v(v);
                if bits == 64 {
                    v
                } else {
                    let ty = clif::Type::int(bits as u16).expect("validated width");
                    let n = self.b.ins().ireduce(ty, v);
                    if matches!(op, Op::Sext(..)) {
                        self.b.ins().sextend(types::I64, n)
                    } else {
                        self.b.ins().uextend(types::I64, n)
                    }
                }
            }
            Op::AddFlags(w, a, bv) | Op::SubFlags(w, a, bv) => {
                let a = self.v(a);
                let bv = self.v(bv);
                let a = self.narrow(w, a);
                let bv = self.narrow(w, bv);
                let (r, c, v) = if matches!(op, Op::AddFlags(..)) {
                    let r = self.b.ins().iadd(a, bv);
                    let c = self.b.ins().icmp(IntCC::UnsignedLessThan, r, a);
                    // Overflow: both inputs differ in sign from the result.
                    let x1 = self.b.ins().bxor(a, r);
                    let x2 = self.b.ins().bxor(bv, r);
                    let x = self.b.ins().band(x1, x2);
                    let v = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, x, 0);
                    (r, c, v)
                } else {
                    let r = self.b.ins().isub(a, bv);
                    let c = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, a, bv);
                    let x1 = self.b.ins().bxor(a, bv);
                    let x2 = self.b.ins().bxor(a, r);
                    let x = self.b.ins().band(x1, x2);
                    let v = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, x, 0);
                    (r, c, v)
                };
                let (n, z) = self.nz(r);
                self.pack_nzcv(n, z, c, v)
            }
            Op::LogicFlags(w, r) => {
                let r = self.v(r);
                let r = self.narrow(w, r);
                let (n, z) = self.nz(r);
                let n = self.bool64(n);
                let z = self.bool64(z);
                let n = self.b.ins().ishl_imm_u(n, 31);
                let z = self.b.ins().ishl_imm_u(z, 30);
                self.b.ins().bor(n, z)
            }
            Op::Cond(cc, nzcv) => {
                let nzcv = self.v(nzcv);
                self.cond(cc, nzcv)
            }
            Op::IsZero(w, v) => {
                let v = self.v(v);
                let v = self.narrow(w, v);
                let z = self.b.ins().icmp_imm_u(IntCC::Equal, v, 0);
                self.bool64(z)
            }
            Op::Select(c, a, bv) => {
                let (c, a, bv) = (self.v(c), self.v(a), self.v(bv));
                self.b.ins().select(c, a, bv)
            }
            Op::FpBin(op, w, a, b) => {
                let va = self.v(a);
                let vb = self.v(b);
                match w {
                    FpWidth::F32 => {
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        let b32 = self.b.ins().ireduce(types::I32, vb);
                        let fa = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), a32);
                        let fb = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), b32);
                        let fres = match op {
                            FpBinOp::Fadd => self.b.ins().fadd(fa, fb),
                            FpBinOp::Fsub => self.b.ins().fsub(fa, fb),
                            FpBinOp::Fmul => self.b.ins().fmul(fa, fb),
                            FpBinOp::Fdiv => self.b.ins().fdiv(fa, fb),
                            FpBinOp::Fmax => self.b.ins().fmax(fa, fb),
                            FpBinOp::Fmin => self.b.ins().fmin(fa, fb),
                        };
                        let ires32 = self.b.ins().bitcast(types::I32, Self::bitcast_flags(), fres);
                        let ires32 = if Self::host_nan_needs_fixup(op) {
                            arm_nan(&mut self.b, a32, b32, ires32, types::I32, 1 << 22, 0x7fc0_0000)
                        } else {
                            ires32
                        };
                        self.b.ins().uextend(types::I64, ires32)
                    }
                    FpWidth::F64 => {
                        let fa = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), va);
                        let fb = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), vb);
                        let fres = match op {
                            FpBinOp::Fadd => self.b.ins().fadd(fa, fb),
                            FpBinOp::Fsub => self.b.ins().fsub(fa, fb),
                            FpBinOp::Fmul => self.b.ins().fmul(fa, fb),
                            FpBinOp::Fdiv => self.b.ins().fdiv(fa, fb),
                            FpBinOp::Fmax => self.b.ins().fmax(fa, fb),
                            FpBinOp::Fmin => self.b.ins().fmin(fa, fb),
                        };
                        let ires = self.b.ins().bitcast(types::I64, Self::bitcast_flags(), fres);
                        if Self::host_nan_needs_fixup(op) {
                            arm_nan(&mut self.b, va, vb, ires, types::I64, 1 << 51, 0x7ff8_0000_0000_0000)
                        } else {
                            ires
                        }
                    }
                }
            }
            Op::FpCompare(w, a, b) => {
                let va = self.v(a);
                let vb = self.v(b);
                let (is_un, is_eq, is_lt) = match w {
                    FpWidth::F32 => {
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        let b32 = self.b.ins().ireduce(types::I32, vb);
                        let fa = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), a32);
                        let fb = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), b32);
                        (
                            self.b.ins().fcmp(FloatCC::Unordered, fa, fb),
                            self.b.ins().fcmp(FloatCC::Equal, fa, fb),
                            self.b.ins().fcmp(FloatCC::LessThan, fa, fb),
                        )
                    }
                    FpWidth::F64 => {
                        let fa = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), va);
                        let fb = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), vb);
                        (
                            self.b.ins().fcmp(FloatCC::Unordered, fa, fb),
                            self.b.ins().fcmp(FloatCC::Equal, fa, fb),
                            self.b.ins().fcmp(FloatCC::LessThan, fa, fb),
                        )
                    }
                };
                let c_gt = self.b.ins().iconst(types::I64, 0x2000_0000);
                let c_lt = self.b.ins().iconst(types::I64, 0x8000_0000);
                let c_eq = self.b.ins().iconst(types::I64, 0x6000_0000);
                let c_un = self.b.ins().iconst(types::I64, 0x3000_0000);

                let r1 = self.b.ins().select(is_lt, c_lt, c_gt);
                let r2 = self.b.ins().select(is_eq, c_eq, r1);
                self.b.ins().select(is_un, c_un, r2)
            }
            Op::IntToFp(w, is_signed, to, v) => {
                let val = self.v(v);
                let iv = match w {
                    Width::W32 => self.b.ins().ireduce(types::I32, val),
                    Width::W64 => val,
                };
                match to {
                    FpWidth::F32 => {
                        let f = if is_signed {
                            self.b.ins().fcvt_from_sint(types::F32, iv)
                        } else {
                            self.b.ins().fcvt_from_uint(types::F32, iv)
                        };
                        let bits = self.b.ins().bitcast(types::I32, Self::bitcast_flags(), f);
                        self.b.ins().uextend(types::I64, bits)
                    }
                    FpWidth::F64 => {
                        let f = if is_signed {
                            self.b.ins().fcvt_from_sint(types::F64, iv)
                        } else {
                            self.b.ins().fcvt_from_uint(types::F64, iv)
                        };
                        self.b.ins().bitcast(types::I64, Self::bitcast_flags(), f)
                    }
                }
            }
            Op::FpToIntSat(from, w, is_signed, v) => {
                let val = self.v(v);
                let f = match from {
                    FpWidth::F32 => {
                        let bits = self.b.ins().ireduce(types::I32, val);
                        self.b.ins().bitcast(types::F32, Self::bitcast_flags(), bits)
                    }
                    FpWidth::F64 => self.b.ins().bitcast(types::F64, Self::bitcast_flags(), val),
                };
                match w {
                    Width::W32 => {
                        let iv = if is_signed {
                            self.b.ins().fcvt_to_sint_sat(types::I32, f)
                        } else {
                            self.b.ins().fcvt_to_uint_sat(types::I32, f)
                        };
                        self.b.ins().uextend(types::I64, iv)
                    }
                    Width::W64 => {
                        if is_signed {
                            self.b.ins().fcvt_to_sint_sat(types::I64, f)
                        } else {
                            self.b.ins().fcvt_to_uint_sat(types::I64, f)
                        }
                    }
                }
            }
            Op::FpSqrt(w, v) => {
                let va = self.v(v);
                match w {
                    FpWidth::F32 => {
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        let fa = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), a32);
                        let fres = self.b.ins().sqrt(fa);
                        let ires32 = self.b.ins().bitcast(types::I32, Self::bitcast_flags(), fres);
                        let ires32 = if !cfg!(target_arch = "aarch64") {
                            arm_nan(&mut self.b, a32, a32, ires32, types::I32, 1 << 22, 0x7fc0_0000)
                        } else {
                            ires32
                        };
                        self.b.ins().uextend(types::I64, ires32)
                    }
                    FpWidth::F64 => {
                        let fa = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), va);
                        let fres = self.b.ins().sqrt(fa);
                        let ires = self.b.ins().bitcast(types::I64, Self::bitcast_flags(), fres);
                        if !cfg!(target_arch = "aarch64") {
                            arm_nan(&mut self.b, va, va, ires, types::I64, 1 << 51, 0x7ff8_0000_0000_0000)
                        } else {
                            ires
                        }
                    }
                }
            }
            Op::FpCvt(from, to, v) => {
                let va = self.v(v);
                match (from, to) {
                    (FpWidth::F32, FpWidth::F64) => {
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        let fa = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), a32);
                        let fd = self.b.ins().fpromote(types::F64, fa);
                        self.b.ins().bitcast(types::I64, Self::bitcast_flags(), fd)
                    }
                    (FpWidth::F64, FpWidth::F32) => {
                        let fa = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), va);
                        let fs = self.b.ins().fdemote(types::F32, fa);
                        let ires32 = self.b.ins().bitcast(types::I32, Self::bitcast_flags(), fs);
                        self.b.ins().uextend(types::I64, ires32)
                    }
                    (FpWidth::F32, FpWidth::F32) => {
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        self.b.ins().uextend(types::I64, a32)
                    }
                    (FpWidth::F64, FpWidth::F64) => va,
                }
            }
            Op::FpFma(w, n, m, a) => {
                let vn = self.v(n);
                let vm = self.v(m);
                let va = self.v(a);
                match w {
                    FpWidth::F32 => {
                        let n32 = self.b.ins().ireduce(types::I32, vn);
                        let m32 = self.b.ins().ireduce(types::I32, vm);
                        let a32 = self.b.ins().ireduce(types::I32, va);
                        let fn_ = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), n32);
                        let fm = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), m32);
                        let fa = self.b.ins().bitcast(types::F32, Self::bitcast_flags(), a32);
                        let fres = self.b.ins().fma(fn_, fm, fa);
                        let ires32 = self.b.ins().bitcast(types::I32, Self::bitcast_flags(), fres);
                        let ires32 = if !cfg!(target_arch = "aarch64") {
                            arm_nan_fma(&mut self.b, [a32, n32, m32], ires32, types::I32, 1 << 22, 0x7fc0_0000)
                        } else {
                            ires32
                        };
                        self.b.ins().uextend(types::I64, ires32)
                    }
                    FpWidth::F64 => {
                        let fn_ = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), vn);
                        let fm = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), vm);
                        let fa = self.b.ins().bitcast(types::F64, Self::bitcast_flags(), va);
                        let fres = self.b.ins().fma(fn_, fm, fa);
                        let ires = self.b.ins().bitcast(types::I64, Self::bitcast_flags(), fres);
                        if !cfg!(target_arch = "aarch64") {
                            arm_nan_fma(
                                &mut self.b,
                                [va, vn, vm],
                                ires,
                                types::I64,
                                1 << 51,
                                0x7ff8_0000_0000_0000,
                            )
                        } else {
                            ires
                        }
                    }
                }
            }
            Op::Load(size, addr, site) => {
                let addr = self.v(addr);
                self.load(size, addr, site)
            }
            Op::Store(size, addr, value, site) => {
                let (addr, value) = (self.v(addr), self.v(value));
                self.store(size, addr, value, site);
                return None;
            }
            Op::StoreIf {
                cond,
                size,
                addr,
                value,
                check_else,
                site,
            } => {
                let (cond, addr, value) = (self.v(cond), self.v(addr), self.v(value));
                let then = self.b.create_block();
                let other = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(cond, then, &[], other, &[]);
                self.b.switch_to_block(then);
                self.store(size, addr, value, site);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(other);
                if check_else {
                    self.check_write(size, addr, site);
                }
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                return None;
            }
            Op::CheckWrite(size, addr, site) => {
                let addr = self.v(addr);
                self.check_write(size, addr, site);
                return None;
            }
            Op::EndInsn { next_pc, insns } => {
                let stop = self.b.use_var(self.stop);
                let out = self.b.create_block();
                let cont = self.b.create_block();
                self.b.set_cold_block(out);
                self.b.ins().brif(stop, out, &[], cont, &[]);
                self.b.switch_to_block(out);
                let pc = self.b.ins().iconst(types::I64, next_pc as i64);
                self.b.ins().store(Self::flags(), pc, self.state, PC_OFFSET);
                self.ret(EXIT_CODE_WRITTEN, insns);
                self.b.switch_to_block(cont);
                return None;
            }
        })
    }
}

#[cfg(test)]
mod nan_tests {
    use super::*;
    use crate::exec::{LINK_SIZE, LinkEntry};
    use crate::{GuestState, MemFault, MemoryBus, WriteEffect};

    struct NoMemory;
    impl MemoryBus for NoMemory {
        fn read(&mut self, _: u64, _: u8) -> Result<u64, MemFault> {
            Err(MemFault)
        }
        fn write(&mut self, _: u64, _: u8, _: u64) -> Result<WriteEffect, MemFault> {
            Err(MemFault)
        }
    }

    // Execute the actual portable lowering even on Arm, supplying the negative NaN an x86
    // arithmetic instruction produces. Operands are runtime loads, not folded constants.
    #[test]
    fn portable_nan_lowering_rewrites_negative_host_nan() {
        let isa = host_isa().unwrap();
        for (ty, quiet, dn, sign, one) in [
            (types::I32, 1u64 << 22, 0x7fc0_0000u64, 1u64 << 31, 0x3f80_0000u64),
            (
                types::I64,
                1u64 << 51,
                0x7ff8_0000_0000_0000,
                1u64 << 63,
                0x3ff0_0000_0000_0000,
            ),
        ] {
            let mut ctx = Context::new();
            let mut fctx = FunctionBuilderContext::new();
            let trampoline = compile_trampoline(&*isa, &mut ctx, &mut fctx).unwrap();
            ctx.clear();
            ctx.func.signature = block_sig();
            {
                let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
                let entry = b.create_block();
                b.append_block_params_for_function_params(entry);
                b.switch_to_block(entry);
                let state = b.block_params(entry)[0];
                let a = b.ins().load(ty, MemFlagsData::trusted(), state, reg_offset(Reg::X(0)));
                let bv = b.ins().load(ty, MemFlagsData::trusted(), state, reg_offset(Reg::X(1)));
                let r = b.ins().load(ty, MemFlagsData::trusted(), state, reg_offset(Reg::X(2)));
                let v = arm_nan(&mut b, a, bv, r, ty, quiet, dn);
                let v = if ty == types::I32 {
                    b.ins().uextend(types::I64, v)
                } else {
                    v
                };
                b.ins().store(MemFlagsData::trusted(), v, state, reg_offset(Reg::X(3)));
                let zero = b.ins().iconst(types::I64, 0);
                b.ins().return_(&[zero]);
                b.seal_all_blocks();
                b.finalize(isa.frontend_config());
            }
            let code = finish(&*isa, &mut ctx).unwrap();
            let stubs = Rc::new(compile_stubs(&*isa, &mut ctx, &mut fctx).unwrap());
            let code = BlockCode::new(&code, stubs).unwrap();
            for (a, bv, r, expected) in [
                (0, dn - quiet, dn | sign, dn), // 0 * inf
                (dn - quiet, 0, dn | sign, dn), // inf * 0
                (one, one, one, one),
                (one, dn | sign | 2, dn | sign, dn | sign | 2),
                (dn | sign | 1, dn | 2, dn | sign, dn | sign | 1),
                (dn | 1, (dn - quiet) | 2, dn | sign, dn | 2),
                ((dn - quiet) | sign | 1, (dn - quiet) | 2, dn, dn | sign | 1),
            ] {
                let mut st = GuestState::default();
                st.x[..3].copy_from_slice(&[a, bv, r]);
                trampoline.run(
                    &code,
                    &mut st,
                    &mut NoMemory,
                    &mut crate::exec::Held::new(),
                    &[LinkEntry::default(); LINK_SIZE],
                    1,
                );
                assert_eq!(st.x[3], expected, "{ty}: {a:x}, {bv:x}, host {r:x}");
            }
        }
    }
}
