//! System V shared memory: `shmget`, `shmat`, `shmdt` and `shmctl`. A segment is a list of shared page frames, so
//! processes see each other's stores as they do in a `MAP_SHARED` anonymous mapping.

use super::*;

const IPC_PRIVATE: i32 = 0;
const IPC_CREAT: u64 = 0o1000;
const IPC_EXCL: u64 = 0o2000;
const IPC_RMID: u32 = 0;
const IPC_SET: u32 = 1;
const IPC_STAT: u32 = 2;
const IPC_INFO: u32 = 3;
const SHM_LOCK: u32 = 11;
const SHM_UNLOCK: u32 = 12;
const SHM_STAT: u32 = 13;
const SHM_INFO: u32 = 14;
const SHM_STAT_ANY: u32 = 15;
/// In a segment's mode: removed, and gone once the last process detaches
const SHM_DEST: u32 = 0o1000;
const SHM_HUGETLB: u64 = 0o4000;
const SHM_RDONLY: u64 = 0o10000;
const SHM_RND: u64 = 0o20000;
const SHM_REMAP: u64 = 0o40000;
const SHM_EXEC: u64 = 0o100000;
/// `SHMMNI`, Linux's default
const MAX_SEGMENTS: usize = 4096;
/// `sizeof(struct shmid64_ds)` on AArch64
const SHMID_DS: usize = 112;

struct Segment {
    key: i32,
    size: u64,
    frames: Vec<Rc<SharedFrame>>,
    mode: u32,
    /// Mappings of it over all processes, which `IPC_STAT` reports as `shm_nattch`
    attached: u64,
    cpid: u32,
    lpid: u32,
    atime: u64,
    dtime: u64,
    ctime: u64,
}

/// The segments of one run, which all its processes share.
#[derive(Default)]
pub(super) struct Segments {
    by_id: BTreeMap<i32, Segment>,
    last_id: i32,
}

/// One mapped piece of a segment in one process, keyed by its start address.
#[derive(Debug, Clone, Copy)]
pub(super) struct Attach {
    end: u64,
    id: i32,
    /// The address `shmat` returned, which `shmdt` takes
    base: u64,
    read_only: bool,
}

impl Process {
    fn seconds(&self) -> u64 {
        self.clock_now(0).map_or(0, |(seconds, _)| seconds)
    }

    pub(super) fn sys_shmget(&mut self, key: u64, size: u64, flags: u64) -> i64 {
        let key = key as i32;
        let ctime = self.seconds();
        let mut shm = self.shared_files.shm.borrow_mut();
        let found = (key != IPC_PRIVATE)
            .then(|| shm.by_id.iter().find(|(_, s)| s.key == key))
            .flatten();
        if let Some((&id, segment)) = found {
            if flags & IPC_CREAT != 0 && flags & IPC_EXCL != 0 {
                return -EEXIST;
            }
            if size > segment.size {
                return -EINVAL;
            }
            // every process of a run is the same user, so only the owner's bits decide
            let wanted = ((flags >> 6) | (flags >> 3) | flags) as u32 & 7;
            return if wanted & !(segment.mode >> 6) != 0 {
                -EACCES
            } else {
                i64::from(id)
            };
        }
        if key != IPC_PRIVATE && flags & IPC_CREAT == 0 {
            return -ENOENT;
        }
        if size == 0 || size > MAX_MMAP_CALL {
            return -EINVAL;
        }
        let held: u64 = shm.by_id.values().map(|s| align_up(s.size)).sum();
        if shm.by_id.len() >= MAX_SEGMENTS || held + align_up(size) > MAX_MMAP_CALL {
            return -ENOSPC;
        }
        // huge pages are not for an ordinary user
        if flags & SHM_HUGETLB != 0 {
            return -EPERM;
        }
        shm.last_id += 1;
        let id = shm.last_id;
        shm.by_id.insert(
            id,
            Segment {
                key,
                size,
                frames: (0..size.div_ceil(PAGE)).map(|_| SharedFrame::new()).collect(),
                mode: flags as u32 & 0o777,
                attached: 0,
                cpid: self.pid,
                lpid: 0,
                atime: 0,
                dtime: 0,
                ctime,
            },
        );
        i64::from(id)
    }

