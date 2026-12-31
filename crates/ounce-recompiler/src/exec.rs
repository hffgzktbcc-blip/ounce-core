//! Executable memory for generated host code. This is the only module in the workspace that may
//! contain `unsafe` (see AGENTS.md, "Unsafe Boundary", and docs/design/m4-native-jit.md section 6).
//!
//! W^X: a buffer is writable while code is copied in, then sealed read+execute and never made
//! writable again. Per host:
//! - macOS on Apple Silicon: `MAP_JIT` mapping; writes are enabled for the current thread only with
//!   `pthread_jit_write_protect_np(0)` and disabled again before the code runs. The kernel requires
//!   `MAP_JIT` regions to be mapped RWX; the per-thread toggle is what enforces W^X.
//! - Other Unix: `mmap` read+write, then `mprotect` read+execute.
//! - Windows: `VirtualAlloc` read+write, then `VirtualProtect` execute+read.
//!
//! The instruction cache is synchronised after every seal on hosts that need it.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;

use crate::{GuestState, LentBytes, MemFault, MemoryBus, PageBytes, WriteEffect};

pub const TLB_SIZE: usize = 512;
pub const TLB_MASK: u64 = (TLB_SIZE as u64) - 1;
/// [`TlbEntry::flags`] of a page held for reading, and of one the bus lent for writing.
pub(crate) const HELD: u32 = 1;
pub(crate) const LENT: u32 = 3;

/// A slot of the direct-mapped table of held pages (memory plan B): generated code reads through it.
/// `#[repr(C)]` so Cranelift lowering can inspect fields by fixed byte offset.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TlbEntry {
    /// Guest page number (VA >> 12). If invalid or unmapped, `u64::MAX`.
    pub page_tag: u64,
    /// Host address of the page's bytes, good only while the run that filled the slot holds them.
    pub host_base: u64,
    /// Bit 0: generated code may read the bytes. Bit 1: it may write them too.
    pub flags: u32,
    pub _pad: u32,
}

impl Default for TlbEntry {
    fn default() -> Self {
        Self {
            page_tag: u64::MAX,
            host_base: 0,
            flags: 0,
            _pad: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    /// The code to seal was empty.
    Empty,
    /// An OS call failed. Holds the call name and the OS error code.
    Os(&'static str, i32),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::Empty => write!(f, "no code to seal"),
            ExecError::Os(call, code) => write!(f, "{call} failed (OS error {code})"),
        }
    }
}

impl std::error::Error for ExecError {}

fn last_os_error(call: &'static str) -> ExecError {
    ExecError::Os(call, std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
}

/// A sealed, read+execute copy of some host machine code.
pub struct ExecBuffer {
    ptr: *mut u8,
    /// Mapped size, a whole number of pages.
    mapped: usize,
}

impl ExecBuffer {
    /// Maps fresh memory, copies `code` into it and seals it read+execute.
    pub fn seal(code: &[u8]) -> Result<Self, ExecError> {
        if code.is_empty() {
            return Err(ExecError::Empty);
        }
        let page = os::page_size();
        let mapped = code.len().div_ceil(page) * page;
        let ptr = os::map(mapped)?;
        let buffer = ExecBuffer { ptr, mapped };
        os::write_and_seal(buffer.ptr, buffer.mapped, code)?;
        Ok(buffer)
    }

    /// Calls the code at the start of the buffer as `extern "C" fn() -> u64`.
    ///
    /// # Safety
    /// The buffer must hold a complete function for the host architecture that follows the host C
    /// calling convention, takes no arguments, returns a 64-bit integer, and touches no memory or
    /// registers it does not own under that convention.
    pub unsafe fn call_u64(&self) -> u64 {
        // SAFETY: `ptr` is the start of a live read+execute mapping that `seal` filled and whose
        // instruction cache was synchronised; the caller guarantees it holds a valid function of
        // this signature.
        let f: extern "C" fn() -> u64 = unsafe { std::mem::transmute(self.ptr) };
        f()
    }
}

impl Drop for ExecBuffer {
    fn drop(&mut self) {
        os::unmap(self.ptr, self.mapped);
    }
}

// --- Translated guest blocks (step 2). ---

/// Entries in the block link table (docs/design/m4-native-linking.md), direct-mapped by
/// `(guest_pc >> 2) & LINK_MASK`.
pub const LINK_SIZE: usize = 4096;
pub const LINK_MASK: u64 = (LINK_SIZE as u64) - 1;

/// One link-table entry: generated code at a linked exit to `guest_pc` tail-calls `host_entry`.
/// `#[repr(C)]`: generated code reads it by fixed offset. An empty entry has `guest_pc == u64::MAX`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkEntry {
    pub guest_pc: u64,
    pub host_entry: u64,
}

impl Default for LinkEntry {
    fn default() -> Self {
        Self {
            guest_pc: u64::MAX,
            host_entry: 0,
        }
    }
}

/// The bytes a slot of [`Held`] keeps live.
enum HeldPage {
    /// Held for reading ([`MemoryBus::pin_page`]): kept only so that the bytes stay alive.
    Pinned(#[allow(dead_code)] Rc<dyn PageBytes>),
    /// Lent for writing ([`MemoryBus::lend_page`]): this is the only reference, and the bus gets it back.
    Lent(Rc<dyn LentBytes>),
}

/// The pages a run holds, and the table generated code reads and writes them through. A slot with a tag always has its
/// page's bytes held, so the address in it is live.
pub(crate) struct Held {
    /// `Cell`s: generated code reads the table through a shared reference while the memory trampolines change it.
    table: Box<[Cell<TlbEntry>; TLB_SIZE]>,
    pages: Box<[Option<HeldPage>; TLB_SIZE]>,
    /// One bit for each slot filled since the last [`Held::release_all`].
    filled: [u64; TLB_SIZE / 64],
}

impl Held {
    pub(crate) fn new() -> Self {
        Held {
            table: Box::new(std::array::from_fn(|_| Cell::new(TlbEntry::default()))),
            pages: Box::new(std::array::from_fn(|_| None)),
            filled: [0; TLB_SIZE / 64],
        }
    }

