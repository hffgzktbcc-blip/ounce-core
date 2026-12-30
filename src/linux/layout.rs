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

/// Host alignment of every native region: the largest host page size in use on AArch64 Linux.
#[cfg(any(feature = "nce", test))]
pub(crate) const NATIVE_ALIGN: u64 = 0x1_0000;
/// The context page plus 1 MiB of rewrite stubs (see `ounce_nce::patch::CONTEXT_AREA`).
#[cfg(any(feature = "nce", test))]
pub(crate) const NATIVE_PATCH_BYTES: u64 = 0x1_0000 + 0x10_0000;
/// Longest image the main stub area can reach (a `B` branch spans +-128 MiB; keep some slack).
#[cfg(any(feature = "nce", test))]
const NATIVE_MAX_IMAGE: u64 = 120 << 20;
#[cfg(any(feature = "nce", test))]
const NATIVE_BRK_ROOM: u64 = 512 << 20;
/// Room for `mmap`. It is reserved, not committed, and has to hold what a program reserves without using: wasm3
/// takes 8 GiB and more of `PROT_NONE` for each module.
#[cfg(any(feature = "nce", test))]
pub(crate) const NATIVE_MMAP_ROOM: u64 = 64 << 30;
/// Used instead when the host will not reserve the whole window, as under `ulimit -v`.
#[cfg(feature = "nce")]
pub(crate) const NATIVE_MMAP_ROOM_SMALL: u64 = 1 << 30;
#[cfg(any(feature = "nce", test))]
const NATIVE_GUARD: u64 = 1 << 20;
#[cfg(any(feature = "nce", test))]
const NATIVE_STACK: u64 = 8 << 20;

#[cfg(any(feature = "nce", test))]
/// The host window a native guest lives in: `[lo, hi)`, with the patch area's context page at `ctx_va`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWindow {
    pub lo: u64,
    pub hi: u64,
    pub ctx_va: u64,
}

impl Layout {
    /// The layout used by the interpreter, Tier-3 and Tier-4.
    pub const fn emulated() -> Self {
        const STACK_TOP: u64 = 0x0000_7fff_0000_0000;
        const STACK_SIZE: u64 = 8 * 1024 * 1024; // as `ulimit -s` on Linux
        const MMAP_BASE: u64 = 0x0000_4000_0000_0000;
        const MMAP_LIMIT: u64 = 0x0000_7ffd_ffe0_0000; // 4 GiB and more below the stack
        Self {
            stack_top: STACK_TOP,
            stack_size: STACK_SIZE,
            mmap_base: MMAP_BASE,
            mmap_limit: MMAP_LIMIT,
            pie_base: 0x0000_0055_5555_0000,
            interp_base: 0x0000_3f00_0000_0000,
            trampoline: MMAP_BASE - PAGE,
        }
    }

    /// Layout for native execution, where guest address == host address and everything must sit in
    /// one contiguous host window (`ounce_nce::Arena` is a single range). From the low end: the patch
    /// area (context page, then rewrite stubs), the image, room for `brk`, the `rt_sigreturn`
    /// trampoline page, the `mmap` area, a guard gap and the stack.
    ///
    /// `image_lo..image_hi` is the page range the image occupies. The stubs must be within `B` range
    /// (+-128 MiB) of the code they replace, so the patch area sits right below the image and the
    /// image may span at most `NATIVE_MAX_IMAGE` bytes. Pure arithmetic: nothing is reserved or mapped.
    #[cfg(any(feature = "nce", test))]
    pub fn native(image_lo: u64, image_hi: u64, mmap_room: u64) -> Result<(Self, NativeWindow), String> {
        let ctx_va = image_lo
            .checked_sub(NATIVE_PATCH_BYTES)
            .map(|v| v & !(NATIVE_ALIGN - 1))
            .filter(|&v| v >= NATIVE_ALIGN)
            .ok_or_else(|| format!("image at {image_lo:#x} leaves no room for the patch area below it"))?;
        if image_hi <= image_lo || image_hi - ctx_va > NATIVE_MAX_IMAGE + NATIVE_PATCH_BYTES {
            return Err(format!(
                "image {image_lo:#x}..{image_hi:#x} is empty or longer than the {} MiB native limit",
                NATIVE_MAX_IMAGE >> 20
            ));
        }
        let brk_end = image_hi.next_multiple_of(NATIVE_ALIGN) + NATIVE_BRK_ROOM;
        let mmap_base = brk_end + NATIVE_ALIGN;
        let mmap_limit = mmap_base + mmap_room;
        let stack_bottom = mmap_limit + NATIVE_GUARD;
        let stack_top = stack_bottom + NATIVE_STACK;
        let layout = Self {
            stack_top,
            stack_size: NATIVE_STACK,
            mmap_base,
            mmap_limit,
            pie_base: image_lo,
            interp_base: mmap_base,
            trampoline: mmap_base - PAGE,
        };
        Ok((
            layout,
            NativeWindow {
                lo: ctx_va,
                hi: stack_top,
                ctx_va,
            },
        ))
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
        assert_eq!(l.stack_size, 8 * 1024 * 1024);
        assert_eq!(l.stack_bottom(), 0x0000_7ffe_ff80_0000);
        assert_eq!(l.mmap_base, 0x0000_4000_0000_0000);
        assert_eq!(l.mmap_limit, 0x0000_7ffd_ffe0_0000);
        assert_eq!(l.pie_base, 0x0000_0055_5555_0000);
        assert_eq!(l.interp_base, 0x0000_3f00_0000_0000);
        assert_eq!(l.trampoline, 0x0000_3fff_ffff_f000);
    }

    #[test]
    fn native_layout_orders_the_regions_inside_one_window() {
        let (l, w) = Layout::native(0x20_0000, 0x21_1000, NATIVE_MMAP_ROOM).unwrap();
        assert_eq!(w.ctx_va, 0xF_0000);
        assert_eq!(w.lo, w.ctx_va);
        assert!(
            w.ctx_va + NATIVE_PATCH_BYTES <= 0x20_0000,
            "patch area ends below the image"
        );
        assert!(
            0x21_1000 + NATIVE_BRK_ROOM <= l.trampoline,
            "brk room before the trampoline"
        );
        assert_eq!(l.trampoline + PAGE, l.mmap_base);
        assert_eq!(l.mmap_limit - l.mmap_base, NATIVE_MMAP_ROOM);
        assert!(l.stack_bottom() > l.mmap_limit, "guard gap between mmap and stack");
        assert_eq!(l.stack_top, w.hi);
        for v in [w.lo, w.hi, w.ctx_va, l.mmap_base, l.stack_bottom()] {
            assert_eq!(v % NATIVE_ALIGN, 0, "{v:#x} is 64 KiB aligned");
        }
    }

    #[test]
    fn native_layout_refuses_what_the_stubs_cannot_reach() {
        assert!(
            Layout::native(0x1000, 0x2000, NATIVE_MMAP_ROOM).is_err(),
            "no room for the patch area"
        );
        assert!(
            Layout::native(0x20_0000, 0x20_0000, NATIVE_MMAP_ROOM).is_err(),
            "empty image"
        );
        assert!(
            Layout::native(0x20_0000, 0x20_0000 + (121 << 20), NATIVE_MMAP_ROOM).is_err(),
            "image too long"
        );
        assert!(Layout::native(0x20_0000, 0x20_0000 + (100 << 20), NATIVE_MMAP_ROOM).is_ok());
    }
}
