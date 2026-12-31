//! Tier-4 native recompiler for ounce-core (M4, `docs/design/m4-native-jit.md`).
//!
//! Step 1: executable-memory handling and a per-host self-test. Step 2: a block IR ([`ir`]), a
//! Cranelift backend, and [`Recompiler`], which compiles IR blocks and runs them against a
//! [`MemoryBus`] (memory plan A, callbacks). `unsafe` is denied crate-wide and allowed only in
//! `exec`.

#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

mod backend;
#[allow(unsafe_code)]
mod exec;
pub mod ir;

use exec::run_return_constant;
pub use exec::{ExecError, LINK_MASK, LINK_SIZE, LinkEntry, TLB_MASK, TLB_SIZE, TlbEntry};
use std::any::Any;
use std::rc::Rc;

/// The bytes of one guest page, held by a counted reference: see [`MemoryBus::pin_page`].
pub trait PageBytes {
    fn bytes(&self) -> &[u8; 4096];
}

impl PageBytes for [u8; 4096] {
    fn bytes(&self) -> &[u8; 4096] {
        self
    }
}

/// The bytes of one guest page, lent for writing: see [`MemoryBus::lend_page`].
pub trait LentBytes: PageBytes {
    fn bytes_mut(&mut self) -> &mut [u8; 4096];
    /// The value as it was lent, so that the bus can tell what it is.
    fn into_any(self: Rc<Self>) -> Rc<dyn Any>;
}

impl LentBytes for [u8; 4096] {
    fn bytes_mut(&mut self) -> &mut [u8; 4096] {
        self
    }

    fn into_any(self: Rc<Self>) -> Rc<dyn Any> {
        self
    }
}

/// A live, exclusively borrowed 4096-byte guest page for reading. The borrow ends after each
/// access: no address of it is kept. [`MemoryBus::pin_page`] is the way to have a page kept.
#[derive(Debug)]
pub struct PageReadMapping<'a> {
    pub data: &'a [u8; 4096],
    pub read: bool,
    pub write: bool,
    pub holds_code: bool,
}

/// A live, exclusively borrowed 4096-byte guest page for writing. The bus may have to materialise
/// copy-on-write bytes to hand it out, so a load must ask for [`PageReadMapping`] instead. The
/// borrow ends after each access: no address of it is kept.
#[derive(Debug)]
pub struct PageMapping<'a> {
    pub data: &'a mut [u8; 4096],
    pub read: bool,
    pub write: bool,
    pub holds_code: bool,
}

/// Guest integer state as generated code sees it. `#[repr(C)]`: the backend addresses fields by
/// offset.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GuestState {
    pub x: [u64; 31],
    pub sp: u64,
    pub pc: u64,
    /// N/Z/C/V in bits 31..28.
    pub nzcv: u64,
    /// 32 128-bit SIMD / Floating-Point registers (V0 to V31).
    pub v: [u128; 32],
    /// Local exclusive monitor: the address that the last load-exclusive tagged ([`ir::Reg::ExclusiveAddr`]).
    pub exclusive_addr: u64,
    /// Bytes the monitor tags; 0 while it is open ([`ir::Reg::ExclusiveSize`]).
    pub exclusive_size: u64,
}

/// A guest memory access that failed (unmapped or not permitted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemFault;

/// What a successful write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteEffect {
    Done,
    /// The write hit guest code that a translation was made from. The block stops at the end of
    /// the current guest instruction so the caller can invalidate before running more.
    CodeWritten,
}

/// Guest memory as seen by generated code. `size` is 1, 2, 4 or 8 (also 16 for [`Self::check_write`]);
/// reads zero-extend.
pub trait MemoryBus {
    fn read(&mut self, va: u64, size: u8) -> Result<u64, MemFault>;
    fn write(&mut self, va: u64, size: u8, value: u64) -> Result<WriteEffect, MemFault>;
    /// The fault a write of `size` bytes at `va` would take, writing nothing ([`ir::Op::CheckWrite`]).
    /// It must succeed only if every write inside that range would. The default refuses, so a bus
    /// that does not implement it faults rather than letting part of an access be written.
    fn check_write(&mut self, _va: u64, _size: u8) -> Result<(), MemFault> {
        Err(MemFault)
    }
    /// Optional: hands out a readable guest page (VA >> 12) to keep, so that generated code reads it without calling
    /// the bus. The reference is dropped before this bus writes that page, and by the end of the run. The bytes must be
    /// the ones [`Self::read`] would give, and only a [`Self::write`] to the same page number may change what it gives:
    /// a bus that maps two page numbers to one page must answer `None`. Handing a page out must change nothing.
    fn pin_page(&mut self, _page_num: u64) -> Option<Rc<dyn PageBytes>> {
        None
    }
    /// Optional: lends the bytes of a page (VA >> 12) that may be read and written, and whose stores change nothing
    /// but those bytes: a page with translated code is not one. Generated code then writes and reads it without
    /// calling the bus, until it comes back through [`Self::return_page`]: before this bus is next asked to read,
    /// write or pin that page number, and by the end of the run. [`Self::check_write`] may be asked meanwhile. The
    /// value must have no other holder, or it is handed straight back unused.
    fn lend_page(&mut self, _page_num: u64) -> Option<Rc<dyn LentBytes>> {
        None
    }
    /// Takes back what [`Self::lend_page`] gave for `page_num`, with what was stored in it. A bus that lends must
    /// implement this: the bytes are the page's.
    fn return_page(&mut self, _page_num: u64, _bytes: Rc<dyn LentBytes>) {}
    /// Optional borrowed fast path for reading a guest page (VA >> 12). Never cache this borrow.
    fn query_page_read(&mut self, _page_num: u64) -> Option<PageReadMapping<'_>> {
        None
    }
    /// Optional borrowed fast path for writing a guest page (VA >> 12). May copy copy-on-write
    /// bytes, so loads use [`Self::query_page_read`]. Never cache this borrow.
    fn query_page(&mut self, _page_num: u64) -> Option<PageMapping<'_>> {
        None
    }
}

pub(crate) const EXIT_FAULT: u32 = u32::MAX;
pub(crate) const EXIT_CODE_WRITTEN: u32 = u32::MAX - 1;

/// Why a block stopped. `pc` in the [`GuestState`] is where the guest continues (for a fault: the
/// faulting instruction).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitKind {
    /// A terminator of the block, with the caller's exit code.
    Code(u32),
    /// A memory access faulted; guest state is as before the faulting instruction (stores made
    /// earlier in that instruction, e.g. the first half of a pair, stay done).
    Fault,
    /// A store hit translated code; see [`WriteEffect::CodeWritten`].
    CodeWritten,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    pub kind: ExitKind,
    /// Guest instructions completed.
    pub insns: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileError {
    UnsupportedHost,
    InvalidIr(String),
    Backend(String),
    Exec(ExecError),
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileError::UnsupportedHost => write!(f, "no native code generator for this host"),
            CompileError::InvalidIr(e) => write!(f, "invalid IR: {e}"),
            CompileError::Backend(e) => write!(f, "code generation failed: {e}"),
            CompileError::Exec(e) => write!(f, "executable memory: {e}"),
        }
    }
}

impl std::error::Error for CompileError {}

/// Handle to a compiled block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BlockId(u32);

/// The compiled blocks of one guest address space and the links between them. A [`Recompiler`] runs the blocks of
/// one set at a time; [`Recompiler::swap_blocks`] exchanges it for another. Dropping a set frees its host code.
pub struct BlockSet {
    blocks: Vec<Option<exec::BlockCode>>,
    /// Guest pc each block is linked under, if any (parallel to `blocks`).
    linked_pc: Vec<Option<u64>>,
    free: Vec<u32>,
    /// Block link table (docs/design/m4-native-linking.md). Invariant: every non-empty entry
    /// points at a live block in `blocks`; `remove` clears an entry before freeing its code.
    links: Box<[LinkEntry; LINK_SIZE]>,
}