    pub(super) fn sys_shmat(&mut self, id: u64, addr: u64, flags: u64, mmu: &mut Memory) -> Result<i64, String> {
        let id = id as i32;
        let atime = self.seconds();
        let Some((frames, mode)) = (self.shared_files.shm.borrow().by_id.get(&id)).map(|s| (s.frames.clone(), s.mode))
        else {
            return Ok(-EINVAL);
        };
        // SHMLBA is the page size on AArch64
        if !addr.is_multiple_of(PAGE) && flags & SHM_RND == 0 {
            return Ok(-EINVAL);
        }
        let addr = addr & !(PAGE - 1);
        if addr == 0 && flags & SHM_REMAP != 0 {
            return Ok(-EINVAL);
        }
        let read_only = flags & SHM_RDONLY != 0;
        let needed = if read_only { 4 } else { 6 } | u32::from(flags & SHM_EXEC != 0);
        if needed & !(mode >> 6) != 0 {
            return Ok(-EACCES);
        }
        let len = frames.len() as u64 * PAGE;
        let base = if addr != 0 {
            if addr < PAGE || addr.checked_add(len).is_none_or(|e| e > self.layout.stack_bottom()) {
                return Ok(-EINVAL);
            }
            if flags & SHM_REMAP == 0 && self.overlaps_mapping(addr, addr + len, mmu) {
                return Ok(-EINVAL);
            }
            addr
        } else {
            let Some(base) = self.free_span(self.mmap_next, len, None, mmu) else {
                return Ok(-ENOMEM);
            };
            base
        };
        // Each mapping holds its own copy of a page until another process runs, as with a file.
        if (self.shm_attached.iter()).any(|(&start, a)| a.id == id && (start < base || a.end > base + len)) {
            return Err("shmat: a second attach of a segment in one process, whose stores one would not see".into());
        }
        let old = self.accounted_bytes(mmu, base, len);
        if self.mmap_total.saturating_sub(old) + len > MAX_MMAP_TOTAL {
            return Ok(-ENOMEM);
        }
        // held while the pieces in the way go, so that remapping a removed segment over itself does not destroy it
        self.count_attach(id, 1);
        mmu.unmap_range(base, len as usize);
        self.forget_mapping(base, base + len);
        let perm = Permission {
            read: true,
            write: !read_only,
            execute: flags & SHM_EXEC != 0,
        };
        mmu.map_range(base, len as usize, perm);
        for (i, frame) in frames.iter().enumerate() {
            mmu.share_page(base + i as u64 * PAGE, frame.clone());
        }
        self.mappings.push(Mapping {
            start: base,
            end: base + len,
            private_anon: false,
            file: None,
        });
        self.count_mappings();
        self.mmap_total = self.mmap_total.saturating_sub(old) + len;
        self.mmap_next = self.mmap_next.max(base + len);
        self.shm_attached.insert(
            base,
            Attach {
                end: base + len,
                id,
                base,
                read_only,
            },
        );
        if let Some(segment) = self.shared_files.shm.borrow_mut().by_id.get_mut(&id) {
            segment.lpid = self.pid;
            segment.atime = atime;
        }
        Ok(base as i64)
    }

    pub(super) fn sys_shmdt(&mut self, addr: u64, mmu: &mut Memory) -> i64 {
        if !addr.is_multiple_of(PAGE) {
            return -EINVAL;
        }
        // As Linux does: where attaches of two segments start at this address, only the lower piece's goes.
        let Some(id) = self.shm_attached.values().find(|a| a.base == addr).map(|a| a.id) else {
            return -EINVAL;
        };
        let pieces: Vec<(u64, u64)> = (self.shm_attached.iter())
            .filter(|(_, a)| a.base == addr && a.id == id)
            .map(|(&start, a)| (start, a.end))
            .collect();
        for (start, end) in pieces {
            let freed = self.accounted_bytes(mmu, start, end - start);
            mmu.unmap_range(start, (end - start) as usize);
            self.forget_mapping(start, end);
            self.mmap_total = self.mmap_total.saturating_sub(freed);
        }
        0
    }

