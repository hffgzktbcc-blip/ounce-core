use super::u64_map::U64Map;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

pub const PAGE_SIZE: usize = 4096;
#[cfg(feature = "nce")]
pub const PAGE_MASK: u64 = !(PAGE_SIZE as u64 - 1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permission {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl Permission {
    pub const NONE: Self = Self {
        read: false,
        write: false,
        execute: false,
    };
    #[cfg(test)]
    pub const READ_ONLY: Self = Self {
        read: true,
        write: false,
        execute: false,
    };
    pub const READ_WRITE: Self = Self {
        read: true,
        write: true,
        execute: false,
    };
    #[cfg(any(test, feature = "nce"))]
    pub const READ_EXECUTE: Self = Self {
        read: true,
        write: false,
        execute: true,
    };
    pub const READ_WRITE_EXECUTE: Self = Self {
        read: true,
        write: true,
        execute: true,
    };
}

thread_local! {
    /// What guest pages alive on this host thread cost: see [`guest_bytes`].
    static GUEST_BYTES: Cell<u64> = const { Cell::new(0) };
}

/// Host bytes charged for one address space's entry for a page, shared bytes or not: its page-table
/// slot and index entry.
const PAGE_ENTRY_BYTES: u64 = 80;

/// Host bytes charged for remembering that an unmapped page held code.
const UNMAPPED_ENTRY_BYTES: u64 = 40;

/// The most entries a table keeps room for after some have gone: twice what it holds, and a little. The count
/// above charges what a table holds, so it may not keep the room that unmapped pages leave.
fn most_room(len: usize) -> usize {
    2 * len + 64
}

/// Guest memory alive on this host thread: each page's 4 KiB once, however many forked address spaces
/// share it, plus `PAGE_ENTRY_BYTES` for each space that maps it. `run-elf` limits the growth.
pub(crate) fn guest_bytes() -> u64 {
    GUEST_BYTES.get()
}

fn charge(bytes: u64) {
    GUEST_BYTES.set(GUEST_BYTES.get().saturating_add(bytes));
}

fn release(bytes: u64) {
    GUEST_BYTES.set(GUEST_BYTES.get().saturating_sub(bytes));
}

/// Bytes counted in `guest_bytes` for as long as this lives; a clone counts them again.
#[derive(Debug, Default)]
pub(crate) struct Charge(u64);

impl Charge {
    pub(crate) fn new(bytes: u64) -> Self {
        charge(bytes);
        Self(bytes)
    }

    /// The record one address space keeps for one page.
    pub(crate) fn page_entry() -> Self {
        Self::new(PAGE_ENTRY_BYTES)
    }

    fn set(&mut self, bytes: u64) {
        *self = Self::new(bytes);
    }
}

impl Clone for Charge {
    fn clone(&self) -> Self {
        Self::new(self.0)
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        release(self.0);
    }
}

/// Bytes the guest makes the emulator hold outside its pages (a program image, a shared mapping's copy of
/// its file), counted with them.
#[derive(Debug)]
pub(crate) struct Held {
    bytes: Vec<u8>,
    _charge: Charge,
}

impl Held {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        let _charge = Charge::new(bytes.len() as u64);
        Self { bytes, _charge }
    }
}

impl Clone for Held {
    fn clone(&self) -> Self {
        Self::new(self.bytes.clone())
    }
}

impl std::ops::Deref for Held {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::ops::DerefMut for Held {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }
}

/// The bytes of one page, counted while they exist.
#[derive(Debug)]
struct Frame([u8; PAGE_SIZE]);

impl Frame {
    fn new(bytes: [u8; PAGE_SIZE]) -> Self {
        charge(PAGE_SIZE as u64);
        Self(bytes)
    }
}

impl Clone for Frame {
    fn clone(&self) -> Self {
        Self::new(self.0)
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        release(PAGE_SIZE as u64);
    }
}

#[cfg(feature = "native-jit")]
impl ounce_recompiler::LentBytes for Frame {
    fn bytes_mut(&mut self) -> &mut [u8; PAGE_SIZE] {
        &mut self.0
    }

    fn into_any(self: Rc<Self>) -> Rc<dyn std::any::Any> {
        self
    }
}

#[cfg(feature = "native-jit")]
impl ounce_recompiler::PageBytes for Frame {
    fn bytes(&self) -> &[u8; PAGE_SIZE] {
        &self.0
    }
}

/// A page's 4 KiB of bytes. Cloning shares them (one refcount bump); a write to shared bytes copies
/// the page first, so address spaces forked from one another never see each other's stores.
#[derive(Debug)]
struct PageData(Rc<Frame>);

impl Clone for PageData {
    fn clone(&self) -> Self {
        charge(PAGE_ENTRY_BYTES);
        Self(Rc::clone(&self.0))
    }
}

impl Drop for PageData {
    fn drop(&mut self) {
        release(PAGE_ENTRY_BYTES);
    }
}

impl PageData {
    fn zeroed() -> Self {
        Self::sharing(&Rc::new(Frame::new([0u8; PAGE_SIZE])))
    }

    /// One more address space entry for `frame`.
    fn sharing(frame: &Rc<Frame>) -> Self {
        charge(PAGE_ENTRY_BYTES);
        Self(Rc::clone(frame))
    }

    #[inline]
    fn read(&self) -> &[u8; PAGE_SIZE] {
        &self.0.0
    }

    /// The bytes for writing, copied first if another address space shares them.
    #[inline]
    fn write(&mut self) -> &mut [u8; PAGE_SIZE] {
        &mut Rc::make_mut(&mut self.0).0
    }
}

/// One page of `MAP_SHARED` memory, held in common by every address space that maps it. Each works on its own
/// copy of the bytes and only one guest process runs at a time, so the one that stops running publishes what it
/// stored and the one that starts takes that over ([`Memory::publish_shared`], [`Memory::refresh_shared`]).
#[derive(Debug)]
pub(crate) struct SharedFrame {
    /// The bytes as last published; none until an address space has had to hand the CPU on.
    latest: RefCell<Option<PageData>>,
    _charge: Charge,
}

impl SharedFrame {
    pub(crate) fn new() -> Rc<Self> {
        Rc::new(Self {
            latest: RefCell::new(None),
            _charge: Charge::page_entry(),
        })
    }
}

/// One address space's hold on a [`SharedFrame`].
#[derive(Debug, Clone)]
struct Attached {
    frame: Rc<SharedFrame>,
    /// The bytes this space last published or took over. A store copies the page first, so a page that still
    /// has these bytes has not been written.
    seen: Option<PageData>,
}

impl Attached {
    /// Hands on the page's bytes if this space has stored to them.
    fn publish(&mut self, page: &Page) {
        if self.seen.as_ref().is_none_or(|seen| !Rc::ptr_eq(&seen.0, &page.data.0)) {
            *self.frame.latest.borrow_mut() = Some(page.data.clone());
            self.seen = Some(page.data.clone());
        }
    }
}

/// One 4 KiB page: its bytes and the metadata of the address space mapping it. `Clone` shares the
/// bytes and copies the metadata; a write through [`Page::data_mut`] copies shared bytes first.
#[derive(Debug, Clone)]
pub struct Page {
    data: PageData,
    pub perm: Permission,
    /// Set when a block cache has compiled instructions from this page.
    pub holds_code: bool,
    /// Value of `Memory::code_write_gen` when code at this address last changed: at a write to this page while it held
    /// code, or when it replaced a page that did. A page that replaces this one starts with it.
    pub code_write_gen: u64,
    /// Guarded page (the stage-1 `GP` bit, FEAT_BTI): indirect branches into it need a landing pad.
    pub guarded: bool,
}

impl Page {
    /// A page of its own zeros.
    #[cfg(test)]
    fn new(perm: Permission) -> Self {
        Self::with_data(PageData::zeroed(), perm)
    }

    fn with_data(data: PageData, perm: Permission) -> Self {
        Self {
            data,
            perm,
            holds_code: false,
            code_write_gen: 0,
            guarded: false,
        }
    }

    /// The page's bytes.
    #[inline]
    pub(crate) fn data(&self) -> &[u8; PAGE_SIZE] {
        self.data.read()
    }

    /// The page's bytes for writing. Copies the page first if another address space shares it.
    #[inline]
    pub(crate) fn data_mut(&mut self) -> &mut [u8; PAGE_SIZE] {
        self.data.write()
    }

    /// Whether two pages share one data allocation (tests: fork shares, a write unshares).
    #[cfg(test)]
    pub(crate) fn shares_data_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.data.0, &other.data.0)
    }
}

/// `(Memory::code_write_gen, page number)` of the latest stores that bumped it, at index `code_write_gen % LEN`.
#[derive(Debug, Clone)]
struct CodeStores(Box<[(u64, u64); Self::LEN]>);

impl CodeStores {
    const LEN: usize = 256;

    #[inline]
    fn record(&mut self, generation: u64, page_idx: u64) {
        self.0[generation as usize % Self::LEN] = (generation, page_idx);
    }

    /// The page of the store that made `generation`, unless something else made it or it is too long ago.
    fn page(&self, generation: u64) -> Option<u64> {
        let (stored_at, page_idx) = self.0[generation as usize % Self::LEN];
        (stored_at == generation).then_some(page_idx)
    }
}

impl Default for CodeStores {
    fn default() -> Self {
        Self(Box::new([(0, 0); Self::LEN]))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("Unmapped memory access at virtual address: 0x{addr:016X}")]
    Unmapped { addr: u64 },

    #[error("Permission denied at 0x{addr:016X}: required {required:?}, actual {actual:?}")]
    PermissionDenied {
        addr: u64,
        required: &'static str,
        actual: Permission,
    },

    #[error("Misaligned memory access at 0x{addr:016X} (size: {size} bytes)")]
    Misaligned { addr: u64, size: usize },
}

impl MemoryError {
    /// The guest virtual address of the failed access.
    pub fn addr(&self) -> u64 {
        match self {
            Self::Unmapped { addr } | Self::PermissionDenied { addr, .. } | Self::Misaligned { addr, .. } => *addr,
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MemoryBucketStats {
    pub total_pages: usize,
    pub total_bytes: usize,
    pub code_bytes: usize,
    pub vram_bytes: usize,
    pub stack_tls_bytes: usize,
    pub heap_data_bytes: usize,
}

/// Mapped pages keyed by page number (VA >> 12).
///
/// Pages live in a dense slab and `index` maps a page number to its slab slot. Most guest
/// accesses hit the page used by the previous one, so `hint` remembers that slot and a lookup
/// first tries it. The hint is only a guess: a slot is accepted when its stored page number
/// equals the one asked for, so a stale hint can never return the wrong page, and page flags
/// (permissions, code state) are always read from the slot itself, never cached.
#[derive(Debug, Default)]
struct PageTable {
    slots: Vec<(u64, Page)>,
    index: U64Map<usize>,
    hint: Cell<usize>,
}

impl Clone for PageTable {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            index: self.index.clone(),
            hint: Cell::new(0),
        }
    }
}

impl PageTable {
    /// Gives back the room that removed pages leave.
    fn trim(&mut self) {
        if self.slots.capacity() > most_room(self.slots.len()) {
            self.slots.shrink_to_fit();
        }
        if self.index.capacity() > most_room(self.index.len()) {
            self.index.shrink_to_fit();
        }
    }