    /// Puts `page` in the slot of `page_num`, whose bytes are at `host_base`, letting go of what was there.
    fn fill(&mut self, page_num: u64, host_base: u64, flags: u32, page: HeldPage, bus: &mut dyn MemoryBus) {
        let slot = (page_num & TLB_MASK) as usize;
        self.vacate(slot, bus);
        self.pages[slot] = Some(page);
        self.table[slot].set(TlbEntry {
            page_tag: page_num,
            host_base,
            flags,
            _pad: 0,
        });
        self.filled[slot / 64] |= 1 << (slot % 64);
    }

    /// Holds `bytes` for reading.
    fn pin(&mut self, page_num: u64, bytes: Rc<dyn PageBytes>, bus: &mut dyn MemoryBus) {
        let host_base = bytes.bytes().as_ptr() as u64;
        self.fill(page_num, host_base, HELD, HeldPage::Pinned(bytes), bus);
    }

    /// Stores `value` at `offset` of the page the bus lent, and keeps it for generated code to use. Hands the page
    /// back, unchanged, if something else holds it.
    fn lend(
        &mut self,
        page_num: u64,
        mut page: Rc<dyn LentBytes>,
        offset: usize,
        size: usize,
        value: u64,
        bus: &mut dyn MemoryBus,
    ) -> Result<(), Rc<dyn LentBytes>> {
        let Some(unique) = Rc::get_mut(&mut page) else {
            return Err(page);
        };
        let bytes = unique.bytes_mut();
        store(&mut bytes[offset..offset + size], value);
        // taken last: a later borrow of the bytes through the reference would end the address's claim to them
        let host_base = bytes.as_mut_ptr() as u64;
        self.fill(page_num, host_base, LENT, HeldPage::Lent(page), bus);
        Ok(())
    }

    /// Empties a slot, handing a lent page back to the bus.
    fn vacate(&mut self, slot: usize, bus: &mut dyn MemoryBus) {
        let page_num = self.table[slot].get().page_tag;
        // first, so that the slot never names a page that is let go
        self.table[slot].set(TlbEntry::default());
        if let Some(HeldPage::Lent(page)) = self.pages[slot].take() {
            bus.return_page(page_num, page);
        }
    }

    /// Lets go of `page_num`, if it is held.
    fn release(&mut self, page_num: u64, bus: &mut dyn MemoryBus) {
        let slot = (page_num & TLB_MASK) as usize;
        if self.table[slot].get().page_tag == page_num {
            self.vacate(slot, bus);
        }
    }