    pub(super) fn sys_shmctl(&mut self, id: u64, cmd: u64, buf: u64, mmu: &mut Memory) -> Result<i64, String> {
        let id = id as i32;
        let now = self.seconds();
        let mut shm = self.shared_files.shm.borrow_mut();
        let cmd = cmd as u32;
        if matches!(cmd, IPC_INFO | SHM_STAT | SHM_INFO | SHM_STAT_ANY) {
            return Err(format!("shmctl command {cmd}, which lists the segments"));
        }
        let Some(segment) = shm.by_id.get_mut(&id) else {
            return Ok(-EINVAL);
        };
        Ok(match cmd {
            IPC_STAT => {
                if segment.mode & 0o400 == 0 {
                    return Ok(-EACCES);
                }
                let mut ds = [0u8; SHMID_DS];
                let mut put = |at: usize, bytes: &[u8]| ds[at..at + bytes.len()].copy_from_slice(bytes);
                put(0, &segment.key.to_le_bytes());
                for at in [4, 12] {
                    put(at, &(UID as u32).to_le_bytes());
                    put(at + 4, &(GID as u32).to_le_bytes());
                }
                put(20, &segment.mode.to_le_bytes());
                put(48, &segment.size.to_le_bytes());
                put(56, &segment.atime.to_le_bytes());
                put(64, &segment.dtime.to_le_bytes());
                put(72, &segment.ctime.to_le_bytes());
                put(80, &segment.cpid.to_le_bytes());
                put(84, &segment.lpid.to_le_bytes());
                put(88, &segment.attached.to_le_bytes());
                if mmu.write_bytes(buf, &ds).is_err() { -EFAULT } else { 0 }
            }
            IPC_SET => {
                let mut ds = [0u8; SHMID_DS];
                if mmu.read_bytes(buf, &mut ds).is_err() {
                    return Ok(-EFAULT);
                }
                let word = |at: usize| u32::from_le_bytes(ds[at..at + 4].try_into().unwrap());
                if word(4) != UID as u32 || word(8) != GID as u32 {
                    return Err("shmctl IPC_SET giving a segment to another user".into());
                }
                segment.mode = (segment.mode & !0o777) | (word(20) & 0o777);
                segment.ctime = now;
                0
            }
            IPC_RMID => {
                // no key finds it any more, and it goes with its last mapping
                segment.key = IPC_PRIVATE;
                segment.mode |= SHM_DEST;
                if segment.attached == 0 {
                    shm.by_id.remove(&id);
                }
                0
            }
            // nothing is ever swapped out
            SHM_LOCK | SHM_UNLOCK => 0,
            _ => -EINVAL,
        })
    }

    /// Adds `by` to the mappings of segment `id`, and destroys a removed segment that has none left.
    fn count_attach(&self, id: i32, by: i64) {
        let mut shm = self.shared_files.shm.borrow_mut();
        let Some(segment) = shm.by_id.get_mut(&id) else {
            return;
        };
        segment.attached = segment.attached.saturating_add_signed(by);
        if segment.attached == 0 && segment.mode & SHM_DEST != 0 {
            shm.by_id.remove(&id);
        }
    }

    /// `start..end` is no longer mapped here: cuts it out of the attached pieces, each of what is left counting as a
    /// mapping, as Linux counts them after a partial `munmap`.
    pub(super) fn shm_unmapped(&mut self, start: u64, end: u64) {
        let cut: Vec<(u64, Attach)> = (self.shm_attached.range(..end))
            .filter(|(_, a)| a.end > start)
            .map(|(&at, &a)| (at, a))
            .collect();
        if cut.is_empty() {
            return;
        }
        let dtime = self.seconds();
        for (at, piece) in cut {
            self.shm_attached.remove(&at);
            let left = [(at, start.min(piece.end)), (end.max(at), piece.end)];
            for (from, to) in left {
                if from < to {
                    self.shm_attached.insert(from, Attach { end: to, ..piece });
                    self.count_attach(piece.id, 1);
                }
            }
            if let Some(segment) = self.shared_files.shm.borrow_mut().by_id.get_mut(&piece.id) {
                segment.lpid = self.pid;
                segment.dtime = dtime;
            }
            self.count_attach(piece.id, -1);
        }
    }

    /// A forked child has its parent's mappings, which Linux counts as the parent's doing.
    pub(super) fn shm_inherit(&self, parent: u32) {
        for piece in self.shm_attached.values() {
            self.count_attach(piece.id, 1);
            if let Some(segment) = self.shared_files.shm.borrow_mut().by_id.get_mut(&piece.id) {
                segment.lpid = parent;
            }
        }
    }

    /// Exit and `execve` unmap everything.
    pub(in crate::linux) fn shm_detach_all(&mut self) {
        self.shm_unmapped(0, u64::MAX);
    }

    /// Whether any attached piece lies in `start..start + len`.
    pub(super) fn has_shm_in(&self, start: u64, len: u64) -> bool {
        let end = start.saturating_add(len.max(1));
        self.shm_attached.range(..end).any(|(_, a)| a.end > start)
    }

    /// Whether `mprotect` would make a read-only attach writable, which Linux refuses.
    pub(super) fn shm_read_only_in(&self, start: u64, len: u64) -> bool {
        let end = start.saturating_add(len.max(1));
        self.shm_attached
            .range(..end)
            .any(|(_, a)| a.read_only && a.end > start)
    }
}