    #[inline(always)]
    fn slot_of(&self, page_num: u64) -> Option<usize> {
        let guess = self.hint.get();
        if let Some(&(num, _)) = self.slots.get(guess)
            && num == page_num
        {
            return Some(guess);
        }
        let slot = *self.index.get(&page_num)?;
        self.hint.set(slot);
        Some(slot)
    }

    #[inline(always)]
    fn get(&self, page_num: &u64) -> Option<&Page> {
        let slot = self.slot_of(*page_num)?;
        self.slots.get(slot).map(|(_, page)| page)
    }

    #[inline(always)]
    fn get_mut(&mut self, page_num: &u64) -> Option<&mut Page> {
        let slot = self.slot_of(*page_num)?;
        self.slots.get_mut(slot).map(|(_, page)| page)
    }

    fn contains_key(&self, page_num: &u64) -> bool {
        self.index.contains_key(page_num)
    }

    fn len(&self) -> usize {
        self.slots.len()
    }

    /// Maps `page_num` to `page`, replacing any page already there.
    fn insert(&mut self, page_num: u64, page: Page) {
        self.hint.set(0);
        match self.index.get(&page_num) {
            Some(&slot) => self.slots[slot].1 = page,
            None => {
                self.index.insert(page_num, self.slots.len());
                self.slots.push((page_num, page));
            }
        }
    }

    fn remove(&mut self, page_num: &u64) -> Option<Page> {
        self.hint.set(0);
        let slot = self.index.remove(page_num)?;
        let (_, page) = self.slots.swap_remove(slot);
        // The last page moved into the freed slot.
        if let Some(&(moved, _)) = self.slots.get(slot) {
            self.index.insert(moved, slot);
        }
        Some(page)
    }

    fn keys(&self) -> impl Iterator<Item = &u64> {
        self.slots.iter().map(|(num, _)| num)
    }

    fn iter(&self) -> impl Iterator<Item = (u64, &Page)> {
        self.slots.iter().map(|(num, page)| (*num, page))
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = (u64, &mut Page)> {
        self.slots.iter_mut().map(|(num, page)| (*num, page))
    }
}

/// The fault of a store to a page with no bytes. A page past the end of a mapped file that the mapping
/// does not allow writing is a permission fault, as on Linux, where the permission check comes first.
fn absent_write(past_eof: &std::collections::BTreeMap<u64, Permission>, addr: u64) -> MemoryError {
    match past_eof.get(&(addr >> 12)) {
        Some(&actual) if !actual.write => MemoryError::PermissionDenied {
            addr,
            required: "WRITE",
            actual,
        },
        _ => MemoryError::Unmapped { addr },
    }
}

/// Virtual Memory Manager (VMM) supporting 64-bit sparse page tables.
#[derive(Debug, Default)]
pub struct Memory {
    /// Maps 4KB-aligned virtual page numbers (VA >> 12) to allocated pages
    pages: PageTable,
    /// The page of zeros that untouched pages share, once there are any.
    zeros: Option<Rc<Frame>>,
    /// Pages of a file mapping that lie wholly past the end of the file, by page number, with the
    /// mapping's permissions. They hold no bytes, so every access faults; Linux raises SIGBUS there.
    past_eof: std::collections::BTreeMap<u64, Permission>,
    /// The `MAP_SHARED` pages, by page number.
    shared: BTreeMap<u64, Attached>,
    /// Counts the entries of `past_eof` and `unmapped_code_gen` in `guest_bytes`.
    record_charge: Charge,
    /// Number of mapped pages carrying the FEAT_BTI guarded bit.
    guarded_pages: usize,
    /// Bumped on writes and mapping changes that affect pages holding cached code.
    /// Block caches compare it against the value they last saw to detect self-modifying code.
    code_write_gen: u64,
    code_stores: CodeStores,
    /// Last invalidation generation for unmapped pages that held cached code or replaced one that did. Retained until a
    /// replacement mapping is installed so unmap+remap between cache sweeps remains observable.
    unmapped_code_gen: U64Map<u64>,
    /// Bumped whenever executable pages are mapped (native execution rewrites new code then).
    exec_map_gen: u64,
    /// Native execution (`--cpu=native`): page bytes live in this host window at guest address ==
    /// host address, where guest code running on the host CPU sees them too. `pages` then holds the
    /// mapping and permissions only.
    #[cfg(feature = "nce")]
    arena: Option<ounce_nce::Arena>,
}

/// A fork's copy of the address space: page bytes are shared with the parent and copied only when
/// either side writes them, so stores in one never reach the other. The page table (slots, index,
/// `past_eof`, `unmapped_code_gen`) and each page's metadata are copied. Native execution's host
/// window (`arena`) is not copied: a forked guest under `--cpu=native` starts without one, so fork
/// must stay off that path until the arena can be shared.
#[allow(clippy::derivable_impls)] // the nce arena is deliberately dropped, so this is not a plain derive
impl Clone for Memory {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.clone(),
            zeros: self.zeros.clone(),
            past_eof: self.past_eof.clone(),
            shared: self.shared.clone(),
            record_charge: self.record_charge.clone(),
            guarded_pages: self.guarded_pages,
            code_write_gen: self.code_write_gen,
            code_stores: self.code_stores.clone(),
            unmapped_code_gen: self.unmapped_code_gen.clone(),
            exec_map_gen: self.exec_map_gen,
            #[cfg(feature = "nce")]
            arena: None,
        }
    }
}

impl Memory {
    pub fn new() -> Self {
        Self {
            pages: PageTable::default(),
            zeros: None,
            past_eof: Default::default(),
            shared: BTreeMap::new(),
            record_charge: Charge::default(),
            guarded_pages: 0,
            code_write_gen: 0,
            code_stores: CodeStores::default(),
            unmapped_code_gen: U64Map::default(),
            exec_map_gen: 0,
            #[cfg(feature = "nce")]
            arena: None,
        }
    }

    /// Memory whose page bytes live in `arena` (see the `arena` field).
    #[cfg(feature = "nce")]
    pub fn with_arena(arena: ounce_nce::Arena) -> Self {
        Self {
            arena: Some(arena),
            ..Self::new()
        }
    }

    #[cfg(feature = "nce")]
    pub fn arena(&self) -> Option<&ounce_nce::Arena> {
        self.arena.as_ref()
    }

    #[cfg(feature = "nce")]
    pub fn arena_mut(&mut self) -> Option<&mut ounce_nce::Arena> {
        self.arena.as_mut()
    }

    /// Changes whenever executable pages are mapped.
    #[cfg(feature = "nce")]
    pub fn exec_map_gen(&self) -> u64 {
        self.exec_map_gen
    }

    /// Mapped pages `(start, end, perm)` merged into runs of equal permission, in address order.
    pub fn regions(&self) -> Vec<(u64, u64, Permission)> {
        self.regions_in(0, u64::MAX)
    }

    /// [`Memory::regions`] of the pages that `start..end` touches.
    pub(crate) fn regions_in(&self, start: u64, end: u64) -> Vec<(u64, u64, Permission)> {
        if end <= start {
            return Vec::new();
        }
        let (first, last) = (start >> 12, (end - 1) >> 12);
        // A range wider than the address space holds pages visits the mapped pages, not every index.
        let keys: Vec<(u64, Permission)> = if last - first >= self.pages.len() as u64 {
            let mapped = self.pages.iter().filter(|(k, _)| (first..=last).contains(k));
            let mut keys: Vec<_> = mapped.map(|(k, page)| (k, page.perm)).collect();
            keys.sort_unstable_by_key(|&(k, _)| k);
            keys
        } else {
            (first..=last)
                .filter_map(|k| Some((k, self.pages.get(&k)?.perm)))
                .collect()
        };
        let mut out: Vec<(u64, u64, Permission)> = Vec::new();
        for (k, perm) in keys {
            match out.last_mut() {
                Some(last) if last.1 == k << 12 && last.2 == perm => last.1 = (k + 1) << 12,
                _ => out.push((k << 12, (k + 1) << 12, perm)),
            }
        }
        out
    }

    /// Page bytes from the arena when there is one; `None` without an arena (use `Page::data()`).
    #[inline]
    fn arena_read(&self, addr: u64, buf: &mut [u8]) -> Option<Result<(), MemoryError>> {
        #[cfg(feature = "nce")]
        if let Some(arena) = &self.arena {
            return Some(arena.read(addr, buf).map_err(|_| MemoryError::Unmapped { addr }));
        }
        let _ = (addr, buf);
        None
    }

    /// Current code generation. Unchanged means cached code mappings were not written or changed.
    #[inline]
    pub fn code_write_gen(&self) -> u64 {
        self.code_write_gen
    }

    /// Flags every mapped page in `[start, end)` as holding cached code, so later writes to it
    /// bump `code_write_gen`.
    pub fn mark_code_range(&mut self, start: u64, end: u64) {
        if end <= start {
            return;
        }
        for page_idx in (start >> 12)..=((end - 1) >> 12) {
            if let Some(page) = self.pages.get_mut(&page_idx) {
                page.holds_code = true;
            }
        }
    }

    /// True if any page in `[start, end)` was written, unmapped, or remapped after `since`.
    pub fn code_written_since(&self, start: u64, end: u64, since: u64) -> bool {
        if end <= start {
            return false;
        }
        ((start >> 12)..=((end - 1) >> 12)).any(|page_idx| match self.pages.get(&page_idx) {
            Some(page) => page.code_write_gen > since,
            // Unmapped since compile: the cached copy is stale too.
            None => true,
        })
    }

    /// The pages with cached code that were stored to after `since`, or `None` if they are not known: too many stores
    /// since then, or a mapping change. [`Self::code_written_since`] answers in every case.
    pub fn code_pages_stored_since(&self, since: u64) -> Option<Vec<u64>> {
        if self.code_write_gen.checked_sub(since)? > CodeStores::LEN as u64 {
            return None;
        }
        (since + 1..=self.code_write_gen)
            .map(|generation| self.code_stores.page(generation))
            .collect()
    }