impl Default for BlockSet {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            linked_pc: Vec::new(),
            free: Vec::new(),
            links: Box::new([LinkEntry::default(); LINK_SIZE]),
        }
    }
}

impl BlockSet {
    /// Gives back room for blocks that it no longer has places for.
    fn give_back_room(&mut self) {
        let most = 2 * self.blocks.len() + 1024;
        if self.blocks.capacity() > most {
            self.blocks.shrink_to_fit();
        }
        if self.linked_pc.capacity() > most {
            self.linked_pc.shrink_to_fit();
        }
        if self.free.capacity() > most {
            self.free.shrink_to_fit();
        }
    }
}

/// Compiles IR blocks to host code and runs them.
pub struct Recompiler {
    isa: cranelift_codegen::isa::OwnedTargetIsa,
    ctx: cranelift_codegen::Context,
    fctx: cranelift_frontend::FunctionBuilderContext,
    set: BlockSet,
    held: exec::Held,
    trampoline: exec::Trampoline,
    /// The routines the blocks' stores call; each block keeps them alive too.
    stubs: Rc<exec::Stubs>,
    links_taken: u64,
}

impl Recompiler {
    pub fn new() -> Result<Self, CompileError> {
        if host_arch().is_none() {
            return Err(CompileError::UnsupportedHost);
        }
        let isa = backend::host_isa()?;
        let mut ctx = cranelift_codegen::Context::new();
        let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
        let trampoline = backend::compile_trampoline(&*isa, &mut ctx, &mut fctx)?;
        let stubs = Rc::new(backend::compile_stubs(&*isa, &mut ctx, &mut fctx)?);
        Ok(Self {
            isa,
            ctx,
            fctx,
            set: BlockSet::default(),
            held: exec::Held::new(),
            trampoline,
            stubs,
            links_taken: 0,
        })
    }

    /// Exchanges the current blocks and links for `other`, so that nothing compiled for one guest address space can
    /// be reached from another. A [`BlockId`] is only good for the set that was current when it was made.
    pub fn swap_blocks(&mut self, other: &mut BlockSet) {
        std::mem::swap(&mut self.set, other);
        other.give_back_room();
    }

    /// Nothing is held or lent between runs, so there is nothing to empty. Kept for callers of earlier versions.
    pub fn flush_tlb(&mut self) {}

    pub fn compile(&mut self, block: &ir::Block) -> Result<BlockId, CompileError> {
        self.compile_region(std::slice::from_ref(block))
    }

    /// Compiles several guest blocks into one function entered at `blocks[0]`. Every block needs
    /// a distinct `entry_pc`; a linked exit to one of them jumps inside the function, so loops
    /// that span these blocks keep guest registers in host registers. Exits to anything else
    /// link or return as for a single block.
    pub fn compile_region(&mut self, blocks: &[ir::Block]) -> Result<BlockId, CompileError> {
        let code = backend::compile(&*self.isa, &mut self.ctx, &mut self.fctx, blocks, &self.stubs)?;
        Ok(match self.set.free.pop() {
            Some(i) => {
                self.set.blocks[i as usize] = Some(code);
                self.set.linked_pc[i as usize] = None;
                BlockId(i)
            }
            None => {
                self.set.blocks.push(Some(code));
                self.set.linked_pc.push(None);
                BlockId((self.set.blocks.len() - 1) as u32)
            }
        })
    }

    /// Registers `id` as the block for `guest_pc`: linked exits to `guest_pc` jump straight to it.
    /// The table is direct-mapped, so this replaces whatever block shared the slot. Panics if
    /// `id` was removed.
    pub fn link(&mut self, id: BlockId, guest_pc: u64) {
        let entry = self.set.blocks[id.0 as usize]
            .as_ref()
            .expect("block was removed")
            .entry();
        if let Some(old) = self.set.linked_pc[id.0 as usize].take() {
            self.unlink(old, entry);
        }
        self.set.links[((guest_pc >> 2) & LINK_MASK) as usize] = LinkEntry {
            guest_pc,
            host_entry: entry,
        };
        self.set.linked_pc[id.0 as usize] = Some(guest_pc);
    }

    /// Clears the table slot for `guest_pc` if it still points at `entry`.
    fn unlink(&mut self, guest_pc: u64, entry: u64) {
        let slot = &mut self.set.links[((guest_pc >> 2) & LINK_MASK) as usize];
        if slot.guest_pc == guest_pc && slot.host_entry == entry {
            *slot = LinkEntry::default();
        }
    }

    /// Empties the link table. Blocks run one at a time again until re-linked.
    pub fn flush_links(&mut self) {
        self.set.links.fill(LinkEntry::default());
        self.set.linked_pc.fill(None);
    }

    /// Links taken by generated code so far (blocks that ran without returning to Rust first).
    pub fn links_taken(&self) -> u64 {
        self.links_taken
    }

    /// Runs a compiled block, never following links. Panics if `id` was removed. A panic inside
    /// `bus` propagates after the block has returned.
    pub fn run(&mut self, id: BlockId, state: &mut GuestState, bus: &mut dyn MemoryBus) -> Exit {
        self.run_linked(id, state, bus, 0)
    }

    /// Runs a compiled block and then any linked blocks after it, while the guest instructions
    /// completed stay below `budget` (the block that crosses it still finishes). `Exit::insns`
    /// counts every block that ran; the exit is the last block's.
    pub fn run_linked(&mut self, id: BlockId, state: &mut GuestState, bus: &mut dyn MemoryBus, budget: u32) -> Exit {
        let code = self.set.blocks[id.0 as usize].as_ref().expect("block was removed");
        let r = self
            .trampoline
            .run(code, state, bus, &mut self.held, &self.set.links, budget as u64);
        self.links_taken += r.links_taken;
        let word = r.word;
        // `chained_insns < budget <= u32::MAX`.
        let insns = ((word >> 32) as u32).saturating_add(r.chained_insns as u32);
        let kind = match word as u32 {
            EXIT_FAULT => ExitKind::Fault,
            EXIT_CODE_WRITTEN => ExitKind::CodeWritten,
            c => ExitKind::Code(c),
        };
        Exit { kind, insns }
    }

    /// Frees a block's code (after guest code it came from changed), clearing its link first.
    pub fn remove(&mut self, id: BlockId) {
        let i = id.0 as usize;
        let Some(entry) = self.set.blocks.get(i).and_then(|b| b.as_ref()).map(|b| b.entry()) else {
            return;
        };
        if let Some(pc) = self.set.linked_pc[i].take() {
            self.unlink(pc, entry);
        }
        self.set.blocks[i] = None;
        self.set.free.push(id.0);
        if self.is_empty() {
            self.set.blocks.clear();
            self.set.linked_pc.clear();
            self.set.free.clear();
        }
    }

    /// Places for blocks, in use or free. A removed block's place is kept for the next one until no block is left.
    pub fn slots(&self) -> usize {
        self.set.blocks.len()
    }

    /// Number of live compiled blocks.
    pub fn len(&self) -> usize {
        self.set.blocks.len() - self.set.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The host architecture this build generates code for, or `None` if the recompiler cannot run here.
pub fn host_arch() -> Option<&'static str> {
    if cfg!(target_arch = "aarch64") {
        Some("aarch64")
    } else if cfg!(target_arch = "x86_64") {
        Some("x86_64")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfTestError {
    /// No code generator for this host architecture.
    UnsupportedHost,
    /// Executable memory could not be set up.
    Exec(ExecError),
    /// The generated function ran but returned the wrong value.
    WrongResult { expected: u64, got: u64 },
}

impl std::fmt::Display for SelfTestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelfTestError::UnsupportedHost => write!(f, "no native code generator for this host"),
            SelfTestError::Exec(e) => write!(f, "executable memory: {e}"),
            SelfTestError::WrongResult { expected, got } => write!(f, "returned {got}, expected {expected}"),
        }
    }
}

impl std::error::Error for SelfTestError {}

