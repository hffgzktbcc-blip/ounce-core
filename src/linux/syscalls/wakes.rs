//! When each thing an `epoll` can watch last woke its watchers. A level-triggered entry only asks what is ready now;
//! an edge-triggered one also has to have been woken since it last reported, as Linux's ready list has it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// Times are ticks of one counter, so that a wake and a report can be put in order.
#[derive(Debug, Default)]
pub(super) struct Wakes {
    tick: Cell<u64>,
    /// By inode: the last wake of its readers and of its writers. Only what an epoll has watched is kept.
    inodes: RefCell<BTreeMap<u64, (u64, u64)>>,
    /// By process id, for a watched pidfd: when it exited or was reaped
    pids: RefCell<BTreeMap<u32, u64>>,
    /// When standard input was last read
    stdin: Cell<u64>,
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

    /// An epoll now watches `ino`: wakes are recorded from here on.
    pub(super) fn watch(&self, ino: u64) {
        self.inodes.borrow_mut().entry(ino).or_default();
    }

    pub(super) fn watch_pid(&self, pid: u32) {
        self.pids.borrow_mut().entry(pid).or_default();
    }

    /// Something arrived at `ino` to be read.
    pub(super) fn readers(&self, ino: u64) {
        let at = self.next();
        if let Some(woke) = self.inodes.borrow_mut().get_mut(&ino) {
            woke.0 = at;
        }
    }

    /// Room to write was made at `ino`.
    pub(super) fn writers(&self, ino: u64) {
        let at = self.next();
        if let Some(woke) = self.inodes.borrow_mut().get_mut(&ino) {
            woke.1 = at;
        }
    }

    /// The state of `ino` changed: an end closed or was shut down, a connection was made, refused or reset.
    pub(super) fn both(&self, ino: u64) {
        let at = self.next();
        if let Some(woke) = self.inodes.borrow_mut().get_mut(&ino) {
            *woke = (at, at);
        }
    }

    pub(super) fn pid(&self, pid: u32) {
        let at = self.next();
        if let Some(woke) = self.pids.borrow_mut().get_mut(&pid) {
            *woke = at;
        }
    }

    /// Bytes were taken from standard input.
    pub(super) fn stdin(&self) {
        self.stdin.set(self.next());
    }

    pub(super) fn of_stdin(&self) -> u64 {
        self.stdin.get()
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

#[cfg(test)]
mod tests {
    use super::Wakes;

    /// A closed pipe or socket must leave nothing behind, so wakes are kept only for what an epoll has watched.
    #[test]
    fn only_watched_inodes_and_processes_are_recorded() {
        let w = Wakes::default();
        w.both(5);
        w.writers(5);
        w.pid(3);
        assert!(w.inodes.borrow().is_empty() && w.pids.borrow().is_empty());
        w.watch(5);
        w.readers(5);
        assert_eq!(w.of_inode(5), (w.now(), 0));
        w.forget(5);
        w.both(5);
        assert!(w.inodes.borrow().is_empty());
    }
}