    /// Computes live memory allocation telemetry categorized by Horizon OS virtual address buckets.
    #[cfg(test)]
    pub fn bucket_stats(&self) -> MemoryBucketStats {
        let mut stats = MemoryBucketStats {
            total_pages: self.pages.len(),
            total_bytes: self.pages.len() * PAGE_SIZE,
            ..Default::default()
        };
        for (page_idx, page) in self.pages.iter() {
            let va = page_idx << 12;
            if (0x9000_0000..0xA000_0000).contains(&va) {
                stats.vram_bytes += PAGE_SIZE;
            } else if va >= 0x7F_FF00_0000 {
                stats.stack_tls_bytes += PAGE_SIZE;
            } else if page.perm.execute {
                stats.code_bytes += PAGE_SIZE;
            } else {
                stats.heap_data_bytes += PAGE_SIZE;
            }
        }
        stats
    }

    /// Makes the mapped page at `addr` one of `frame`'s: it takes the frame's bytes, if any were published.
    pub(crate) fn share_page(&mut self, addr: u64, frame: Rc<SharedFrame>) {
        let Some(page) = self.pages.get_mut(&(addr >> 12)) else {
            return;
        };
        let seen = frame.latest.borrow().clone();
        if let Some(latest) = &seen {
            page.data = latest.clone();
        }
        self.shared.insert(addr >> 12, Attached { frame, seen });
    }

    /// The frame of the `MAP_SHARED` page holding `addr`.
    pub(crate) fn shared_frame(&self, addr: u64) -> Option<&Rc<SharedFrame>> {
        self.shared.get(&(addr >> 12)).map(|attached| &attached.frame)
    }

    /// Whether any `MAP_SHARED` page lies in `start..start + size`.
    pub(crate) fn has_shared_in(&self, start: u64, size: u64) -> bool {
        let last = start.saturating_add(size.saturating_sub(1)) >> 12;
        size != 0 && self.shared.range(start >> 12..=last).next().is_some()
    }

    /// Publishes what this space stored in its `MAP_SHARED` pages, before another process runs.
    pub(crate) fn publish_shared(&mut self) {
        for (num, attached) in &mut self.shared {
            if let Some(page) = self.pages.get(num) {
                attached.publish(page);
            }
        }
    }

    /// Takes over what other processes published, before this space's process runs again.
    pub(crate) fn refresh_shared(&mut self) {
        for (num, attached) in &mut self.shared {
            let latest = attached.frame.latest.borrow();
            let Some(latest) = latest.as_ref() else {
                continue;
            };
            if attached
                .seen
                .as_ref()
                .is_some_and(|seen| Rc::ptr_eq(&seen.0, &latest.0))
            {
                continue;
            }
            if let Some(page) = self.pages.get_mut(num) {
                page.data = latest.clone();
                attached.seen = Some(latest.clone());
                if page.holds_code {
                    self.code_write_gen += 1;
                    page.code_write_gen = self.code_write_gen;
                }
            }
        }
    }

    /// Lets go of a shared page that is about to be unmapped or replaced, keeping what was stored in it.
    fn unshare(&mut self, page_num: u64) {
        if let Some(mut attached) = self.shared.remove(&page_num)
            && let Some(page) = self.pages.get(&page_num)
        {
            attached.publish(page);
        }
    }

    /// Allocate every page intersecting a contiguous virtual memory range.
    /// An empty range leaves existing mappings unchanged.
    ///
    /// # Panics
    /// Panics before changing any mappings if the range exceeds the 64-bit address space.
    pub fn map_range(&mut self, base_addr: u64, size: usize, perm: Permission) {
        self.map_pages(base_addr, size, perm, PageData::zeroed);
    }

    /// [`Memory::map_range`] for private anonymous memory: the pages share one page of zeros, and each gets its own
    /// at its first write, as a forked child's pages do.
    pub(crate) fn map_untouched(&mut self, base_addr: u64, size: usize, perm: Permission) {
        let zeros = self.zeros();
        self.map_pages(base_addr, size, perm, || PageData::sharing(&zeros));
    }

    fn zeros(&mut self) -> Rc<Frame> {
        let zeros = self.zeros.get_or_insert_with(|| Rc::new(Frame::new([0u8; PAGE_SIZE])));
        Rc::clone(zeros)
    }

    /// Makes the mapped pages of `start..start + size` (page aligned) untouched again: they read as zeros and
    /// hold no memory. Their permissions stay.
    pub(crate) fn discard_range(&mut self, start: u64, size: u64) {
        let zeros = self.zeros();
        for (lo, hi, _) in self.regions_in(start, start.saturating_add(size)) {
            for page_idx in lo >> 12..hi >> 12 {
                let Some(page) = self.pages.get_mut(&page_idx) else {
                    continue;
                };
                page.data = PageData::sharing(&zeros);
                if page.holds_code {
                    self.code_write_gen += 1;
                    page.code_write_gen = self.code_write_gen;
                }
                #[cfg(feature = "nce")]
                if let Some(arena) = &mut self.arena
                    && let Err(error) = arena.write(page_idx << 12, &zeros.0)
                {
                    eprintln!("[NCE] clearing guest page {:#x} failed: {error}", page_idx << 12);
                }
            }
        }
    }

    /// Moves the bytes of `src..src + size` to the pages mapped at `dst` (both page aligned, apart from each other)
    /// without copying them, and unmaps `src`. A page that was never written stays so.
    pub(crate) fn move_bytes(&mut self, src: u64, dst: u64, size: u64) {
        for offset in (0..size).step_by(PAGE_SIZE) {
            let (from, to) = (src + offset, dst + offset);
            #[cfg(feature = "nce")]
            if let Some(arena) = &mut self.arena {
                let mut bytes = [0u8; PAGE_SIZE];
                if let Err(error) = arena.read(from, &mut bytes).and_then(|()| arena.write(to, &bytes)) {
                    eprintln!("[NCE] moving guest page {from:#x} -> {to:#x} failed: {error}");
                }
                continue;
            }
            let Some(data) = self.pages.get(&(from >> 12)).map(|page| page.data.clone()) else {
                continue;
            };
            if let Some(page) = self.pages.get_mut(&(to >> 12)) {
                page.data = data;
            }
        }
        self.unmap_range(src, size as usize);
    }

    fn map_pages(&mut self, base_addr: u64, size: usize, perm: Permission, mut data: impl FnMut() -> PageData) {
        if size == 0 {
            return;
        }

        let last_addr = base_addr
            .checked_add((size - 1) as u64)
            .expect("memory range exceeds the 64-bit address space");
        let start_page = base_addr >> 12;
        let last_page = last_addr >> 12;
        if perm.execute {
            self.exec_map_gen += 1;
        }

        for page_idx in start_page..=last_page {
            self.past_eof.remove(&page_idx);
            self.unshare(page_idx);
            if self.pages.get(&page_idx).is_some_and(|old| old.guarded) {
                self.guarded_pages -= 1;
            }
            let mut page = Page::with_data(data(), perm);
            if let Some(old) = self.pages.get(&page_idx) {
                page.code_write_gen = if old.holds_code {
                    // Remapping over cached code replaces it.
                    self.code_write_gen += 1;
                    self.code_write_gen
                } else {
                    // A cache that has not looked since may hold code of the page before the old one.
                    old.code_write_gen
                };
            } else if let Some(generation) = self.unmapped_code_gen.remove(&page_idx) {
                // Preserve an unmap invalidation when the page is remapped before a JIT cache
                // gets a chance to observe that the address was unmapped.
                page.code_write_gen = generation;
            }
            self.pages.insert(page_idx, page);
        }
        self.count_records();
        #[cfg(feature = "nce")]
        if let Some(arena) = &mut self.arena {
            let (start, end) = (start_page << 12, (last_page + 1) << 12);
            if let Err(error) = arena.commit(start, end - start) {
                eprintln!("[NCE] guest mapping {start:#x}..{end:#x} has no host memory: {error}");
            }
        }
    }

    /// Replaces `start..start + size` (page aligned) with pages that lie past the end of a mapped file.
    pub(crate) fn map_past_eof(&mut self, start: u64, size: u64, perm: Permission) {
        self.unmap_range(start, size as usize);
        for page_idx in start >> 12..(start + size) >> 12 {
            self.past_eof.insert(page_idx, perm);
        }
        self.count_records();
    }

    fn count_records(&mut self) {
        if self.unmapped_code_gen.capacity() > most_room(self.unmapped_code_gen.len()) {
            self.unmapped_code_gen.shrink_to_fit();
        }
        let past_eof = self.past_eof.len() as u64 * PAGE_ENTRY_BYTES;
        let unmapped = self.unmapped_code_gen.len() as u64 * UNMAPPED_ENTRY_BYTES;
        self.record_charge.set(past_eof + unmapped);
    }

    /// The permissions of the page holding `addr`, if it lies past the end of a mapped file.
    pub(crate) fn past_eof(&self, addr: u64) -> Option<Permission> {
        self.past_eof.get(&(addr >> 12)).copied()
    }

    /// Whether an access to `addr` that found no page is Linux's `SIGBUS`: a page past the end of a mapped
    /// file, unless the mapping is `PROT_NONE`.
    pub(crate) fn is_bus_page(&self, addr: u64) -> bool {
        self.past_eof(addr).is_some_and(|p| p.read || p.write || p.execute)
    }

    /// Bytes of `start..start + size` (page aligned) that lie past the end of a mapped file.
    pub(crate) fn past_eof_bytes(&self, start: u64, size: u64) -> u64 {
        let end = start.saturating_add(size);
        (self.past_eof.range(start >> 12..end >> 12).count() * PAGE_SIZE) as u64
    }

    /// Copy software-backed memory for a fault probe without changing the live guest.
    /// Native arenas cannot be copied this way.
    // `..Self::new()` supplies the `nce`-only `arena` field; without that feature it is redundant.
    #[allow(clippy::needless_update)]
    pub(crate) fn fault_snapshot(&self) -> Option<Self> {
        #[cfg(feature = "nce")]
        if self.arena.is_some() {
            return None;
        }
        Some(Self {
            pages: self.pages.clone(),
            zeros: self.zeros.clone(),
            past_eof: self.past_eof.clone(),
            record_charge: self.record_charge.clone(),
            guarded_pages: self.guarded_pages,
            code_write_gen: self.code_write_gen,
            code_stores: self.code_stores.clone(),
            unmapped_code_gen: self.unmapped_code_gen.clone(),
            exec_map_gen: self.exec_map_gen,
            ..Self::new()
        })
    }