/// Generates, seals and runs a tiny native function that returns 42. Proves that this host can
/// allocate W^X memory, synchronise the instruction cache and call generated code.
pub fn host_selftest() -> Result<u64, SelfTestError> {
    run_return_constant(42, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BorrowedBus {
        page: Option<Box<[u8; 4096]>>,
        writable: bool,
        holds_code: bool,
    }

    impl MemoryBus for BorrowedBus {
        fn read(&mut self, _: u64, _: u8) -> Result<u64, MemFault> {
            Err(MemFault)
        }
        fn write(&mut self, _: u64, _: u8, _: u64) -> Result<WriteEffect, MemFault> {
            if self.holds_code {
                Ok(WriteEffect::CodeWritten)
            } else {
                Err(MemFault)
            }
        }
        fn query_page_read(&mut self, page: u64) -> Option<PageReadMapping<'_>> {
            if page != 1 {
                return None;
            }
            Some(PageReadMapping {
                data: self.page.as_deref()?,
                read: true,
                write: self.writable,
                holds_code: self.holds_code,
            })
        }
        fn query_page(&mut self, page: u64) -> Option<PageMapping<'_>> {
            if page != 1 {
                return None;
            }
            Some(PageMapping {
                data: self.page.as_deref_mut()?,
                read: true,
                write: self.writable,
                holds_code: self.holds_code,
            })
        }
    }

    #[test]
    fn borrowed_pages_follow_replacement_unmap_permissions_and_bus_identity() {
        let mut b = ir::BlockBuilder::new();
        let addr = b.konst(0x1000);
        let value = b.push(ir::Op::Load(1, addr, ir::FaultSite { pc: 0x80, insns: 0 }));
        b.set(ir::Reg::X(0), value);
        let pc = b.konst(0x84);
        let block = b.finish(ir::Terminator::Exit(ir::ExitTo {
            code: 0,
            pc,
            insns: 1,
            link: false,
        }));
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&block).unwrap();
        let mut state = GuestState::default();
        let mut bus = BorrowedBus {
            page: Some(Box::new([1; 4096])),
            writable: true,
            holds_code: false,
        };
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!(state.x[0], 1);
        bus.page = Some(Box::new([2; 4096]));
        rec.run(id, &mut state, &mut bus);
        assert_eq!(state.x[0], 2);
        bus.page = None;
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Fault);
        let mut another = BorrowedBus {
            page: Some(Box::new([3; 4096])),
            writable: false,
            holds_code: false,
        };
        rec.run(id, &mut state, &mut another);
        assert_eq!(state.x[0], 3);

        let mut b = ir::BlockBuilder::new();
        let addr = b.konst(0x1000);
        let value = b.konst(4);
        b.push(ir::Op::Store(1, addr, value, ir::FaultSite { pc: 0x80, insns: 0 }));
        b.push(ir::Op::EndInsn {
            next_pc: 0x84,
            insns: 1,
        });
        let pc = b.konst(0x84);
        let block = b.finish(ir::Terminator::Exit(ir::ExitTo {
            code: 0,
            pc,
            insns: 1,
            link: false,
        }));
        let write = rec.compile(&block).unwrap();
        assert_eq!(rec.run(write, &mut state, &mut another).kind, ExitKind::Fault);
        assert_eq!(another.page.as_ref().unwrap()[0], 3);
        another.writable = true;
        assert_eq!(rec.run(write, &mut state, &mut another).kind, ExitKind::Code(0));
        assert_eq!(another.page.as_ref().unwrap()[0], 4);
        another.holds_code = true;
        assert_eq!(rec.run(write, &mut state, &mut another).kind, ExitKind::CodeWritten);
    }
    use exec::ExecBuffer;

    #[test]
    fn selftest_returns_42() {
        assert_eq!(host_selftest(), Ok(42));
    }

    #[test]
    fn independent_buffers_return_their_own_constants() {
        assert_eq!(run_return_constant(0x1234, 0), Ok(0x1234));
        assert_eq!(run_return_constant(7, 0), Ok(7));
    }

    #[test]
    fn code_spanning_several_pages_runs() {
        // 64 KiB of no-ops before the return: crosses 4 KiB and 16 KiB page boundaries.
        assert_eq!(run_return_constant(99, 16 * 1024), Ok(99));
    }

    #[test]
    fn empty_code_is_rejected() {
        assert!(matches!(ExecBuffer::seal(&[]), Err(ExecError::Empty)));
    }

    use ir::{BinOp, BlockBuilder, ExitTo, FaultSite, Op, Reg, Terminator, Width};
    use std::collections::HashMap;

    /// Byte-addressed test memory; one 4 KiB page at 0x1000, page 0x2000 holds "code".
    #[derive(Default)]
    struct TestBus {
        bytes: HashMap<u64, u8>,
    }

    impl MemoryBus for TestBus {
        fn read(&mut self, va: u64, size: u8) -> Result<u64, MemFault> {
            let mut v = 0u64;
            for i in 0..size as u64 {
                let a = va.wrapping_add(i);
                if !(0x1000..0x3000).contains(&a) {
                    return Err(MemFault);
                }
                v |= (*self.bytes.get(&a).unwrap_or(&0) as u64) << (8 * i);
            }
            Ok(v)
        }

        fn write(&mut self, va: u64, size: u8, value: u64) -> Result<WriteEffect, MemFault> {
            if va == 0xDEAD {
                panic!("bus panic");
            }
            for i in 0..size as u64 {
                if !(0x1000..0x3000).contains(&va.wrapping_add(i)) {
                    return Err(MemFault);
                }
            }
            for i in 0..size as u64 {
                self.bytes.insert(va + i, (value >> (8 * i)) as u8);
            }
            Ok(if va >= 0x2000 {
                WriteEffect::CodeWritten
            } else {
                WriteEffect::Done
            })
        }

        fn check_write(&mut self, va: u64, size: u8) -> Result<(), MemFault> {
            if va == 0xDEAD {
                panic!("bus panic");
            }
            if !(0..size as u64).all(|i| (0x1000..0x3000).contains(&va.wrapping_add(i))) {
                return Err(MemFault);
            }
            Ok(())
        }
    }

    fn exit_to(b: &mut BlockBuilder, code: u32, pc: u64, insns: u32) -> ExitTo {
        let pc = b.konst(pc);
        ExitTo {
            code,
            pc,
            insns,
            link: false,
        }
    }

    fn run(block: ir::Block, state: &mut GuestState, bus: &mut TestBus) -> Exit {
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&block).unwrap();
        rec.run(id, state, bus)
    }

    /// Guest memory that lets its pages be held, and counts how it is asked.
    struct PinBus {
        pages: HashMap<u64, Rc<[u8; 4096]>>,
        pins: u32,
        reads: u32,
        /// How many holders the first page of each write had.
        holders: Vec<usize>,
        /// Whether pages are lent for writing, and whether the bus wrongly keeps a hold on what it lends.
        lends: bool,
        keeps: bool,
        loans: u32,
        returns: u32,
        checks: u32,
    }

    impl PinBus {
        fn new(pages: &[u64]) -> Self {
            let page = |n: u64| {
                let mut bytes = [0u8; 4096];
                for (i, b) in bytes.iter_mut().enumerate() {
                    *b = (n as usize * 7 + i) as u8;
                }
                (n, Rc::new(bytes))
            };
            PinBus {
                pages: pages.iter().copied().map(page).collect(),
                pins: 0,
                reads: 0,
                holders: Vec::new(),
                lends: false,
                keeps: false,
                loans: 0,
                returns: 0,
                checks: 0,
            }
        }

        fn lending(pages: &[u64]) -> Self {
            PinBus {
                lends: true,
                ..PinBus::new(pages)
            }
        }

        /// The little-endian value of the `size` bytes at `va`.
        fn value(&self, va: u64, size: u8) -> u64 {
            (0..u64::from(size)).fold(0, |v, i| {
                let a = va + i;
                v | u64::from(self.pages[&(a >> 12)][(a & 0xfff) as usize]) << (8 * i)
            })
        }
    }

    impl MemoryBus for PinBus {
        fn read(&mut self, va: u64, size: u8) -> Result<u64, MemFault> {
            self.reads += 1;
            let mapped = (va..va + u64::from(size)).all(|a| self.pages.contains_key(&(a >> 12)));
            if mapped {
                Ok(self.value(va, size))
            } else {
                Err(MemFault)
            }
        }

        fn write(&mut self, va: u64, size: u8, value: u64) -> Result<WriteEffect, MemFault> {
            if va == 0xDEAD {
                panic!("bus panic");
            }
            self.holders
                .push(self.pages.get(&(va >> 12)).map_or(0, Rc::strong_count));
            for i in 0..u64::from(size) {
                let a = va + i;
                let page = self.pages.get_mut(&(a >> 12)).ok_or(MemFault)?;
                Rc::make_mut(page)[(a & 0xfff) as usize] = (value >> (8 * i)) as u8;
            }
            Ok(WriteEffect::Done)
        }

        /// Every write to these pages is permitted.
        fn check_write(&mut self, _va: u64, _size: u8) -> Result<(), MemFault> {
            self.checks += 1;
            Ok(())
        }

        fn pin_page(&mut self, page_num: u64) -> Option<Rc<dyn PageBytes>> {
            self.pins += 1;
            let page = Rc::clone(self.pages.get(&page_num)?);
            Some(page)
        }

        /// A lent page leaves the bus, so that any use of it before it comes back faults.
        fn lend_page(&mut self, page_num: u64) -> Option<Rc<dyn LentBytes>> {
            if !self.lends {
                return None;
            }
            let page = if self.keeps {
                Rc::clone(self.pages.get(&page_num)?)
            } else {
                self.pages.remove(&page_num)?
            };
            self.loans += 1;
            Some(page)
        }

        fn return_page(&mut self, page_num: u64, bytes: Rc<dyn LentBytes>) {
            let bytes = bytes.into_any().downcast::<[u8; 4096]>().expect("lent by this bus");
            let before = self.pages.insert(page_num, bytes);
            assert!(before.is_none() || self.keeps, "page {page_num} came back twice");
            self.returns += 1;
        }
    }

    /// A block that stores `(address, size, value)` in turn, then loads `(address, size)` into `X0`, `X1` and so on.
    fn stores(to: &[(u64, u8, u64)], then_load: &[(u64, u8)]) -> ir::Block {
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        for &(va, size, value) in to {
            let addr = b.konst(va);
            let value = b.konst(value);
            b.push(Op::Store(size, addr, value, site));
        }
        for (i, &(va, size)) in then_load.iter().enumerate() {
            let addr = b.konst(va);
            let v = b.push(Op::Load(size, addr, site));
            b.set(Reg::X(i as u8), v);
        }
        let exit = exit_to(&mut b, 0, 0x84, 1);
        b.finish(Terminator::Exit(exit))
    }

    /// What `bus` holds after `to`, applied by hand.
    fn stored(mut bus: PinBus, to: &[(u64, u8, u64)]) -> PinBus {
        for &(va, size, value) in to {
            for i in 0..u64::from(size) {
                let a = va + i;
                Rc::make_mut(bus.pages.get_mut(&(a >> 12)).unwrap())[(a & 0xfff) as usize] = (value >> (8 * i)) as u8;
            }
        }
        bus
    }

    fn run_on(block: &ir::Block, state: &mut GuestState, bus: &mut PinBus) -> ExitKind {
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(block).unwrap();
        rec.run(id, state, bus).kind
    }

    #[test]
    fn a_lent_page_is_stored_to_without_calling_the_bus() {
        // every width, unaligned, up to the last bytes of the page
        let to = [
            (0x1000, 8, 0x1122_3344_5566_7788),
            (0x1009, 4, 0x99aa_bbcc),
            (0x100f, 2, 0xddee),
            (0x1011, 1, 0xf1),
            (0x1ff8, 8, 0x0102_0304_0506_0708),
            (0x1ffc, 4, 0x1112_1314),
            (0x1ffe, 2, 0x2122),
            (0x1fff, 1, 0x31),
        ];
        let block = stores(&to, &[(0x1000, 8), (0x1ff8, 8)]);
        let mut bus = PinBus::lending(&[1]);
        let want = stored(PinBus::new(&[1]), &to);
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&block).unwrap();
        let mut state = GuestState::default();
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!((bus.loans, bus.returns, bus.pins, bus.reads), (1, 1, 0, 0));
        assert!(bus.holders.is_empty(), "the bus was never asked to write");
        assert_eq!(bus.pages[&1], want.pages[&1]);
        assert_eq!((state.x[0], state.x[1]), (want.value(0x1000, 8), want.value(0x1ff8, 8)));
        assert_eq!(Rc::strong_count(&bus.pages[&1]), 1);
        // the next run borrows it afresh
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!((bus.loans, bus.returns), (2, 2));
    }

    #[test]
    fn a_lent_page_comes_back_before_the_bus_uses_it() {
        let to = [
            (0x1010, 8, 1),
            (0x1ffc, 8, 0x0807_0605_0403_0201), // across two pages: the bus writes it
            (0x1020, 8, 2),
        ];
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        for &(va, size, value) in &to {
            let addr = b.konst(va);
            let value = b.konst(value);
            b.push(Op::Store(size, addr, value, site));
        }
        let across = b.konst(0x1ffc);
        let x0 = b.push(Op::Load(8, across, site)); // and reads this one
        b.set(Reg::X(0), x0);
        let addr = b.konst(0x1030);
        let value = b.konst(3);
        b.push(Op::Store(8, addr, value, site));
        let x1 = b.push(Op::Load(8, addr, site));
        b.set(Reg::X(1), x1);
        let exit = exit_to(&mut b, 0, 0x84, 1);
        let block = b.finish(Terminator::Exit(exit));
        let mut bus = PinBus::lending(&[1, 2]);
        let mut state = GuestState::default();
        assert_eq!(run_on(&block, &mut state, &mut bus), ExitKind::Code(0));
        let want = stored(stored(PinBus::new(&[1, 2]), &to), &[(0x1030, 8, 3)]);
        assert_eq!(
            (bus.pages[&1].clone(), bus.pages[&2].clone()),
            (want.pages[&1].clone(), want.pages[&2].clone())
        );
        assert_eq!((state.x[0], state.x[1]), (0x0807_0605_0403_0201, 3));
        // lent for 0x1010, again for 0x1020, again for 0x1030; the bus held each page alone when it wrote
        assert_eq!(
            (bus.loans, bus.returns, bus.reads, bus.holders.as_slice()),
            (3, 3, 1, [1].as_slice())
        );
    }

    #[test]
    fn a_lent_page_comes_back_when_its_slot_is_needed() {
        let other = 1 + TLB_SIZE as u64;
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        let low = b.konst(0x1010);
        let high = b.konst(other << 12 | 0x10);
        let (one, two, three) = (b.konst(1), b.konst(2), b.konst(3));
        b.push(Op::Store(8, low, one, site));
        b.push(Op::Store(8, high, two, site));
        let x0 = b.push(Op::Load(8, low, site));
        b.push(Op::Store(8, low, three, site));
        let x1 = b.push(Op::Load(8, high, site));
        let x2 = b.push(Op::Load(8, low, site));
        b.set(Reg::X(0), x0);
        b.set(Reg::X(1), x1);
        b.set(Reg::X(2), x2);
        let exit = exit_to(&mut b, 0, 0x84, 1);
        let block = b.finish(Terminator::Exit(exit));
        let mut bus = PinBus::lending(&[1, other]);
        let mut state = GuestState::default();
        assert_eq!(run_on(&block, &mut state, &mut bus), ExitKind::Code(0));
        assert_eq!(state.x[..3], [1, 2, 3]);
        assert_eq!((bus.value(0x1010, 8), bus.value(other << 12 | 0x10, 8)), (3, 2));
        assert_eq!(bus.loans, bus.returns);
        assert!(bus.holders.is_empty());
    }

    #[test]
    fn lent_pages_come_back_when_a_run_faults_or_panics() {
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        let low = b.konst(0x1010);
        let unmapped = b.konst(0x9000);
        let seven = b.konst(7);
        b.push(Op::Store(8, low, seven, site));
        let v = b.push(Op::Load(8, unmapped, site));
        b.set(Reg::X(0), v);
        let exit = exit_to(&mut b, 0, 0x84, 1);
        let faults = b.finish(Terminator::Exit(exit));
        let mut bus = PinBus::lending(&[1]);
        let mut state = GuestState::default();
        assert_eq!(run_on(&faults, &mut state, &mut bus), ExitKind::Fault);
        assert_eq!((bus.value(0x1010, 8), bus.loans, bus.returns), (7, 1, 1));

        let panics = stores(&[(0x1018, 8, 8), (0xDEAD, 8, 1)], &[]);
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&panics).unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rec.run(id, &mut state, &mut bus)));
        assert!(caught.is_err());
        assert_eq!((bus.value(0x1018, 8), bus.loans, bus.returns), (8, 2, 2));
    }

    #[test]
    fn a_lent_page_needs_no_call_to_be_checked_for_writing() {
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        let seven = b.konst(7);
        // the check before a pair store, three times: the page is not lent yet, then it is, then the span leaves it
        for va in [0x1010, 0x1020, 0x1ff8] {
            let addr = b.konst(va);
            b.push(Op::CheckWrite(16, addr, site));
            b.push(Op::Store(8, addr, seven, site));
        }
        let exit = exit_to(&mut b, 0, 0x84, 1);
        let block = b.finish(Terminator::Exit(exit));
        let mut bus = PinBus::lending(&[1, 2]);
        let mut state = GuestState::default();
        assert_eq!(run_on(&block, &mut state, &mut bus), ExitKind::Code(0));
        assert_eq!(bus.checks, 2);
        assert_eq!((bus.loans, bus.returns), (1, 1));
    }

    #[test]
    fn blocks_keep_the_routines_they_call_after_their_recompiler_is_gone() {
        let block = stores(&[(0x1010, 8, 9)], &[]);
        let mut first = Recompiler::new().unwrap();
        let id = first.compile(&block).unwrap();
        let mut set = BlockSet::default();
        first.swap_blocks(&mut set);
        // made before the first goes, so that its memory cannot land where the first one's was
        let mut second = Recompiler::new().unwrap();
        drop(first);
        second.swap_blocks(&mut set);
        let mut bus = PinBus::lending(&[1]);
        let mut state = GuestState::default();
        assert_eq!(second.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!(bus.value(0x1010, 8), 9);
    }

    #[test]
    fn a_page_the_bus_still_holds_is_not_written_directly() {
        let mut bus = PinBus::lending(&[1]);
        bus.keeps = true;
        let elsewhere = Rc::clone(&bus.pages[&1]);
        let mut state = GuestState::default();
        let block = stores(&[(0x1010, 8, 5)], &[(0x1010, 8)]);
        assert_eq!(run_on(&block, &mut state, &mut bus), ExitKind::Code(0));
        assert_eq!((state.x[0], bus.holders.len()), (5, 1), "the bus wrote it itself");
        assert_eq!(
            elsewhere[0x10],
            PinBus::new(&[1]).pages[&1][0x10],
            "what was shared did not change"
        );
    }

    /// A block that loads `(address, size)` into `X0`, `X1` and so on.
    fn loads(from: &[(u64, u8)]) -> ir::Block {
        let mut b = BlockBuilder::new();
        for (i, &(va, size)) in from.iter().enumerate() {
            let addr = b.konst(va);
            let v = b.push(Op::Load(size, addr, FaultSite { pc: 0x80, insns: 0 }));
            b.set(Reg::X(i as u8), v);
        }
        let exit = exit_to(&mut b, 0, 0x84, 1);
        b.finish(Terminator::Exit(exit))
    }

    #[test]
    fn a_held_page_is_read_without_calling_the_bus() {
        // every width, unaligned, up to the last bytes of the page, then one read that leaves it
        let from = [
            (0x1000, 8),
            (0x1003, 4),
            (0x1005, 2),
            (0x1007, 1),
            (0x1ff8, 8),
            (0x1ffc, 4),
            (0x1ffe, 2),
            (0x1fff, 1),
            (0x1ffd, 8),
        ];
        let mut bus = PinBus::new(&[1, 2]);
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&loads(&from)).unwrap();
        let mut state = GuestState::default();
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        for (i, (va, size)) in from.into_iter().enumerate() {
            assert_eq!(state.x[i], bus.value(va, size), "{size} bytes at {va:#x}");
        }
        assert_eq!((bus.pins, bus.reads), (1, 1));
        // nothing is held once the run is over
        assert_eq!(Rc::strong_count(&bus.pages[&1]), 1);
        // so the next run sees a page that was replaced, or gone
        bus.pages.insert(1, Rc::new([9; 4096]));
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!(state.x[3], 9);
        bus.pages.remove(&1);
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Fault);
    }

    #[test]
    fn a_page_is_let_go_before_the_bus_writes_it() {
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x80, insns: 0 };
        let low = b.konst(0x1ff8);
        let across = b.konst(0x1ffc);
        let high = b.konst(0x2000);
        let value = b.konst(0x0102_0304_0506_0708);
        // hold both pages, write across them, and read both again
        b.push(Op::Load(8, low, site));
        b.push(Op::Load(8, high, site));
        b.push(Op::Store(8, across, value, site));
        let x0 = b.push(Op::Load(8, low, site));
        let x1 = b.push(Op::Load(8, high, site));
        b.set(Reg::X(0), x0);
        b.set(Reg::X(1), x1);
        let exit = exit_to(&mut b, 0, 0x84, 1);
        let block = b.finish(Terminator::Exit(exit));
        let mut bus = PinBus::new(&[1, 2]);
        let mut state = GuestState::default();
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&block).unwrap();
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        assert_eq!((state.x[0], state.x[1]), (bus.value(0x1ff8, 8), bus.value(0x2000, 8)));
        assert_eq!(state.x[0] >> 32, 0x0506_0708);
        // held twice, let go for the write (only the bus had the page then), held twice again
        assert_eq!((bus.pins, bus.holders.as_slice()), (4, [1].as_slice()));
    }

    #[test]
    fn pages_that_share_a_table_slot_are_told_apart() {
        let other = 1 + TLB_SIZE as u64;
        let from = [
            (0x1010, 8),
            (other << 12 | 0x20, 8),
            (0x1030, 8),
            (other << 12 | 0x40, 8),
        ];
        let mut bus = PinBus::new(&[1, other]);
        let mut state = GuestState::default();
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&loads(&from)).unwrap();
        assert_eq!(rec.run(id, &mut state, &mut bus).kind, ExitKind::Code(0));
        for (i, (va, size)) in from.into_iter().enumerate() {
            assert_eq!(state.x[i], bus.value(va, size), "{va:#x}");
        }
        assert_eq!(Rc::strong_count(&bus.pages[&other]), 1);
    }

    #[test]
    fn alu_flags_and_conditional_exit() {
        let mut b = BlockBuilder::new();
        let x0 = b.get(Reg::X(0));
        let x1 = b.get(Reg::X(1));
        let sum = b.bin(BinOp::Add, Width::W32, x0, x1);
        b.set(Reg::X(2), sum);
        let f = b.push(Op::AddFlags(Width::W32, x0, x1));
        b.set(Reg::Nzcv, f);
        let cs = b.push(Op::Cond(0x2, f)); // CS
        let taken = exit_to(&mut b, 1, 0x100, 3);
        let not_taken = exit_to(&mut b, 2, 0x200, 3);
        let block = b.finish(Terminator::Branch {
            cond: cs,
            taken,
            not_taken,
        });

        let mut st = GuestState::default();
        st.x[0] = 0xFFFF_FFFF;
        st.x[1] = 1;
        let exit = run(block, &mut st, &mut TestBus::default());
        assert_eq!(st.x[2], 0);
        assert_eq!(st.nzcv, 0b0110 << 28, "Z and C set");
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(1),
                insns: 3
            }
        );
        assert_eq!(st.pc, 0x100);
    }

    #[test]
    fn division_never_traps() {
        let mut b = BlockBuilder::new();
        let x0 = b.get(Reg::X(0));
        let x1 = b.get(Reg::X(1));
        let x2 = b.get(Reg::X(2));
        let q0 = b.bin(BinOp::Udiv, Width::W64, x0, x1); // x1 = 0
        b.set(Reg::X(3), q0);
        let q1 = b.bin(BinOp::Sdiv, Width::W64, x0, x2); // MIN / -1
        b.set(Reg::X(4), q1);
        let q2 = b.bin(BinOp::Sdiv, Width::W32, x0, x2);
        b.set(Reg::X(5), q2);
        let e = exit_to(&mut b, 0, 0, 1);
        let mut st = GuestState::default();
        st.x[0] = i64::MIN as u64;
        st.x[2] = u64::MAX;
        st.x[3] = 7;
        run(b.finish(Terminator::Exit(e)), &mut st, &mut TestBus::default());
        assert_eq!(st.x[3], 0);
        assert_eq!(st.x[4], i64::MIN as u64);
        assert_eq!(st.x[5], 0, "low word of MIN is 0, 0 / -1 = 0");
    }

    #[test]
    fn load_store_and_precise_fault() {
        let mut b = BlockBuilder::new();
        let addr = b.konst(0x1008);
        let val = b.konst(0x1122_3344_5566_7788);
        b.push(Op::Store(8, addr, val, FaultSite { pc: 0x40, insns: 0 }));
        let ld = b.push(Op::Load(2, addr, FaultSite { pc: 0x44, insns: 1 }));
        b.set(Reg::X(0), ld);
        let bad = b.konst(0x0FFF);
        let ld2 = b.push(Op::Load(8, bad, FaultSite { pc: 0x48, insns: 2 }));
        b.set(Reg::X(1), ld2);
        let e = exit_to(&mut b, 0, 0x4C, 3);
        let mut st = GuestState::default();
        st.x[1] = 5;
        let mut bus = TestBus::default();
        let exit = run(b.finish(Terminator::Exit(e)), &mut st, &mut bus);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Fault,
                insns: 2
            }
        );
        assert_eq!(st.pc, 0x48);
        assert_eq!(st.x[0], 0x7788);
        assert_eq!(st.x[1], 5, "faulting load must not write its register");
        assert_eq!(bus.read(0x1008, 8), Ok(0x1122_3344_5566_7788));
    }

    #[test]
    fn store_to_code_stops_at_instruction_end() {
        let mut b = BlockBuilder::new();
        let addr = b.konst(0x2000);
        let one = b.konst(1);
        b.push(Op::Store(4, addr, one, FaultSite { pc: 0x10, insns: 0 }));
        b.set(Reg::X(9), one); // writeback-like update in the same instruction
        b.push(Op::EndInsn {
            next_pc: 0x14,
            insns: 1,
        });
        b.set(Reg::X(0), one);
        let e = exit_to(&mut b, 0, 0x18, 2);
        let mut st = GuestState::default();
        let exit = run(b.finish(Terminator::Exit(e)), &mut st, &mut TestBus::default());
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::CodeWritten,
                insns: 1
            }
        );
        assert_eq!((st.pc, st.x[9], st.x[0]), (0x14, 1, 0));
    }

    /// Two 8-byte stores behind a `CheckWrite` of all 16 bytes, as a 16-byte guest store is lowered.
    fn checked_store(addr: u64) -> ir::Block {
        let mut b = BlockBuilder::new();
        let site = FaultSite { pc: 0x44, insns: 1 };
        let lo = b.konst(addr);
        let hi = b.konst(addr + 8);
        let v = b.konst(0x1122_3344_5566_7788);
        b.set(Reg::X(9), v); // an earlier instruction
        b.push(Op::CheckWrite(16, lo, site));
        b.push(Op::Store(8, lo, v, site));
        b.push(Op::Store(8, hi, v, site));
        let e = exit_to(&mut b, 0, 0x48, 2);
        b.finish(Terminator::Exit(e))
    }

    #[test]
    fn check_write_faults_before_the_stores_after_it() {
        // Only the first half of the 16 bytes is in range.
        let mut st = GuestState::default();
        let mut bus = TestBus::default();
        let exit = run(checked_store(0x2FF8), &mut st, &mut bus);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Fault,
                insns: 1
            }
        );
        assert_eq!((st.pc, st.x[9]), (0x44, 0x1122_3344_5566_7788));
        assert!(bus.bytes.is_empty(), "the first half must not be written");

        let exit = run(checked_store(0x1FF8), &mut st, &mut bus);
        assert_eq!(exit.kind, ExitKind::Code(0));
        assert_eq!(bus.read(0x1FF8, 8), Ok(0x1122_3344_5566_7788));
        assert_eq!(bus.read(0x2000, 8), Ok(0x1122_3344_5566_7788));

        // A bus without `check_write` refuses, although its stores would succeed.
        let mut bus = BorrowedBus {
            page: Some(Box::new([0; 4096])),
            writable: true,
            holds_code: false,
        };
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&checked_store(0x1000)).unwrap();
        assert_eq!(rec.run(id, &mut st, &mut bus).kind, ExitKind::Fault);
        assert_eq!(bus.page.unwrap()[..16], [0; 16]);
    }

    #[test]
    fn store_if_writes_only_when_its_condition_holds() {
        for check_else in [false, true] {
            // if X0 != 0 { [X1] = 7 }; the monitor registers round-trip around it.
            let mut b = BlockBuilder::new();
            let cond = b.get(Reg::X(0));
            let addr = b.get(Reg::X(1));
            let value = b.konst(7);
            let tagged = b.get(Reg::ExclusiveAddr);
            b.set(Reg::ExclusiveSize, value);
            b.set(Reg::ExclusiveAddr, addr);
            b.set(Reg::X(3), tagged);
            b.push(Op::StoreIf {
                cond,
                size: 4,
                addr,
                value,
                check_else,
                site: FaultSite { pc: 0x40, insns: 0 },
            });
            b.push(Op::EndInsn {
                next_pc: 0x44,
                insns: 1,
            });
            b.set(Reg::X(2), value);
            let e = exit_to(&mut b, 0, 0x48, 2);
            let mut rec = Recompiler::new().unwrap();
            let id = rec.compile(&b.finish(Terminator::Exit(e))).unwrap();

            let ran = (ExitKind::Code(0), 2, 0x48, 7);
            let code_written = (ExitKind::CodeWritten, 1, 0x44, 0);
            let fault = (ExitKind::Fault, 0, 0x40, 0);
            for (x0, x1, expected, stored) in [
                (1, 0x1000, ran, 7),
                (u64::MAX, 0x1000, ran, 7),
                (0, 0x1000, ran, 0),
                (1, 0x2000, code_written, 7),
                (0, 0x2000, ran, 0), // nothing was written, so the block goes on
                (1, 0x0FFF, fault, 0),
                (0, 0x0FFF, if check_else { fault } else { ran }, 0),
            ] {
                let mut st = GuestState {
                    exclusive_addr: 5,
                    ..GuestState::default()
                };
                st.x[0] = x0;
                st.x[1] = x1;
                let mut bus = TestBus::default();
                let exit = rec.run(id, &mut st, &mut bus);
                let what = format!("check_else {check_else}, x0 {x0:#x}, x1 {x1:#x}");
                assert_eq!((exit.kind, exit.insns, st.pc, st.x[2]), expected, "{what}");
                assert_eq!((st.x[3], st.exclusive_addr, st.exclusive_size), (5, x1, 7), "{what}");
                assert_eq!(bus.read(x1, 4).unwrap_or(0), stored, "{what}");
            }
        }

        let mut b = BlockBuilder::new();
        let v = b.konst(0x1000);
        b.push(Op::StoreIf {
            cond: v,
            size: 3,
            addr: v,
            value: v,
            check_else: false,
            site: FaultSite { pc: 0, insns: 0 },
        });
        let e = exit_to(&mut b, 0, 0, 1);
        assert!(matches!(
            Recompiler::new().unwrap().compile(&b.finish(Terminator::Exit(e))),
            Err(CompileError::InvalidIr(_))
        ));
    }

    #[test]
    fn bus_panic_propagates_after_block_returns() {
        let mut b = BlockBuilder::new();
        let addr = b.konst(0xDEAD);
        b.push(Op::Store(1, addr, addr, FaultSite { pc: 0, insns: 0 }));
        let e = exit_to(&mut b, 0, 0, 1);
        let block = b.finish(Terminator::Exit(e));
        let r = std::panic::catch_unwind(|| run(block, &mut GuestState::default(), &mut TestBus::default()));
        assert!(r.is_err());
        let block = checked_store(0xDEAD);
        let r = std::panic::catch_unwind(|| run(block, &mut GuestState::default(), &mut TestBus::default()));
        assert!(r.is_err());
    }

    #[test]
    fn invalid_ir_is_rejected() {
        let mut b = BlockBuilder::new();
        let v = b.konst(1);
        let e = ExitTo {
            code: ir::RESERVED_CODES,
            pc: v,
            insns: 0,
            link: false,
        };
        let mut rec = Recompiler::new().unwrap();
        assert!(matches!(
            rec.compile(&b.finish(Terminator::Exit(e))),
            Err(CompileError::InvalidIr(_))
        ));

        let mut b = BlockBuilder::new();
        let addr = b.konst(0x1000);
        b.push(Op::CheckWrite(3, addr, FaultSite { pc: 0, insns: 0 }));
        let e = exit_to(&mut b, 0, 0, 1);
        assert!(matches!(
            rec.compile(&b.finish(Terminator::Exit(e))),
            Err(CompileError::InvalidIr(_))
        ));
    }

    #[test]
    fn removed_slots_are_reused() {
        let mut rec = Recompiler::new().unwrap();
        let mk = || {
            let mut b = BlockBuilder::new();
            let e = exit_to(&mut b, 0, 0, 0);
            b.finish(Terminator::Exit(e))
        };
        let a = rec.compile(&mk()).unwrap();
        rec.remove(a);
        assert!(rec.is_empty());
        assert_eq!(rec.compile(&mk()).unwrap(), a);
    }

    /// `x0 += 1`, then a linked exit to `next` (code 7). One guest instruction.
    fn counting_block(next: u64) -> ir::Block {
        let mut b = BlockBuilder::new();
        let x0 = b.get(Reg::X(0));
        let x0 = b.bin_imm(BinOp::Add, Width::W64, x0, 1);
        b.set(Reg::X(0), x0);
        let pc = b.konst(next);
        b.finish(Terminator::Exit(ExitTo {
            code: 7,
            pc,
            insns: 1,
            link: true,
        }))
    }

    #[test]
    fn linked_blocks_run_until_budget() {
        let mut rec = Recompiler::new().unwrap();
        let a = rec.compile(&counting_block(0x200)).unwrap();
        let b = rec.compile(&counting_block(0x200)).unwrap(); // loops on itself
        rec.link(a, 0x100);
        rec.link(b, 0x200);
        let mut st = GuestState::default();
        let exit = rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000);
        // Links are taken while `chained + 1 < 1000`, so 999 blocks link onward and the 1000th returns.
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 1_000
            }
        );
        assert_eq!((st.x[0], st.pc), (1_000, 0x200));
        assert_eq!(rec.links_taken(), 999);

        // Budget 0 (`run`) never links.
        let exit = rec.run(a, &mut st, &mut TestBus::default());
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 1
            }
        );
        assert_eq!(rec.links_taken(), 999);
    }

    #[test]
    fn removed_block_is_unlinked() {
        let mut rec = Recompiler::new().unwrap();
        let a = rec.compile(&counting_block(0x200)).unwrap();
        let b = rec.compile(&counting_block(0x300)).unwrap();
        rec.link(b, 0x200);
        rec.remove(b);
        let mut st = GuestState::default();
        let exit = rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 1
            }
        );
        assert_eq!((st.x[0], st.pc, rec.links_taken()), (1, 0x200, 0));

        // A new block in the reused slot is not reachable until linked again.
        let c = rec.compile(&counting_block(0x300)).unwrap();
        assert_eq!(c, b);
        assert_eq!(rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000).insns, 1);
        rec.link(c, 0x200);
        assert_eq!(rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000).insns, 2);
        rec.flush_links();
        assert_eq!(rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000).insns, 1);
    }

    #[test]
    fn a_set_put_aside_gives_back_room_once_its_blocks_are_gone() {
        let mut rec = Recompiler::new().unwrap();
        let ids: Vec<_> = (0..3).map(|_| rec.compile(&counting_block(0x200)).unwrap()).collect();
        rec.remove(ids[0]);
        assert_eq!((rec.len(), rec.slots()), (2, 3), "the last block still has its place");
        rec.remove(ids[1]);
        rec.remove(ids[2]);
        assert_eq!((rec.len(), rec.slots()), (0, 0));
        rec.set.blocks.reserve(100_000);
        rec.set.linked_pc.reserve(100_000);
        rec.set.free.reserve(100_000);
        let mut aside = BlockSet::default();
        rec.swap_blocks(&mut aside);
        let room = [
            &aside.blocks.capacity(),
            &aside.linked_pc.capacity(),
            &aside.free.capacity(),
        ];
        assert!(room.iter().all(|&&room| room <= 1024), "{room:?}");
    }

    #[test]
    fn a_block_never_links_into_another_set() {
        let mut rec = Recompiler::new().unwrap();
        let run = |rec: &mut Recompiler, id| {
            let mut st = GuestState::default();
            let exit = rec.run_linked(id, &mut st, &mut TestBus::default(), 1_000);
            (exit.insns, st.pc)
        };
        let a = rec.compile(&counting_block(0x200)).unwrap();
        let b = rec.compile(&counting_block(0x300)).unwrap();
        rec.link(b, 0x200);
        assert_eq!(run(&mut rec, a), (2, 0x300));

        // the same guest code in another address space, where nothing is compiled at 0x200
        let mut other = BlockSet::default();
        rec.swap_blocks(&mut other);
        assert!(rec.is_empty());
        let c = rec.compile(&counting_block(0x200)).unwrap();
        assert_eq!(run(&mut rec, c), (1, 0x200));

        // back in the first one the link is still there, and gone once its block is
        rec.swap_blocks(&mut other);
        drop(other);
        assert_eq!((rec.len(), run(&mut rec, a)), (2, (2, 0x300)));
        rec.remove(b);
        assert_eq!(run(&mut rec, a), (1, 0x200));
    }

    #[test]
    fn indirect_exit_links_through_runtime_pc() {
        let mut rec = Recompiler::new().unwrap();
        // `x0 += 1`, then a linked exit to the pc held in X1 (like `BR X1` / `RET`).
        let mut b = BlockBuilder::new();
        let x0 = b.get(Reg::X(0));
        let x0 = b.bin_imm(BinOp::Add, Width::W64, x0, 1);
        b.set(Reg::X(0), x0);
        let pc = b.get(Reg::X(1));
        let a = rec
            .compile(&b.finish(Terminator::Exit(ExitTo {
                code: 3,
                pc,
                insns: 1,
                link: true,
            })))
            .unwrap();
        let target = rec.compile(&counting_block(0x5000)).unwrap();
        rec.link(target, 0x4000);
        let mut st = GuestState::default();

        st.x[1] = 0x4000;
        let exit = rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 2
            }
        );
        assert_eq!((st.x[0], st.pc), (2, 0x5000));

        // Same slot, different pc (0x4000 + 4 * LINK_SIZE), and a misaligned pc: both miss.
        for miss in [0x4000 + 4 * LINK_SIZE as u64, 0x4002, u64::MAX] {
            st.x[1] = miss;
            let exit = rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000);
            assert_eq!(
                exit,
                Exit {
                    kind: ExitKind::Code(3),
                    insns: 1
                }
            );
            assert_eq!(st.pc, miss);
        }
        assert_eq!(rec.links_taken(), 1);
    }

    #[test]
    fn self_loop_runs_in_registers_until_budget() {
        let mut rec = Recompiler::new().unwrap();
        let mut block = counting_block(0x200);
        block.set_entry_pc(0x200);
        // Not in the link table: the loop back to its own pc needs no table entry.
        let id = rec.compile(&block).unwrap();
        let mut st = GuestState::default();
        let exit = rec.run_linked(id, &mut st, &mut TestBus::default(), 500);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 500
            }
        );
        assert_eq!((st.x[0], st.pc, rec.links_taken()), (500, 0x200, 499));
        // `run` (budget 0) never loops.
        assert_eq!(rec.run(id, &mut st, &mut TestBus::default()).insns, 1);
        assert_eq!(st.x[0], 501);
    }

    #[test]
    fn fault_inside_self_loop_is_precise() {
        // 0x200: x1 += 8; 0x204: x0 = [x1]; b 0x200
        let mut b = BlockBuilder::new();
        let x1 = b.get(Reg::X(1));
        let x1 = b.bin_imm(BinOp::Add, Width::W64, x1, 8);
        b.set(Reg::X(1), x1);
        let v = b.push(Op::Load(8, x1, FaultSite { pc: 0x204, insns: 1 }));
        b.set(Reg::X(0), v);
        let pc = b.konst(0x200);
        let mut block = b.finish(Terminator::Exit(ExitTo {
            code: 0,
            pc,
            insns: 2,
            link: true,
        }));
        block.set_entry_pc(0x200);
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile(&block).unwrap();
        let mut st = GuestState::default();
        st.x[0] = 0x55;
        st.x[1] = 0x2FE8; // loads at 0x2FF0, 0x2FF8, then 0x3000 faults (bus ends at 0x3000)
        let exit = rec.run_linked(id, &mut st, &mut TestBus::default(), 1_000);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Fault,
                insns: 5
            }
        );
        assert_eq!(
            (st.x[1], st.pc, st.x[0]),
            (0x3000, 0x204, 0),
            "x0 holds the last good load"
        );
    }

    #[test]
    fn region_loops_across_blocks_without_the_table() {
        // 0x100 -> 0x200 -> 0x100 ..., compiled as one region and never put in the link table.
        let mut a = counting_block(0x200);
        a.set_entry_pc(0x100);
        let mut b = counting_block(0x100);
        b.set_entry_pc(0x200);
        let mut rec = Recompiler::new().unwrap();
        let id = rec.compile_region(&[a.clone(), b.clone()]).unwrap();
        let mut st = GuestState::default();
        let exit = rec.run_linked(id, &mut st, &mut TestBus::default(), 301);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(7),
                insns: 301
            }
        );
        assert_eq!(
            (st.x[0], st.pc, rec.links_taken()),
            (301, 0x200, 300),
            "ends after an a-block, heading to b"
        );

        // Regions need an entry pc on every block, and distinct ones.
        let mut plain = counting_block(0x100);
        assert!(matches!(
            rec.compile_region(&[a.clone(), plain.clone()]),
            Err(CompileError::InvalidIr(_))
        ));
        plain.set_entry_pc(0x100);
        assert!(matches!(
            rec.compile_region(&[a, plain]),
            Err(CompileError::InvalidIr(_))
        ));
        assert!(matches!(rec.compile_region(&[]), Err(CompileError::InvalidIr(_))));
    }

    #[test]
    fn fault_after_link_counts_all_blocks() {
        let mut rec = Recompiler::new().unwrap();
        let a = rec.compile(&counting_block(0x200)).unwrap();
        let mut b = BlockBuilder::new();
        let bad = b.konst(0x0FFF);
        let v = b.push(Op::Load(8, bad, FaultSite { pc: 0x200, insns: 0 }));
        b.set(Reg::X(1), v);
        let pc = b.konst(0x204);
        let faulting = rec
            .compile(&b.finish(Terminator::Exit(ExitTo {
                code: 0,
                pc,
                insns: 1,
                link: false,
            })))
            .unwrap();
        rec.link(faulting, 0x200);
        let mut st = GuestState::default();
        let exit = rec.run_linked(a, &mut st, &mut TestBus::default(), 1_000);
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Fault,
                insns: 1
            }
        );
        assert_eq!((st.x[0], st.pc), (1, 0x200));
    }

    #[test]
    fn host_is_supported_on_ci_targets() {
        assert!(host_arch().is_some());
    }

    #[test]
    fn fp_ops_and_v_registers_run() {
        let mut b = BlockBuilder::new();
        let d1 = b.get(ir::Reg::VLo(1));
        let d2 = b.get(ir::Reg::VLo(2));
        let sum = b.push(ir::Op::FpBin(ir::FpBinOp::Fadd, ir::FpWidth::F64, d1, d2));
        b.set(ir::Reg::VLo(0), sum);
        let zero = b.konst(0);
        b.set(ir::Reg::VHi(0), zero);

        // FCMP d1 vs d2 (12.5 vs 29.5 => less => 0x8000_0000)
        let flags = b.push(ir::Op::FpCompare(ir::FpWidth::F64, d1, d2));
        b.set(ir::Reg::Nzcv, flags);

        let e = exit_to(&mut b, 0, 0x1000, 2);
        let block = b.finish(Terminator::Exit(e));

        let mut st = GuestState::default();
        st.v[1] = 12.5f64.to_bits() as u128;
        st.v[2] = 29.5f64.to_bits() as u128;

        let exit = run(block, &mut st, &mut TestBus::default());
        assert_eq!(
            exit,
            Exit {
                kind: ExitKind::Code(0),
                insns: 2
            }
        );
        assert_eq!(f64::from_bits(st.v[0] as u64), 42.0);
        assert_eq!(st.v[0] >> 64, 0);
        assert_eq!(st.nzcv, 0x8000_0000);
    }

    /// Arm `FPMulAdd`: a quiet-NaN addend with inf * 0 gives the default NaN, not the addend.
    #[test]
    fn fused_multiply_add_nan_rules() {
        for (width, dn, inf, one, sign) in [
            (
                ir::FpWidth::F32,
                0x7fc0_0000u64,
                0x7f80_0000u64,
                0x3f80_0000u64,
                1u64 << 31,
            ),
            (
                ir::FpWidth::F64,
                0x7ff8_0000_0000_0000,
                0x7ff0_0000_0000_0000,
                0x3ff0_0000_0000_0000,
                1 << 63,
            ),
        ] {
            let mut b = BlockBuilder::new();
            let n = b.get(ir::Reg::VLo(0));
            let m = b.get(ir::Reg::VLo(1));
            let a = b.get(ir::Reg::VLo(2));
            let r = b.push(ir::Op::FpFma(width, n, m, a));
            b.set(ir::Reg::VLo(3), r);
            let e = exit_to(&mut b, 0, 0x1000, 1);
            let mut rec = Recompiler::new().unwrap();
            let id = rec.compile(&b.finish(Terminator::Exit(e))).unwrap();

            let qnan = dn | 2;
            let snan = inf | 3;
            for (n, m, a, expected) in [
                (inf, 0, qnan, dn),
                (0, inf, qnan, dn),
                (inf | sign, sign, qnan | sign, dn),
                (sign, inf | sign, qnan, dn),
                (inf, 0, one, dn),
                (inf, 0, snan, snan | dn), // a signalling addend is quieted, not replaced
                (inf, one, qnan, qnan),    // no inf * 0: the addend's payload survives
                (0, one, qnan, qnan),
                (inf, dn | 1, qnan, qnan),
                (snan, 0, qnan, snan | dn),
            ] {
                let mut st = GuestState::default();
                st.v[0] = n as u128;
                st.v[1] = m as u128;
                st.v[2] = a as u128;
                rec.run(id, &mut st, &mut TestBus::default());
                assert_eq!(st.v[3], expected as u128, "{width:?}: {n:#x} * {m:#x} + {a:#x}");
            }
        }
    }
}