    pub(crate) fn release_all(&mut self, bus: &mut dyn MemoryBus) {
        for word in 0..self.filled.len() {
            while self.filled[word] != 0 {
                let slot = word * 64 + self.filled[word].trailing_zeros() as usize;
                self.filled[word] &= self.filled[word] - 1;
                self.vacate(slot, bus);
            }
        }
    }
}

/// What generated block code gets as its second argument: the caller's memory bus, plus room for
/// a panic raised inside it, which is carried across the generated frames and resumed afterwards.
/// Generated code also reads `links` and `budget` and updates `chained_insns` and `links_taken`
/// (by `offset_of!`) when it jumps from one block to the next, and reads `table` for its loads.
pub(crate) struct CallCtx<'a> {
    pub(crate) bus: &'a mut dyn MemoryBus,
    pub(crate) panic: Option<Box<dyn std::any::Any + Send>>,
    /// The start of `held`'s table.
    pub(crate) table: *const Cell<TlbEntry>,
    pub(crate) held: &'a mut Held,
    /// Start of the `LINK_SIZE`-entry link table, borrowed for the run.
    pub(crate) links: *const LinkEntry,
    /// Guest instructions completed by blocks that jumped on to another block in this run.
    pub(crate) chained_insns: u64,
    /// A block links onward only while `chained_insns + its insns < budget`.
    pub(crate) budget: u64,
    /// Links taken in this run.
    pub(crate) links_taken: u64,
}

/// What one run through the trampoline did.
pub(crate) struct RunResult {
    /// Packed exit word of the last block (`code | insns << 32`).
    pub(crate) word: u64,
    pub(crate) chained_insns: u64,
    pub(crate) links_taken: u64,
}

/// Status codes the memory trampolines return to generated code.
pub(crate) const MEM_OK: u32 = 0;
pub(crate) const MEM_FAULT: u32 = 1;
pub(crate) const MEM_CODE_WRITTEN: u32 = 2;

/// The little-endian value of 1, 2, 4 or 8 bytes. Each width is its own fixed-size copy: a copy of a length known only
/// at run time calls `memcpy`, which costs more than the access.
#[inline(always)]
fn load(bytes: &[u8]) -> u64 {
    match *bytes {
        [a] => u64::from(a),
        [a, b] => u64::from(u16::from_le_bytes([a, b])),
        [a, b, c, d] => u64::from(u32::from_le_bytes([a, b, c, d])),
        [a, b, c, d, e, f, g, h] => u64::from_le_bytes([a, b, c, d, e, f, g, h]),
        _ => unreachable!("an access is 1, 2, 4 or 8 bytes"),
    }
}

/// Stores the low `bytes.len()` bytes of `value`, little-endian (see [`load`]).
#[inline(always)]
fn store(bytes: &mut [u8], value: u64) {
    match bytes.len() {
        1 => bytes[0] = value as u8,
        2 => bytes.copy_from_slice(&(value as u16).to_le_bytes()),
        4 => bytes.copy_from_slice(&(value as u32).to_le_bytes()),
        8 => bytes.copy_from_slice(&value.to_le_bytes()),
        _ => unreachable!("an access is 1, 2, 4 or 8 bytes"),
    }
}

/// `extern "C" fn(ctx, va, size, out) -> status`: reads through the bus into `*out`.
extern "C" fn mem_read(ctx: *mut CallCtx<'_>, va: u64, size: u32, out: *mut u64) -> u32 {
    // SAFETY: generated code passes the `CallCtx` pointer that `run_block` handed it (live and
    // exclusively borrowed for the call) and a pointer to its own 8-byte, 8-aligned stack slot.
    let (ctx, out) = unsafe { (&mut *ctx, &mut *out) };
    if ctx.panic.is_some() {
        return MEM_FAULT;
    }
    if !matches!(size, 1 | 2 | 4 | 8) {
        return MEM_FAULT;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let offset = (va & 0xfff) as usize;
        if offset + size as usize <= 4096 {
            if let Some(page) = ctx.bus.pin_page(va >> 12) {
                let value = load(&page.bytes()[offset..offset + size as usize]);
                ctx.held.pin(va >> 12, page, ctx.bus);
                return Ok(value);
            }
            if let Some(mapping) = ctx.bus.query_page_read(va >> 12)
                && mapping.read
            {
                return Ok(load(&mapping.data[offset..offset + size as usize]));
            }
        } else {
            // The bus reads both pages: it gets back any it lent.
            ctx.held.release(va >> 12, ctx.bus);
            ctx.held.release(va.wrapping_add(u64::from(size) - 1) >> 12, ctx.bus);
        }
        ctx.bus.read(va, size as u8)
    }));
    match result {
        Ok(Ok(value)) => {
            *out = value;
            MEM_OK
        }
        Ok(Err(MemFault)) => MEM_FAULT,
        Err(payload) => {
            ctx.panic = Some(payload);
            MEM_FAULT
        }
    }
}

