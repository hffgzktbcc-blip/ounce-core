//! `O_ASYNC`: `SIGIO` for the owner of a socket or pipe when something happens to it, as Linux's `kill_fasync`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const O_ASYNC: u32 = 0o20000;

/// Who `F_SETOWN` named for an open file description: a process, or every process of a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    Process(u32),
    Group(u32),
}

/// What happened to a socket or pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Io {
    /// Data or a connection arrived at a socket.
    Arrived,
    /// A socket's writer has room again.
    Room,
    /// A stream socket's peer closed or stopped writing, which a reader asleep on the socket takes.
    HungUp,
    /// A connection was made, refused or reset, or an end of a pipe was closed.
    Changed,
    /// A `read` of a pipe ran: whoever writes it is told.
    PipeRead,
    /// A `write` of a pipe ran: whoever reads it is told.
    PipeWrite,
}

#[derive(Debug, Default)]
pub(super) struct Sigio {
    /// By inode: its open file descriptions that have `O_ASYNC` on
    on: RefCell<BTreeMap<u64, BTreeSet<u64>>>,
    owners: RefCell<BTreeMap<u64, Owner>>,
    /// Sockets whose writer has found no room since it last had some: only they are told of room
    full: RefCell<BTreeSet<u64>>,
    /// What happened to those inodes since the runner last looked
    events: RefCell<Vec<(u64, Io)>>,
}

impl Sigio {
    pub(super) fn turn_on(&self, ino: u64, desc: u64) {
        self.on.borrow_mut().entry(ino).or_default().insert(desc);
    }

    pub(super) fn turn_off(&self, ino: u64, desc: u64) {
        let mut on = self.on.borrow_mut();
        if let Some(descs) = on.get_mut(&ino) {
            descs.remove(&desc);
            if descs.is_empty() {
                on.remove(&ino);
            }
        }
    }

    /// `ino` is gone.
    pub(super) fn forget(&self, ino: u64) {
        self.on.borrow_mut().remove(&ino);
        self.full.borrow_mut().remove(&ino);
    }

    pub(super) fn descs(&self, ino: u64) -> Vec<u64> {
        self.on.borrow().get(&ino).into_iter().flatten().copied().collect()
    }

    pub(super) fn set_owner(&self, desc: u64, owner: Option<Owner>) {
        match owner {
            Some(owner) => self.owners.borrow_mut().insert(desc, owner),
            None => self.owners.borrow_mut().remove(&desc),
        };
    }

    pub(super) fn owner(&self, desc: u64) -> Option<Owner> {
        self.owners.borrow().get(&desc).copied()
    }

    /// Whether some descriptor of `ino` has `O_ASYNC` on.
    pub(super) fn is_on(&self, ino: u64) -> bool {
        self.on.borrow().contains_key(&ino)
    }

    /// A send found no room at `ino`. As Linux's `SOCK_ASYNC_NOSPACE`, this is recorded only while `O_ASYNC` is on,
    /// and then kept when it is turned off.
    pub(super) fn found_full(&self, ino: u64) {
        if self.is_on(ino) {
            self.full.borrow_mut().insert(ino);
        }
    }

    pub(super) fn note(&self, ino: u64, io: Io) {
        if !self.is_on(ino) || (io == Io::Room && !self.full.borrow_mut().remove(&ino)) {
            return;
        }
        self.events.borrow_mut().push((ino, io));
    }

    pub(super) fn pending(&self) -> bool {
        !self.events.borrow().is_empty()
    }

    pub(super) fn take(&self) -> Vec<(u64, Io)> {
        std::mem::take(&mut self.events.borrow_mut())
    }
}