    /// Commit missing pages and change permissions without discarding existing bytes.
    pub fn commit_range(&mut self, start: u64, size: usize, perm: Permission) {
        let end = start + size as u64;
        let mut at = start;
        while at < end {
            let missing = |addr| !self.is_mapped(addr) && self.past_eof(addr).is_none();
            let run = (at..end).step_by(PAGE_SIZE).take_while(|&addr| missing(addr)).count();
            self.map_untouched(at, run * PAGE_SIZE, perm);
            at += (run.max(1) * PAGE_SIZE) as u64;
        }
        self.protect_range(start, size, perm);
    }

    /// Change only existing pages; holes remain unbacked. Invalidate compiled code.
    pub fn protect_range(&mut self, start: u64, size: usize, perm: Permission) {
        let end = start.saturating_add(size as u64);
        for (_, old) in self.past_eof.range_mut(start >> 12..end.div_ceil(PAGE_SIZE as u64)) {
            *old = perm;
        }
        let mut protect = |page: &mut Page| {
            if page.holds_code {
                self.code_write_gen += 1;
                page.code_write_gen = self.code_write_gen;
            }
            page.perm = perm;
        };
        let pages = start.div_ceil(PAGE_SIZE as u64)..end.div_ceil(PAGE_SIZE as u64);
        // A range wider than the address space holds pages visits the mapped pages, not every index.
        if pages.end.saturating_sub(pages.start) >= self.pages.len() as u64 {
            self.pages
                .iter_mut()
                .filter(|(idx, _)| pages.contains(idx))
                .for_each(|(_, page)| protect(page));
        } else {
            for idx in pages {
                if let Some(page) = self.pages.get_mut(&idx) {
                    protect(page);
                }
            }
        }
        if perm.execute {
            self.exec_map_gen += 1;
        }
    }

    /// Checks if a virtual address is mapped.
    /// Moves the pages of `src..src + size` to `dst` (both page aligned): the data appears at `dst` and
    /// `src` becomes unmapped. Models svcMapMemory, after which Horizon makes the source inaccessible.
    /// Unmapped source pages leave the matching destination pages unmapped.
    #[cfg(test)]
    pub fn move_range(&mut self, src: u64, dst: u64, size: usize) {
        let pages = (size as u64).div_ceil(PAGE_SIZE as u64);
        for i in 0..pages {
            let src_page_idx = (src >> 12) + i;
            let dst_page_idx = (dst >> 12) + i;
            #[cfg(feature = "nce")]
            if let Some(arena) = &mut self.arena
                && self.pages.contains_key(&src_page_idx)
            {
                let mut bytes = vec![0u8; PAGE_SIZE];
                let (from, to) = (src_page_idx << 12, dst_page_idx << 12);
                let moved = arena
                    .read(from, &mut bytes)
                    .and_then(|_| arena.commit(to, PAGE_SIZE as u64))
                    .and_then(|_| arena.write(to, &bytes));
                if let Err(error) = moved {
                    eprintln!("[NCE] moving guest page {from:#x} -> {to:#x} failed: {error}");
                }
            }
            self.unshare(dst_page_idx);
            if let Some(attached) = self.shared.remove(&src_page_idx) {
                self.shared.insert(dst_page_idx, attached);
            }
            if let Some(mut page) = self.pages.remove(&src_page_idx) {
                let moved_guarded = page.guarded;
                if moved_guarded {
                    self.guarded_pages -= 1;
                }

                // The translation embeds its original guest PC, so moving a code page invalidates
                // the old source address even though the bytes themselves did not change.
                if page.holds_code {
                    self.code_write_gen += 1;
                    self.unmapped_code_gen.insert(src_page_idx, self.code_write_gen);
                } else if page.code_write_gen != 0 {
                    self.unmapped_code_gen.insert(src_page_idx, page.code_write_gen);
                }

                let mut replaced_code = false;
                let mut prior_generation = self.unmapped_code_gen.remove(&dst_page_idx);
                if let Some(old) = self.pages.remove(&dst_page_idx) {
                    if old.guarded {
                        self.guarded_pages -= 1;
                    }
                    replaced_code = old.holds_code;
                    prior_generation = Some(old.code_write_gen);
                }
                if replaced_code {
                    self.code_write_gen += 1;
                    page.code_write_gen = self.code_write_gen;
                } else if let Some(generation) = prior_generation {
                    page.code_write_gen = page.code_write_gen.max(generation);
                }

                self.pages.insert(dst_page_idx, page);
                if moved_guarded {
                    self.guarded_pages += 1;
                }
            }
        }
        self.count_records();
        #[cfg(feature = "nce")]
        if let Some(arena) = &mut self.arena {
            let _ = arena.decommit(src, pages * PAGE_SIZE as u64);
        }
    }

    /// Unmaps every page that overlaps `base_addr..base_addr + size`. Unmapped pages are skipped.
    pub fn unmap_range(&mut self, base_addr: u64, size: usize) {
        if size == 0 {
            return;
        }
        let last = base_addr.saturating_add(size as u64 - 1) >> 12;
        let first = base_addr >> 12;
        self.past_eof.retain(|i, _| !(first..=last).contains(i));
        // A range wider than the address space holds pages visits the mapped pages, not every index.
        let doomed: Vec<u64> = if last - first >= self.pages.len() as u64 {
            self.pages
                .keys()
                .copied()
                .filter(|i| (first..=last).contains(i))
                .collect()
        } else {
            (first..=last).collect()
        };
        for page_idx in doomed {
            self.unshare(page_idx);
            if let Some(page) = self.pages.remove(&page_idx) {
                if page.guarded {
                    self.guarded_pages -= 1;
                }
                if page.holds_code {
                    self.code_write_gen += 1;
                    self.unmapped_code_gen.insert(page_idx, self.code_write_gen);
                } else if page.code_write_gen != 0 {
                    // A cache that has not looked since may hold code of the page before this one.
                    self.unmapped_code_gen.insert(page_idx, page.code_write_gen);
                }
            }
        }
        self.pages.trim();
        self.count_records();
        #[cfg(feature = "nce")]
        if let Some(arena) = &mut self.arena {
            let start = base_addr & PAGE_MASK;
            let _ = arena.decommit(start, ((last + 1) << 12) - start);
        }
    }

    /// The run of pages around `addr` that are all mapped or all unmapped, as `(start, end, mapped)`.
    /// An unmapped run is bounded by the nearest mapped pages, or by the 48-bit address space.
    #[cfg(feature = "nce")]
    pub fn region_at(&self, addr: u64) -> (u64, u64, bool) {
        let page = addr >> 12;
        if self.pages.contains_key(&page) {
            let mut lo = page;
            while lo > 0 && self.pages.contains_key(&(lo - 1)) {
                lo -= 1;
            }
            let mut hi = page + 1;
            while self.pages.contains_key(&hi) {
                hi += 1;
            }
            (lo << 12, hi << 12, true)
        } else {
            let below = self.pages.keys().filter(|&&p| p < page).max().map_or(0, |p| p + 1);
            let above = self
                .pages
                .keys()
                .filter(|&&p| p > page)
                .min()
                .map_or(1u64 << 36, |&p| p);
            (below << 12, above << 12, false)
        }
    }

    pub fn is_mapped(&self, addr: u64) -> bool {
        self.pages.contains_key(&(addr >> 12))
    }

    /// Sets or clears the guarded-page flag (FEAT_BTI) on every mapped page in `[start, start + size)`.
    /// Nothing sets it by default; remapping a page clears it.
    #[cfg(test)]
    pub fn set_guarded(&mut self, start: u64, size: u64, guarded: bool) {
        if size == 0 {
            return;
        }
        let end = start.saturating_add(size - 1);
        for page_idx in (start >> 12)..=(end >> 12) {
            if let Some(page) = self.pages.get_mut(&page_idx) {
                if page.guarded != guarded {
                    if guarded {
                        self.guarded_pages += 1;
                    } else {
                        self.guarded_pages -= 1;
                    }
                }
                page.guarded = guarded;
            }
        }
    }

    /// True if any mapped page requires FEAT_BTI landing-pad checks.
    #[cfg(any(test, feature = "native-jit"))]
    #[inline]
    pub fn has_guarded_pages(&self) -> bool {
        self.guarded_pages != 0
    }

    /// True if `addr` is in a mapped guarded page.
    #[inline]
    pub fn is_guarded(&self, addr: u64) -> bool {
        self.pages.get(&(addr >> 12)).is_some_and(|p| p.guarded)
    }

    /// Borrows actual page storage for one translated access. Materialises copy-on-write bytes, so
    /// only a store may use it; loads read through [`Memory::get_page`]. Arena-backed memory must
    /// use the ordinary accessors: its Page::data() is metadata storage, not the guest bytes.
    #[cfg(feature = "native-jit")]
    pub(crate) fn direct_page(&mut self, page_num: u64) -> Option<&mut Page> {
        #[cfg(feature = "nce")]
        if self.arena.is_some() {
            return None;
        }
        self.pages.get_mut(&page_num)
    }

    /// The bytes of a readable page, for compiled code to read until it lets them go. Nothing changes them while they
    /// are held: a store to the page copies it first.
    #[cfg(feature = "native-jit")]
    pub(crate) fn hold_page(&self, page_num: u64) -> Option<Rc<dyn ounce_recompiler::PageBytes>> {
        #[cfg(feature = "nce")]
        if self.arena.is_some() {
            return None;
        }
        let page = self.pages.get(&page_num)?;
        let bytes = page.perm.read.then(|| Rc::clone(&page.data.0))?;
        Some(bytes)
    }

    /// The bytes of a page the guest may read and write, lent to compiled code to store to until
    /// [`Memory::take_back_page`]. A page holding translated code is not lent: its stores have to be counted. The page
    /// reads as zeros meanwhile, so nothing may read it; its permissions stay.
    #[cfg(feature = "native-jit")]
    pub(crate) fn lend_page(&mut self, page_num: u64) -> Option<Rc<dyn ounce_recompiler::LentBytes>> {
        #[cfg(feature = "nce")]
        if self.arena.is_some() {
            return None;
        }
        let zeros = self.zeros();
        let page = self.pages.get_mut(&page_num)?;
        if !(page.perm.read && page.perm.write) || page.holds_code {
            return None;
        }
        // a copy of its own first, as the store about to happen would make
        page.data_mut();
        let frame = std::mem::replace(&mut page.data.0, zeros);
        Some(frame)
    }

