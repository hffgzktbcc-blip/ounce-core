//! Guest virtual address-space layout for a Linux process.
//!
//! Every engine today uses [`Layout::emulated`]. The values are the ones the loader, the syscall
//! layer and signal delivery have always used; they live here so a later engine can pick a
//! different map without touching each user.

use super::elf::PAGE;

/// Where the stack, `mmap` area, loaded images and signal trampoline sit in the guest address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Top of the user stack (exclusive). The stack grows down from here.
    pub stack_top: u64,
    /// Size of the mapped user stack.
    pub stack_size: u64,
    /// Anonymous `mmap` allocations are carved upward from here; ELF segments must end below it.
    pub mmap_base: u64,
    /// End (exclusive) of the area anonymous `mmap` and `mremap` may move into: 4 GiB below the stack.
    pub mmap_limit: u64,
    /// Where a position-independent main program (`ET_DYN`) is placed.
    pub pie_base: u64,
    /// Where its program interpreter (`PT_INTERP`, e.g. `ld-musl-aarch64.so.1`) is placed: below the mmap area.
    pub interp_base: u64,
    /// One page holding the `rt_sigreturn` return stub, just below the mmap area.
    pub trampoline: u64,
}

impl Layout {
    /// The layout used by the interpreter, Tier-3 and Tier-4.
    pub const fn emulated() -> Self {
        const STACK_TOP: u64 = 0x0000_7fff_0000_0000;
        const STACK_SIZE: u64 = 2 * 1024 * 1024;
        const MMAP_BASE: u64 = 0x0000_4000_0000_0000;
        Self {
            stack_top: STACK_TOP,
            stack_size: STACK_SIZE,
            mmap_base: MMAP_BASE,
            mmap_limit: STACK_TOP - STACK_SIZE - (1 << 32),
            pie_base: 0x0000_0055_5555_0000,
            interp_base: 0x0000_3f00_0000_0000,
            trampoline: MMAP_BASE - PAGE,
        }
    }

    /// Lowest address of the mapped user stack.
    pub const fn stack_bottom(&self) -> u64 {
        self.stack_top - self.stack_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emulated_matches_historic_constants() {
        let l = Layout::emulated();
        assert_eq!(l.stack_top, 0x0000_7fff_0000_0000);
        assert_eq!(l.stack_size, 2 * 1024 * 1024);
        assert_eq!(l.stack_bottom(), 0x0000_7ffe_ffe0_0000);
        assert_eq!(l.mmap_base, 0x0000_4000_0000_0000);
        assert_eq!(l.mmap_limit, 0x0000_7ffd_ffe0_0000);
        assert_eq!(l.pie_base, 0x0000_0055_5555_0000);
        assert_eq!(l.interp_base, 0x0000_3f00_0000_0000);
        assert_eq!(l.trampoline, 0x0000_3fff_ffff_f000);
    }
}