/// `extern "C" fn(ctx, va, size, value) -> status`: writes through the bus.
extern "C" fn mem_write(ctx: *mut CallCtx<'_>, va: u64, size: u32, value: u64) -> u32 {
    // SAFETY: as in `mem_read`.
    let ctx = unsafe { &mut *ctx };
    if ctx.panic.is_some() {
        return MEM_FAULT;
    }
    if !matches!(size, 1 | 2 | 4 | 8) {
        return MEM_FAULT;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // Let go of the pages before the bus writes them: it need not copy them to keep them for this run, and it
        // gets back any it lent.
        ctx.held.release(va >> 12, ctx.bus);
        ctx.held.release(va.wrapping_add(u64::from(size) - 1) >> 12, ctx.bus);
        let offset = (va & 0xfff) as usize;
        if offset + size as usize <= 4096 {
            if let Some(page) = ctx.bus.lend_page(va >> 12) {
                match ctx.held.lend(va >> 12, page, offset, size as usize, value, ctx.bus) {
                    Ok(()) => return Ok(WriteEffect::Done),
                    Err(page) => ctx.bus.return_page(va >> 12, page),
                }
            }
            if let Some(mapping) = ctx.bus.query_page(va >> 12)
                && mapping.write
                && !mapping.holds_code
            {
                store(&mut mapping.data[offset..offset + size as usize], value);
                return Ok(WriteEffect::Done);
            }
        }
        ctx.bus.write(va, size as u8, value)
    }));
    match result {
        Ok(Ok(WriteEffect::Done)) => MEM_OK,
        Ok(Ok(WriteEffect::CodeWritten)) => MEM_CODE_WRITTEN,
        Ok(Err(MemFault)) => MEM_FAULT,
        Err(payload) => {
            ctx.panic = Some(payload);
            MEM_FAULT
        }
    }
}

/// `extern "C" fn(ctx, va, size, unused) -> status`: asks the bus whether a write would fault. It has
/// the signature of `mem_write` so that generated code needs only one.
extern "C" fn mem_check_write(ctx: *mut CallCtx<'_>, va: u64, size: u32, _unused: u64) -> u32 {
    // SAFETY: as in `mem_read`.
    let ctx = unsafe { &mut *ctx };
    if ctx.panic.is_some() {
        return MEM_FAULT;
    }
    if !matches!(size, 1 | 2 | 4 | 8 | 16) {
        return MEM_FAULT;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.bus.check_write(va, size as u8)));
    match result {
        Ok(Ok(())) => MEM_OK,
        Ok(Err(MemFault)) => MEM_FAULT,
        Err(payload) => {
            ctx.panic = Some(payload);
            MEM_FAULT
        }
    }
}