    /// Puts back the bytes [`Memory::lend_page`] gave for `page_num`.
    #[cfg(feature = "native-jit")]
    pub(crate) fn take_back_page(&mut self, page_num: u64, bytes: Rc<dyn ounce_recompiler::LentBytes>) {
        let frame = bytes.into_any().downcast::<Frame>().expect("bytes this memory lent");
        let page = self
            .pages
            .get_mut(&page_num)
            .expect("a page lent for a run stays mapped");
        page.data.0 = frame;
    }

    /// Access the Page for a page number (VA >> 12), if mapped.
    pub fn get_page(&self, page_num: u64) -> Option<&Page> {
        self.pages.get(&page_num)
    }

    /// Read raw byte slice from virtual memory.
    #[inline]
    pub fn read_bytes(&self, addr: u64, buf: &mut [u8]) -> Result<(), MemoryError> {
        self.copy_out(addr, buf, false)
    }

    /// Reads instruction bytes: every page must be executable, and need not be readable.
    #[inline]
    pub(crate) fn fetch_bytes(&self, addr: u64, buf: &mut [u8]) -> Result<(), MemoryError> {
        self.copy_out(addr, buf, true)
    }

    #[inline(always)]
    fn copy_out(&self, addr: u64, buf: &mut [u8], fetch: bool) -> Result<(), MemoryError> {
        if !buf.is_empty() && addr.checked_add((buf.len() - 1) as u64).is_none() {
            return Err(MemoryError::Unmapped { addr });
        }
        let mut curr_addr = addr;
        let mut offset = 0;

        while offset < buf.len() {
            let page_idx = curr_addr >> 12;
            let page_offset = (curr_addr as usize) & (PAGE_SIZE - 1);
            let bytes_in_page = (PAGE_SIZE - page_offset).min(buf.len() - offset);

            let page = self
                .pages
                .get(&page_idx)
                .ok_or(MemoryError::Unmapped { addr: curr_addr })?;

            if !(if fetch { page.perm.execute } else { page.perm.read }) {
                return Err(MemoryError::PermissionDenied {
                    addr: curr_addr,
                    required: if fetch { "EXECUTE" } else { "READ" },
                    actual: page.perm,
                });
            }

            match self.arena_read(curr_addr, &mut buf[offset..offset + bytes_in_page]) {
                Some(result) => result?,
                None => buf[offset..offset + bytes_in_page]
                    .copy_from_slice(&page.data()[page_offset..page_offset + bytes_in_page]),
            }

            offset += bytes_in_page;
            if offset < buf.len() {
                curr_addr += bytes_in_page as u64;
            }
        }

        Ok(())
    }

    /// The fault a store of `len` bytes at `addr` would take, without storing anything.
    pub(crate) fn check_write(&self, addr: u64, len: usize) -> Result<(), MemoryError> {
        if len == 0 {
            return Ok(());
        }
        let end = addr
            .checked_add((len - 1) as u64)
            .ok_or(MemoryError::Unmapped { addr })?;
        let mut next = addr;
        loop {
            let page = self
                .pages
                .get(&(next >> 12))
                .ok_or_else(|| absent_write(&self.past_eof, next))?;
            if !page.perm.write {
                return Err(MemoryError::PermissionDenied {
                    addr: next,
                    required: "WRITE",
                    actual: page.perm,
                });
            }
            if next >> 12 == end >> 12 {
                return Ok(());
            }
            next = (next | (PAGE_SIZE as u64 - 1)) + 1;
        }
    }

    /// A store made of several parts (a pair, several registers, several elements) calls this first: it
    /// faults, writing nothing, if the parts cross a page and any byte could not be written.
    #[inline]
    pub(crate) fn check_write_span(&self, addr: u64, len: usize) -> Result<(), MemoryError> {
        if len != 0 && addr >> 12 != addr.wrapping_add(len as u64 - 1) >> 12 {
            self.check_write(addr, len)?;
        }
        Ok(())
    }

