//! When each thing an `epoll` can watch last woke its watchers. A level-triggered entry only asks what is ready now;
//! an edge-triggered one also has to have been woken since it last reported, as Linux's ready list has it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// Times are ticks of one counter, so that a wake and a report can be put in order.
#[derive(Debug, Default)]
pub(super) struct Wakes {
    tick: Cell<u64>,
    /// By inode: the last wake of its readers and of its writers
    inodes: RefCell<BTreeMap<u64, (u64, u64)>>,
    /// By process id: when it exited or was reaped
    pids: RefCell<BTreeMap<u32, u64>>,
}

impl Wakes {
    /// The time of a report: every wake so far is at or before it.
    pub(super) fn now(&self) -> u64 {
        self.tick.get()
    }

    /// The time of a new wake, after every report so far.
    pub(super) fn next(&self) -> u64 {
        self.tick.set(self.tick.get() + 1);
        self.tick.get()
    }

    /// Something arrived at `ino` to be read.
    pub(super) fn readers(&self, ino: u64) {
        let at = self.next();
        self.inodes.borrow_mut().entry(ino).or_default().0 = at;
    }

    /// Room to write was made at `ino`.
    pub(super) fn writers(&self, ino: u64) {
        let at = self.next();
        self.inodes.borrow_mut().entry(ino).or_default().1 = at;
    }

    /// The state of `ino` changed: an end closed or was shut down, a connection was made, refused or reset.
    pub(super) fn both(&self, ino: u64) {
        let at = self.next();
        self.inodes.borrow_mut().insert(ino, (at, at));
    }

    pub(super) fn pid(&self, pid: u32) {
        let at = self.next();
        self.pids.borrow_mut().insert(pid, at);
    }

    /// The last wakes of `ino`: (readers, writers).
    pub(super) fn of_inode(&self, ino: u64) -> (u64, u64) {
        self.inodes.borrow().get(&ino).copied().unwrap_or_default()
    }

    pub(super) fn of_pid(&self, pid: u32) -> u64 {
        self.pids.borrow().get(&pid).copied().unwrap_or_default()
    }

    /// `ino` is gone; inode numbers are not used again.
    pub(super) fn forget(&self, ino: u64) {
        self.inodes.borrow_mut().remove(&ino);
    }
}
