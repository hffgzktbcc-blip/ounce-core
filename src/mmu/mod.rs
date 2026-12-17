pub mod memory;
pub mod u64_map;

pub use memory::{Memory, MemoryError, Permission};

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

/// A task's handle to an address space.
///
/// `fork` gives the child its own copy-on-write copy ([`MmuHandle::cow_copy`]); `CLONE_VM`, which
/// `vfork` and `posix_spawn` pass, gives it a handle to the parent's address space
/// ([`MmuHandle::clone_vm`]), so a store in either process is seen by both, as on Linux where they
/// share one `mm`. Tasks run one at a time, so a borrow is never held across a task switch.
#[derive(Debug)]
#[allow(dead_code)]
pub struct MmuHandle(Rc<RefCell<Memory>>);

impl MmuHandle {
    #[allow(dead_code)]
    pub fn new(memory: Memory) -> Self {
        Self(Rc::new(RefCell::new(memory)))
    }

    /// `fork`'s address space: a copy-on-write copy of this one, as a new handle. Page bytes are
    /// shared until either side writes them; page metadata and mappings are copied.
    #[allow(dead_code)]
    pub fn cow_copy(&self) -> Self {
        Self::new(self.borrow().clone())
    }

    /// `CLONE_VM`'s address space: the same one, as another handle. Both processes see each
    /// other's stores and mapping changes, as under one Linux `mm`.
    #[allow(dead_code)]
    pub fn clone_vm(&self) -> Self {
        Self(Rc::clone(&self.0))
    }

    /// Whether both handles name one address space (`CLONE_VM`), not two copies (tests).
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn shares_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    #[allow(dead_code)]
    pub fn borrow(&self) -> Ref<'_, Memory> {
        self.0.borrow()
    }

    #[allow(dead_code)]
    pub fn borrow_mut(&self) -> RefMut<'_, Memory> {
        self.0.borrow_mut()
    }
}