    /// Write raw byte slice into virtual memory.
    #[inline]
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), MemoryError> {
        if !data.is_empty() && addr.checked_add((data.len() - 1) as u64).is_none() {
            return Err(MemoryError::Unmapped { addr });
        }
        // A faulting cross-page guest store must not modify its accessible prefix.
        // Keep the common single-page path to one page-table lookup.
        if !data.is_empty() && addr >> 12 != (addr + (data.len() - 1) as u64) >> 12 {
            self.check_write(addr, data.len())?;
        }
        let mut curr_addr = addr;
        let mut offset = 0;

        while offset < data.len() {
            let page_idx = curr_addr >> 12;
            let page_offset = (curr_addr as usize) & (PAGE_SIZE - 1);
            let bytes_in_page = (PAGE_SIZE - page_offset).min(data.len() - offset);

            let page = self
                .pages
                .get_mut(&page_idx)
                .ok_or_else(|| absent_write(&self.past_eof, curr_addr))?;

            if !page.perm.write {
                return Err(MemoryError::PermissionDenied {
                    addr: curr_addr,
                    required: "WRITE",
                    actual: page.perm,
                });
            }

            // Borrow the disjoint arena field directly so permission checking, copying and
            // code invalidation share one page-table lookup, including for ordinary RAM.
            #[cfg(feature = "nce")]
            if let Some(arena) = &mut self.arena {
                arena
                    .write(curr_addr, &data[offset..offset + bytes_in_page])
                    .map_err(|_| MemoryError::Unmapped { addr: curr_addr })?;
            }
            #[cfg(feature = "nce")]
            let in_arena = self.arena.is_some();
            #[cfg(not(feature = "nce"))]
            let in_arena = false;
            if !in_arena {
                page.data_mut()[page_offset..page_offset + bytes_in_page]
                    .copy_from_slice(&data[offset..offset + bytes_in_page]);
            }
            if page.holds_code {
                self.code_write_gen += 1;
                page.code_write_gen = self.code_write_gen;
                self.code_stores.record(self.code_write_gen, page_idx);
            }

            offset += bytes_in_page;
            if offset < data.len() {
                curr_addr += bytes_in_page as u64;
            }
        }

        Ok(())
    }

    /// Whether the guest's bytes live in the host window `--cpu=native` runs them from, not in the pages here.
    #[inline(always)]
    pub(crate) fn has_arena(&self) -> bool {
        #[cfg(feature = "nce")]
        {
            self.arena.is_some()
        }
        #[cfg(not(feature = "nce"))]
        {
            false
        }
    }

    #[inline(always)]
    fn read_in_page<const N: usize>(&self, addr: u64) -> Result<[u8; N], MemoryError> {
        let page_offset = (addr as usize) & (PAGE_SIZE - 1);
        if page_offset <= PAGE_SIZE - N && !self.has_arena() {
            let page = self.pages.get(&(addr >> 12)).ok_or(MemoryError::Unmapped { addr })?;
            if !page.perm.read {
                return Err(MemoryError::PermissionDenied {
                    addr,
                    required: "READ",
                    actual: page.perm,
                });
            }
            let mut buf = [0u8; N];
            buf.copy_from_slice(&page.data()[page_offset..page_offset + N]);
            return Ok(buf);
        }
        let mut buf = [0u8; N];
        self.read_bytes(addr, &mut buf)?;
        Ok(buf)
    }

    #[inline(always)]
    fn write_in_page<const N: usize>(&mut self, addr: u64, data: [u8; N]) -> Result<(), MemoryError> {
        let page_offset = (addr as usize) & (PAGE_SIZE - 1);
        if page_offset <= PAGE_SIZE - N && !self.has_arena() {
            let page = self
                .pages
                .get_mut(&(addr >> 12))
                .ok_or_else(|| absent_write(&self.past_eof, addr))?;
            if !page.perm.write {
                return Err(MemoryError::PermissionDenied {
                    addr,
                    required: "WRITE",
                    actual: page.perm,
                });
            }
            page.data_mut()[page_offset..page_offset + N].copy_from_slice(&data);
            if page.holds_code {
                self.code_write_gen += 1;
                page.code_write_gen = self.code_write_gen;
                self.code_stores.record(self.code_write_gen, addr >> 12);
            }
            return Ok(());
        }
        self.write_bytes(addr, &data)
    }

    // Scalar reads (Little Endian)
    #[inline]
    pub fn read_u8(&self, addr: u64) -> Result<u8, MemoryError> {
        Ok(self.read_in_page::<1>(addr)?[0])
    }

    #[inline]
    pub fn read_u16(&self, addr: u64) -> Result<u16, MemoryError> {
        Ok(u16::from_le_bytes(self.read_in_page::<2>(addr)?))
    }

    #[inline]
    pub fn read_u32(&self, addr: u64) -> Result<u32, MemoryError> {
        Ok(u32::from_le_bytes(self.read_in_page::<4>(addr)?))
    }

    #[inline]
    pub fn read_u64(&self, addr: u64) -> Result<u64, MemoryError> {
        Ok(u64::from_le_bytes(self.read_in_page::<8>(addr)?))
    }

    /// Instruction fetch: the page must be executable, and need not be readable.
    #[inline]
    pub(crate) fn fetch_u32(&self, addr: u64) -> Result<u32, MemoryError> {
        let page = self.pages.get(&(addr >> 12)).ok_or(MemoryError::Unmapped { addr })?;
        if !page.perm.execute {
            return Err(MemoryError::PermissionDenied {
                addr,
                required: "EXECUTE",
                actual: page.perm,
            });
        }
        let offset = (addr as usize) & (PAGE_SIZE - 1);
        if offset <= PAGE_SIZE - 4 && !self.has_arena() {
            let mut word = [0u8; 4];
            word.copy_from_slice(&page.data()[offset..offset + 4]);
            return Ok(u32::from_le_bytes(word));
        }
        let mut word = [0u8; 4];
        self.fetch_bytes(addr, &mut word)?;
        Ok(u32::from_le_bytes(word))
    }

    /// The word at `pc` for a diagnostic or trace, if the guest could either execute or read it.
    pub(crate) fn peek_u32(&self, pc: u64) -> Option<u32> {
        self.fetch_u32(pc).or_else(|_| self.read_u32(pc)).ok()
    }

    // Scalar writes (Little Endian)
    #[inline]
    pub fn write_u8(&mut self, addr: u64, val: u8) -> Result<(), MemoryError> {
        self.write_in_page::<1>(addr, [val])
    }

    #[inline]
    pub fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), MemoryError> {
        self.write_in_page::<2>(addr, val.to_le_bytes())
    }

    #[inline]
    pub fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), MemoryError> {
        self.write_in_page::<4>(addr, val.to_le_bytes())
    }

    #[inline]
    pub fn write_u64(&mut self, addr: u64, val: u64) -> Result<(), MemoryError> {
        self.write_in_page::<8>(addr, val.to_le_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accesses_at_address_space_end_do_not_wrap_or_overflow() {
        let mut memory = Memory::new();
        memory.map_range(u64::MAX, 1, Permission::READ_WRITE);
        memory.write_u8(u64::MAX, 7).unwrap();
        assert_eq!(memory.read_u8(u64::MAX).unwrap(), 7);
        assert!(memory.read_bytes(u64::MAX, &mut [0; 2]).is_err());
        assert!(memory.write_bytes(u64::MAX, &[8, 9]).is_err());
        assert_eq!(memory.read_u8(u64::MAX).unwrap(), 7);
    }

    #[test]
    fn guarded_page_count_tracks_mapping_changes() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 0x3000, Permission::READ_WRITE);
        memory.set_guarded(0x1000, 0x1000, true);
        memory.set_guarded(0x3000, 0x1000, true);
        assert!(memory.has_guarded_pages());

        memory.map_range(0x1000, 0x1000, Permission::READ_WRITE);
        assert!(memory.has_guarded_pages());
        memory.move_range(0x3000, 0x4000, PAGE_SIZE);
        memory.unmap_range(0x4000, PAGE_SIZE);
        assert!(!memory.has_guarded_pages());
    }

    #[test]
    fn test_map_range_covers_exactly_the_intersecting_pages() {
        let cases = [
            (0x0000, 1, 1),
            (0x1000, PAGE_SIZE, 1),
            (0x1000, PAGE_SIZE + 1, 2),
            (0x1001, PAGE_SIZE - 1, 1),
            (0x1001, PAGE_SIZE, 2),
            (0x1FFF, 1, 1),
            (0x1FFF, 2, 2),
            (0x1FFF, PAGE_SIZE + 1, 2),
            (0x1FFF, PAGE_SIZE + 2, 3),
        ];

        for (base_addr, size, expected_pages) in cases {
            let mut memory = Memory::new();
            memory.map_range(base_addr, size, Permission::READ_WRITE);

            let first_page = base_addr >> 12;
            assert_eq!(memory.pages.len(), expected_pages);
            for page in first_page..first_page + expected_pages as u64 {
                assert!(memory.is_mapped(page * PAGE_SIZE as u64));
            }
            if first_page > 0 {
                assert!(!memory.is_mapped((first_page - 1) * PAGE_SIZE as u64));
            }
            assert!(!memory.is_mapped((first_page + expected_pages as u64) * PAGE_SIZE as u64));
        }
    }

    #[test]
    fn test_read_write_bytes_across_unaligned_mapped_pages() {
        let mut memory = Memory::new();
        let base_addr = 0x1FFF;
        let data: Vec<u8> = (0..PAGE_SIZE + 2).map(|i| i as u8).collect();
        memory.map_range(base_addr, data.len(), Permission::READ_WRITE);

        memory.write_bytes(base_addr, &data).unwrap();
        let mut actual = vec![0; data.len()];
        memory.read_bytes(base_addr, &mut actual).unwrap();
        assert_eq!(actual, data);
    }

    #[test]
    fn test_read_write_scalar_across_page_boundary() {
        let mut memory = Memory::new();
        memory.map_range(0x1FFC, 8, Permission::READ_WRITE);

        memory.write_u64(0x1FFC, 0x0123_4567_89AB_CDEF).unwrap();
        assert_eq!(memory.read_u64(0x1FFC).unwrap(), 0x0123_4567_89AB_CDEF);
        assert_eq!(memory.read_u32(0x2000).unwrap(), 0x0123_4567);
    }

    #[test]
    fn test_read_only_permissions_apply_to_every_mapped_page() {
        let mut memory = Memory::new();
        memory.map_range(0x1FFF, 2, Permission::READ_ONLY);

        let mut actual = [1; 2];
        memory.read_bytes(0x1FFF, &mut actual).unwrap();
        assert_eq!(actual, [0; 2]);

        for addr in [0x1FFF, 0x2000] {
            assert!(matches!(
                memory.write_u8(addr, 1),
                Err(MemoryError::PermissionDenied {
                    addr: denied_addr,
                    required: "WRITE",
                    actual: Permission::READ_ONLY,
                }) if denied_addr == addr
            ));
            assert_eq!(memory.read_u8(addr).unwrap(), 0);
        }
    }

    #[test]
    fn test_access_to_adjacent_unmapped_page_is_rejected() {
        let mut memory = Memory::new();
        memory.map_range(0x1FFF, 2, Permission::READ_WRITE);

        assert!(matches!(
            memory.read_u8(0x3000),
            Err(MemoryError::Unmapped { addr: 0x3000 })
        ));
        assert!(matches!(
            memory.write_u8(0x3000, 1),
            Err(MemoryError::Unmapped { addr: 0x3000 })
        ));
    }

    #[test]
    fn test_empty_range_does_not_map_or_replace_pages() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1FFF, 42).unwrap();

        for base_addr in [0, 0x1000, 0x1FFF, 0x2000, u64::MAX] {
            memory.map_range(base_addr, 0, Permission::NONE);
        }

        assert_eq!(memory.pages.len(), 1);
        assert_eq!(memory.read_u8(0x1FFF).unwrap(), 42);
        memory.write_u8(0x1FFF, 43).unwrap();
        assert_eq!(memory.read_u8(0x1FFF).unwrap(), 43);
    }

    #[test]
    fn test_map_range_can_end_at_the_last_address() {
        let cases = [
            (u64::MAX, 1, 1),
            (u64::MAX - PAGE_SIZE as u64 + 1, PAGE_SIZE, 1),
            (u64::MAX - PAGE_SIZE as u64, PAGE_SIZE + 1, 2),
        ];

        for (base_addr, size, expected_pages) in cases {
            let mut memory = Memory::new();
            memory.map_range(base_addr, size, Permission::READ_WRITE);

            assert_eq!(memory.pages.len(), expected_pages);
            assert!(memory.is_mapped(base_addr));
            assert!(memory.is_mapped(u64::MAX));
            assert!(!memory.is_mapped(0));
        }
    }

    #[test]
    fn test_overflowing_range_is_rejected_before_mapping() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 42).unwrap();

        for (base_addr, size) in [(u64::MAX, 2), (u64::MAX - PAGE_SIZE as u64 + 1, PAGE_SIZE + 1)] {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                memory.map_range(base_addr, size, Permission::READ_WRITE);
            }));

            assert!(result.is_err());
            assert_eq!(memory.pages.len(), 1);
            assert_eq!(memory.read_u8(0x1000).unwrap(), 42);
        }
    }

    // The page table keeps a one-entry "last page" hint; these tests check that no sequence of
    // mapping changes lets the hint change what an access returns.

    #[test]
    fn page_hint_after_map_then_access() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u32(0x1004, 0xAABB_CCDD).unwrap();
        assert_eq!(memory.read_u32(0x1004).unwrap(), 0xAABB_CCDD);
        // A neighbouring page mapped after the hint was set is found and is independent.
        memory.map_range(0x2000, PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(memory.read_u32(0x2004).unwrap(), 0);
        memory.write_u32(0x2004, 7).unwrap();
        assert_eq!(memory.read_u32(0x1004).unwrap(), 0xAABB_CCDD);
        assert_eq!(memory.read_u32(0x2004).unwrap(), 7);
    }

    #[test]
    fn page_hint_after_unmap_faults() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 3 * PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 1).unwrap();
        memory.write_u8(0x2000, 2).unwrap();
        memory.write_u8(0x3000, 3).unwrap();
        // Hint now names the page at 0x3000.
        memory.unmap_range(0x3000, PAGE_SIZE);
        assert!(matches!(
            memory.read_u8(0x3000),
            Err(MemoryError::Unmapped { addr: 0x3000 })
        ));
        assert!(matches!(
            memory.write_u8(0x3000, 9),
            Err(MemoryError::Unmapped { addr: 0x3000 })
        ));
        // Unmapping a page that is not last moves another page into the freed slot.
        memory.read_u8(0x2000).unwrap();
        memory.unmap_range(0x1000, PAGE_SIZE);
        assert!(matches!(
            memory.read_u8(0x1000),
            Err(MemoryError::Unmapped { addr: 0x1000 })
        ));
        assert!(matches!(
            memory.write_u8(0x1000, 9),
            Err(MemoryError::Unmapped { addr: 0x1000 })
        ));
        assert_eq!(memory.read_u8(0x2000).unwrap(), 2);
        assert!(!memory.is_mapped(0x1000));
        assert!(!memory.is_mapped(0x3000));
    }

    #[test]
    fn page_hint_sees_current_permissions_after_protect() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 5).unwrap();
        memory.protect_range(0x1000, PAGE_SIZE, Permission::READ_ONLY);
        assert!(matches!(
            memory.write_u8(0x1000, 6),
            Err(MemoryError::PermissionDenied {
                addr: 0x1000,
                required: "WRITE",
                ..
            })
        ));
        assert_eq!(memory.read_u8(0x1000).unwrap(), 5);
        memory.protect_range(0x1000, PAGE_SIZE, Permission::NONE);
        assert!(matches!(
            memory.read_u8(0x1000),
            Err(MemoryError::PermissionDenied {
                addr: 0x1000,
                required: "READ",
                ..
            })
        ));
        memory.protect_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 6).unwrap();
        assert_eq!(memory.read_u8(0x1000).unwrap(), 6);
    }

    #[test]
    fn page_hint_after_remap_and_move_sees_new_contents() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 2 * PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u64(0x1000, 0x1111).unwrap();
        memory.write_u64(0x2000, 0x2222).unwrap();
        // Remapping over a page replaces it with a zeroed page.
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(memory.read_u64(0x1000).unwrap(), 0);
        assert_eq!(memory.read_u64(0x2000).unwrap(), 0x2222);
        // Unmap then map again yields a fresh page too.
        memory.write_u64(0x2000, 0x3333).unwrap();
        memory.unmap_range(0x2000, PAGE_SIZE);
        memory.map_range(0x2000, PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(memory.read_u64(0x2000).unwrap(), 0);
        // Moving a page makes its data appear at the destination and removes the source.
        memory.write_u64(0x1000, 0x4444).unwrap();
        memory.move_range(0x1000, 0x8000, PAGE_SIZE);
        assert!(memory.read_u64(0x1000).is_err());
        assert_eq!(memory.read_u64(0x8000).unwrap(), 0x4444);
        assert_eq!(memory.read_u64(0x2000).unwrap(), 0);
    }

    #[test]
    fn page_hint_write_to_code_page_bumps_code_generation() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 2 * PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        memory.mark_code_range(0x1000, 0x2000);
        let start = memory.code_write_gen();
        // Read through the hint first, then write: the hinted page must still count the write.
        memory.read_u32(0x1000).unwrap();
        memory.write_u32(0x1000, 1).unwrap();
        assert_eq!(memory.code_write_gen(), start + 1);
        memory.write_u8(0x1001, 2).unwrap();
        assert_eq!(memory.code_write_gen(), start + 2);
        assert!(memory.code_written_since(0x1000, 0x2000, start));
        // A write to the neighbouring, non-code page leaves the generation alone.
        memory.write_u32(0x2000, 1).unwrap();
        assert_eq!(memory.code_write_gen(), start + 2);
        memory.write_u32(0x1000, 3).unwrap();
        assert_eq!(memory.code_write_gen(), start + 3);
    }

    #[test]
    fn stored_code_pages_are_named_or_said_to_be_unknown() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 4 * PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        memory.mark_code_range(0x1000, 0x4000);
        let start = memory.code_write_gen();
        assert_eq!(memory.code_pages_stored_since(start), Some(vec![]));
        memory.write_u32(0x1000, 1).unwrap();
        memory.write_bytes(0x2FFE, &[1; 4]).unwrap(); // pages 2 and 3
        memory.write_u32(0x4000, 1).unwrap(); // holds no code
        assert_eq!(memory.code_pages_stored_since(start), Some(vec![1, 2, 3]));
        assert_eq!(memory.clone().code_pages_stored_since(start + 1), Some(vec![2, 3]));
        assert_eq!(memory.code_pages_stored_since(start + 4), None, "not this memory's");

        memory.protect_range(0x2000, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        let changed = memory.code_write_gen();
        memory.write_u32(0x1000, 1).unwrap();
        assert_eq!(memory.code_pages_stored_since(start), None);
        assert_eq!(memory.code_pages_stored_since(changed), Some(vec![1]));

        for _ in 1..CodeStores::LEN {
            memory.write_u32(0x1000, 1).unwrap();
        }
        assert_eq!(memory.code_pages_stored_since(changed), Some(vec![1; CodeStores::LEN]));
        memory.write_u32(0x1000, 1).unwrap();
        assert_eq!(memory.code_pages_stored_since(changed), None);
        // the unmapping leaves the older store at its index, which must not be taken for it
        memory.unmap_range(0x1000, PAGE_SIZE);
        assert_eq!(memory.code_pages_stored_since(memory.code_write_gen() - 1), None);
    }

    #[test]
    fn page_hint_alternating_pages_stay_distinct() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE);
        memory.map_range(0x5000, PAGE_SIZE, Permission::READ_ONLY);
        for i in 0..16u64 {
            memory.write_u64(0x1000 + i * 8, i).unwrap();
            assert!(memory.write_u64(0x5000 + i * 8, i).is_err());
            assert_eq!(memory.read_u64(0x5000 + i * 8).unwrap(), 0);
            assert_eq!(memory.read_u64(0x1000 + i * 8).unwrap(), i);
        }
    }

    #[test]
    fn page_hint_fault_snapshot_is_independent_of_the_original() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 3 * PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 1).unwrap();
        memory.write_u8(0x2000, 2).unwrap();
        memory.write_u8(0x3000, 3).unwrap();
        // The hint now names the page at 0x3000; the snapshot starts with its own hint.
        let mut snapshot = memory
            .fault_snapshot()
            .expect("software-backed memory can be snapshotted");
        // Change the original: free a page that is not last (another page moves into its slot) and write.
        memory.unmap_range(0x2000, PAGE_SIZE);
        memory.write_u8(0x1000, 0xEE).unwrap();
        // The snapshot still has every page with its old contents.
        assert_eq!(snapshot.read_u8(0x1000).unwrap(), 1);
        assert_eq!(snapshot.read_u8(0x2000).unwrap(), 2);
        assert_eq!(snapshot.read_u8(0x3000).unwrap(), 3);
        // Change the snapshot; the original must not see it.
        snapshot.write_u8(0x3000, 0x77).unwrap();
        snapshot.unmap_range(0x1000, PAGE_SIZE);
        assert_eq!(memory.read_u8(0x3000).unwrap(), 3);
        assert_eq!(memory.read_u8(0x1000).unwrap(), 0xEE);
        assert!(matches!(
            memory.read_u8(0x2000),
            Err(MemoryError::Unmapped { addr: 0x2000 })
        ));
        assert!(matches!(
            snapshot.read_u8(0x1000),
            Err(MemoryError::Unmapped { addr: 0x1000 })
        ));
    }

    #[test]
    fn page_hint_after_unmapping_the_last_slots_never_returns_old_pages() {
        let mut memory = Memory::new();
        memory.map_range(0x1000, 3 * PAGE_SIZE, Permission::READ_WRITE);
        memory.write_u8(0x1000, 1).unwrap();
        memory.write_u8(0x2000, 2).unwrap();
        memory.write_u8(0x3000, 3).unwrap();
        // The hint names the last page; unmap a very large range (more pages than are mapped) so every
        // slot is freed, the last one included.
        memory.unmap_range(0, 0x1000_0000);
        for addr in [0x1000u64, 0x2000, 0x3000] {
            assert!(!memory.is_mapped(addr));
            assert!(matches!(
                memory.read_u8(addr),
                Err(MemoryError::Unmapped { addr: a }) if a == addr
            ));
        }
        // Map one page again at an address that used to hold data: it is a fresh zeroed page.
        memory.map_range(0x2000, PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(memory.read_u8(0x2000).unwrap(), 0);
        assert!(matches!(
            memory.read_u8(0x3000),
            Err(MemoryError::Unmapped { addr: 0x3000 })
        ));
        assert!(matches!(
            memory.read_u8(0x1000),
            Err(MemoryError::Unmapped { addr: 0x1000 })
        ));
    }

    /// A page clone shares its bytes; the first write on either side copies them, so each keeps its
    /// own contents, and a second write on the now-unshared page copies nothing.
    #[test]
    fn cloned_pages_share_bytes_until_a_write() {
        let mut original = Page::new(Permission::READ_WRITE);
        original.data_mut()[0] = 0x11;
        let mut copy = original.clone();
        assert!(
            Rc::ptr_eq(&original.data.0, &copy.data.0),
            "a cloned page shares its bytes"
        );

        copy.data_mut()[0] = 0x22;
        assert_eq!(
            original.data()[0],
            0x11,
            "a store in the copy must not reach the original"
        );
        assert_eq!(copy.data()[0], 0x22);
        assert!(
            !Rc::ptr_eq(&original.data.0, &copy.data.0),
            "the first write unshares the page"
        );

        let unshared = Rc::as_ptr(&copy.data.0);
        copy.data_mut()[0] = 0x33;
        assert_eq!(
            Rc::as_ptr(&copy.data.0),
            unshared,
            "a second write on an unshared page copies nothing"
        );
        assert_eq!(copy.data()[0], 0x33);
        assert_eq!(original.data()[0], 0x11);
    }

    /// Every read path of a cloned address space reads the shared bytes without copying them: the
    /// page stays shared and the allocation is the same.
    #[test]
    fn reads_of_a_cloned_address_space_do_not_copy_page_bytes() {
        let mut memory = Memory::new();
        memory.map_range(0x10_000, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        memory.write_u32(0x10_000, 0x1122_3344).unwrap();
        let copy = memory.clone();
        let page = 0x10_000 >> 12;
        assert!(
            Rc::ptr_eq(
                &memory.pages.get(&page).unwrap().data.0,
                &copy.pages.get(&page).unwrap().data.0
            ),
            "a cloned address space shares its page bytes"
        );
        let shared = Rc::as_ptr(&copy.pages.get(&page).unwrap().data.0);

        // The scalar, slice and instruction-fetch read paths.
        assert_eq!(copy.read_u8(0x10_000).unwrap(), 0x44);
        assert_eq!(copy.read_u32(0x10_000).unwrap(), 0x1122_3344);
        let mut bytes = [0u8; 4];
        copy.read_bytes(0x10_000, &mut bytes).unwrap();
        assert_eq!(bytes, [0x44, 0x33, 0x22, 0x11]);
        assert_eq!(copy.fetch_u32(0x10_000).unwrap(), 0x1122_3344);

        assert_eq!(
            Rc::as_ptr(&copy.pages.get(&page).unwrap().data.0),
            shared,
            "reads must not copy the page"
        );
        assert_eq!(Rc::strong_count(&copy.pages.get(&page).unwrap().data.0), 2);
    }

    /// A cloned address space copies page metadata: a permission, guarded or code mark in one is
    /// not seen in the other, and a write to code bumps only the writer's generation.
    #[test]
    fn cloned_address_spaces_have_independent_page_metadata() {
        let mut original = Memory::new();
        original.map_range(0x10_000, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        original.write_u32(0x10_000, 0x1234_5678).unwrap();
        let mut copy = original.clone();
        let page = 0x10_000 >> 12;

        copy.mark_code_range(0x10_000, 0x11_000);
        assert!(!original.get_page(page).unwrap().holds_code);
        let generation = original.code_write_gen();
        copy.write_u32(0x10_000, 0).unwrap();
        assert!(
            copy.code_write_gen() > generation,
            "the code write bumps the copy's generation"
        );
        assert_eq!(original.code_write_gen(), generation, "and not the original's");

        copy.protect_range(0x10_000, PAGE_SIZE, Permission::READ_ONLY);
        assert_eq!(
            original.get_page(page).unwrap().perm,
            Permission::READ_WRITE_EXECUTE,
            "a child's mprotect must not change the parent's page"
        );
        assert_eq!(copy.get_page(page).unwrap().perm, Permission::READ_ONLY);

        copy.set_guarded(0x10_000, PAGE_SIZE as u64, true);
        assert!(copy.has_guarded_pages());
        assert!(!original.has_guarded_pages());
        assert!(!original.get_page(page).unwrap().guarded);
    }

    /// Dropping a cloned address space leaves the original's page unshared: the shared
    /// allocation is freed with the last reference, not leaked.
    #[test]
    fn dropping_a_cloned_address_space_leaves_the_original_unshared() {
        let mut original = Memory::new();
        original.map_range(0x10_000, PAGE_SIZE, Permission::READ_WRITE);
        original.write_u8(0x10_000, 9).unwrap();
        let page = 0x10_000 >> 12;
        let copy = original.clone();
        assert!(Rc::ptr_eq(
            &original.pages.get(&page).unwrap().data.0,
            &copy.pages.get(&page).unwrap().data.0
        ));
        drop(copy);
        assert_eq!(Rc::strong_count(&original.pages.get(&page).unwrap().data.0), 1);
        assert_eq!(original.read_u8(0x10_000).unwrap(), 9);
    }
}

#[cfg(test)]
mod fault_atomicity_tests {
    use super::*;

    #[test]
    fn cross_page_store_fault_leaves_prefix_and_code_generation_unchanged() {
        for perm in [None, Some(Permission::NONE), Some(Permission::READ_ONLY)] {
            let mut mem = Memory::new();
            mem.map_range(0x1000, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
            mem.write_u64(0x1ff8, u64::MAX).unwrap();
            mem.mark_code_range(0x1000, 0x2000);
            let generation = mem.code_write_gen();
            if let Some(perm) = perm {
                mem.map_range(0x2000, PAGE_SIZE, perm);
            }
            assert!(mem.write_u64(0x1ffc, 0).is_err());
            assert_eq!(mem.read_u64(0x1ff8).unwrap(), u64::MAX);
            assert_eq!(mem.code_write_gen(), generation);
            mem.map_range(0x2000, PAGE_SIZE, Permission::READ_WRITE);
            mem.write_u64(0x1ffc, 42).unwrap();
            assert_eq!(mem.read_u64(0x1ffc).unwrap(), 42);
        }
    }

    /// A fork's address space is a copy: stores in it never reach the original, and a page mapped
    /// only there is absent from the original.
    #[test]
    fn a_cloned_address_space_is_independent() {
        let mut original = Memory::new();
        original.map_range(0x10_000, PAGE_SIZE, Permission::READ_WRITE);
        original.write_u64(0x10_000, 0xaaaa).unwrap();
        let mut copy = original.clone();
        copy.write_u64(0x10_000, 0xbbbb).unwrap();
        assert_eq!(original.read_u64(0x10_000).unwrap(), 0xaaaa);
        assert_eq!(copy.read_u64(0x10_000).unwrap(), 0xbbbb);
        copy.map_range(0x20_000, PAGE_SIZE, Permission::READ_ONLY);
        assert!(original.read_u64(0x20_000).is_err());
        assert_eq!(copy.read_u64(0x20_000).unwrap(), 0);
    }

    /// The count behind `run-elf`'s memory limit: bytes a fork shares are counted once, a write copies and
    /// counts the page, and dropping an address space gives back what only it held.
    #[test]
    fn guest_bytes_counts_held_copies_and_past_eof_entries() {
        let start = guest_bytes();
        let held = Held::new(vec![0; 10_000]);
        let copy = held.clone();
        assert_eq!(guest_bytes() - start, 20_000);
        drop((held, copy));
        let mut memory = Memory::new();
        memory.map_past_eof(0x10_0000, 16 * PAGE_SIZE as u64, Permission::READ_WRITE);
        assert_eq!(guest_bytes() - start, 16 * PAGE_ENTRY_BYTES);
        let child = memory.clone();
        assert_eq!(guest_bytes() - start, 32 * PAGE_ENTRY_BYTES);
        memory.unmap_range(0x10_0000, 8 * PAGE_SIZE);
        assert_eq!(guest_bytes() - start, 24 * PAGE_ENTRY_BYTES);
        drop((memory, child));
        assert_eq!(guest_bytes(), start);
    }

    #[test]
    fn guest_bytes_counts_the_records_of_unmapped_code_pages() {
        let start = guest_bytes();
        let mut memory = Memory::new();
        memory.map_range(0x10_0000, 4 * PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        memory.mark_code_range(0x10_0000, 0x10_0000 + 4 * PAGE_SIZE as u64);
        memory.unmap_range(0x10_0000, 4 * PAGE_SIZE);
        assert_eq!(guest_bytes() - start, 4 * UNMAPPED_ENTRY_BYTES);
        let child = memory.clone();
        assert_eq!(guest_bytes() - start, 8 * UNMAPPED_ENTRY_BYTES);
        drop((memory, child));
        assert_eq!(guest_bytes(), start);
    }

    #[test]
    fn an_unmap_gives_back_the_page_tables_room() {
        let mut memory = Memory::new();
        memory.map_range(0x10_0000, 4096 * PAGE_SIZE, Permission::READ_WRITE);
        memory.unmap_range(0x10_0000, 4095 * PAGE_SIZE);
        for table in [&memory.pages, &memory.clone().pages] {
            assert!(table.slots.capacity() <= most_room(1) && table.index.capacity() <= most_room(1));
        }
    }

    #[test]
    fn guest_bytes_counts_shared_pages_once_and_copies_when_written() {
        let start = guest_bytes();
        let held = || guest_bytes() - start;
        let (page, entry) = (PAGE_SIZE as u64, PAGE_ENTRY_BYTES);
        let mut original = Memory::new();
        original.map_range(0x10_000, 2 * PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(held(), 2 * (page + entry));
        let mut copy = original.clone();
        assert_eq!(held(), 2 * (page + entry) + 2 * entry);
        copy.write_u8(0x10_000, 1).unwrap();
        assert_eq!(held(), 3 * page + 4 * entry);
        copy.write_u8(0x10_001, 2).unwrap();
        assert_eq!(held(), 3 * page + 4 * entry, "a page is copied once");
        drop(copy);
        assert_eq!(held(), 2 * (page + entry));
        drop(original);
        assert_eq!(held(), 0);
    }

    #[test]
    fn untouched_pages_cost_no_page_memory_until_written() {
        let start = guest_bytes();
        let held = || guest_bytes() - start;
        let (page, entry) = (PAGE_SIZE as u64, PAGE_ENTRY_BYTES);
        let mut memory = Memory::new();
        memory.map_untouched(0x10_000, 2048 * PAGE_SIZE, Permission::READ_WRITE);
        assert_eq!(held(), page + 2048 * entry);
        memory.write_u8(0x10_000, 7).unwrap();
        assert_eq!(held(), 2 * page + 2048 * entry);
        assert_eq!(memory.read_u8(0x10_000).unwrap(), 7);
        assert_eq!(
            memory.read_u8(0x10_000 + PAGE_SIZE as u64).unwrap(),
            0,
            "the other pages stay zero"
        );
        drop(memory);
        assert_eq!(held(), 0);
    }

    #[test]
    fn a_code_change_is_still_seen_after_the_page_is_replaced_again() {
        const CODE: u64 = 0x1000;
        const SPARE: u64 = 0x8000;
        type Replace = fn(&mut Memory);
        let ways: [(&str, Replace); 3] = [
            ("map", |m| m.map_range(CODE, PAGE_SIZE, Permission::READ_WRITE_EXECUTE)),
            ("unmap and map", |m| {
                m.unmap_range(CODE, PAGE_SIZE);
                m.map_range(CODE, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
            }),
            ("move", |m| {
                m.map_range(SPARE, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
                m.move_range(SPARE, CODE, PAGE_SIZE);
            }),
        ];
        for (first_name, first) in ways {
            for (second_name, second) in ways {
                let mut memory = Memory::new();
                memory.map_range(CODE, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
                memory.mark_code_range(CODE, CODE + 4);
                let seen = memory.code_write_gen;
                first(&mut memory);
                second(&mut memory);
                assert!(
                    memory.code_written_since(CODE, CODE + 4, seen),
                    "{first_name}, then {second_name}"
                );
            }
        }
    }

    #[test]
    fn discarding_a_code_page_invalidates_its_cached_code() {
        let mut memory = Memory::new();
        memory.map_untouched(0x1000, 2 * PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
        memory.write_u32(0x1000, 0xD503_201F).unwrap();
        memory.mark_code_range(0x1000, 0x2000);
        let since = memory.code_write_gen();
        assert!(!memory.code_written_since(0x1000, 0x2000, since));
        memory.discard_range(0x1000, 2 * PAGE_SIZE as u64);
        assert!(memory.code_written_since(0x1000, 0x2000, since));
        assert!(
            !memory.code_written_since(0x2000, 0x3000, since),
            "the other page held no code"
        );
        assert_eq!(memory.fetch_u32(0x1000).unwrap(), 0);
    }

    /// A range narrower than the number of mapped pages is walked by page number, a wider one by mapped page.
    #[test]
    fn narrow_and_wide_ranges_see_the_same_pages() {
        const PAGE: u64 = PAGE_SIZE as u64;
        const BASE: u64 = 0x10_0000;
        let build = |elsewhere: usize| {
            let mut memory = Memory::new();
            // Three pages among holes, mapped out of address order.
            memory.map_untouched(BASE + 6 * PAGE, PAGE_SIZE, Permission::READ_ONLY);
            memory.map_untouched(BASE + PAGE, PAGE_SIZE, Permission::READ_WRITE);
            memory.map_untouched(BASE + 2 * PAGE, PAGE_SIZE, Permission::READ_WRITE_EXECUTE);
            memory.mark_code_range(BASE + 2 * PAGE, BASE + 3 * PAGE);
            memory.map_untouched(BASE + 0x100 * PAGE, elsewhere * PAGE_SIZE, Permission::READ_WRITE);
            memory
        };
        let here = |memory: &Memory| memory.regions_in(BASE, BASE + 0x100 * PAGE);
        // Ends inside a page as well as on its edge.
        let edges: Vec<u64> = (0..=9u64)
            .flat_map(|page| [BASE + page * PAGE, BASE + page * PAGE + 16])
            .collect();
        let mut compared = 0;
        for &start in &edges {
            for &end in edges.iter().filter(|&&end| end > start) {
                let (mut narrow, mut wide) = (build(64), build(0));
                let span = ((end - 1) >> 12) - (start >> 12);
                assert!(span < narrow.pages.len() as u64);
                // `protect_range` starts at the first whole page, so leave a page to spare.
                if span <= wide.pages.len() as u64 {
                    continue;
                }
                compared += 1;
                let size = (end - start) as usize;
                assert_eq!(
                    narrow.regions_in(start, end),
                    wide.regions_in(start, end),
                    "{start:#x}..{end:#x}"
                );
                let since = narrow.code_write_gen();
                assert_eq!(since, wide.code_write_gen());
                narrow.protect_range(start, size, Permission::NONE);
                wide.protect_range(start, size, Permission::NONE);
                assert_eq!(here(&narrow), here(&wide), "{start:#x}..{end:#x} protected");
                assert_ne!(here(&narrow), here(&build(0)), "something was protected");
                assert_eq!(narrow.code_write_gen(), wide.code_write_gen());
                let code = (BASE + 2 * PAGE, BASE + 3 * PAGE);
                assert_eq!(
                    narrow.code_written_since(code.0, code.1, since),
                    wide.code_written_since(code.0, code.1, since)
                );
            }
        }
        assert!(compared > 50, "{compared}");
    }
}