/// Addresses of the memory trampolines, embedded as constants in generated code.
pub(crate) fn mem_read_addr() -> u64 {
    mem_read as extern "C" fn(*mut CallCtx<'_>, u64, u32, *mut u64) -> u32 as usize as u64
}

pub(crate) fn mem_write_addr() -> u64 {
    mem_write as extern "C" fn(*mut CallCtx<'_>, u64, u32, u64) -> u32 as usize as u64
}

pub(crate) fn mem_check_write_addr() -> u64 {
    mem_check_write as extern "C" fn(*mut CallCtx<'_>, u64, u32, u64) -> u32 as usize as u64
}

/// Sealed host code for one guest block. Only `backend::compile` creates these.
pub(crate) struct BlockCode {
    buffer: ExecBuffer,
    /// The routines the code calls. A set of blocks can outlive the [`crate::Recompiler`] that compiled it, so each
    /// block keeps them.
    _stubs: Rc<Stubs>,
}

impl BlockCode {
    /// Wraps code produced by the backend.
    ///
    /// The code must be a Cranelift `tail`-convention `fn(*mut GuestState, *mut CallCtx) -> u64`
    /// that only reads and writes the `GuestState` fields and the `CallCtx` link fields, reads the `CallCtx` table and,
    /// for a slot whose tag is the page of the address, bytes inside that page at its `host_base`, calls `mem_read`
    /// or a [`Stub`] with its context pointer, and either returns or tail-calls the
    /// `host_entry` of a matching link-table entry with the same two arguments.
    /// `backend::compile` is the only caller and emits exactly that, calling the routines of `stubs`.
    pub(crate) fn new(code: &[u8], stubs: Rc<Stubs>) -> Result<Self, ExecError> {
        Ok(BlockCode {
            buffer: ExecBuffer::seal(code)?,
            _stubs: stubs,
        })
    }

    /// Host address of the block's entry, for the link table.
    pub(crate) fn entry(&self) -> u64 {
        self.buffer.ptr as u64
    }
}

/// A routine with the signature of `mem_write` that block code calls for stores and write checks.
/// Only `backend::compile_stubs` creates these.
pub(crate) struct Stub {
    buffer: ExecBuffer,
}

impl Stub {
    /// The code must be an `extern "C" fn(*mut CallCtx, u64, u32, u64) -> u32` that reads the `CallCtx` table and,
    /// for a slot lent for the page of the address, stores at most its own access size inside that page at its
    /// `host_base`, and otherwise returns what `mem_write` or `mem_check_write` returns for the same arguments.
    pub(crate) fn new(code: &[u8]) -> Result<Self, ExecError> {
        Ok(Stub {
            buffer: ExecBuffer::seal(code)?,
        })
    }

    fn address(&self) -> u64 {
        self.buffer.ptr as u64
    }
}

/// The routines for stores of 1, 2, 4 and 8 bytes, and for write checks of those and of 16.
pub(crate) struct Stubs {
    pub(crate) store: [Stub; 4],
    pub(crate) check: [Stub; 5],
}

impl Stubs {
    /// The address of the routine for a store of `size` bytes.
    pub(crate) fn store(&self, size: u8) -> u64 {
        self.store[size.trailing_zeros() as usize].address()
    }

    /// The address of the routine that checks a write of `size` bytes.
    pub(crate) fn check(&self, size: u8) -> u64 {
        self.check[size.trailing_zeros() as usize].address()
    }
}

/// The only way from Rust into block code: an `extern "C" fn(entry, state, ctx) -> u64` that
/// calls `entry` with the `tail` convention. Only `backend::compile_trampoline` creates these.
pub(crate) struct Trampoline {
    buffer: ExecBuffer,
}

impl Trampoline {
    pub(crate) fn new(code: &[u8]) -> Result<Self, ExecError> {
        Ok(Trampoline {
            buffer: ExecBuffer::seal(code)?,
        })
    }

    /// Runs `block` on `state` with `bus`. Linked blocks may run after it, while `budget` allows.
    ///
    /// Every non-empty entry of `links` must point at the entry of a live `BlockCode`; the owner
    /// (`Recompiler`) clears an entry before freeing the code it points to.
    pub(crate) fn run(
        &self,
        block: &BlockCode,
        state: &mut GuestState,
        bus: &mut dyn MemoryBus,
        held: &mut Held,
        links: &[LinkEntry; LINK_SIZE],
        budget: u64,
    ) -> RunResult {
        let mut ctx = CallCtx {
            bus,
            panic: None,
            table: held.table.as_ptr(),
            held,
            links: links.as_ptr(),
            chained_insns: 0,
            budget,
            links_taken: 0,
        };
        // SAFETY: `Trampoline::new` and `BlockCode::new` document the functions these buffers
        // hold. `block` is live for the call; every block reachable through `links` is live
        // (caller contract above) and `links` is borrowed, so no entry changes during the run.
        // Both pointers come from live exclusive borrows that outlive the call; the memory
        // trampolines never unwind.
        //
        // Generated code also reads and writes guest bytes through the table. A slot with a tag holds a
        // counted reference to its page (`Held::fill`), so the bytes are not freed while it is set. A
        // pinned page is not changed either: nothing can reach it mutably while that reference lives. A
        // lent page is stored to only when the slot says so, and its reference is the only one
        // (`Held::lend`), so nothing else reads or writes those bytes until the slot gives them back.
        // Only the memory trampolines, which clear a slot before letting its page go, run during the call.
        let word = unsafe {
            let f: extern "C" fn(u64, *mut GuestState, *mut CallCtx<'_>) -> u64 = std::mem::transmute(self.buffer.ptr);
            f(block.entry(), state, &mut ctx)
        };
        let CallCtx {
            bus,
            panic,
            chained_insns,
            links_taken,
            held,
            ..
        } = ctx;
        // no page stays held or lent, and no address stays in the table, once the run is over
        held.release_all(bus);
        if let Some(payload) = panic {
            std::panic::resume_unwind(payload);
        }
        RunResult {
            word,
            chained_insns,
            links_taken,
        }
    }
}

// --- Self-test code: the only generated code the crate runs in step 1. ---

/// Host machine code for `fn() -> u64 { value }`, followed by `pad_nops` no-op instructions placed
/// before it. `value` must fit in 16 bits (aarch64 `MOVZ`) / 32 bits (x86_64 `MOV r32`).
pub(crate) fn return_constant_code(value: u16, pad_nops: usize) -> Option<Vec<u8>> {
    let mut code = Vec::new();
    if cfg!(target_arch = "aarch64") {
        for _ in 0..pad_nops {
            code.extend_from_slice(&0xD503_201Fu32.to_le_bytes()); // nop
        }
        code.extend_from_slice(&(0xD280_0000u32 | (value as u32) << 5).to_le_bytes()); // movz x0, #value
        code.extend_from_slice(&0xD65F_03C0u32.to_le_bytes()); // ret
    } else if cfg!(target_arch = "x86_64") {
        code.extend(std::iter::repeat_n(0x90u8, pad_nops)); // nop
        code.push(0xB8); // mov eax, imm32 (zero-extends into rax)
        code.extend_from_slice(&(value as u32).to_le_bytes());
        code.push(0xC3); // ret
    } else {
        return None;
    }
    Some(code)
}

pub(crate) fn run_return_constant(value: u16, pad_nops: usize) -> Result<u64, crate::SelfTestError> {
    let code = return_constant_code(value, pad_nops).ok_or(crate::SelfTestError::UnsupportedHost)?;
    let buffer = ExecBuffer::seal(&code).map_err(crate::SelfTestError::Exec)?;
    // SAFETY: `code` is a complete `extern "C" fn() -> u64` for this host built just above: optional
    // NOPs, a move of a constant into the return register, and a return. It touches nothing else.
    let got = unsafe { buffer.call_u64() };
    if got == value as u64 {
        Ok(got)
    } else {
        Err(crate::SelfTestError::WrongResult {
            expected: value as u64,
            got,
        })
    }
}

#[cfg(unix)]
mod os {
    use super::{ExecError, last_os_error};

    pub fn page_size() -> usize {
        // SAFETY: sysconf has no preconditions.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if size > 0 { size as usize } else { 4096 }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub fn map(len: usize) -> Result<*mut u8, ExecError> {
        // SAFETY: anonymous private mapping at a kernel-chosen address; no existing memory is touched.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
                -1,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            Err(last_os_error("mmap(MAP_JIT)"))
        } else {
            Ok(ptr as *mut u8)
        }
    }

    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    pub fn map(len: usize) -> Result<*mut u8, ExecError> {
        // SAFETY: anonymous private mapping at a kernel-chosen address; no existing memory is touched.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            Err(last_os_error("mmap"))
        } else {
            Ok(ptr as *mut u8)
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub fn write_and_seal(ptr: *mut u8, _mapped: usize, code: &[u8]) -> Result<(), ExecError> {
        unsafe extern "C" {
            fn sys_icache_invalidate(start: *mut libc::c_void, len: usize);
        }
        // SAFETY: `ptr` is a fresh MAP_JIT mapping of at least `code.len()` bytes owned by the
        // caller. Writes are enabled for this thread only, for the duration of the copy, and the
        // instruction cache is invalidated for exactly the written range before any execution.
        unsafe {
            libc::pthread_jit_write_protect_np(0);
            std::ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
            libc::pthread_jit_write_protect_np(1);
            sys_icache_invalidate(ptr as *mut libc::c_void, code.len());
        }
        Ok(())
    }

    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    pub fn write_and_seal(ptr: *mut u8, mapped: usize, code: &[u8]) -> Result<(), ExecError> {
        // SAFETY: `ptr` is a fresh read+write mapping of `mapped >= code.len()` bytes owned by the
        // caller; after the copy it is switched to read+execute, so it is never writable and
        // executable at once.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
            if libc::mprotect(ptr as *mut libc::c_void, mapped, libc::PROT_READ | libc::PROT_EXEC) != 0 {
                return Err(last_os_error("mprotect"));
            }
        }
        flush_icache(ptr, code.len());
        Ok(())
    }

    #[cfg(all(not(target_os = "macos"), target_arch = "aarch64"))]
    fn flush_icache(start: *mut u8, len: usize) {
        use std::arch::asm;
        let start = start as usize;
        let end = start + len;
        let ctr: u64;
        // SAFETY: CTR_EL0 is readable at EL0 on Linux and the BSDs; the maintenance instructions
        // only act on addresses inside the mapping we just wrote (Arm ARM, "Concurrent modification
        // and execution of instructions").
        unsafe {
            asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack));
            let dline = 4usize << ((ctr >> 16) & 0xF);
            let iline = 4usize << (ctr & 0xF);
            let mut addr = start & !(dline - 1);
            while addr < end {
                asm!("dc cvau, {}", in(reg) addr, options(nostack));
                addr += dline;
            }
            asm!("dsb ish", options(nostack));
            let mut addr = start & !(iline - 1);
            while addr < end {
                asm!("ic ivau, {}", in(reg) addr, options(nostack));
                addr += iline;
            }
            asm!("dsb ish", "isb", options(nostack));
        }
    }

    #[cfg(not(target_arch = "aarch64"))]
    fn flush_icache(_start: *mut u8, _len: usize) {
        // x86 keeps instruction fetch coherent with data writes.
    }

    pub fn unmap(ptr: *mut u8, len: usize) {
        // SAFETY: `ptr`/`len` describe a mapping created by `map` and not yet unmapped; the
        // ExecBuffer that owned it is being dropped, so no code in it can still be running.
        unsafe {
            libc::munmap(ptr as *mut libc::c_void, len);
        }
    }
}

#[cfg(windows)]
mod os {
    use super::{ExecError, last_os_error};
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        VirtualProtect,
    };
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    pub fn page_size() -> usize {
        // SAFETY: GetSystemInfo only writes the struct we pass it.
        let info = unsafe {
            let mut info: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&mut info);
            info
        };
        if info.dwPageSize > 0 {
            info.dwPageSize as usize
        } else {
            4096
        }
    }

    pub fn map(len: usize) -> Result<*mut u8, ExecError> {
        // SAFETY: reserves and commits fresh pages at a system-chosen address.
        let ptr = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if ptr.is_null() {
            Err(last_os_error("VirtualAlloc"))
        } else {
            Ok(ptr as *mut u8)
        }
    }

    pub fn write_and_seal(ptr: *mut u8, mapped: usize, code: &[u8]) -> Result<(), ExecError> {
        // SAFETY: `ptr` is a fresh read+write allocation of `mapped >= code.len()` bytes owned by the
        // caller; after the copy it becomes execute+read and the instruction cache is flushed.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), ptr, code.len());
            let mut old = 0u32;
            if VirtualProtect(ptr as *const _, mapped, PAGE_EXECUTE_READ, &mut old) == 0 {
                return Err(last_os_error("VirtualProtect"));
            }
            if FlushInstructionCache(GetCurrentProcess(), ptr as *const _, code.len()) == 0 {
                return Err(last_os_error("FlushInstructionCache"));
            }
        }
        Ok(())
    }

    pub fn unmap(ptr: *mut u8, _len: usize) {
        // SAFETY: `ptr` came from VirtualAlloc and the owning ExecBuffer is being dropped.
        unsafe {
            VirtualFree(ptr as *mut _, 0, MEM_RELEASE);
        }
    }
}
