//! Minimal Linux AArch64 syscall layer: `SVC #0` with the number in x8 and arguments in x0..x5.
//! Anything not handled here is reported as [`Outcome::UnknownSyscall`] or [`Outcome::Unimplemented`] so the runner
//! can name it.

use super::elf::{PAGE, align_up};
use super::layout::Layout;
use super::signals::{
    CLD_CONTINUED, CLD_STOPPED, JobEvent, PendingSignal, SIGALRM, SIGPROF, SIGVTALRM, SigWait, SignalRead, UNBLOCKABLE,
};
use crate::mmu::memory::{Charge, Held, SharedFrame};
use crate::mmu::{Memory, Permission};
use std::cell::{Cell, Ref, RefCell, RefMut};
use std::collections::{BTreeMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::Instant;

mod shm;
mod sigio;
mod sockets;
mod wakes;

pub(crate) use sigio::Owner;
use sigio::{Io, O_ASYNC};

pub(crate) const F_SETOWN: u64 = 8;
pub(crate) const F_SETOWN_EX: u64 = 15;

pub const EPERM: i64 = 1;
pub(super) const E2BIG: i64 = 7;
pub(super) const ENOEXEC: i64 = 8;
pub const EAFNOSUPPORT: i64 = 97;
pub const ENOENT: i64 = 2;
pub const ESRCH: i64 = 3;
pub const EBADF: i64 = 9;
pub const EAGAIN: i64 = 11;
pub const ENOMEM: i64 = 12;
pub const EACCES: i64 = 13;
pub const EINTR: i64 = 4;
pub const EFAULT: i64 = 14;
pub const EBUSY: i64 = 16;
pub const EEXIST: i64 = 17;
pub const EXDEV: i64 = 18;
pub const ENODEV: i64 = 19;
const ECONNRESET: i64 = 104;
const EPROTONOSUPPORT: i64 = 93;
const ESOCKTNOSUPPORT: i64 = 94;
pub const ENOTDIR: i64 = 20;
pub const EISDIR: i64 = 21;
pub const EINVAL: i64 = 22;
pub const ERANGE: i64 = 34;
pub const EMFILE: i64 = 24;
pub const ENOTTY: i64 = 25;
pub const EFBIG: i64 = 27;
pub const EROFS: i64 = 30;
pub const ENOSPC: i64 = 28;
pub const ENXIO: i64 = 6;
pub const ESPIPE: i64 = 29;
pub const EPIPE: i64 = 32;
pub const ENAMETOOLONG: i64 = 36;
pub const ELOOP: i64 = 40;
pub const ENOSYS: i64 = 38;
pub const ENOTEMPTY: i64 = 39;
pub const EOVERFLOW: i64 = 75;
pub const ENODATA: i64 = 61;
pub const EOPNOTSUPP: i64 = 95;

pub const SYS_DUP: u64 = 23;
pub const SYS_DUP3: u64 = 24;
pub const SYS_FCNTL: u64 = 25;
pub const SYS_FLOCK: u64 = 32;
/// `flock`'s do-not-wait bit
pub const LOCK_NB: u32 = 4;
pub const SYS_IOCTL: u64 = 29;
pub const SYS_MKDIRAT: u64 = 34;
pub const SYS_UNLINKAT: u64 = 35;
pub const SYS_SYMLINKAT: u64 = 36;
pub const SYS_LINKAT: u64 = 37;
pub const SYS_RENAMEAT: u64 = 38;
pub const SYS_RENAMEAT2: u64 = 276;
pub const SYS_MADVISE: u64 = 233;
pub const SYS_STATFS: u64 = 43;
pub const SYS_FSTATFS: u64 = 44;
pub const SYS_FTRUNCATE: u64 = 46;
pub const SYS_TRUNCATE: u64 = 45;
pub const SYS_FALLOCATE: u64 = 47;
pub const SYS_SYNC: u64 = 81;
pub const SYS_SYNCFS: u64 = 267;
pub const SYS_CLOSE_RANGE: u64 = 436;
pub const SYS_OPENAT: u64 = 56;
pub const SYS_EVENTFD2: u64 = 19;
pub const SYS_SIGNALFD4: u64 = 74;
pub const SYS_TIMERFD_CREATE: u64 = 85;
pub const SYS_TIMERFD_SETTIME: u64 = 86;
pub const SYS_TIMERFD_GETTIME: u64 = 87;
pub const SYS_PIPE2: u64 = 59;
pub const SYS_GETDENTS64: u64 = 61;
pub const SYS_GETCWD: u64 = 17;
pub const SYS_FACCESSAT: u64 = 48;
pub const SYS_CHDIR: u64 = 49;
pub const SYS_FCHDIR: u64 = 50;
pub const SYS_FCHMOD: u64 = 52;
pub const SYS_FCHOWNAT: u64 = 54;
pub const SYS_FCHOWN: u64 = 55;
pub const SYS_FCHMODAT: u64 = 53;
pub const SYS_FCHMODAT2: u64 = 452;
pub const SYS_CLOSE: u64 = 57;
pub const SYS_LSEEK: u64 = 62;
pub const SYS_READ: u64 = 63;
pub const SYS_WRITE: u64 = 64;
pub const SYS_READV: u64 = 65;
pub const SYS_WRITEV: u64 = 66;
/// Unit tests only (see `Process::dispatch`): not a Linux syscall number.
#[cfg(test)]
pub const TEST_PANIC_SYSCALL: u64 = 0x7ff;
pub const SYS_PREAD64: u64 = 67;
pub const SYS_PWRITE64: u64 = 68;
pub const SYS_PREADV: u64 = 69;
pub const SYS_PWRITEV: u64 = 70;
pub const SYS_PREADV2: u64 = 286;
pub const SYS_PWRITEV2: u64 = 287;
pub const SYS_COPY_FILE_RANGE: u64 = 285;
pub const SYS_MEMFD_CREATE: u64 = 279;
pub const SYS_PSELECT6: u64 = 72;
pub const SYS_PPOLL: u64 = 73;
pub const SYS_READLINKAT: u64 = 78;
pub const SYS_NEWFSTATAT: u64 = 79;
pub const SYS_FSTAT: u64 = 80;
pub const SYS_UTIMENSAT: u64 = 88;
pub const SYS_FSYNC: u64 = 82;
pub const SYS_FDATASYNC: u64 = 83;
pub const SYS_EXIT: u64 = 93;
pub const SYS_EXIT_GROUP: u64 = 94;
pub const SYS_SET_TID_ADDRESS: u64 = 96;
pub const SYS_EXECVE: u64 = 221;
pub const SYS_EXECVEAT: u64 = 281;
/// A file's access, modification and change times, each `(seconds since 1970, nanoseconds)`.
#[derive(Debug, Clone, Copy)]
struct FileTimes {
    atime: (i64, u32),
    mtime: (i64, u32),
    ctime: (i64, u32),
}

impl FileTimes {
    const fn at(when: (i64, u32)) -> Self {
        Self {
            atime: when,
            mtime: when,
            ctime: when,
        }
    }

    fn now() -> Self {
        Self::at(time_now())
    }

    /// A host file's own times. Where the host keeps no change time, the modification time stands for it.
    fn of_host(meta: &std::fs::Metadata) -> Self {
        let mtime = meta.modified().map_or((0, 0), since_epoch);
        let atime = meta.accessed().map_or(mtime, since_epoch);
        #[cfg(unix)]
        let ctime = {
            use std::os::unix::fs::MetadataExt;
            (meta.ctime(), meta.ctime_nsec() as u32)
        };
        #[cfg(not(unix))]
        let ctime = mtime;
        Self { atime, mtime, ctime }
    }

    /// The contents changed.
    fn wrote(&mut self) {
        self.mtime = time_now();
        self.ctime = self.mtime;
    }

    /// Only the mode or owner changed.
    fn changed(&mut self) {
        self.ctime = time_now();
    }
}

fn since_epoch(t: std::time::SystemTime) -> (i64, u32) {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => (after.as_secs() as i64, after.subsec_nanos()),
        Err(e) => {
            let before = e.duration();
            match before.subsec_nanos() {
                0 => (-(before.as_secs() as i64), 0),
                nanos => (-(before.as_secs() as i64) - 1, 1_000_000_000 - nanos),
            }
        }
    }
}

fn time_now() -> (i64, u32) {
    since_epoch(std::time::SystemTime::now())
}

#[derive(Clone, Copy)]
struct StatMeta {
    dev: u64,
    ino: u64,
    mode: u32,
    nlink: u32,
    rdev: u64,
    size: i64,
    /// `None` where there is no file of its own to date: a terminal, a timer descriptor, `/proc`.
    times: Option<FileTimes>,
}

impl StatMeta {
    const fn new(dev: u64, ino: u64, mode: u32, nlink: u32, rdev: u64, size: i64) -> Self {
        Self {
            dev,
            ino,
            mode,
            nlink,
            rdev,
            size,
            times: None,
        }
    }

    const fn dated(mut self, times: FileTimes) -> Self {
        self.times = Some(times);
        self
    }
}

/// The stat of `/dev/zero` (character device 1:5).
const ZERO_META: StatMeta = StatMeta::new(5, ZERO_INO, 0o20666, 1, 0x0105, 0);

/// The stat of `/dev/random` (character device 1:8) or `/dev/urandom` (1:9).
const fn random_meta(ino: u64) -> StatMeta {
    let rdev = if ino == RANDOM_INO { 0x0108 } else { 0x0109 };
    StatMeta::new(5, ino, 0o20666, 1, rdev, 0)
}

pub const SYS_CLOCK_GETTIME: u64 = 113;
pub const SYS_CLOCK_GETRES: u64 = 114;
const CLOCK_REALTIME_COARSE: u64 = 5;
const CLOCK_MONOTONIC_COARSE: u64 = 6;
pub const SYS_SCHED_SETAFFINITY: u64 = 122;
pub const SYS_SCHED_GETAFFINITY: u64 = 123;
pub const SYS_SCHED_YIELD: u64 = 124;
pub const SYS_RT_SIGSUSPEND: u64 = 133;
pub const SYS_RT_SIGACTION: u64 = 134;
pub const SYS_RT_SIGPROCMASK: u64 = 135;
pub const SYS_RT_SIGPENDING: u64 = 136;
pub const SYS_RT_SIGTIMEDWAIT: u64 = 137;
pub const SYS_SETPGID: u64 = 154;
pub const SYS_GETPGID: u64 = 155;
pub const SYS_SETSID: u64 = 157;
pub const SYS_UNAME: u64 = 160;
pub const SYS_UMASK: u64 = 166;
pub const SYS_EPOLL_CREATE1: u64 = 20;
pub const SYS_EPOLL_CTL: u64 = 21;
pub const SYS_EPOLL_PWAIT: u64 = 22;
pub const SYS_MEMBARRIER: u64 = 283;
pub const SYS_GETCPU: u64 = 168;
pub const SYS_GETRUSAGE: u64 = 165;
pub const SYS_GETTIMEOFDAY: u64 = 169;
pub const SYS_NANOSLEEP: u64 = 101;
pub const SYS_GETITIMER: u64 = 102;
pub const SYS_SETITIMER: u64 = 103;
pub const SYS_CLOCK_NANOSLEEP: u64 = 115;
pub const SYS_GETPID: u64 = 172;
pub const SYS_GETPPID: u64 = 173;
/// `prctl` options that act on the process (the thread table keeps the per-thread ones).
pub const PR_SET_CHILD_SUBREAPER: u64 = 36;
pub const PR_GET_CHILD_SUBREAPER: u64 = 37;
pub const SYS_GETUID: u64 = 174;
pub const SYS_GETEUID: u64 = 175;
pub const SYS_GETGID: u64 = 176;
pub const SYS_GETEGID: u64 = 177;
pub const SYS_GETTID: u64 = 178;
pub const SYS_SYSINFO: u64 = 179;
pub const SYS_BRK: u64 = 214;
pub const SYS_SHMGET: u64 = 194;
pub const SYS_SHMCTL: u64 = 195;
pub const SYS_SHMAT: u64 = 196;
pub const SYS_SHMDT: u64 = 197;
pub const SYS_MUNMAP: u64 = 215;
pub const SYS_MREMAP: u64 = 216;
pub const SYS_STATX: u64 = 291;
pub const SYS_CLONE: u64 = 220;
const SYS_MSYNC: u64 = 227;
pub const SYS_MMAP: u64 = 222;
pub const SYS_FADVISE64: u64 = 223;
pub const SYS_MPROTECT: u64 = 226;
pub const SYS_MINCORE: u64 = 232;
pub const SYS_MLOCK: u64 = 228;
pub const SYS_MUNLOCK: u64 = 229;
pub const SYS_MLOCKALL: u64 = 230;
pub const SYS_MUNLOCKALL: u64 = 231;
pub const SYS_MLOCK2: u64 = 284;
const MLOCK_ONFAULT: u64 = 1;
const MCL_CURRENT: u64 = 1;
const MCL_FUTURE: u64 = 2;
const MCL_ONFAULT: u64 = 4;
pub const SYS_CLONE3: u64 = 435;
pub const SYS_PIDFD_OPEN: u64 = 434;
pub const SYS_PIDFD_SEND_SIGNAL: u64 = 424;
/// `pidfd_open`'s only flag (Linux 5.10): the pidfd is opened non-blocking, as `O_NONBLOCK`.
pub(super) const PIDFD_NONBLOCK: u32 = O_NONBLOCK;
pub const SYS_WAIT4: u64 = 260;
pub const SYS_WAITID: u64 = 95;
pub const CLONE_THREAD: u64 = 0x0001_0000;
const CLONE_VM: u64 = 0x100;
const CLONE_FS: u64 = 0x200;
const CLONE_FILES: u64 = 0x400;
const CLONE_SIGHAND: u64 = 0x800;
const CLONE_VFORK: u64 = 0x4000;
const CLONE_SETTLS: u64 = 0x8_0000;
const CLONE_PARENT_SETTID: u64 = 0x10_0000;
const CLONE_CHILD_CLEARTID: u64 = 0x20_0000;
const CLONE_DETACHED: u64 = 0x40_0000;
const CLONE_CHILD_SETTID: u64 = 0x100_0000;
/// The `clone` flags a fork-style child (no `CLONE_THREAD`) may pass: the kernel's fork/vfork sharing
/// hints, the tid/stack/TLS arguments, and the low byte (the exit signal). Anything else (pidfd, the
/// namespace and tracing flags) is refused with `EINVAL` rather than silently ignored.
const CLONE_FORK_KNOWN: u64 = 0xFF
    | CLONE_VM
    | CLONE_FS
    | CLONE_FILES
    | CLONE_SIGHAND
    | CLONE_VFORK
    | CLONE_SETTLS
    | CLONE_PARENT_SETTID
    | CLONE_CHILD_CLEARTID
    | CLONE_DETACHED
    | CLONE_CHILD_SETTID;
/// `wait4`/`waitid` options: `WNOHANG` returns 0 instead of waiting; `WUNTRACED`/`WSTOPPED` and `WCONTINUED` also
/// report a child that a stop signal stopped and one that `SIGCONT` resumed.
pub const WNOHANG: u32 = 1;
const WUNTRACED: u32 = 2;
/// `waitid`'s name for `WUNTRACED`.
const WSTOPPED: u32 = WUNTRACED;
const WCONTINUED: u32 = 8;
/// `waitid` option: report exit events (`wait4` always does).
pub const WEXITED: u32 = 4;
/// `waitid` option: report the child but leave it waitable for a later call.
pub const WNOWAIT: u32 = 0x0100_0000;
/// `wait4`/`waitid` option (`__WCLONE`): wait for "clone" children only, those whose `clone` exit
/// signal is not `SIGCHLD` (0 included); ignored when `__WALL` is also set.
pub const WCLONE: u32 = 0x8000_0000;
/// `wait4`/`waitid` option (`__WALL`): wait for clone and non-clone children alike.
pub const WALL: u32 = 0x4000_0000;
pub const ECHILD: i64 = 10;

/// The arguments of a fork-style `clone` that the runner needs the new pid for. `Process::dispatch`
/// validates the flags and hands this to the runner, which creates the child task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForkSpec {
    pub flags: u64,
    pub stack: u64,
    pub ptid: u64,
    pub tls: u64,
    pub ctid: u64,
}

/// What an `execve`/`execveat` call hands the runner: the new program's image and its arguments.
/// The syscall layer has already read the file and the strings; the runner loads the image.
#[derive(Clone, PartialEq, Eq)]
pub struct ExecSpec {
    /// The normalized absolute guest path being executed (AT_EXECFN, `/proc/self/exe`).
    pub path: String,
    /// The new `argv` (empty when the caller passed NULL).
    pub argv: Vec<String>,
    /// The new `envp` (empty when the caller passed NULL).
    pub envp: Vec<String>,
    /// The bytes of the file being executed.
    pub image: Vec<u8>,
}

impl std::fmt::Debug for ExecSpec {
    /// The image is up to 256 MiB: the trace shows its size, not its bytes.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecSpec")
            .field("path", &self.path)
            .field("argv", &self.argv)
            .field("envp", &self.envp)
            .field("image", &format_args!("{} bytes", self.image.len()))
            .finish()
    }
}

impl ForkSpec {
    /// Whether the child shares the parent's address space (`CLONE_VM`, what `vfork` and
    /// `posix_spawn` pass) instead of getting a copy-on-write copy: on Linux both processes keep
    /// one `mm`, so a store in either is seen by the other.
    pub fn shares_mm(&self) -> bool {
        self.flags & CLONE_VM != 0
    }

    /// Whether the parent must sleep until the child execs or exits (`CLONE_VFORK`, what `vfork` and
    /// `posix_spawn` pass): Linux's `wait_for_vfork_done`.
    pub fn is_vfork(&self) -> bool {
        self.flags & CLONE_VFORK != 0
    }

    /// Where `CLONE_PARENT_SETTID` asks the parent's memory to receive the child tid.
    pub fn parent_settid(&self) -> Option<u64> {
        (self.flags & CLONE_PARENT_SETTID != 0).then_some(self.ptid)
    }

    /// Where `CLONE_CHILD_SETTID` asks the child's memory to receive its tid.
    pub fn child_settid(&self) -> Option<u64> {
        (self.flags & CLONE_CHILD_SETTID != 0).then_some(self.ctid)
    }

    /// The low byte of the clone flags: the signal sent to the parent when the child exits
    /// (what glibc's `fork` passes as `SIGCHLD`; 0 queues nothing).
    pub fn exit_signal(&self) -> u64 {
        self.flags & 0xff
    }

    /// The child's `TPIDR_EL0` under `CLONE_SETTLS`.
    pub fn tls(&self) -> Option<u64> {
        (self.flags & CLONE_SETTLS != 0).then_some(self.tls)
    }

    /// The word the child's leader zeroes and wakes when it exits under `CLONE_CHILD_CLEARTID` (0: none).
    pub fn child_cleartid(&self) -> u64 {
        if self.flags & CLONE_CHILD_CLEARTID != 0 {
            self.ctid
        } else {
            0
        }
    }
}

const O_ACCMODE: u32 = 0o3;
const O_PATH: u32 = 0o10_000_000;
const O_RDONLY: u32 = 0;
const O_WRONLY: u32 = 1;
const O_RDWR: u32 = 2;
const O_CREAT: u32 = 0o100;
const O_EXCL: u32 = 0o200;
const O_TRUNC: u32 = 0o1000;
const O_APPEND: u32 = 0o2000;
/// arm64's value (x86's is `0o200000`, which on arm64 is `O_DIRECT`)
const O_DIRECTORY: u32 = 0o40000;
/// arm64's `O_TMPFILE`: the `__O_TMPFILE` bit (`0o20000000`) together with `O_DIRECTORY`
const O_TMPFILE: u32 = 0o20000000 | O_DIRECTORY;
/// arm64's value, like `O_DIRECTORY`
const O_NOFOLLOW: u32 = 0o100000;
const AT_SYMLINK_NOFOLLOW: i32 = 0x100;
const O_NONBLOCK: u32 = 0o4000;
const O_CLOEXEC: u32 = 0o2000000;

/// Open descriptors at once, including 0, 1 and 2: the same 1024 the guest is told by `RLIMIT_NOFILE` (it was 64).
pub const MAX_OPEN_FDS: usize = 1024;
/// One past the highest descriptor number. `install_fd`, `dup3`, `fcntl` and `ppoll` refuse a descriptor at or
/// above this, and `getrlimit` / `prlimit64` report it as `RLIMIT_NOFILE`.
const NOFILE_LIMIT: u32 = 1024;
pub const MAX_SCRATCH_FILES: usize = 4096;
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PIPE_BYTES: usize = 64 * 1024;
/// Linux's `PIPE_BUF`: a write of up to this many bytes to a pipe goes in whole or not at all.
const PIPE_BUF: usize = 4096;

/// The room a write of `len` bytes needs in a pipe or a stream socket before any of it goes in: a pipe takes up to
/// `PIPE_BUF` bytes whole or not at all (`whole`), and anything else goes in piece by piece.
fn room_needed(len: usize, whole: bool) -> usize {
    if whole && len <= PIPE_BUF { len } else { 1 }
}
pub const MAX_TOTAL_SCRATCH_BYTES: usize = 256 * 1024 * 1024;

const AT_FDCWD: i64 = -100;
const AT_EMPTY_PATH: u64 = 0x1000;
/// Inodes 1 to 3 are `/dev/null`, `/proc/self/auxv` and `/tmp`; scratch files start at 10.
const URANDOM_INO: u64 = 4;
/// `/dev/random`: the same stream as `/dev/urandom` (as on Linux since 5.18, once the pool is ready).
const RANDOM_INO: u64 = 8;
const ZERO_INO: u64 = 9;
/// `lseek` whence values beyond `SEEK_END`
const SEEK_DATA: u64 = 3;
const SEEK_HOLE: u64 = 4;
/// The program image behind `/proc/self/exe`, and the inode of that link itself.
const EXE_INO: u64 = 5;
const EXE_LINK_INO: u64 = 6;
/// The inodes of the `/proc/self/fd/N` links, above any a scratch file is given.
const FD_LINK_INO: u64 = 1 << 62;
/// The inode of `/proc/self/stat`.
const PROC_STAT_INO: u64 = 7;
/// What reading `/proc/self/stat` gives: one line of the 52 fields Linux prints, in its order. The guest is one
/// process with no parent, one thread, state `R`; the name is the program's file name cut to 15 bytes like Linux's `comm`.
/// Times, memory sizes and addresses are 0: this is a fixed line, not a live reading, and every guest sees the same.
fn proc_stat_line(exe: &str, pid: u32) -> Vec<u8> {
    let base = exe.rsplit('/').next().unwrap_or("");
    let comm: String = if base.is_empty() {
        "ounce".into()
    } else {
        base.chars().take(15).collect()
    };
    let mut f: Vec<String> = vec![pid.to_string(), format!("({comm})"), "R".into()];
    // 4..=52: ppid, pgrp, session, tty_nr, tpgid, flags, then the counters
    let rest: [&str; 49] = [
        "0",
        "1",
        "1",
        "0",
        "-1",
        "4194304", // ppid pgrp session tty_nr tpgid flags
        "0",
        "0",
        "0",
        "0", // minflt cminflt majflt cmajflt
        "0",
        "0",
        "0",
        "0", // utime stime cutime cstime
        "20",
        "0",
        "1",
        "0",
        "1", // priority nice num_threads itrealvalue starttime
        "0",
        "0",
        "18446744073709551615", // vsize rss rsslim
        "0",
        "0",
        "0",
        "0",
        "0", // startcode endcode startstack kstkesp kstkeip
        "0",
        "0",
        "0",
        "0", // signal blocked sigignore sigcatch
        "0",
        "0",
        "0", // wchan nswap cnswap
        "17",
        "0",
        "0",
        "0", // exit_signal processor rt_priority policy
        "0",
        "0",
        "0", // delayacct_blkio_ticks guest_time cguest_time
        "0",
        "0",
        "0",
        "0",
        "0",
        "0",
        "0", // start_data end_data start_brk arg_start arg_end env_start env_end
        "0", // exit_code
    ];
    f.extend(rest.iter().map(|x| (*x).to_string()));
    let mut line = f.join(" ");
    line.push('\n');
    line.into_bytes()
}

/// The largest `AF_UNIX` datagram Linux takes with its default send buffer, and the bytes one end may queue.
const MAX_DGRAM: usize = 212_960;
/// Datagrams one end may queue, so that empty ones cannot grow without bound.
const MAX_QUEUED_DGRAMS: usize = 256;
/// Maximum number of file descriptors in a single `SCM_RIGHTS` message (`SCM_MAX_FD` on Linux).
const SCM_MAX_FD: usize = 253;
/// Maximum total in-flight `SCM_RIGHTS` file descriptors queued across all sockets.
const MAX_INFLIGHT_FDS: usize = 1024;
const MSG_PEEK: u64 = 0x2;
const MSG_CTRUNC: u64 = 0x8;
const MSG_TRUNC: u64 = 0x20;
pub(super) const MSG_DONTWAIT: u64 = 0x40;
const MSG_NOSIGNAL: u64 = 0x4000;
const MSG_CMSG_CLOEXEC: u64 = 0x4000_0000;
const ETXTBSY: i64 = 26;
const ENOTSOCK: i64 = 88;
const EMSGSIZE: i64 = 90;
const ENOPROTOOPT: i64 = 92;
const EISCONN: i64 = 106;
const ENOTCONN: i64 = 107;
const ETOOMANYREFS: i64 = 109;
const ECONNREFUSED: i64 = 111;

/// The `SCM_RIGHTS` open file description IDs queued with one message. On a stream socket they go with the bytes from
/// `stream_off` up to `end`; a datagram's entry has 0 for both.
#[derive(Debug, Clone)]
struct CmsgFds {
    stream_off: u64,
    end: u64,
    fds: Vec<u64>,
}

/// The most bytes one stream receive may take: as on Linux, it reads on through the message that carries descriptors
/// and stops after it.
fn stream_segment_limit(rx_head: u64, cmsg_fds: &VecDeque<CmsgFds>) -> usize {
    cmsg_fds.front().map_or(usize::MAX, |c| {
        usize::try_from(c.end.saturating_sub(rx_head)).unwrap_or(usize::MAX)
    })
}

/// What a blocked `write` of a pipe or stream socket has put in so far, and the open file description it is on.
#[derive(Debug, Clone, Copy)]
pub(super) struct BlockedWrite {
    pub(super) done: usize,
    desc: u64,
}

/// Message boundaries of a datagram socket: the length of each datagram queued in `rx`, and whether a send
/// to a closed peer has already answered ECONNREFUSED.
#[derive(Debug, Clone, Default)]
struct Datagrams {
    lens: VecDeque<usize>,
    refused: bool,
}

#[derive(Debug, Clone)]
enum InodeKind {
    Regular(Vec<u8>),
    Pipe(VecDeque<u8>),
    /// `eventfd2`: the 64-bit counter. `semaphore`: `EFD_SEMAPHORE`, each read takes one.
    EventFd {
        count: u64,
        semaphore: bool,
    },
    DevNull,
    ProcAuxv,
    /// `/proc/self/stat`: one fixed line in the Linux layout (see `proc_stat_line`), read-only
    ProcStat,
    /// `/dev/urandom` and `/dev/random`: the same fixed-seed stream as `getrandom`
    Urandom,
    /// `/dev/zero`: reads are zeros, writes are discarded
    Zero,
    /// One end of an `AF_UNIX` `socketpair`: the bytes waiting for this end, and the other end's inode
    /// (gone once its last descriptor closes). `reset`: a stream peer closed with unread data, so one read is
    /// ECONNRESET. `shut_rd`/`shut_wr`: half-close state from `shutdown(2)`. `dgram`: set on a datagram pair.
    /// `cmsg_fds`: queued `SCM_RIGHTS` open file description IDs. `meta`: set on a connection made by `connect`.
    Socket {
        rx: VecDeque<u8>,
        rx_head: u64,
        peer: u64,
        reset: bool,
        shut_rd: bool,
        shut_wr: bool,
        dgram: Option<Datagrams>,
        cmsg_fds: VecDeque<CmsgFds>,
        meta: Option<Box<sockets::SockMeta>>,
    },
    /// A socket made by `socket` that is not connected: fresh, bound or listening
    Unconnected(Box<sockets::Unconnected>),
    /// What `bind` leaves at an `AF_UNIX` path: the inode of the socket that was bound there
    SocketFile(u64),
    Directory,
    /// A symbolic link in the scratch area, storing its target path verbatim.
    Symlink(String),
    /// A file under `--root`, read in full when opened (read-only; freed with its last descriptor)
    HostFile(Vec<u8>),
    /// A directory under `--root`: its entries (name, `d_type`, host inode), `.` and `..` first, then sorted
    HostDir(Vec<(String, u8, u64)>),
}

/// The largest host file `--root` reads into the guest.
const MAX_HOST_FILE: u64 = 256 << 20;
/// Host-file bytes `--root` may hold in memory at once, over every open host file. Each open reads its file
/// in full, so without a total, opening one large file again and again would grow host memory without bound.
pub const MAX_HOST_FILES_TOTAL: u64 = 1 << 30;

/// What `statfs` reports a guest file to be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuestFs {
    /// `/tmp`, `/var/tmp`, `/dev/null` and standard input: the in-memory scratch area
    Scratch,
    /// A file or directory under `--root`
    Root,
    /// `/proc/self/auxv`
    Proc,
    /// Standard output and error, which `fstat` reports as a terminal
    Terminal,
}

#[derive(Debug, Clone)]
struct Inode {
    kind: InodeKind,
    /// Reported `st_ino`: matches the map key for scratch inodes, and the host inode for `--root` files/dirs.
    ino: u64,
    mode: u32,
    nlink: u32,
    times: FileTimes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKind {
    Stdin,
    Stdout,
    Stderr,
    /// `/proc/self/exe`, opened: this process's own executable image (see `Process::exe_image`),
    /// read-only and seekable. Unlike [`FileKind::Inode`] it is not shared through `SharedFiles`.
    Exe,
    Inode(u64),
    /// `signalfd4`: the key of its mask in `SharedFiles::signalfds`
    SignalFd(u64),
    /// `timerfd_create`: the key of its `TimerFdState` in `Process::timerfds`
    TimerFd(u64),
    /// `epoll_create1`: the key of its watch list in `Process::epolls`
    Epoll(u64),
    /// `pidfd_open` or `CLONE_PIDFD`: a file descriptor referring to a process (by PID).
    /// Not readable/writable; pollable for process exit.
    PidFd(u32),
}

/// The most descriptors all epoll instances may watch together; beyond it `epoll_ctl` is `ENOSPC`, as at
/// Linux's `max_user_watches`.
const MAX_EPOLL_WATCHES: usize = 65_536;
const EPOLLIN: u32 = 0x1;
const EPOLLOUT: u32 = 0x4;
const EPOLLERR: u32 = 0x8;
/// `poll`'s answer for a descriptor it cannot use
const POLLNVAL: u16 = 0x20;
const EPOLLHUP: u32 = 0x10;
const EPOLLPRI: u32 = 0x2;
const EPOLLRDNORM: u32 = 0x40;
const EPOLLWRNORM: u32 = 0x100;
const EPOLLRDHUP: u32 = 0x2000;
const EPOLLEXCLUSIVE: u32 = 1 << 28;
const EPOLLONESHOT: u32 = 1 << 30;
const EPOLLET: u32 = 1 << 31;

/// One entry of an epoll interest list. Linux keys it by descriptor number and open file description, and it
/// lasts as long as the description does, through any `dup` of it.
#[derive(Debug, Clone, Copy)]
struct EpollWatch {
    /// The process that added it: Linux ties a watch on a signalfd to that process's signals.
    pid: u32,
    /// A call of another process asked about it, which on Linux can take it off the instance's ready list.
    seen_elsewhere: bool,
    fd: u32,
    desc: u64,
    events: u32,
    data: u64,
    /// an `EPOLLONESHOT` entry that has reported once and waits for `EPOLL_CTL_MOD`
    spent: bool,
    /// When it last reported, in ticks of `Wakes`; `None` since it was added or modified
    seen: Option<u64>,
}

/// A timer behind a `timerfd`. Times are nanoseconds on the timer's own clock, kept as `u128` so that a time
/// the guest sets far in the future (`i64::MAX` seconds) never overflows.
#[derive(Debug, Clone)]
struct TimerFdState {
    /// `CLOCK_REALTIME` 0, `CLOCK_MONOTONIC` 1 or `CLOCK_BOOTTIME` 7
    clockid: u64,
    /// The next expiry on `clockid`, or `None` while disarmed
    next_expiry_ns: Option<u128>,
    /// When it was last set or read, in ticks of `Wakes`: until then an edge-triggered watch that reported stays quiet
    woke: u64,
    /// `timerfd_gettime` restarted it with expirations unread: a wake of this tick that happens at this time on
    /// `clockid`
    rearm: Option<(u64, u128)>,
    /// `it_interval`; kept while the timer is disarmed, as Linux does
    interval_ns: u128,
    /// Expirations already counted and not yet read
    expirations: u64,
}

/// An open file description: what `openat` creates and `dup` shares, offset and status flags included.
#[derive(Debug, Clone)]
struct OpenFile {
    kind: FileKind,
    offset: u64,
    flags: u32,
    /// A directory descriptor's guest path, for `fchdir` and paths relative to it in `*at` calls
    dir: Option<String>,
    /// Where the last `getdents64` of a scratch directory stopped, and the last name it gave: a call that starts
    /// there resumes after that name, so removing or adding names in between does not make it skip one
    listed: Option<(u64, String)>,
}

/// A file descriptor: the open file description it refers to, and its own close-on-exec flag.
#[derive(Debug, Clone, Copy)]
struct Fd {
    desc: u64,
    cloexec: bool,
}

/// The open file description behind descriptor `fd`. Free functions, so a caller can borrow other `Process`
/// fields at the same time.
/// A `struct itimerspec` (interval, then value; each seconds and nanoseconds as `i64`) for the given times.
fn itimerspec_bytes(value_ns: u128, interval_ns: u128) -> [u8; 32] {
    let split = |ns: u128| {
        let sec = i64::try_from(ns / 1_000_000_000).unwrap_or(i64::MAX);
        (sec, (ns % 1_000_000_000) as i64)
    };
    let ((vs, vn), (is, inn)) = (split(value_ns), split(interval_ns));
    let mut b = [0u8; 32];
    for (i, x) in [is, inn, vs, vn].into_iter().enumerate() {
        b[i * 8..i * 8 + 8].copy_from_slice(&x.to_le_bytes());
    }
    b
}

/// The bytes `readv` has room for over `cnt` buffers at `iov`; 0 when the vector cannot be read (the call then
/// fails on its own).
fn iov_total(iov: u64, cnt: u64, mmu: &Memory) -> u64 {
    if cnt > MAX_IOV {
        return 0;
    }
    (0..cnt)
        .try_fold(0u64, |sum, i| {
            mmu.read_u64(iov.wrapping_add(i * 16 + 8))
                .ok()
                .map(|len| sum.saturating_add(len))
        })
        .unwrap_or(0)
}

fn desc_mut<'a>(
    files: &BTreeMap<u32, Fd>,
    descs: &'a mut BTreeMap<u64, OpenFile>,
    fd: u32,
) -> Option<&'a mut OpenFile> {
    descs.get_mut(&files.get(&fd)?.desc)
}

const MREMAP_MAYMOVE: u64 = 1;
const MAP_SHARED: u64 = 1;
const MS_ASYNC: u64 = 1;
const MS_INVALIDATE: u64 = 2;
const MS_SYNC: u64 = 4;
const MADV_DONTNEED: u64 = 4;
const MAP_PRIVATE: u64 = 2;
const MAP_SHARED_VALIDATE: u64 = 3;
const MAP_TYPE: u64 = 0xf;
const MAP_FIXED: u64 = 0x10;
const MAP_FIXED_NOREPLACE: u64 = 0x100000;
const MAP_ANONYMOUS: u64 = 0x20;
const PROT_READ: u64 = 1;
const PROT_WRITE: u64 = 2;
const PROT_EXEC: u64 = 4;
const MAX_BRK_GROWTH: u64 = 512 << 20;
const MAX_MMAP_CALL: u64 = 1 << 30;
/// What one process may have mapped. Untouched pages hold only their page-table entries; what a run really holds
/// is limited by the runner's `MAX_GUEST_BYTES`.
const MAX_MMAP_TOTAL: u64 = 16 << 30;
/// The memory `sysinfo` reports.
const TOTAL_RAM: u64 = 1 << 30;
const MAX_IO_CALL: u64 = 64 << 20;
const MAX_IOV: u64 = 1024;
/// Linux's `MAX_RW_COUNT` with 4 KiB pages.
const MAX_RW_COUNT: u64 = 0x7fff_f000;
/// The first address past an `AArch64` process's 48-bit address space (`TASK_SIZE`).
const USER_END: u64 = 1 << 48;

/// Linux's `access_ok`: the buffer lies in user space, mapped or not.
fn access_ok(base: u64, len: u64) -> bool {
    len <= USER_END && base <= USER_END - len
}
// `preadv2`/`pwritev2` flags
const RWF_HIPRI: u32 = 0x1;
const RWF_DSYNC: u32 = 0x2;
const RWF_SYNC: u32 = 0x4;
pub const RWF_NOWAIT: u32 = 0x8;
const RWF_APPEND: u32 = 0x10;
const RWF_NOAPPEND: u32 = 0x20;
const RWF_NOSIGNAL: u32 = 0x100;
const RWF_KNOWN: u32 = RWF_HIPRI | RWF_DSYNC | RWF_SYNC | RWF_NOWAIT | RWF_APPEND | RWF_NOAPPEND | RWF_NOSIGNAL;
const MAX_GETRANDOM: u64 = 256;
const RNG_SEED: u64 = 0x6f75_6e63_655f_726e;
pub const PID: u64 = 1;
pub const UID: u64 = 1000;
pub const GID: u64 = 1000;

/// The line a guest run with `--root` and no environment reads in a file that has none for its id: the file, the id
/// and the line. The user's home is the one `HOME` names.
const GUEST_ENTRIES: [(&str, u64, &str); 2] = [
    ("/etc/passwd", UID, "ounce:x:1000:1000:ounce:/tmp:/bin/sh\n"),
    ("/etc/group", GID, "ounce:x:1000:\n"),
];

// scheduler policies, and the flag `sched_setscheduler` takes with one
const SCHED_OTHER: i32 = 0;
const SCHED_FIFO: i32 = 1;
const SCHED_RR: i32 = 2;
const SCHED_BATCH: i32 = 3;
const SCHED_IDLE: i32 = 5;
const SCHED_RESET_ON_FORK: i32 = 0x4000_0000;

/// Whether a `chown` asks for nothing but the guest's own ids (-1 leaves an id as it is).
fn keeps_owner(uid: u32, gid: u32) -> bool {
    (uid == u32::MAX || u64::from(uid) == UID) && (gid == u32::MAX || u64::from(gid) == GID)
}

/// Where guest `write`s to fd 1 and 2 go.
pub trait Output {
    fn write(&mut self, fd: u64, data: &[u8]);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Value for x0 (negative errno on failure, as the kernel returns it).
    Return(i64),
    Exit(i32),
    /// The process died of the default action of signal `sig` (1 to 64): the runner ends the run
    /// with the shell status `128 + sig`, and a forked child's parent reaps the raw signalled
    /// wait status (the signal's number, as `wait(2)` encodes it).
    Signalled(u64),
    /// A fork-style `clone`: the runner creates the child task and returns its pid to the parent.
    Fork(ForkSpec),
    /// `execve`/`execveat`: the runner replaces the task's image with this program.
    Exec(ExecSpec),
    /// `kill`/`rt_sigqueueinfo` aimed at another guest process: the runner resolves the pid
    /// against the task table (the syscall layer only sees its own task). `info` is the first 48
    /// bytes of the `siginfo` to deliver with the signal, synthesised for a plain `kill`'s
    /// `SI_USER` and taken from the guest for `rt_sigqueueinfo`.
    Kill {
        pid: u32,
        sig: u64,
        info: Option<[u8; 48]>,
    },
    /// `pidfd_open` for a target PID: the runner validates the PID exists and allocates a pidfd
    /// in the calling process's descriptor table.
    PidFdOpen {
        pid: u32,
        flags: u32,
    },
    /// `wait4` found no exited child while its children still run: block the calling thread until one exits.
    WaitForChild,
    /// `rt_sigtimedwait` or a signalfd read has nothing to return yet: block the calling thread until it does.
    WaitForSignal,
    /// A handler interrupted a call that `SA_RESTART` restarts: the thread runs it again once the handler returns.
    Restart,
    /// Syscall mode (or signal delivery) this layer does not implement; the string says which. Stops the run.
    Unimplemented(String),
    /// A syscall number this layer does not implement. The runner answers `-ENOSYS`, or stops under
    /// `--strict-syscalls`.
    UnknownSyscall(String),
    /// The guest would wait past a host limit (today only real `nanosleep` time); the run stops as an
    /// exhausted budget and the string says why.
    BudgetExhausted(String),
}

const ITIMER_REAL: u64 = 0;

/// An armed interval timer, in nanoseconds: on [`Process::itimer_now`]'s clock for `ITIMER_REAL`, on the process's CPU
/// time for `ITIMER_VIRTUAL` and `ITIMER_PROF`.
#[derive(Clone)]
pub(super) struct ITimer {
    deadline: u128,
    interval: u128,
}

/// Moves an expired timer on: a periodic one to its next expiry after `now`, a one shot off.
fn rearm(slot: &mut Option<ITimer>, now: u128) {
    if let Some(timer) = slot {
        match now.saturating_sub(timer.deadline).checked_div(timer.interval) {
            Some(missed) => timer.deadline += (missed + 1) * timer.interval,
            None => *slot = None,
        }
    }
}

/// Total real host time `nanosleep`/`clock_nanosleep` may wait in one run without `--deterministic`. A guest
/// sleep that would pass it stops the run before sleeping, so a stray `sleep(UINT_MAX)` cannot hang CI.
pub const MAX_REAL_SLEEP_NS: u128 = 3_600 * 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mapping {
    start: u64,
    end: u64,
    private_anon: bool,
    /// The inode of a file mapping.
    file: Option<u64>,
}

/// The most unknown syscall numbers one process reports.
const MAX_NOTED_UNKNOWN: usize = 256;

/// What the processes that map one page of a file `MAP_SHARED` have in common.
struct FilePage {
    /// The page as they see it.
    frame: Rc<SharedFrame>,
    /// The file's bytes at the last merge (none for a page past the end of the file).
    shadow: RefCell<Held>,
}

impl FilePage {
    fn new(bytes: &[u8]) -> Rc<Self> {
        Rc::new(Self {
            frame: SharedFrame::new(),
            shadow: RefCell::new(Held::new(bytes.to_vec())),
        })
    }
}

/// One page of a `MAP_SHARED` mapping of a file opened for writing. Guest memory holds a copy of the file, kept
/// coherent by `Process::sync_shared` around every system call and every change of process: only those can look
/// at the file.
#[derive(Clone)]
struct SharedPage {
    ino: u64,
    offset: usize,
    /// The guest has had `PROT_WRITE` on it, so another mapping of the file would miss its stores.
    writable: bool,
    /// The file's size at `mmap`; the mapping cannot follow a change.
    file_len: usize,
    file: Rc<FilePage>,
    /// Each process has its own entry.
    _entry: Charge,
}

/// The program image for `image`: the one another live process already holds, if the bytes are the same.
fn shared_image(image: &[u8]) -> Rc<Held> {
    thread_local! {
        static LIVE: RefCell<Vec<std::rc::Weak<Held>>> = const { RefCell::new(Vec::new()) };
    }
    LIVE.with_borrow_mut(|live| {
        live.retain(|held| held.strong_count() > 0);
        if let Some(held) = live
            .iter()
            .filter_map(std::rc::Weak::upgrade)
            .find(|held| held[..] == *image)
        {
            return held;
        }
        let held = Rc::new(Held::new(image.to_vec()));
        live.push(Rc::downgrade(&held));
        held
    })
}

/// A child process made with fork, and its raw Linux wait status once it has exited (`None` while
/// it runs): a normal exit's `code << 8`, or a signal death's signal number (low 7 bits, the
/// core-dump bit `0x80` never set here). `wait4` writes it out unchanged.
#[derive(Clone)]
struct Child {
    pid: u32,
    status: Option<i32>,
    /// The clone low byte: the signal queued on this process when the child exits.
    exit_signal: u64,
    /// The signal that stopped it, until a wait reports that or it is continued.
    stop: Option<u64>,
    /// It was continued, until a wait reports that or it is stopped again.
    continued: bool,
}

/// File state shared by a process and the children it forks, as Linux shares open file descriptions:
/// `descs` holds each description once (offset and status flags included), so a pipe write in one sharing
/// process is readable in another, file offsets move together, and `pipe_has_writers` sees every live end.
/// `desc_refs` counts descriptors across all sharing processes; a description leaves `descs` only at the
/// global last close. The descriptor tables themselves stay per-process (see `Process::files`), so each
/// process keeps its own `O_CLOEXEC` flags. The scheduler is one host thread, so `Rc`/`RefCell` is sound.
struct SharedFiles {
    descs: RefCell<BTreeMap<u64, OpenFile>>,
    desc_refs: RefCell<BTreeMap<u64, usize>>,
    /// `flock` locks by open file description: `true` is exclusive
    flocks: RefCell<BTreeMap<u64, bool>>,
    timerfds: RefCell<BTreeMap<u64, TimerFdState>>,
    next_timerfd: Cell<u64>,
    /// The mask of each signalfd, which a blocked read holds too, so that it outlives the last `close`.
    signalfds: RefCell<BTreeMap<u64, Rc<Cell<u64>>>>,
    inodes: RefCell<BTreeMap<u64, Inode>>,
    dentries: RefCell<BTreeMap<String, u64>>,
    next_desc: Cell<u64>,
    next_ino: Cell<u64>,
    /// Where the next search for a free TCP port starts
    next_port: Cell<u16>,
    /// Interest lists by epoll instance
    epolls: RefCell<BTreeMap<u64, Vec<EpollWatch>>>,
    /// What last woke the watchers of each file, for edge-triggered watches
    wakes: wakes::Wakes,
    /// System V shared memory segments
    shm: RefCell<shm::Segments>,
    /// Pids that have exited, for open pidfds: `false` while a zombie lingers, `true` once reaped.
    /// Pids are never reused, so an entry stays for the run and readiness outlives the reaping.
    pid_exits: RefCell<BTreeMap<u32, bool>>,
    /// The file pages that some process maps `MAP_SHARED`, by inode and offset, so that a second process that
    /// maps one gets the same memory, also once the file is unlinked.
    file_pages: RefCell<BTreeMap<(u64, u64), Weak<FilePage>>>,
    /// The state of the random stream behind `getrandom` and `/dev/urandom`: one for the whole run, as for one kernel,
    /// so that no process repeats another's bytes.
    rng: Cell<u64>,
}

#[derive(Clone)]
pub struct Process {
    /// This process's id, what `getpid` reports; a thread's id starts here too.
    pub pid: u32,
    /// The parent process's id (`getppid`); 0 for the first process, as on Linux.
    pub ppid: u32,
    /// `prctl(PR_SET_CHILD_SUBREAPER)`: this process adopts the orphans of its descendants instead of
    /// init. Per process; a forked child starts with it off, `execve` keeps it, as on Linux.
    pub child_subreaper: bool,
    /// The process group id (`getpgid`): the process's own pid at first; a forked child starts in its parent's group.
    pgid: u32,
    /// The session id (`getsid`): the process's own pid at first; a forked child starts in its parent's session.
    sid: u32,
    /// Children made with fork: `wait4` reports an exited one and forgets it. The child's own copy is empty.
    children: Vec<Child>,
    pub brk_start: u64,
    pub brk_cur: u64,
    brk_mapped_end: u64,
    mmap_next: u64,
    mmap_total: u64,
    /// Virtual mappings (anonymous and file-backed), including unbacked PROT_NONE reservations.
    mappings: Vec<Mapping>,
    /// Counts `mappings` in `guest_bytes`: a `PROT_NONE` reservation has a record here and no pages.
    mappings_charge: Charge,
    /// Pages to keep coherent with their files, by address.
    shared_pages: BTreeMap<u64, SharedPage>,
    /// The attached pieces of System V segments, by start address
    shm_attached: BTreeMap<u64, shm::Attach>,
    pub(super) signal_mask: u64,
    /// Signals sent and not yet delivered or discarded, oldest first (see `signals.rs`).
    pub(super) signals: Vec<PendingSignal>,
    /// The threads blocked in `rt_sigtimedwait` or in a signalfd read, by tid.
    pub(super) sigwaits: BTreeMap<u32, SigWait>,
    /// Linux's `saved_sigmask`: the mask to come back once the handlers of a signal that ended a `pselect6` or
    /// `epoll_pwait` are framed. Set only between such a call and that delivery.
    pub(super) restore_mask: Option<u64>,
    /// Whether the process has had a second thread, which on Linux may have pruned an epoll instance's ready list.
    pub(super) had_threads: bool,
    /// `[ss_sp, ss_flags, ss_size]` as `sigaltstack` stored them; a disabled stack is `[0, SS_DISABLE, 0]`.
    pub(super) alt_stack: [u64; 3],
    /// Tid owning `signal_mask` and `alt_stack` (the currently running guest thread).
    pub(super) current_tid: u32,
    /// Saved `(signal_mask, alt_stack)` for live non-current threads of this process.
    pub(super) thread_sigstate: BTreeMap<u32, (u64, [u64; 3])>,
    /// The guest's `sp` at the system call being handled, which `sigaltstack` needs to tell whether the guest is on the alternate stack.
    pub(super) cur_sp: u64,
    pub(super) sigactions: [[u8; 32]; 65],
    started: Instant,
    /// The host's time when this run started, the date of whatever has none of its own.
    started_at: (i64, u32),
    pub(super) deterministic_ticks: Option<u64>,
    /// Real host nanoseconds slept so far (outside `--deterministic`), checked against `MAX_REAL_SLEEP_NS`.
    real_slept_ns: u128,
    /// The `ITIMER_REAL` timer behind `alarm` and `setitimer`.
    pub(super) itimer: Option<ITimer>,
    /// The CPU time of this process: one nanosecond for each instruction its threads retired.
    cpu_ns: u128,
    /// `ITIMER_VIRTUAL` and `ITIMER_PROF`. No system time is kept apart, so they count alike.
    cpu_timers: [Option<ITimer>; 2],
    retired_instructions: u64,
    /// The nice value `setpriority` set, -20 to 19. It changes no scheduling.
    nice: i32,
    /// The policy `sched_setscheduler` set, with `SCHED_RESET_ON_FORK` if asked. It changes no scheduling.
    sched_policy: i32,
    pub auxv_data: Vec<u8>,
    /// Shared by forked processes; each has only its own position in it.
    pub stdin_data: Rc<[u8]>,
    files: BTreeMap<u32, Fd>,
    /// Open file descriptions, inodes and the rest shared with forked children (see [`SharedFiles`]);
    /// `forked` clones this handle and bumps each inherited descriptor's reference count.
    shared_files: Rc<SharedFiles>,
    /// Set by a `pselect6` that found nothing ready and asks to wait: whether the wait can time out.
    pub(super) wait_timed: bool,
    /// Set by the runner on the retry of a timed wait that no other thread can end.
    pub(super) wait_expired: bool,
    /// Another process or another thread of this one exists, set by the runner before each call.
    pub(super) beside: bool,
    /// The call that just finished was a sleep that others ran beside, so it owes them no turn.
    pub(super) slept: bool,
    /// How long the select or epoll that has just asked to wait may still take.
    pub(super) wait_for: Option<u128>,
    /// What was left of the wait that ran out: its retried call lets this much time pass.
    pub(super) wait_left: Option<u128>,
    /// Job control: set while a stop signal's default action holds the process, until `SIGCONT` or `SIGKILL`.
    pub(super) stopped: bool,
    /// A stop or continue that the runner has not yet told the parent of.
    pub(super) job_event: Option<JobEvent>,
    /// `MAX_HOST_FILES_TOTAL`, lowered by unit tests so they need not hold a gigabyte.
    host_files_limit: u64,
    /// What a waiting `write` of a pipe or stream socket has put in so far, by thread: its retried call goes on from
    /// there.
    pub(super) write_done: BTreeMap<u32, BlockedWrite>,
    /// Set when a write put bytes in and now waits for room, so that the runner lets the readers run.
    pub(super) wrote_part: bool,
    /// Set when the last reader left a write part way: it answers what went in, and still sends `SIGPIPE`.
    pub(super) reader_left: bool,
    warned_epoll: bool,
    /// When a signal was last queued on this process, in ticks of `Wakes`: what wakes its signalfds
    signalled: u64,
    /// `--strict-syscalls`: an unknown syscall number stops the run instead of returning `-ENOSYS`.
    pub(super) strict_syscalls: bool,
    /// Unknown syscall numbers already noted on stderr.
    noted_unknown: std::collections::BTreeSet<u64>,
    /// `--root=DIR` (canonical): guest paths outside the scratch area name files under it, read-only
    host_root: Option<std::path::PathBuf>,
    /// Files under `--root` that the guest reads with other contents than the host's: the host path and the contents
    /// (see [`Process::add_guest_user`])
    guest_files: Vec<(std::path::PathBuf, Rc<[u8]>)>,
    /// The working directory: a normalized absolute guest path (`/` at start)
    cwd: String,
    /// What `/proc/self/exe` links to: the program path as a normalized absolute guest path (empty: no link)
    exe: String,
    /// The bytes opening `/proc/self/exe` reads: this process's own executable image. It is per
    /// process, not shared through [`SharedFiles`]: a forked child's exec replaces only its own
    /// (the `Rc` keeps a fork from copying the image).
    exe_image: Option<Rc<Held>>,
    /// The file mode creation mask (`umask`); new scratch files get `mode & !umask`
    umask: u32,
    /// `membarrier(REGISTER_PRIVATE_EXPEDITED)` has been called.
    membarrier_private: bool,
    /// Limits the guest set with `setrlimit` / `prlimit64`, by resource: they override what
    /// `reported_rlimit` answers. Per process, so a forked child inherits them.
    rlimits: BTreeMap<u64, (u64, u64)>,
    /// Guest address-space layout (stack, mmap area, trampoline)
    pub(super) layout: Layout,
}

impl Process {
    fn descs(&self) -> Ref<'_, BTreeMap<u64, OpenFile>> {
        self.shared_files.descs.borrow()
    }

    fn descs_mut(&self) -> RefMut<'_, BTreeMap<u64, OpenFile>> {
        self.shared_files.descs.borrow_mut()
    }

    fn inodes(&self) -> Ref<'_, BTreeMap<u64, Inode>> {
        self.shared_files.inodes.borrow()
    }

    fn inodes_mut(&self) -> RefMut<'_, BTreeMap<u64, Inode>> {
        self.shared_files.inodes.borrow_mut()
    }

    fn dentries(&self) -> Ref<'_, BTreeMap<String, u64>> {
        self.shared_files.dentries.borrow()
    }

    fn dentries_mut(&self) -> RefMut<'_, BTreeMap<String, u64>> {
        self.shared_files.dentries.borrow_mut()
    }

    fn timerfds(&self) -> Ref<'_, BTreeMap<u64, TimerFdState>> {
        self.shared_files.timerfds.borrow()
    }

    fn timerfds_mut(&self) -> RefMut<'_, BTreeMap<u64, TimerFdState>> {
        self.shared_files.timerfds.borrow_mut()
    }

    fn signalfds(&self) -> Ref<'_, BTreeMap<u64, Rc<Cell<u64>>>> {
        self.shared_files.signalfds.borrow()
    }

    fn signalfds_mut(&self) -> RefMut<'_, BTreeMap<u64, Rc<Cell<u64>>>> {
        self.shared_files.signalfds.borrow_mut()
    }

    fn epolls(&self) -> Ref<'_, BTreeMap<u64, Vec<EpollWatch>>> {
        self.shared_files.epolls.borrow()
    }

    fn epolls_mut(&self) -> RefMut<'_, BTreeMap<u64, Vec<EpollWatch>>> {
        self.shared_files.epolls.borrow_mut()
    }

    fn flocks(&self) -> Ref<'_, BTreeMap<u64, bool>> {
        self.shared_files.flocks.borrow()
    }

    fn flocks_mut(&self) -> RefMut<'_, BTreeMap<u64, bool>> {
        self.shared_files.flocks.borrow_mut()
    }

    /// A copy of the open file description behind descriptor `fd`, if it is open.
    fn file_of(&self, fd: u32) -> Option<OpenFile> {
        let desc = self.files.get(&fd)?.desc;
        self.shared_files.descs.borrow().get(&desc).cloned()
    }

    /// One more descriptor referring to open file description `desc`.
    fn ref_desc(&self, desc: u64) {
        let mut refs = self.shared_files.desc_refs.borrow_mut();
        *refs.entry(desc).or_insert(0) += 1;
    }

    /// One fewer descriptor referring to `desc`; true when that was the last one across all sharing
    /// processes, so the description itself goes away.
    fn unref_desc(&self, desc: u64) -> bool {
        let mut refs = self.shared_files.desc_refs.borrow_mut();
        let Some(count) = refs.get_mut(&desc) else {
            return true;
        };
        *count -= 1;
        if *count == 0 {
            refs.remove(&desc);
            true
        } else {
            false
        }
    }

    /// Soft and hard limit `getrlimit` / `prlimit64` report for a resource, or `None` when the
    /// resource stays `EINVAL`. A limit the guest set itself wins over the default.
    fn reported_rlimit(&self, resource: u64) -> Option<(u64, u64)> {
        if let Some(&limits) = self.rlimits.get(&resource) {
            return Some(limits);
        }
        let limit = match resource {
            RLIMIT_CPU | RLIMIT_FSIZE | RLIMIT_DATA | RLIMIT_NPROC | RLIMIT_AS => RLIM_INFINITY,
            RLIMIT_STACK => self.layout.stack_size,
            RLIMIT_CORE => 0,
            RLIMIT_NOFILE => u64::from(NOFILE_LIMIT),
            RLIMIT_MEMLOCK => MEMLOCK_LIMIT,
            _ => return None,
        };
        Some((limit, limit))
    }

    /// `setrlimit` or a `prlimit64` write: the new soft and hard limit is taken when
    /// `cur <= max` and `max` does not exceed the hard limit already in force, `EINVAL` or
    /// `EPERM` otherwise. Lowering the hard limit is irreversible, as without `CAP_SYS_RESOURCE`.
    fn set_rlimit(&mut self, resource: u64, cur: u64, max: u64) -> i64 {
        let Some((_, hard)) = self.reported_rlimit(resource) else {
            return -EINVAL;
        };
        if cur > max {
            return -EINVAL;
        }
        if max > hard {
            return -EPERM;
        }
        self.rlimits.insert(resource, (cur, max));
        0
    }

    pub fn new(brk_start: u64) -> Self {
        let mut std_files = BTreeMap::new();
        std_files.insert(
            0,
            OpenFile {
                kind: FileKind::Stdin,
                offset: 0,
                flags: O_RDONLY,
                dir: None,
                listed: None,
            },
        );
        std_files.insert(
            1,
            OpenFile {
                kind: FileKind::Stdout,
                offset: 0,
                flags: O_WRONLY,
                dir: None,
                listed: None,
            },
        );
        std_files.insert(
            2,
            OpenFile {
                kind: FileKind::Stderr,
                offset: 0,
                flags: O_WRONLY,
                dir: None,
                listed: None,
            },
        );

        let started_at = time_now();
        let mut inodes = std::collections::BTreeMap::new();
        let mut dentries = std::collections::BTreeMap::new();

        inodes.insert(
            1,
            Inode {
                kind: InodeKind::DevNull,
                ino: 1,
                mode: 0o20666,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/dev/null".to_string(), 1);

        inodes.insert(
            2,
            Inode {
                kind: InodeKind::ProcAuxv,
                ino: 2,
                mode: 0o100444,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/proc/self/auxv".to_string(), 2);

        inodes.insert(
            PROC_STAT_INO,
            Inode {
                kind: InodeKind::ProcStat,
                ino: PROC_STAT_INO,
                mode: 0o100444,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/proc/self/stat".to_string(), PROC_STAT_INO);

        inodes.insert(
            URANDOM_INO,
            Inode {
                kind: InodeKind::Urandom,
                ino: URANDOM_INO,
                mode: 0o20666,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/dev/urandom".to_string(), URANDOM_INO);

        inodes.insert(
            RANDOM_INO,
            Inode {
                kind: InodeKind::Urandom,
                ino: RANDOM_INO,
                mode: 0o20666,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/dev/random".to_string(), RANDOM_INO);

        inodes.insert(
            ZERO_INO,
            Inode {
                kind: InodeKind::Zero,
                ino: ZERO_INO,
                mode: 0o20666,
                nlink: 1,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/dev/zero".to_string(), ZERO_INO);

        inodes.insert(
            3,
            Inode {
                kind: InodeKind::Directory,
                ino: 3,
                mode: 0o41777,
                nlink: 2,
                times: FileTimes::at(started_at),
            },
        );
        dentries.insert("/tmp".to_string(), 3);
        dentries.insert("/var/tmp".to_string(), 3);
        dentries.insert("/dev/shm".to_string(), 3);

        Self {
            pid: PID as u32,
            ppid: 0,
            child_subreaper: false,
            pgid: PID as u32,
            sid: PID as u32,
            children: Vec::new(),
            brk_start,
            brk_cur: brk_start,
            brk_mapped_end: brk_start,
            mmap_next: Layout::emulated().mmap_base,
            layout: Layout::emulated(),
            mmap_total: 0,
            mappings: Vec::new(),
            mappings_charge: Charge::default(),
            shared_pages: BTreeMap::new(),
            shm_attached: BTreeMap::new(),
            sigactions: [[0; 32]; 65],
            signal_mask: 0,
            signals: Vec::new(),
            sigwaits: BTreeMap::new(),
            restore_mask: None,
            had_threads: false,
            alt_stack: [0, 2, 0],
            current_tid: PID as u32,
            thread_sigstate: BTreeMap::new(),
            cur_sp: 0,
            started: Instant::now(),
            started_at,
            deterministic_ticks: None,
            real_slept_ns: 0,
            itimer: None,
            cpu_ns: 0,
            cpu_timers: [None, None],
            retired_instructions: 0,
            nice: 0,
            sched_policy: SCHED_OTHER,
            auxv_data: Vec::new(),
            stdin_data: Rc::from(&[][..]),
            files: (0..3)
                .map(|fd| {
                    (
                        fd,
                        Fd {
                            desc: u64::from(fd),
                            cloexec: false,
                        },
                    )
                })
                .collect(),
            shared_files: Rc::new(SharedFiles {
                desc_refs: RefCell::new(std_files.keys().map(|&desc| (desc, 1)).collect()),
                descs: RefCell::new(std_files),
                flocks: RefCell::new(BTreeMap::new()),
                timerfds: RefCell::new(BTreeMap::new()),
                signalfds: RefCell::new(BTreeMap::new()),
                next_timerfd: Cell::new(1),
                pid_exits: RefCell::new(BTreeMap::new()),
                inodes: RefCell::new(inodes),
                dentries: RefCell::new(dentries),
                next_desc: Cell::new(3),
                next_ino: Cell::new(10),
                next_port: Cell::new(0),
                epolls: RefCell::new(BTreeMap::new()),
                wakes: Default::default(),
                shm: Default::default(),
                file_pages: RefCell::new(BTreeMap::new()),
                rng: Cell::new(super::host_entropy()),
            }),
            wait_timed: false,
            wait_expired: false,
            beside: false,
            slept: false,
            wait_for: None,
            wait_left: None,
            stopped: false,
            job_event: None,
            host_files_limit: MAX_HOST_FILES_TOTAL,
            write_done: BTreeMap::new(),
            wrote_part: false,
            reader_left: false,
            warned_epoll: false,
            signalled: 0,
            strict_syscalls: false,
            noted_unknown: Default::default(),
            host_root: None,
            guest_files: Vec::new(),
            cwd: "/".to_string(),
            exe: String::new(),
            exe_image: None,
            umask: 0o022,
            membarrier_private: false,
            rlimits: BTreeMap::new(),
        }
    }

    /// Sets what `/proc/self/exe` links to, from the program path the guest sees in `AT_EXECFN`.
    pub(super) fn set_exe(&mut self, execfn: &str) {
        self.exe = self.resolve(AT_FDCWD, execfn).unwrap_or_default();
    }

    /// Sets the bytes that opening `/proc/self/exe` reads.
    pub(super) fn set_exe_image(&mut self, image: &[u8]) {
        self.exe_image = Some(shared_image(image));
    }

    /// Whether `norm` names the program's own `/proc/<self or pid>/exe` link.
    fn is_exe_link(&self, norm: &str) -> bool {
        !self.exe.is_empty()
            && norm
                .strip_prefix("/proc/")
                .and_then(|rest| rest.strip_suffix("/exe"))
                .is_some_and(|who| who == "self" || who.parse() == Ok(u64::from(self.pid)))
    }

    /// Whether `norm` names something below that link, which is a file, so `ENOTDIR`.
    fn is_under_exe_link(&self, norm: &str) -> bool {
        norm.match_indices("/exe/")
            .any(|(at, _)| self.is_exe_link(&norm[..at + 4]))
    }

    fn exe_image_len(&self) -> Option<usize> {
        self.exe_image.as_ref().map(|i| i.len())
    }

    /// `openat` of the exe link: it opens the program image, read-only, as Linux does for a running program.
    fn open_exe(&mut self, flags: u32, trailing_slash: bool) -> i64 {
        if flags & O_CREAT != 0 && flags & O_EXCL != 0 {
            return -EEXIST;
        }
        if flags & O_NOFOLLOW != 0 && !trailing_slash {
            return -ELOOP;
        }
        if self.exe_image_len().is_none() {
            return -ENOENT;
        }
        if flags & O_DIRECTORY != 0 || trailing_slash {
            return -ENOTDIR;
        }
        if flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0 {
            return -ETXTBSY;
        }
        let file = OpenFile {
            kind: FileKind::Exe,
            offset: 0,
            flags,
            dir: None,
            listed: None,
        };
        match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
            Ok(fd) => fd as i64,
            Err(e) => e,
        }
    }

    pub fn set_auxv(&mut self, data: Vec<u8>) {
        self.auxv_data = data;
    }

    pub fn set_stdin(&mut self, data: Vec<u8>) {
        self.stdin_data = data.into();
    }

    pub fn set_retired_instructions(&mut self, retired: u64) {
        self.retired_instructions = retired;
    }

    pub fn is_fd_open(&self, fd: u64) -> bool {
        u32::try_from(fd)
            .map(|fd32| self.files.contains_key(&fd32))
            .unwrap_or(false)
    }

    pub fn is_fd_readable(&self, fd: u64) -> bool {
        let Ok(fd32) = u32::try_from(fd) else { return false };
        let Some(f) = self.file_of(fd32) else {
            return false;
        };
        match f.kind {
            FileKind::Stdin => true,
            FileKind::Stdout | FileKind::Stderr => false,
            // the program image is a regular file, opened read-only
            FileKind::Exe => true,
            FileKind::TimerFd(id) => self.timerfd_readable(id),
            FileKind::SignalFd(id) => self.signalfds().get(&id).is_some_and(|m| self.signalfd_ready(m.get())),
            // an epoll instance is never watched by another, so this cannot recurse
            FileKind::Epoll(id) => !self.epoll_scan(id, 1).is_empty(),
            // A pidfd is readable (POLLIN) once its target has exited, whoever holds the fd and
            // whether or not the target was ever this process's child (see `pidfd_state`).
            FileKind::PidFd(pid) => self.pidfd_state(pid).is_some(),
            FileKind::Inode(ino) => {
                if let Some(inode) = self.inodes().get(&ino) {
                    match &inode.kind {
                        InodeKind::DevNull
                        | InodeKind::ProcAuxv
                        | InodeKind::ProcStat
                        | InodeKind::Urandom
                        | InodeKind::Zero => true,
                        // a connection waits for `accept`, or a refused `connect` left nothing to wait for
                        InodeKind::Unconnected(u) => u.refused || u.pending.as_ref().is_some_and(|p| !p.is_empty()),
                        InodeKind::SocketFile(_) => false,
                        InodeKind::Socket {
                            dgram: Some(d),
                            shut_rd,
                            ..
                        } => !d.lens.is_empty() || *shut_rd,
                        InodeKind::Socket {
                            rx,
                            peer,
                            reset,
                            shut_rd,
                            ..
                        } => !rx.is_empty() || *reset || *shut_rd || !self.inodes().contains_key(peer),
                        InodeKind::Regular(_) => f.flags & O_ACCMODE != O_WRONLY,
                        InodeKind::EventFd { count, .. } => *count > 0,
                        InodeKind::Pipe(buf) => {
                            f.flags & O_ACCMODE != O_WRONLY && (!buf.is_empty() || !self.pipe_has_writers(ino))
                        }
                        InodeKind::Directory | InodeKind::HostDir(_) | InodeKind::Symlink(_) => false,
                        InodeKind::HostFile(_) => true,
                    }
                } else {
                    false
                }
            }
        }
    }

    pub fn is_fd_writable(&self, fd: u64) -> bool {
        let Ok(fd32) = u32::try_from(fd) else { return false };
        let Some(f) = self.file_of(fd32) else {
            return false;
        };
        match f.kind {
            FileKind::Stdin => false,
            FileKind::Stdout | FileKind::Stderr => true,
            FileKind::Exe => false,
            FileKind::TimerFd(_) | FileKind::SignalFd(_) | FileKind::Epoll(_) => false,
            FileKind::PidFd(_) => false,
            FileKind::Inode(ino) => {
                if let Some(inode) = self.inodes().get(&ino) {
                    match &inode.kind {
                        InodeKind::DevNull | InodeKind::Urandom | InodeKind::Zero => true,
                        InodeKind::Unconnected(u) => u.pending.is_none(),
                        InodeKind::SocketFile(_) => false,
                        InodeKind::Socket { peer, shut_wr, .. } => {
                            if *shut_wr {
                                true
                            } else {
                                match self.inodes().get(peer).map(|i| &i.kind) {
                                    // a send there is `EPIPE` at once
                                    Some(InodeKind::Socket {
                                        dgram: Some(_),
                                        shut_rd: true,
                                        ..
                                    }) => true,
                                    Some(InodeKind::Socket { rx, dgram: Some(d), .. }) => {
                                        rx.len() < MAX_DGRAM && d.lens.len() < MAX_QUEUED_DGRAMS
                                    }
                                    Some(InodeKind::Socket { rx, .. }) => rx.len() < MAX_PIPE_BYTES,
                                    _ => true,
                                }
                            }
                        }
                        InodeKind::ProcAuxv
                        | InodeKind::ProcStat
                        | InodeKind::Directory
                        | InodeKind::HostFile(_)
                        | InodeKind::HostDir(_)
                        | InodeKind::Symlink(_) => false,
                        InodeKind::Regular(_) => f.flags & O_ACCMODE != O_RDONLY,
                        InodeKind::EventFd { count, .. } => *count < u64::MAX - 1,
                        InodeKind::Pipe(buf) => {
                            f.flags & O_ACCMODE != O_RDONLY
                                && (buf.len() + PIPE_BUF <= MAX_PIPE_BYTES || !self.pipe_has_readers(ino))
                        }
                    }
                } else {
                    false
                }
            }
        }
    }

    /// A new open file description for `file`, on the lowest free descriptor from `min_fd`.
    #[cfg(test)]
    pub fn set_host_files_limit(&mut self, bytes: u64) {
        self.host_files_limit = bytes;
    }

    /// Bytes held by open `--root` host files (each is freed with its last descriptor).
    fn host_file_bytes(&self) -> u64 {
        self.inodes()
            .values()
            .map(|i| match &i.kind {
                InodeKind::HostFile(d) => d.len() as u64,
                _ => 0,
            })
            .sum()
    }

    fn alloc_fd(&mut self, file: OpenFile, cloexec: bool, min_fd: u32) -> Result<u32, i64> {
        let desc = self.shared_files.next_desc.get();
        self.shared_files.next_desc.set(self.shared_files.next_desc.get() + 1);
        self.descs_mut().insert(desc, file);
        let fd = self.install_fd(desc, cloexec, min_fd);
        if fd.is_err() {
            self.descs_mut().remove(&desc);
        }
        fd
    }

    /// Allocates a pidfd for the given target PID: `O_RDWR`, `O_NONBLOCK` when `PIDFD_NONBLOCK`
    /// was asked for, and always close-on-exec, as Linux opens it.
    pub(super) fn alloc_pidfd(&mut self, pid: u32, flags: u32) -> Result<u32, i64> {
        let file = OpenFile {
            kind: FileKind::PidFd(pid),
            offset: 0,
            flags: O_RDWR | (flags & PIDFD_NONBLOCK),
            dir: None,
            listed: None,
        };
        self.alloc_fd(file, true, 0)
    }

    /// The lowest free descriptor from `min_fd`, made to refer to open file description `desc`.
    fn install_fd(&mut self, desc: u64, cloexec: bool, min_fd: u32) -> Result<u32, i64> {
        if self.files.len() >= MAX_OPEN_FDS {
            return Err(-EMFILE);
        }
        let fd = (min_fd..NOFILE_LIMIT)
            .find(|fd| !self.files.contains_key(fd))
            .ok_or(-EMFILE)?;
        self.files.insert(fd, Fd { desc, cloexec });
        self.ref_desc(desc);
        Ok(fd)
    }

    /// Closes `fd`; its open file description goes with its last descriptor in any sharing process, and a
    /// deleted file with its last open file description.
    fn close_fd(&mut self, fd: u32) -> i64 {
        let Some(slot) = self.files.remove(&fd) else {
            return -EBADF;
        };
        self.drop_desc(slot.desc);
        0
    }

    fn drop_desc(&mut self, desc: u64) {
        self.drain_drop_worklist(vec![desc]);
    }

    fn drain_drop_worklist(&mut self, mut worklist: Vec<u64>) {
        while let Some(desc) = worklist.pop() {
            if !self.unref_desc(desc) {
                continue;
            }
            self.flocks_mut().remove(&desc);
            let Some(file) = self.descs_mut().remove(&desc) else {
                continue;
            };
            self.shared_files.wakes.sigio.set_owner(desc, None);
            match file.kind {
                FileKind::Inode(ino) => {
                    self.shared_files.wakes.sigio.turn_off(ino, desc);
                    // Linux wakes both sides of a pipe when one side of it has just gone
                    if matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Pipe(_)))
                        && self.pipe_has_readers(ino) != self.pipe_has_writers(ino)
                    {
                        self.shared_files.wakes.both(ino);
                    }
                    self.cleanup_inode_into(ino, &mut worklist)
                }
                FileKind::TimerFd(id) => {
                    self.timerfds_mut().remove(&id);
                }
                FileKind::SignalFd(id) => {
                    self.signalfds_mut().remove(&id);
                }
                FileKind::Epoll(id) => {
                    self.epolls_mut().remove(&id);
                }
                _ => {}
            }
        }
    }

    /// Closes every descriptor of this process, as exiting does; descriptions other processes still refer
    /// to stay alive for them.
    pub(super) fn close_all_fds(&mut self) {
        let fds: Vec<u32> = self.files.keys().copied().collect();
        for fd in fds {
            self.close_fd(fd);
        }
    }

    /// The descriptor `norm` names, for `/dev/fd/N`, `/proc/self/fd/N`, `/dev/stdin`, `/dev/stdout` and
    /// `/dev/stderr`: links to whatever the descriptor refers to. A shell's `<(command)` opens one.
    fn fd_link(&self, norm: &str) -> Option<u32> {
        let number = match norm {
            "/dev/stdin" => return Some(0),
            "/dev/stdout" => return Some(1),
            "/dev/stderr" => return Some(2),
            _ => norm
                .strip_prefix("/dev/fd/")
                .or_else(|| norm.strip_prefix("/proc/self/fd/"))
                .or_else(|| norm.strip_prefix(&format!("/proc/{}/fd/", self.pid)))?,
        };
        // the kernel's names are plain decimal: no sign and no leading zero
        number.parse::<u32>().ok().filter(|fd| fd.to_string() == number)
    }

    /// `openat` of a [`Self::fd_link`]: Linux opens the object behind the descriptor anew, so a file starts at
    /// offset 0 with the new flags, and a pipe gives another end of the same pipe. The runner's own standard
    /// streams have one open file description each, which is shared instead.
    fn open_fd_link(&mut self, fd: u32, flags: u32) -> i64 {
        let Some((slot, file)) = self.files.get(&fd).copied().zip(self.file_of(fd)) else {
            return -ENOENT;
        };
        if flags & O_CREAT != 0 && flags & O_EXCL != 0 {
            return -EEXIST;
        }
        let (kind, dir) = (file.kind, file.dir.clone());
        let writes = flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0;
        let cloexec = flags & O_CLOEXEC != 0;
        match kind {
            FileKind::Stdin | FileKind::Stdout | FileKind::Stderr => {
                if self.files.len() >= MAX_OPEN_FDS {
                    return -EMFILE;
                }
                let Some(new) = (0..NOFILE_LIMIT).find(|n| !self.files.contains_key(n)) else {
                    return -EMFILE;
                };
                self.files.insert(
                    new,
                    Fd {
                        desc: slot.desc,
                        cloexec,
                    },
                );
                self.ref_desc(slot.desc);
                i64::from(new)
            }
            FileKind::Exe => self.open_exe(flags, false),
            FileKind::Inode(ino) => {
                match self.inodes().get(&ino).map(|i| &i.kind) {
                    Some(
                        InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                        | InodeKind::SocketFile(_)
                        | InodeKind::EventFd { .. },
                    ) => return -ENXIO,
                    Some(InodeKind::HostFile(_)) if writes => return -EROFS,
                    Some(InodeKind::Directory | InodeKind::HostDir(_)) if writes => return -EISDIR,
                    Some(InodeKind::Directory | InodeKind::HostDir(_)) => {}
                    Some(_) if flags & O_DIRECTORY != 0 => return -ENOTDIR,
                    Some(_) => {}
                    None => return -ENOENT,
                }
                if let Some(inode) = self.inodes_mut().get_mut(&ino)
                    && let InodeKind::Regular(buf) = &mut inode.kind
                    && flags & O_TRUNC != 0
                    && flags & O_ACCMODE != O_RDONLY
                {
                    buf.clear();
                    inode.times.wrote();
                }
                let anew = OpenFile {
                    kind: FileKind::Inode(ino),
                    offset: 0,
                    flags,
                    dir,
                    listed: None,
                };
                match self.alloc_fd(anew, cloexec, 0) {
                    Ok(new) => new as i64,
                    Err(e) => e,
                }
            }
            FileKind::SignalFd(_) | FileKind::TimerFd(_) | FileKind::Epoll(_) | FileKind::PidFd(_) => -ENXIO,
        }
    }

    /// `dup3(old, new, flags)`: `new` becomes another descriptor for `old`'s open file description, closing
    /// whatever `new` was. The checks run in the kernel's order.
    fn sys_dup3(&mut self, old: u64, new: u64, flags: u64) -> i64 {
        if flags & !u64::from(O_CLOEXEC) != 0 || old == new {
            return -EINVAL;
        }
        let Some(new32) = u32::try_from(new).ok().filter(|&fd| fd < NOFILE_LIMIT) else {
            return -EBADF;
        };
        let Some(slot) = u32::try_from(old).ok().and_then(|fd| self.files.get(&fd)).copied() else {
            return -EBADF;
        };
        if !self.files.contains_key(&new32) && self.files.len() >= MAX_OPEN_FDS {
            return -EMFILE;
        }
        self.close_fd(new32);
        self.files.insert(
            new32,
            Fd {
                desc: slot.desc,
                cloexec: flags != 0,
            },
        );
        self.ref_desc(slot.desc);
        new as i64
    }

    fn cleanup_inode(&mut self, ino: u64) {
        let mut worklist = Vec::new();
        self.cleanup_inode_into(ino, &mut worklist);
        self.drain_drop_worklist(worklist);
    }

    fn cleanup_inode_into(&mut self, ino: u64, worklist: &mut Vec<u64>) {
        let still_open = self.descs().values().any(|f| f.kind == FileKind::Inode(ino));
        if still_open {
            return;
        }
        let unlinked = self.inodes().get(&ino).is_some_and(|inode| inode.nlink == 0);
        if !unlinked {
            return;
        }
        let Some(inode) = self.inodes_mut().remove(&ino) else {
            return;
        };
        self.shared_files.wakes.forget(ino);
        if let InodeKind::Unconnected(u) = inode.kind {
            // connections that nobody accepted are reset, and what was on its way to them is dropped
            if let Some(pending) = u.pending {
                worklist.extend(self.reset_pending(pending));
            }
        } else if let InodeKind::Socket {
            rx,
            peer,
            dgram,
            cmsg_fds,
            shut_wr,
            meta,
            ..
        } = inode.kind
        {
            for entry in cmsg_fds {
                worklist.extend(entry.fds);
            }
            // the peer is told: always over `AF_UNIX`, and over TCP unless a FIN already went and nothing is lost
            let tcp = meta.is_some_and(|m| m.domain == sockets::AF_INET);
            if dgram.is_none() && (!tcp || !shut_wr || !rx.is_empty()) {
                // over TCP, unread data makes it a reset
                if tcp && !rx.is_empty() {
                    self.shared_files.wakes.both(peer);
                } else {
                    self.shared_files.wakes.hung_up(peer);
                }
            }
            // datagrams this end never read are freed, which gives their sender room
            if dgram.is_some() && !rx.is_empty() {
                self.shared_files.wakes.writers(peer);
            }
            if dgram.is_none()
                && !rx.is_empty()
                && let Some(InodeKind::Socket { reset, meta, .. }) =
                    self.inodes_mut().get_mut(&peer).map(|i| &mut i.kind)
            {
                sockets::reset_connection(reset, meta);
            }
        }
    }

    fn total_scratch_bytes(&self) -> usize {
        self.inodes()
            .values()
            .map(|i| match &i.kind {
                InodeKind::Regular(data) => data.len(),
                InodeKind::Pipe(buf) | InodeKind::Socket { rx: buf, .. } => buf.len(),
                InodeKind::Symlink(target) => target.len(),
                _ => 0,
            })
            .sum()
    }

    fn scratch_inode_count(&self) -> usize {
        self.inodes()
            .iter()
            .filter(|&(&ino, i)| {
                ino >= 4
                    && matches!(
                        i.kind,
                        InodeKind::Regular(_)
                            | InodeKind::Pipe(_)
                            | InodeKind::Socket { .. }
                            | InodeKind::Unconnected(_)
                            | InodeKind::SocketFile(_)
                            | InodeKind::EventFd { .. }
                            | InodeKind::Directory
                    )
            })
            .count()
    }

    fn check_scratch_parent(&self, norm: &str) -> Result<(), i64> {
        let parent = norm
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("/");
        if parent == "/tmp" || parent == "/var/tmp" || parent == "/dev/shm" {
            return Ok(());
        }
        let dentries = self.dentries();
        let inodes = self.inodes();
        match dentries.get(parent).and_then(|ino| inodes.get(ino)) {
            Some(inode) if matches!(inode.kind, InodeKind::Directory) => Ok(()),
            Some(_) => Err(-ENOTDIR),
            None => {
                let mut cur = parent;
                while cur != "/tmp" && cur != "/var/tmp" && cur != "/dev/shm" {
                    if let Some(inode) = dentries.get(cur).and_then(|ino| inodes.get(ino))
                        && !matches!(inode.kind, InodeKind::Directory)
                    {
                        return Err(-ENOTDIR);
                    }
                    let Some((up, _)) = cur.rsplit_once('/') else {
                        break;
                    };
                    if up.is_empty() {
                        break;
                    }
                    cur = up;
                }
                Err(-ENOENT)
            }
        }
    }

    /// A receive took a socket's queue from `had` bytes to `has`. The writers of its peer are woken if they had no
    /// room, and, over `AF_UNIX`, when the queue empties, as Linux wakes them when a message is used up.
    fn socket_drained(&self, peer: u64, unix: bool, had: usize, has: usize) {
        if has < had && ((had >= MAX_PIPE_BYTES && has < MAX_PIPE_BYTES) || (unix && has == 0)) {
            self.shared_files.wakes.writers(peer);
        }
    }

    /// A signal was queued on this process: an edge-triggered watch of a signalfd may report again.
    pub(super) fn wake_signalfds(&mut self) {
        self.signalled = self.shared_files.wakes.next();
    }

    /// `POLLHUP` when the other end of a socket has closed, plus `POLLERR` while ECONNRESET is pending, and what
    /// `shutdown` leaves. A TCP connection reports `POLLHUP` only once both directions are shut.
    fn socket_poll_flags(&self, fd: u64) -> i16 {
        const HUP: i16 = 0x0010;
        const RDHUP: i16 = 0x2000;
        const ERR: i16 = 0x0008;
        let Some(file) = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)) else {
            return 0;
        };
        let FileKind::Inode(ino) = file.kind else {
            return 0;
        };
        let inodes = self.inodes();
        let (peer, reset, shut_rd, shut_wr, datagram, meta) = match inodes.get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Socket {
                peer,
                reset,
                shut_rd,
                shut_wr,
                dgram,
                meta,
                ..
            }) => (*peer, *reset, *shut_rd, *shut_wr, dgram.is_some(), meta),
            // a socket that is neither listening nor connected is hung up
            Some(InodeKind::Unconnected(u)) if u.pending.is_none() => {
                let refused = if u.refused { RDHUP } else { 0 };
                return HUP | refused | if u.error != 0 { ERR } else { 0 };
            }
            _ => return 0,
        };
        // a datagram socket reports nothing when its peer closes, only its own shutdown
        if datagram {
            return if shut_rd { RDHUP } else { 0 } | if shut_rd && shut_wr { HUP } else { 0 };
        }
        let gone = !inodes.contains_key(&peer);
        let hup = match meta {
            Some(m) if m.domain == sockets::AF_INET => (shut_wr && (shut_rd || gone)) || (gone && m.sent_to_closed),
            _ => (shut_rd && shut_wr) || gone,
        };
        let err = if reset || meta.as_ref().is_some_and(|m| m.broken) {
            ERR
        } else {
            0
        };
        let hup = if hup { HUP } else { 0 };
        let rdhup = if shut_rd || gone { RDHUP } else { 0 };
        hup | rdhup | err
    }

    /// A path served from memory: a fixed node or the scratch tree. Any other path is looked up under `--root`.
    fn is_allowed_path(&self, path: &str) -> bool {
        self.is_fixed_node(path) || is_scratch_tree(path)
    }

    /// The files outside the scratch tree that every guest has. `/dev/zero`, `/dev/urandom` and `/dev/random` give way
    /// to a `--root` tree that has its own (see `set_host_root`). `/dev` is a directory of those device nodes, unless
    /// `--root` has a `/dev`.
    fn is_fixed_node(&self, path: &str) -> bool {
        matches!(path, "/dev/null" | "/proc/self/auxv" | "/proc/self/stat")
            || (matches!(path, "/dev/urandom" | "/dev/random" | "/dev/zero") && self.dentries().contains_key(path))
            || (path == "/dev" && self.host_lookup("/dev", false).is_err())
    }

    /// Whether `fd` is a pipe, socket or eventfd without `O_NONBLOCK`: a read of it that found nothing (`EAGAIN`) must
    /// wait instead of returning to the guest.
    pub(super) fn is_blocking_stream(&self, fd: u64) -> bool {
        let Some(file) = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)) else {
            return false;
        };
        if matches!(file.kind, FileKind::TimerFd(_)) {
            // a read that found no armed timer: it would wait for ever, so the thread waits for another to arm it
            return file.flags & O_NONBLOCK == 0;
        }
        let FileKind::Inode(ino) = file.kind else { return false };
        file.flags & O_NONBLOCK == 0
            && matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(
                    InodeKind::Pipe(_)
                        | InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                        | InodeKind::EventFd { .. }
                )
            )
    }

    fn pipe_has_writers(&self, ino: u64) -> bool {
        self.descs()
            .values()
            .any(|f| f.kind == FileKind::Inode(ino) && (f.flags & O_ACCMODE) != O_RDONLY)
    }

    fn pipe_has_readers(&self, ino: u64) -> bool {
        self.descs()
            .values()
            .any(|f| f.kind == FileKind::Inode(ino) && (f.flags & O_ACCMODE) != O_WRONLY)
    }

    /// `--root=DIR`: expose the host directory `dir` read-only as the guest's file system outside the scratch
    /// area (`/tmp`, `/var/tmp`, `/dev/null`, `/proc/self/auxv`). Nothing outside `dir` can be reached.
    pub fn set_host_root(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        let canonical = dir.canonicalize()?;
        if !canonical.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                "--root must be a directory",
            ));
        }
        self.host_root = Some(canonical);
        for node in ["/dev/urandom", "/dev/random", "/dev/zero"] {
            if self.host_lookup(node, false).is_ok() {
                self.dentries_mut().remove(node);
            }
        }
        Ok(())
    }

    /// Where `/etc/passwd` or `/etc/group` under `--root` has no entry for the guest's id, the guest reads the file
    /// with one added. The host file is not written, and a missing one stays missing.
    pub(super) fn add_guest_user(&mut self) {
        let Some(root) = self.host_root.clone() else { return };
        for (path, id, entry) in GUEST_ENTRIES {
            let (Some(real), Ok(mut data)) = (self.host_path(path), read_under_root(&root, path)) else {
                continue;
            };
            if entry_for(&data, id).is_some() {
                continue;
            }
            if data.last().is_some_and(|&b| b != b'\n') {
                data.push(b'\n');
            }
            data.extend_from_slice(entry.as_bytes());
            self.guest_files.push((real, data.into()));
        }
    }

    /// What the guest reads in place of the host file `real`, if anything.
    fn guest_file(&self, real: &std::path::Path) -> Option<&[u8]> {
        let (_, data) = self.guest_files.iter().find(|(path, _)| path == real)?;
        Some(data)
    }

    /// The host path of guest path `norm` (normalized, absolute) under `--root`, if it exists there, following
    /// symlinks inside the root (see [`lookup_in_root`]).
    fn host_path(&self, norm: &str) -> Option<std::path::PathBuf> {
        self.host_lookup(norm, true).ok()
    }

    /// [`lookup_in_root`] for `--root`; `ENOENT` without one.
    fn host_lookup(&self, norm: &str, follow_last: bool) -> Result<std::path::PathBuf, i64> {
        lookup_in_root(self.host_root.as_ref().ok_or(-ENOENT)?, norm, follow_last)
    }

    /// `readlinkat(dirfd, path, buf, bufsiz)`: the text of a symlink in the scratch area or under `--root`,
    /// cut to `bufsiz`, no NUL.
    fn sys_readlinkat(&self, dirfd: i64, path_ptr: u64, buf: u64, bufsiz: u64, mmu: &mut Memory) -> i64 {
        let path = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        if bufsiz == 0 || bufsiz > i32::MAX as u64 {
            return -EINVAL;
        }
        let norm = match self.resolve(dirfd, &path) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, path.ends_with('/')) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if self.is_exe_link(&norm) {
            let n = self.exe.len().min(bufsiz as usize);
            if mmu.write_bytes(buf, &self.exe.as_bytes()[..n]).is_err() {
                return -EFAULT;
            }
            return n as i64;
        }
        if self.is_allowed_path(&norm) {
            if let Some(&ino) = self.dentries().get(&norm)
                && let Some(inode) = self.inodes().get(&ino)
            {
                if let InodeKind::Symlink(target) = &inode.kind {
                    let n = target.len().min(bufsiz as usize);
                    if mmu.write_bytes(buf, &target.as_bytes()[..n]).is_err() {
                        return -EFAULT;
                    }
                    return n as i64;
                }
                return -EINVAL;
            }
            return if self.is_fixed_node(&norm) || norm == "/tmp" || norm == "/var/tmp" {
                -EINVAL
            } else {
                -ENOENT
            };
        }
        let real = match self.host_lookup(&norm, false) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let Ok(target) = std::fs::read_link(&real) else {
            return -EINVAL;
        };
        let text = target.to_string_lossy();
        let n = text.len().min(bufsiz as usize);
        if mmu.write_bytes(buf, &text.as_bytes()[..n]).is_err() {
            return -EFAULT;
        }
        n as i64
    }

    /// `openat` of a path under `--root`: read-only; a directory gets its listing, a file its contents.
    fn open_host(&mut self, norm: &str, flags: u32) -> i64 {
        let writes = flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0;
        let real = match self.host_lookup(norm, flags & O_NOFOLLOW == 0) {
            Ok(real) => real,
            Err(e) if e == -ENOENT && flags & O_CREAT != 0 => return -EROFS,
            Err(e) => return e,
        };
        if std::fs::symlink_metadata(&real).is_ok_and(|m| m.file_type().is_symlink()) {
            return -ELOOP; // O_NOFOLLOW on a symlink
        }
        let Ok(meta) = std::fs::metadata(&real) else {
            return -ENOENT;
        };
        let (kind, mode) = if meta.is_dir() {
            if writes {
                return -EISDIR;
            }
            // the guest's root is its own parent
            let parent_ino = if norm == "/" {
                host_ino(&meta)
            } else {
                real.parent()
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map_or(0, |m| host_ino(&m))
            };
            let mut entries = vec![
                (".".to_string(), 4u8, host_ino(&meta)),
                ("..".to_string(), 4u8, parent_ino),
            ];
            let mut children: Vec<(String, u8, u64)> = std::fs::read_dir(&real)
                .map(|rd| {
                    rd.filter_map(Result::ok)
                        .map(|e| {
                            let t = e.file_type().ok();
                            let d_type = match t {
                                Some(t) if t.is_dir() => 4,
                                Some(t) if t.is_symlink() => 10,
                                Some(t) if t.is_file() => 8,
                                _ => 0,
                            };
                            (e.file_name().to_string_lossy().into_owned(), d_type, host_entry_ino(&e))
                        })
                        .collect()
                })
                .unwrap_or_default();
            children.sort();
            entries.extend(children);
            (InodeKind::HostDir(entries), 0o40000 | host_perm(&meta, 0o555))
        } else {
            if flags & O_DIRECTORY != 0 {
                return -ENOTDIR;
            }
            if !meta.is_file() {
                return -ENODEV;
            }
            if writes {
                return -EROFS;
            }
            if meta.len() > MAX_HOST_FILE {
                return -EFBIG;
            }
            let remaining = self.host_files_limit.saturating_sub(self.host_file_bytes());
            if meta.len() > remaining {
                return -ENOMEM;
            }
            let cap = MAX_HOST_FILE.min(remaining);
            let Ok(file) = std::fs::File::open(&real) else {
                return -EACCES;
            };
            let mut data = Vec::new();
            if std::io::Read::read_to_end(&mut std::io::Read::take(file, cap.saturating_add(1)), &mut data).is_err() {
                return -EACCES;
            }
            if data.len() as u64 > MAX_HOST_FILE {
                return -EFBIG;
            }
            if data.len() as u64 > remaining {
                return -ENOMEM; // the file grew between the size check and the read
            }
            if let Some(shown) = self.guest_file(&real) {
                data = shown.to_vec();
            }
            (InodeKind::HostFile(data), 0o100000 | host_perm(&meta, 0o444))
        };
        let key = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        // nlink 0: no dentry in the scratch area, so the inode goes with its last descriptor.
        // Store the host inode number in `inode.ino` so `fstat` agrees with `newfstatat`/`statx`.
        self.inodes_mut().insert(
            key,
            Inode {
                kind,
                ino: host_ino(&meta),
                mode,
                nlink: 0,
                times: FileTimes::of_host(&meta),
            },
        );
        let file = OpenFile {
            kind: FileKind::Inode(key),
            offset: 0,
            flags,
            dir: meta.is_dir().then(|| norm.to_string()),
            listed: None,
        };
        match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
            Ok(fd) => fd as i64,
            Err(e) => {
                self.inodes_mut().remove(&key);
                e
            }
        }
    }

    /// `getdents64`: `linux_dirent64` records (`d_ino`, `d_off`, `d_reclen`, `d_type`, name) for a `--root`
    /// directory, continuing from the descriptor's offset (an entry index).
    /// The bytes a read of `/dev/zero`, `/dev/urandom` or `/dev/random` gets; `None` for every other inode.
    fn stream_bytes(&mut self, ino: u64, count: usize) -> Option<Vec<u8>> {
        match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Zero) => return Some(vec![0; count]),
            Some(InodeKind::Urandom) => {}
            _ => return None,
        }
        Some(random_bytes(&self.shared_files.rng, count))
    }

    fn sys_getdents64(&mut self, fd: u64, dirp: u64, count: u64, mmu: &mut Memory) -> Outcome {
        let Ok(fd32) = u32::try_from(fd) else {
            return Outcome::Return(-EBADF);
        };
        let Some(file) = self.file_of(fd32) else {
            return Outcome::Return(-EBADF);
        };
        let FileKind::Inode(ino) = file.kind else {
            return Outcome::Return(-ENOTDIR);
        };
        let dentries = self.dentries();
        let inodes = self.inodes();
        let entries: std::borrow::Cow<[(String, u8, u64)]> = match inodes.get(&ino).map(|i| &i.kind) {
            Some(InodeKind::HostDir(e)) => e.into(),
            // `/tmp`, `/var/tmp`, or a scratch subdirectory: `.`, `..`, then direct children, sorted
            Some(InodeKind::Directory) => {
                let dir = file.dir.as_deref().unwrap_or("/tmp");
                let prefix = format!("{dir}/");
                let parent = match dir.rsplit_once('/') {
                    Some(("", _)) | None => "/",
                    Some((parent, _)) => parent,
                };
                // the number `fstatat` gives the same name
                let ino_of = |path: &str| self.stat_norm(path, AT_SYMLINK_NOFOLLOW).map_or(0, |m| m.ino);
                let mut listing = vec![
                    (".".to_string(), 4u8, ino_of(dir)),
                    ("..".to_string(), 4u8, ino_of(parent)),
                ];
                for (path, &child_ino) in dentries.iter() {
                    if let Some(name) = path.strip_prefix(&prefix)
                        && !name.contains('/')
                    {
                        let d_type = match inodes.get(&child_ino).map(|i| &i.kind) {
                            Some(InodeKind::Directory) => 4u8,
                            Some(InodeKind::Symlink(_)) => 10u8,
                            Some(InodeKind::SocketFile(_)) => 12u8,
                            _ => 8u8,
                        };
                        listing.push((name.to_string(), d_type, ino_of(path)));
                    }
                }
                listing.into()
            }
            _ => return Outcome::Return(-ENOTDIR),
        };
        // only a scratch directory changes while it is listed; its names follow `.` and `..` in order
        let scratch = matches!(entries, std::borrow::Cow::Owned(_));
        let mut buf = Vec::new();
        let mut next = match &file.listed {
            Some((at, last)) if *at == file.offset => 2 + entries[2..].partition_point(|e| e.0 <= *last),
            _ => file.offset as usize,
        };
        while let Some((name, d_type, entry_ino)) = entries.get(next) {
            let reclen = (19 + name.len() + 1).next_multiple_of(8);
            if buf.len() + reclen > count as usize {
                break;
            }
            let mut rec = vec![0u8; reclen];
            // never 0, which a C library takes for a deleted entry
            let d_ino = if *entry_ino == 0 { next as u64 + 1 } else { *entry_ino };
            rec[0..8].copy_from_slice(&d_ino.to_le_bytes());
            rec[8..16].copy_from_slice(&(next as i64 + 1).to_le_bytes());
            rec[16..18].copy_from_slice(&(reclen as u16).to_le_bytes());
            rec[18] = *d_type;
            rec[19..19 + name.len()].copy_from_slice(name.as_bytes());
            buf.extend_from_slice(&rec);
            next += 1;
        }
        if buf.is_empty() && next < entries.len() {
            return Outcome::Return(-EINVAL); // the next entry does not fit
        }
        if mmu.write_bytes(dirp, &buf).is_err() {
            return Outcome::Return(-EFAULT);
        }
        let listed = match entries.get(next.wrapping_sub(1)) {
            Some((name, ..)) if scratch && next > 2 => Some((next as u64, name.clone())),
            _ => None,
        };
        let mut descs = self.descs_mut();
        let desc = desc_mut(&self.files, &mut descs, fd32).unwrap();
        desc.offset = next as u64;
        desc.listed = listed;
        Outcome::Return(buf.len() as i64)
    }

    /// The normalized absolute guest path that `raw` names: as given when absolute, else relative to the working
    /// directory (`AT_FDCWD`) or to the directory open as `dirfd` (`EBADF` if closed, `ENOTDIR` if not a directory).
    fn resolve(&self, dirfd: i64, raw: &str) -> Result<String, i64> {
        if raw.starts_with('/') {
            return Ok(normalize_path(raw));
        }
        // `dfd` is a C `int`: only the low 32 bits of the register count.
        let dirfd = i64::from(dirfd as i32);
        let base = if dirfd == AT_FDCWD {
            self.cwd.clone()
        } else {
            self.dir_path(dirfd)?
        };
        Ok(normalize_path(&format!("{base}/{raw}")))
    }

    /// Walks a normalized guest path, expanding any scratch symlinks along the way (and redirecting to
    /// `--root` if a scratch symlink points outside the scratch tree). `follow_last` controls whether a
    /// final symlink component is followed. Returns `-ELOOP` after 40 symlink expansions or `-ENOTDIR`
    /// if an intermediate scratch component is neither a directory nor a symlink.
    fn resolve_scratch_links(&self, norm: &str, follow_last: bool) -> Result<String, i64> {
        if !is_scratch_tree(norm) {
            return Ok(norm.to_string());
        }
        let split_parts = |text: &str| {
            text.split('/')
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        let mut todo: VecDeque<String> = split_parts(norm).into();
        let mut done: Vec<String> = Vec::new();
        let mut links = 0u32;
        while let Some(comp) = todo.pop_front() {
            match comp.as_str() {
                "." => continue,
                ".." => {
                    done.pop();
                    continue;
                }
                _ => {}
            }
            done.push(comp);
            let cur = format!("/{}", done.join("/"));
            if is_scratch_tree(&cur)
                && cur != "/tmp"
                && cur != "/var/tmp"
                && let Some(&ino) = self.dentries().get(&cur)
                && let Some(inode) = self.inodes().get(&ino)
            {
                match &inode.kind {
                    InodeKind::Symlink(target) if follow_last || !todo.is_empty() => {
                        links += 1;
                        if links > 40 {
                            return Err(-ELOOP);
                        }
                        if target.starts_with('/') {
                            done.clear();
                        } else {
                            done.pop();
                        }
                        for c in split_parts(target).into_iter().rev() {
                            todo.push_front(c);
                        }
                    }
                    InodeKind::Directory | InodeKind::Symlink(_) => {}
                    _ if !todo.is_empty() => return Err(-ENOTDIR),
                    _ => {}
                }
            }
        }
        Ok(format!("/{}", done.join("/")))
    }

    /// The guest path of directory descriptor `fd`.
    fn dir_path(&self, fd: i64) -> Result<String, i64> {
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)).ok_or(-EBADF)?;
        file.dir.clone().ok_or(-ENOTDIR)
    }

    /// `getcwd(buf, size)`: the working directory and its NUL; the result is the length written, NUL included.
    fn sys_getcwd(&self, buf: u64, size: u64, mmu: &mut Memory) -> i64 {
        let mut bytes = self.cwd.clone().into_bytes();
        bytes.push(0);
        if size < bytes.len() as u64 {
            return -ERANGE;
        }
        if mmu.write_bytes(buf, &bytes).is_err() {
            return -EFAULT;
        }
        bytes.len() as i64
    }

    /// `chdir(path)`: `/tmp`, `/var/tmp` and directories under `--root`; a file is `ENOTDIR`.
    fn sys_chdir(&mut self, path_ptr: u64, mmu: &Memory) -> i64 {
        let path = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(AT_FDCWD, &path) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, true) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let is_dir = if self.is_allowed_path(&norm) {
            if norm == "/tmp" || norm == "/var/tmp" {
                true
            } else if self.is_fixed_node(&norm) {
                false
            } else if let Some(&ino) = self.dentries().get(&norm) {
                matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory))
            } else {
                return -ENOENT;
            }
        } else {
            match self.host_path(&norm) {
                Some(real) => real.is_dir(),
                None => return -ENOENT,
            }
        };
        if !is_dir {
            return -ENOTDIR;
        }
        self.cwd = norm;
        0
    }

    /// `faccessat`: existence (`F_OK`) and read permission (`R_OK`) on the scratch area and `--root`; `W_OK` under
    /// `--root` is EROFS. `X_OK` on a file needs the owner's execute bit, as `execve` does (`read_executable`).
    fn sys_faccessat(&self, dirfd: i64, path_ptr: u64, mode: u64, mmu: &mut Memory) -> i64 {
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, true) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if self.is_under_exe_link(&norm) {
            return -ENOTDIR;
        }
        if self.is_exe_link(&norm) {
            return match self.exe_image_len() {
                None => -ENOENT,
                Some(_) if mode & 2 != 0 => -EROFS,
                Some(_) => 0,
            };
        }
        if let Some(fd) = self.fd_link(&norm) {
            return if self.files.contains_key(&fd) { 0 } else { -ENOENT };
        }
        if self.is_allowed_path(&norm) {
            let known = (self.is_fixed_node(&norm) || norm == "/tmp" || norm == "/var/tmp")
                || self.dentries().contains_key(&norm);
            if !known {
                return -ENOENT;
            }
            let ino = self.dentries().get(&norm).copied();
            let not_executable = ino.is_some_and(|ino| {
                matches!(self.inodes().get(&ino), Some(Inode { kind: InodeKind::Regular(_), mode: bits, .. }) if bits & 0o100 == 0)
            });
            return if mode & 1 != 0 && not_executable { -EACCES } else { 0 };
        }
        let Some(real) = self.host_path(&norm) else {
            return -ENOENT;
        };
        if mode & 2 != 0 {
            return -EROFS;
        }
        // the guest owns every file it sees; a host without permission bits has no execute bit to show
        if mode & 1 != 0
            && !std::fs::metadata(&real).is_ok_and(|meta| meta.is_dir() || host_perm(&meta, 0o444) & 0o100 != 0)
        {
            return -EACCES;
        }
        0
    }

    /// Fixed virtual time for reproducible single-process experiments. Each successful
    /// clock read advances the shared clock by 1 ms; rejected reads do not advance it.
    /// A process whose `brk`, `mmap`, `mremap` and stack bookkeeping follow `layout` instead of
    /// [`Layout::emulated`] (native execution, where the whole guest sits in one host window).
    #[cfg(feature = "nce")]
    pub fn with_layout(brk_start: u64, layout: Layout) -> Self {
        Self {
            mmap_next: layout.mmap_base,
            layout,
            ..Self::new(brk_start)
        }
    }

    pub fn new_deterministic(brk_start: u64) -> Self {
        let process = Self {
            deterministic_ticks: Some(0),
            ..Self::new(brk_start)
        };
        process.shared_files.rng.set(RNG_SEED);
        process
    }

    /// `setsid()`: the caller becomes the leader of a new session and of a new process group, both named by its
    /// pid, which is the result. A process that already leads a group (`pgid == pid`) gets `EPERM`, as on Linux.
    fn sys_setsid(&mut self) -> i64 {
        if self.pgid == self.pid {
            return -EPERM;
        }
        self.pgid = self.pid;
        self.sid = self.pid;
        i64::from(self.pid)
    }

    /// `setpgid(pid, pgid)` for the caller (`pid` 0 or its own pid); `pgid` 0 means the caller's pid. A session
    /// leader gets `EPERM`, a negative `pgid` `EINVAL`. Joining a group is only modelled for the caller's own
    /// group and its own pid (a new group): another group needs the task table, and so does a child as the
    /// target (what a shell does after `fork`); those stop the run as unimplemented. A pid that is neither the
    /// caller nor its child is `ESRCH`.
    fn sys_setpgid(&mut self, pid: u64, pgid: u64) -> Outcome {
        let (pid, pgid) = (pid as i32, pgid as i32);
        if pgid < 0 {
            return Outcome::Return(-EINVAL);
        }
        if pid < 0 {
            return Outcome::Return(-ESRCH);
        }
        if pid != 0 && pid != self.pid as i32 {
            if self.children.iter().any(|c| c.pid as i32 == pid) {
                return Outcome::Unimplemented(format!(
                    "setpgid of a child process (pid {pid}): another process's group is not modelled"
                ));
            }
            return Outcome::Return(-ESRCH);
        }
        let target = if pgid == 0 { self.pid } else { pgid as u32 };
        if self.sid == self.pid {
            return Outcome::Return(-EPERM);
        }
        if target == self.pid || target == self.pgid {
            self.pgid = target;
            return Outcome::Return(0);
        }
        Outcome::Unimplemented(format!(
            "setpgid into process group {target}: joining another process's group is not modelled"
        ))
    }

    /// The process state of a child made by fork: its own descriptor table (with its own close-on-exec
    /// flags) over the same open file descriptions, working directory and signal handlers under a new
    /// `pid`, whose parent is this process. The child starts with no children of its own (the parent's
    /// list would otherwise make it wait for its siblings) and, as on Linux, no pending signals (the
    /// parent's queued `SIGCHLD` must not be delivered again in the child) and no interval timer (an
    /// `alarm`/`setitimer` the parent armed fires in the parent only; `execve` keeps it, see `exec_reset`).
    pub fn forked(&self, pid: u32) -> Self {
        let mut child = self.clone();
        child.ppid = self.pid;
        child.pid = pid;
        child.child_subreaper = false;
        child.children.clear();
        child.signals.clear();
        child.sigwaits.clear();
        child.write_done.clear();
        child.had_threads = false;
        child.stopped = false;
        child.job_event = None;
        child.current_tid = pid;
        child.thread_sigstate.clear();
        child.itimer = None;
        child.cpu_ns = 0;
        child.cpu_timers = [None, None];
        child.sched_policy &= !SCHED_RESET_ON_FORK;
        let inherited: Vec<u64> = child.files.values().map(|f| f.desc).collect();
        for desc in inherited {
            child.ref_desc(desc);
        }
        child.shm_inherit(self.pid);
        child
    }

    /// The process state after a successful `execve`: the address-space bookkeeping starts over at
    /// `brk_start`, descriptors with `O_CLOEXEC` close, caught signal handlers go back to default and
    /// pending signals are dropped. The pid, ppid, children, working directory, `--root`, signal mask,
    /// remaining files, the scratch file system and an armed interval timer (`alarm`/`setitimer`) stay,
    /// as on Linux.
    pub(super) fn exec_reset(&mut self, brk_start: u64, execfn: &str, image: &[u8], auxv: Vec<u8>) {
        let cloexec: Vec<u32> = self
            .files
            .iter()
            .filter(|(_, f)| f.cloexec)
            .map(|(&fd, _)| fd)
            .collect();
        for fd in cloexec {
            self.close_fd(fd);
        }
        self.brk_start = brk_start;
        self.brk_cur = brk_start;
        self.brk_mapped_end = brk_start;
        self.mmap_next = self.layout.mmap_base;
        self.mmap_total = 0;
        self.mappings.clear();
        self.count_mappings();
        self.shared_pages.clear();
        self.shm_detach_all();
        // as Linux's exec: caught handlers go back to default (ignored ones stay ignored), pending
        // signals are dropped and the alternate stack is disabled; the blocked mask is kept
        for action in &mut self.sigactions {
            let handler = u64::from_le_bytes(action[0..8].try_into().unwrap());
            if handler != 1 {
                *action = [0; 32];
            }
        }
        self.signals.clear();
        self.sigwaits.clear();
        self.write_done.clear();
        self.alt_stack = [0, 2, 0];
        self.current_tid = self.pid;
        self.thread_sigstate.clear();
        self.cur_sp = 0;
        self.wait_timed = false;
        self.wait_expired = false;
        self.auxv_data = auxv;
        self.set_exe(execfn);
        self.set_exe_image(image);
    }

    /// The canonical `--root` directory, if the guest has one.
    pub(super) fn host_root(&self) -> Option<&std::path::Path> {
        self.host_root.as_deref()
    }

    /// Records a new child so `wait4` can find it, with the clone exit signal queued on
    /// this process when it exits.
    pub fn add_child(&mut self, pid: u32, exit_signal: u64) {
        self.children.push(Child {
            pid,
            status: None,
            exit_signal,
            stop: None,
            continued: false,
        });
    }

    /// Records that the running child `pid` stopped or was continued, for `WUNTRACED` and `WCONTINUED`.
    pub(super) fn record_child_job(&mut self, pid: u32, event: JobEvent) {
        if let Some(child) = self.children.iter_mut().find(|c| c.pid == pid) {
            (child.stop, child.continued) = match event {
                JobEvent::Stopped(sig) => (Some(sig), false),
                JobEvent::Continued => (None, true),
            };
        }
    }

    /// The clone exit signal recorded for `pid`, if this process forked it.
    pub(super) fn child_exit_signal(&self, pid: u32) -> Option<u64> {
        self.children.iter().find(|c| c.pid == pid).map(|c| c.exit_signal)
    }

    /// Moves every child record (a running child or an unreaped exit) to `reaper` (init, or the
    /// nearest ancestor that is a child subreaper), as Linux's `reparent_leader` does when a
    /// process dies: the exit signal becomes `SIGCHLD` whatever the `clone` asked for, so an orphan
    /// cannot kill the reaper with it, and the reaper is sent one for a child that has already
    /// exited. Returns whether an exited child was among them, so a `wait4` blocked in the reaper
    /// can be woken.
    pub(super) fn reparent_children_to(&mut self, reaper: &mut Process) -> bool {
        let mut adopted_zombie = false;
        for mut child in self.children.drain(..) {
            child.exit_signal = super::signals::SIGCHLD;
            if let Some(raw) = child.status {
                adopted_zombie = true;
                let (code, status) = match raw & 0x7f {
                    0 => (CLD_EXITED, raw >> 8),
                    sig => (CLD_KILLED, sig),
                };
                // Linux's `reparent_leader` calls `do_notify_parent` too: the new parent (init
                // or the nearest subreaper) ignoring `SIGCHLD` (or with `SA_NOCLDWAIT`) reaps
                // the adopted zombie on the spot
                let (autoreap, send_signal) = reaper.child_autoreap(child.exit_signal);
                if send_signal {
                    reaper.queue_child_exit_signal(child.exit_signal, child.pid, status, code);
                }
                if autoreap {
                    continue;
                }
            }
            reaper.children.push(child);
        }
        adopted_zombie
    }

    /// `prctl(PR_SET_CHILD_SUBREAPER, flag)` and `prctl(PR_GET_CHILD_SUBREAPER, &int)`: a
    /// subreaper adopts the orphans of its descendants (see `TaskTable::remove_task`) instead of
    /// init. Any other `prctl` option is the thread table's.
    fn sys_prctl_subreaper(&mut self, option: u64, arg: u64, mmu: &mut Memory) -> i64 {
        match option {
            PR_SET_CHILD_SUBREAPER => {
                self.child_subreaper = arg != 0;
                0
            }
            PR_GET_CHILD_SUBREAPER => match mmu.write_u32(arg, u32::from(self.child_subreaper)) {
                Ok(()) => 0,
                Err(_) => -EFAULT,
            },
            _ => -EINVAL,
        }
    }

    /// Whether a child that exits with clone exit signal `exit_signal` is reaped by the kernel at once,
    /// and whether its exit signal is dropped. Linux's `do_notify_parent`: for `SIGCHLD`, a `SIG_IGN`
    /// disposition or `SA_NOCLDWAIT` auto-reaps the child (no zombie, `wait4` later reports `ECHILD`),
    /// and `SIG_IGN` also sends no signal; `SA_NOCLDWAIT` alone still sends it. Returns
    /// `(autoreap, send_signal)`.
    pub(super) fn child_autoreap(&self, exit_signal: u64) -> (bool, bool) {
        const SA_NOCLDWAIT: u64 = 2;
        if exit_signal != super::signals::SIGCHLD {
            return (false, true);
        }
        let action = &self.sigactions[exit_signal as usize];
        let handler = u64::from_le_bytes(action[0..8].try_into().unwrap());
        let flags = u64::from_le_bytes(action[8..16].try_into().unwrap());
        let ignored = handler == 1;
        (ignored || flags & SA_NOCLDWAIT != 0, !ignored)
    }

    /// Forgets the child `pid` without a status to report: an auto-reaped exit (see `child_autoreap`).
    pub(super) fn discard_child(&mut self, pid: u32) {
        self.children.retain(|c| c.pid != pid);
        self.note_pid_exit(pid, true);
    }

    /// Records `pid`'s exit for open pidfds (shared by every process that inherited the fd table):
    /// `reaped` is false when the task exited and left a zombie, true when it was reaped. Linux's
    /// pidfd stays ready for good after the exit (POLLIN, plus POLLHUP once reaped), so this state
    /// deliberately outlives the child's entry in its parent.
    pub(super) fn note_pid_exit(&self, pid: u32, reaped: bool) {
        self.shared_files.pid_exits.borrow_mut().insert(pid, reaped);
        self.shared_files.wakes.pid(pid);
    }

    /// A pidfd target's state: `None` while it runs, `Some(false)` once it exited (a zombie or an
    /// auto-reaped exit), `Some(true)` once it was reaped.
    fn pidfd_state(&self, pid: u32) -> Option<bool> {
        self.shared_files.pid_exits.borrow().get(&pid).copied()
    }

    /// The pidfd target behind `fd`, if `fd` is a pidfd.
    pub(super) fn pidfd_target(&self, fd: u64) -> Option<u32> {
        let fd = u32::try_from(fd).ok()?;
        match self.file_of(fd)?.kind {
            FileKind::PidFd(pid) => Some(pid),
            _ => None,
        }
    }

    /// A pidfd's `poll` bits: `POLLIN | POLLRDNORM` once its target exited and `POLLHUP` once it
    /// was reaped (matching Linux's `kernel/fork.c:pidfd_poll`); never `POLLOUT`. `None` for any
    /// other descriptor.
    fn pidfd_poll(&self, fd: u64) -> Option<i16> {
        let pid = self.pidfd_target(fd)?;
        Some(match self.pidfd_state(pid) {
            None => 0,
            Some(false) => 0x001 | 0x040,
            Some(true) => 0x001 | 0x040 | 0x010,
        })
    }

    /// The child `pid` exited with `status`, the raw Linux wait status a normal exit's `code << 8`
    /// or a signal death's signal number: a later `wait4` reaps it unchanged.
    pub fn record_child_exit(&mut self, pid: u32, status: i32) {
        if let Some(child) = self.children.iter_mut().find(|c| c.pid == pid) {
            child.status = Some(status);
        }
    }
    /// Whether an exited, not yet reaped child `pid` (a zombie) is recorded here: its pid still
    /// exists for `kill`, which says 0 and drops the signal, as on Linux.
    pub fn is_zombie_child(&self, pid: u32) -> bool {
        self.children.iter().any(|c| c.pid == pid && c.status.is_some())
    }

    /// The `clone` arguments for a fork-style child, or the errno the call returns.
    fn fork_spec(&self, a: [u64; 6]) -> Result<ForkSpec, i64> {
        let flags = a[0];
        // CLONE_THREAD clones go to the thread layer before dispatch; a thread's clone needs
        // CLONE_SIGHAND, and CLONE_SIGHAND without CLONE_VM is invalid (kernel copy_process checks).
        if flags & CLONE_THREAD != 0 || (flags & (CLONE_SIGHAND | CLONE_VM)) == CLONE_SIGHAND {
            return Err(-EINVAL);
        }
        if flags & !CLONE_FORK_KNOWN != 0 {
            return Err(-EINVAL);
        }
        Ok(ForkSpec {
            flags,
            stack: a[1],
            ptid: a[2],
            tls: a[3],
            ctid: a[4],
        })
    }

    /// `execve`/`execveat` of a plain path: reads the program's arguments and image (the interpreter's, for a
    /// `#!` script) and hands them to the runner, which does the loading. `execveat` accepts `AT_EMPTY_PATH`
    /// (an empty path runs the file `dirfd` refers to, as `fexecve` does); `AT_SYMLINK_NOFOLLOW` is not
    /// supported (`EOPNOTSUPP`) and any other flag bit is `EINVAL`.
    fn sys_exec(
        &mut self,
        path_ptr: u64,
        argv_ptr: u64,
        envp_ptr: u64,
        dirfd: i64,
        flags: u64,
        mmu: &Memory,
    ) -> Outcome {
        if flags & !(AT_EMPTY_PATH | AT_SYMLINK_NOFOLLOW as u64) != 0 {
            return Outcome::Return(-EINVAL);
        }
        if flags & AT_SYMLINK_NOFOLLOW as u64 != 0 {
            return Outcome::Return(-EOPNOTSUPP);
        }
        let path = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() && flags & AT_EMPTY_PATH == 0 => return Outcome::Return(-ENOENT),
            Ok(p) => p,
            Err(e) => return Outcome::Return(e),
        };
        // `fexecve`: an empty path with AT_EMPTY_PATH runs the file `dirfd` refers to. Linux names it
        // `/dev/fd/N`; a script reached that way cannot be re-opened by its interpreter once the
        // descriptor closes on exec, so it is ENOENT.
        let (norm, path, image) = if path.is_empty() {
            let (norm, image, cloexec) = match self.exec_image_of_fd(dirfd) {
                Ok(v) => v,
                Err(e) => return Outcome::Return(e),
            };
            if cloexec && image.starts_with(b"#!") {
                return Outcome::Return(-ENOENT);
            }
            (norm, format!("/dev/fd/{dirfd}"), Some(image))
        } else {
            let norm = match self
                .resolve(dirfd, &path)
                .and_then(|n| self.resolve_scratch_links(&n, true))
            {
                Ok(n) => n,
                Err(e) => return Outcome::Return(e),
            };
            (norm, path, None)
        };
        let argv = match read_string_vec(argv_ptr, mmu) {
            Ok(v) => v,
            Err(e) => return Outcome::Return(e),
        };
        let envp = match read_string_vec(envp_ptr, mmu) {
            Ok(v) => v,
            Err(e) => return Outcome::Return(e),
        };
        let image = match image {
            Some(image) => image,
            None => match self.read_executable(&norm) {
                Ok(image) => image,
                Err(e) => return Outcome::Return(e),
            },
        };
        match self.follow_shebangs(norm, &path, argv, image) {
            Ok((norm, argv, image)) => Outcome::Exec(ExecSpec {
                path: norm,
                argv,
                envp,
                image,
            }),
            Err(e) => Outcome::Return(e),
        }
    }

    /// The file descriptor `fd` as an exec target: its guest path (the scratch dentry that names the
    /// inode, else `/dev/fd/N`), its bytes, and whether it closes on exec. Only a regular file with
    /// execute permission or the running program's own image can be run; anything else (a pipe, a
    /// directory, `AT_FDCWD`, a file without the caller's execute bit) is `EACCES`, as `do_open_execat`
    /// checks `MAY_EXEC` for `AT_EMPTY_PATH` too.
    fn exec_image_of_fd(&self, fd: i64) -> Result<(String, Vec<u8>, bool), i64> {
        if fd == AT_FDCWD {
            return Err(-EACCES);
        }
        let fd = u32::try_from(fd).map_err(|_| -EBADF)?;
        let cloexec = self.files.get(&fd).map(|f| f.cloexec).ok_or(-EBADF)?;
        let file = self.file_of(fd).ok_or(-EBADF)?;
        let fallback = format!("/dev/fd/{fd}");
        match file.kind {
            FileKind::Exe => {
                let image = self.exe_image.as_ref().ok_or(-ENOENT)?;
                Ok((fallback, image.to_vec(), cloexec))
            }
            FileKind::Inode(ino) => {
                let inodes = self.inodes();
                match inodes.get(&ino) {
                    Some(Inode {
                        kind: InodeKind::Regular(data) | InodeKind::HostFile(data),
                        mode,
                        ..
                    }) if mode & 0o100 != 0 => {
                        let name = self
                            .dentries()
                            .iter()
                            .find(|(_, i)| **i == ino)
                            .map_or(fallback, |(n, _)| n.clone());
                        Ok((name, data.clone(), cloexec))
                    }
                    _ => Err(-EACCES),
                }
            }
            _ => Err(-EACCES),
        }
    }

    /// Linux's `binfmt_script`: a file that starts with `#!` is not run itself, its interpreter is, with
    /// `argv` rebuilt as `[interpreter, optional-argument, script path as given, argv[1..]]`. An interpreter
    /// that is itself a script is followed in turn; the sixth nested script is `ELOOP`. A missing interpreter
    /// is `ENOENT`, a first line that is empty or has no newline within 256 bytes is `ENOEXEC`.
    fn follow_shebangs(
        &self,
        mut norm: String,
        given: &str,
        mut argv: Vec<String>,
        mut image: Vec<u8>,
    ) -> Result<(String, Vec<String>, Vec<u8>), i64> {
        let mut script = given.to_string();
        for _ in 0..=MAX_SCRIPT_DEPTH {
            if !image.starts_with(b"#!") {
                return Ok((norm, argv, image));
            }
            let (interp, arg) = parse_shebang(&image)?;
            let mut rebuilt = vec![interp.clone()];
            rebuilt.extend(arg);
            rebuilt.push(script);
            rebuilt.extend(argv.into_iter().skip(1));
            argv = rebuilt;
            norm = self
                .resolve(AT_FDCWD, &interp)
                .and_then(|n| self.resolve_scratch_links(&n, true))?;
            image = self.read_executable(&norm)?;
            script = interp;
        }
        Err(-ELOOP)
    }

    /// The bytes of the file `norm` names, as `exec` would read them: a scratch inode from memory, anything
    /// else from under `--root`. A directory is `EACCES`, as on Linux, and so is a regular file without the
    /// caller's execute permission: Linux's `do_open_execat` checks `MAY_EXEC` before it reads the image. The
    /// guest is the owner of every file it sees (`stat` reports uid 1000, the caller's), so the owner's
    /// execute bit decides, as in `inode_permission`.
    fn read_executable(&self, norm: &str) -> Result<Vec<u8>, i64> {
        if self.is_allowed_path(norm) {
            if norm == "/tmp" || norm == "/var/tmp" {
                return Err(-EACCES);
            }
            let Some(&ino) = self.dentries().get(norm) else {
                return Err(-ENOENT);
            };
            let inodes = self.inodes();
            return match inodes.get(&ino) {
                Some(Inode {
                    kind: InodeKind::Regular(data),
                    mode,
                    ..
                }) if mode & 0o100 != 0 => Ok(data.clone()),
                _ => Err(-EACCES),
            };
        }
        let real = self.host_lookup(norm, true)?;
        let Ok(meta) = std::fs::metadata(&real) else {
            return Err(-ENOENT);
        };
        if !meta.is_file() {
            return Err(-EACCES);
        }
        // A host without POSIX permission bits (Windows) has no execute permission to check;
        // `host_perm`'s fallback has no execute bit, so only Unix can enforce it.
        #[cfg(unix)]
        {
            if host_perm(&meta, 0o444) & 0o100 == 0 {
                return Err(-EACCES);
            }
        }
        if meta.len() > MAX_HOST_FILE {
            return Err(-EFBIG);
        }
        std::fs::read(&real).map_err(|_| -EACCES)
    }

    /// The first child, oldest first, that `matches` and has something `options` asks for, with the raw wait
    /// status: an exit (`WEXITED`), a stop not yet reported (`WUNTRACED`) or a continue (`WCONTINUED`). An
    /// exit removes the child and a stop or continue is reported once, unless `keep`.
    fn take_child_report(&mut self, matches: impl Fn(&Child) -> bool, options: u32, keep: bool) -> Option<(u32, i32)> {
        for index in 0..self.children.len() {
            let child = &mut self.children[index];
            if !matches(child) {
                continue;
            }
            let pid = child.pid;
            if let Some(status) = child.status {
                if options & WEXITED == 0 {
                    continue;
                }
                if !keep {
                    self.children.remove(index);
                    self.note_pid_exit(pid, true);
                }
                return Some((pid, status));
            }
            if options & WUNTRACED != 0
                && let Some(sig) = child.stop
            {
                if !keep {
                    child.stop = None;
                }
                return Some((pid, (sig as i32) << 8 | 0x7f));
            }
            if options & WCONTINUED != 0 && child.continued {
                if !keep {
                    child.continued = false;
                }
                return Some((pid, CONTINUED_STATUS));
            }
        }
        None
    }

    /// `wait4(pid, status, options, rusage)`: reaps one exited child, `WaitForChild` when a child still runs
    /// and the caller did not ask `WNOHANG`, or `ECHILD` when there is nothing to wait for. Without a real
    /// process group, `pid <= 0` means any child; exits are always reported, stops and continues with
    /// `WUNTRACED` and `WCONTINUED`. The child set is Linux's `eligible_child`: a child cloned with an exit signal
    /// other than `SIGCHLD` (0 included) is a "clone child", reported only with `__WCLONE` and skipped
    /// otherwise; `__WALL` reports both kinds (see `clone_child_matches`). The status is Linux's 16-bit wait
    /// status: a normal exit's `code << 8`, a signal death's signal number (`WIFSIGNALED`/`WTERMSIG`),
    /// `sig << 8 | 0x7f` for a stop or `0xffff` for a continue; `rusage` is zeroed.
    fn sys_wait4(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let pid = a[0] as i64;
        let options = a[2] as u32;
        if options & !(WNOHANG | WUNTRACED | WCONTINUED | WCLONE | WALL) != 0 {
            return Outcome::Return(-EINVAL);
        }
        let matches =
            |c: &Child| ((pid > 0 && u64::from(c.pid) == a[0]) || pid <= 0) && clone_child_matches(c, options);
        if !self.children.iter().any(matches) {
            return Outcome::Return(-ECHILD);
        }
        let Some((child_pid, child_status)) = self.take_child_report(matches, options | WEXITED, false) else {
            return if options & WNOHANG != 0 {
                Outcome::Return(0)
            } else {
                Outcome::WaitForChild
            };
        };
        // the raw wait status
        let status = child_status as u32;
        if a[1] != 0 && mmu.write_u32(a[1], status).is_err() {
            // Linux reaps the child before copying the status out, so the error does not undo the reap
            return Outcome::Return(-EFAULT);
        }
        if a[3] != 0 && mmu.write_bytes(a[3], &[0u8; RUSAGE_SIZE]).is_err() {
            return Outcome::Return(-EFAULT);
        }
        Outcome::Return(i64::from(child_pid))
    }

    /// `waitid(idtype, id, infop, options[, rusage])`: reports one waitable child in Linux's 128-byte
    /// `siginfo_t`, reaping an exit unless `WNOWAIT`. `WEXITED`, `WSTOPPED` and `WCONTINUED` say which events
    /// are asked for; a wait that would block with only exited children left and no `WEXITED` is `ECHILD`. With
    /// `WNOHANG` and
    /// nothing waitable, `infop` is zeroed (POSIX requires `si_signo`/`si_pid` to read 0) and 0 returned;
    /// for `P_PIDFD` with a `PIDFD_NONBLOCK` descriptor and a running child, `infop` is likewise zeroed
    /// and `EAGAIN` returned (matching Linux 6.18.65). A null `infop` is accepted, as Linux accepts it
    /// (its man page lists it as a bug); a non-null one that cannot take the 128 bytes is `EFAULT`.
    /// A `P_PID` id of 0 or less, or a negative `P_PGID`/`P_PIDFD` id, is `EINVAL` before any child lookup,
    /// as Linux's `kernel_waitid_prepare` checks (`P_PGID` 0 means the caller's group). `P_ALL` only
    /// ignores the id: the `__WCLONE`/`__WALL` child filter still applies, as `kernel/exit.c`'s
    /// `eligible_child` runs for every child whatever the id type (its man page: these options work
    /// with `waitid` since Linux 4.7). The `siginfo`'s `si_code`/`si_status` decode the child's raw wait
    /// status as Linux does: `CLD_EXITED` with `status >> 8`, `CLD_KILLED`/`CLD_DUMPED` with the signal,
    /// `CLD_STOPPED` with the stop signal or `CLD_CONTINUED` with `SIGCONT`.
    fn sys_waitid(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        const P_ALL: u32 = 0;
        const P_PID: u32 = 1;
        const P_PGID: u32 = 2;
        const P_PIDFD: u32 = 3;
        let idtype = a[0] as u32;
        // `id` is a pid_t (int), so only the low 32 bits count, sign-extended
        let id = a[1] as u32 as i32 as i64;
        let (infop, options) = (a[2], a[3] as u32);
        if options & !(WNOHANG | WNOWAIT | WEXITED | WSTOPPED | WCONTINUED | WCLONE | WALL) != 0
            || options & (WEXITED | WSTOPPED | WCONTINUED) == 0
            || idtype > P_PIDFD
        {
            return Outcome::Return(-EINVAL);
        }
        // as Linux's kernel_waitid_prepare: P_PID needs a positive id and P_PGID/P_PIDFD a non-negative
        // one (P_PGID 0 is the caller's own group), so a bad id is EINVAL, not ECHILD
        if (idtype == P_PID && id <= 0) || ((idtype == P_PGID || idtype == P_PIDFD) && id < 0) {
            return Outcome::Return(-EINVAL);
        }
        let (target_pid, pidfd_nonblock) = if idtype == P_PIDFD {
            let Some(file) = self.file_of(id as u32) else {
                return Outcome::Return(-EBADF);
            };
            let FileKind::PidFd(pid) = file.kind else {
                return Outcome::Return(-EBADF);
            };
            (Some(pid), file.flags & PIDFD_NONBLOCK != 0)
        } else {
            (None, false)
        };
        let mypid = i64::from(self.pid);
        // There are no real process groups: `getpgid` reports the caller's pid and a forked child
        // inherits that group, so P_PGID matches every child for id 0 (the caller's group) or the
        // caller's pid, and none otherwise. P_ALL ignores id but still applies the clone filter.
        let matches = |c: &Child| {
            let id_matches = match idtype {
                P_ALL => true,
                P_PID => i64::from(c.pid) == id,
                P_PGID => id == 0 || id == mypid,
                P_PIDFD => target_pid == Some(c.pid),
                _ => false,
            };
            id_matches && clone_child_matches(c, options)
        };
        // as on Linux, an exited child is nothing to wait for without `WEXITED`; with `WNOHANG` the answer stays 0
        if !(self.children.iter()).any(|c| matches(c) && (c.status.is_none() || options & (WEXITED | WNOHANG) != 0)) {
            return Outcome::Return(-ECHILD);
        }
        let Some((child_pid, child_status)) = self.take_child_report(matches, options, options & WNOWAIT != 0) else {
            if options & WNOHANG == 0 {
                if pidfd_nonblock {
                    if infop != 0 && mmu.write_bytes(infop, &[0u8; SIGINFO_SIZE]).is_err() {
                        return Outcome::Return(-EFAULT);
                    }
                    return Outcome::Return(-EAGAIN);
                }
                return Outcome::WaitForChild;
            }
            if infop != 0 && mmu.write_bytes(infop, &[0u8; SIGINFO_SIZE]).is_err() {
                return Outcome::Return(-EFAULT);
            }
            return Outcome::Return(0);
        };
        if infop != 0 && mmu.write_bytes(infop, &child_siginfo(child_pid, child_status)).is_err() {
            // as wait4: Linux reaps the child before the copyout, so the error does not undo it
            return Outcome::Return(-EFAULT);
        }
        if a[4] != 0 && mmu.write_bytes(a[4], &[0u8; RUSAGE_SIZE]).is_err() {
            return Outcome::Return(-EFAULT);
        }
        Outcome::Return(0)
    }

    /// The default answer to an unknown syscall: one stderr line per number, so a guest loop cannot flood it.
    pub(super) fn refuse_unknown(&mut self, nr: u64, out: &mut dyn Output) -> i64 {
        // Past the cap, no more lines and no more memory.
        if self.noted_unknown.len() < MAX_NOTED_UNKNOWN && self.noted_unknown.insert(nr) {
            let name = syscall_name(nr).map(|n| format!(" ({n})")).unwrap_or_default();
            let msg = format!("[run-elf] unimplemented Linux syscall {nr}{name}: returning -ENOSYS\n");
            out.write(2, msg.as_bytes());
        }
        -ENOSYS
    }

    pub fn dispatch(&mut self, nr: u64, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> Outcome {
        // Stores reach the file before the system call looks at it (or unmaps, or exits) ...
        if let Err(why) = self.sync_shared(mmu) {
            return Outcome::Unimplemented(why);
        }
        let mut outcome = self.dispatch_synced(nr, a, mmu, out);
        // write, writev, sendto, sendmsg and pwritev2
        if matches!(nr, SYS_WRITE | SYS_WRITEV | 206 | 211 | SYS_PWRITEV2) {
            outcome = self.end_blocked_write(outcome);
        }
        // ... and what the call wrote reaches the mapping before the guest runs again.
        match (self.sync_shared(mmu), outcome) {
            (Err(why), Outcome::Return(_)) => Outcome::Unimplemented(why),
            (_, outcome) => outcome,
        }
    }

    fn dispatch_synced(&mut self, nr: u64, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> Outcome {
        // Unit tests only: a syscall number that panics, to prove a host panic becomes a structured stop.
        #[cfg(test)]
        if nr == TEST_PANIC_SYSCALL {
            panic!("test-only panic syscall");
        }
        if matches!(nr, SYS_PSELECT6 | SYS_PPOLL | SYS_EPOLL_PWAIT)
            && let Some(why) = self.epoll_signalfd_unmodelled(nr, a, mmu)
        {
            return Outcome::Unimplemented(why.into());
        }
        let r = match nr {
            SYS_WRITE => {
                let written = self.sys_write(a, mmu, out);
                return self.socket_sigpipe_after(a[0], written, false);
            }
            SYS_WRITEV => {
                let written = self.sys_writev(a, mmu, out);
                return self.socket_sigpipe_after(a[0], written, false);
            }
            SYS_EXIT | SYS_EXIT_GROUP => return Outcome::Exit(a[0] as i32),
            SYS_BRK => self.sys_brk(a[0], mmu),
            SYS_MMAP => match self.sys_mmap(a, mmu) {
                Ok(v) => v,
                Err(why) => return Outcome::Unimplemented(why),
            },
            SYS_MPROTECT => {
                if a[2] & PROT_WRITE != 0
                    && let Err(why) = self.allow_shared_stores(a[0], a[1])
                {
                    return Outcome::Unimplemented(why);
                }
                self.sys_mprotect(a, mmu)
            }
            SYS_MUNMAP => self.sys_munmap(a[0], a[1], mmu),
            SYS_MREMAP
                if self
                    .shared_pages
                    .range(a[0]..a[0].saturating_add(a[1].max(1)))
                    .next()
                    .is_some() =>
            {
                return Outcome::Unimplemented("mremap of a MAP_SHARED mapping of a writable file".into());
            }
            // what a grown mapping adds would have to be shared with the other processes too
            SYS_MREMAP if a[2].div_ceil(PAGE) > a[1].div_ceil(PAGE) && mmu.has_shared_in(a[0], a[1]) => {
                return Outcome::Unimplemented("mremap that grows a MAP_SHARED mapping".into());
            }
            SYS_MREMAP if self.has_shm_in(a[0], a[1]) => {
                return Outcome::Unimplemented("mremap of an attached System V segment".into());
            }
            SYS_MREMAP => self.sys_mremap(a, mmu),
            // not under `--cpu=native`, where a detached segment's stores would be lost
            SYS_SHMGET if !mmu.has_arena() => self.sys_shmget(a[0], a[1], a[2]),
            SYS_SHMCTL if !mmu.has_arena() => match self.sys_shmctl(a[0], a[1], a[2], mmu) {
                Ok(v) => v,
                Err(why) => return Outcome::Unimplemented(why),
            },
            SYS_SHMAT if !mmu.has_arena() => match self.sys_shmat(a[0], a[1], a[2], mmu) {
                Ok(v) => v,
                Err(why) => return Outcome::Unimplemented(why),
            },
            SYS_SHMDT if !mmu.has_arena() => self.sys_shmdt(a[0], mmu),
            SYS_MSYNC => self.sys_msync(a[0], a[1], a[2], mmu),
            SYS_IOCTL => self.sys_ioctl(a[0], a[1], a[2], mmu),
            SYS_SET_TID_ADDRESS => i64::from(self.pid),
            // set_robust_list(head, len): Linux accepts any head and checks only that len is the size of
            // `struct robust_list_head` (24 on AArch64). `Threads` has already kept the head, which it walks
            // when the thread or its process ends.
            99 => {
                if a[1] == 24 {
                    0
                } else {
                    -EINVAL
                }
            }
            // rseq: answered ENOSYS, as by a kernel built without CONFIG_RSEQ. glibc and musl then run without
            // restartable sequences; no registration is kept and no cpu_id is ever written.
            293 => -ENOSYS,
            // landlock_create_ruleset / landlock_add_rule / landlock_restrict_self: answered ENOSYS,
            // as by a kernel built without CONFIG_SECURITY_LANDLOCK. Programs such as xz then run
            // without Landlock sandboxing.
            444..=446 => -ENOSYS,
            // NUMA memory policy calls (mbind, get_mempolicy, set_mempolicy, set_mempolicy_home_node):
            // answered ENOSYS, as by a kernel built without CONFIG_NUMA. OpenBLAS and libnuma then run
            // with default memory placement.
            235..=237 | 450 => -ENOSYS,
            SYS_RT_SIGACTION => {
                if a[0] == 0 || a[0] > 64 || matches!(a[0], 9 | 19) || a[3] != 8 {
                    -EINVAL
                } else {
                    let mut action = [0; 32];
                    // Read the new action before writing the old one back, as the kernel does.
                    if (a[1] != 0 && mmu.read_bytes(a[1], &mut action).is_err())
                        || (a[2] != 0 && mmu.write_bytes(a[2], &self.sigactions[a[0] as usize]).is_err())
                    {
                        -EFAULT
                    } else {
                        if a[1] != 0 {
                            self.sigactions[a[0] as usize] = action;
                            self.discard_pending_if_ignored(a[0]);
                        }
                        0
                    }
                }
            }
            SYS_RT_SIGPROCMASK => {
                let old = self.signal_mask;
                if a[3] != 8 || (a[1] != 0 && a[0] > 2) {
                    -EINVAL
                } else if a[2] != 0 && mmu.write_u64(a[2], old).is_err() {
                    -EFAULT
                } else if a[1] == 0 {
                    0
                } else if let Ok(mask) = mmu.read_u64(a[1]) {
                    self.signal_mask = match a[0] {
                        0 => old | mask,
                        1 => old & !mask,
                        _ => mask,
                    } & !(1 << 8 | 1 << 18);
                    if let Some(outcome) = self.deliver_pending() {
                        return outcome;
                    }
                    0
                } else {
                    -EFAULT
                }
            }
            SYS_RT_SIGPENDING => {
                if a[1] > 8 {
                    -EINVAL
                } else {
                    let pending = self.pending_set() & self.signal_mask;
                    if mmu.write_bytes(a[0], &pending.to_le_bytes()[..a[1] as usize]).is_err() {
                        -EFAULT
                    } else {
                        0
                    }
                }
            }
            129 => return self.sys_kill(a),
            130 => return self.sys_tkill(a),
            131 => return self.sys_tgkill(a),
            SYS_RT_SIGTIMEDWAIT => return self.sys_rt_sigtimedwait(a, mmu),
            138 => return self.sys_rt_sigqueueinfo(a, mmu),
            132 => self.sys_sigaltstack(a, mmu),
            SYS_CLOSE => self.close_fd(a[0] as u32),
            SYS_FCNTL => self.sys_fcntl(a[0], a[1], a[2], mmu),
            SYS_FLOCK => self.sys_flock(a[0], a[1]),
            SYS_DUP => match u32::try_from(a[0]).ok().and_then(|fd| self.files.get(&fd)).copied() {
                Some(slot) => self.install_fd(slot.desc, false, 0).map_or_else(|e| e, i64::from),
                None => -EBADF,
            },
            SYS_DUP3 => self.sys_dup3(a[0], a[1], a[2]),
            // the extended-attribute calls: setxattr, getxattr, listxattr, removexattr (path, l-, f- forms)
            5 | 6 | 8 | 9 | 11 | 12 | 14 | 15 => match read_path(a[0], mmu) {
                Ok(path) => self.path_fs(&path).map_or(-ENOENT, |fs| xattr_result(nr, fs)),
                Err(e) => e,
            },
            7 | 10 | 13 | 16 => self.fd_fs(a[0]).map_or(-EBADF, |fs| xattr_result(nr, fs)),
            SYS_MKDIRAT => self.sys_mkdirat(a[0] as i64, a[1], a[2] as u32, mmu),
            SYS_UNLINKAT => self.sys_unlinkat(a[0] as i64, a[1], a[2] as i32, mmu),
            SYS_SYMLINKAT => self.sys_symlinkat(a[0], a[1] as i64, a[2], mmu),
            SYS_LINKAT => self.sys_linkat(a[0] as i64, a[1], a[2] as i64, a[3], a[4] as i32, mmu),
            SYS_RENAMEAT => self.sys_renameat2(a[0] as i64, a[1], a[2] as i64, a[3], 0, mmu),
            SYS_RENAMEAT2 => self.sys_renameat2(a[0] as i64, a[1], a[2] as i64, a[3], a[4] as u32, mmu),
            SYS_FTRUNCATE => self.sys_ftruncate(a[0], a[1]),
            SYS_TRUNCATE => self.sys_truncate(a, mmu),
            SYS_FALLOCATE => self.sys_fallocate(a[0], a[1], a[2] as i64, a[3] as i64),
            SYS_CLOSE_RANGE => self.sys_close_range(a[0] as u32, a[1] as u32, a[2] as u32),
            // sync/syncfs: like fsync below, nothing to flush in an in-memory file system.
            SYS_SYNC => 0,
            SYS_SYNCFS => {
                if self.is_fd_open(a[0]) {
                    0
                } else {
                    -EBADF
                }
            }
            SYS_OPENAT => self.sys_openat(a, mmu),
            SYS_PIPE2 => self.sys_pipe2(a[0], a[1], mmu),
            SYS_EVENTFD2 => self.sys_eventfd2(a[0] as u32, a[1] as u32),
            SYS_SIGNALFD4 => return self.sys_signalfd4(a, mmu),
            SYS_TIMERFD_CREATE => self.sys_timerfd_create(a[0], a[1]),
            SYS_TIMERFD_SETTIME => self.sys_timerfd_settime(a[0], a[1], a[2], a[3], mmu),
            SYS_TIMERFD_GETTIME => self.sys_timerfd_gettime(a[0], a[1], mmu),
            // a signalfd read may wait, and a blocked one runs again whatever its descriptor names by now
            SYS_READ | SYS_READV | SYS_PREADV2 if self.reads_signalfd(a[0]) => {
                return self.sys_signalfd_read(nr, a, mmu);
            }
            SYS_PREADV => self.sys_preadv(a[0], a[1], a[2], a[3], mmu),
            SYS_PWRITEV => self.sys_pwritev(a[0], a[1], a[2], a[3], mmu, out),
            SYS_PREADV2 => {
                // offset -1 is a `readv`, which may have to wait for a timer; RWF_NOWAIT never does
                if a[3] == u64::MAX
                    && a[5] as u32 & RWF_NOWAIT == 0
                    && let Some(stop) = self.timerfd_wait(a[0], iov_total(a[1], a[2], mmu))
                {
                    return stop;
                }
                self.sys_preadv2(false, a, mmu, out)
            }
            SYS_PWRITEV2 => {
                let written = self.sys_preadv2(true, a, mmu, out);
                return self.socket_sigpipe_after(a[0], written, false);
            }
            SYS_LSEEK => self.sys_lseek(a[0], a[1] as i64, a[2]),
            SYS_READ => {
                if let Some(stop) = self.timerfd_wait(a[0], a[2]) {
                    return stop;
                }
                self.sys_read(a[0], a[1], a[2], mmu)
            }
            SYS_READV => {
                if let Some(stop) = self.timerfd_wait(a[0], iov_total(a[1], a[2], mmu)) {
                    return stop;
                }
                self.sys_readv(a[0], a[1], a[2], mmu)
            }
            SYS_PREAD64 => self.sys_pread64(a[0], a[1], a[2], a[3], mmu),
            SYS_PWRITE64 => self.sys_pwrite64(a[0], a[1], a[2], a[3], mmu),
            SYS_COPY_FILE_RANGE => self.sys_copy_file_range(a, mmu),
            SYS_MEMFD_CREATE => self.sys_memfd_create(a[0], a[1] as u32, mmu),
            SYS_PSELECT6 => {
                let outcome = self.sys_pselect6(a, mmu);
                return self.end_ready_wait(outcome);
            }
            SYS_RT_SIGSUSPEND => {
                let outcome = self.sys_rt_sigsuspend(a[0], a[1], mmu);
                return self.end_ready_wait(outcome);
            }
            SYS_PPOLL if a[1] == 0 && a[2] == 0 && self.itimer_interrupts_within(u128::MAX).is_some() => {
                return self.pause_for_alarm();
            }
            SYS_PPOLL => {
                let outcome = self.sys_ppoll(a, mmu);
                return self.end_ready_wait(outcome);
            }
            SYS_READLINKAT => self.sys_readlinkat(a[0] as i64, a[1], a[2], a[3], mmu),
            SYS_NEWFSTATAT => self.sys_newfstatat(a[0] as i64, a[1], a[2], a[3] as i32, mmu),
            SYS_FSTAT => self.sys_fstat(a[0], a[1], mmu),
            SYS_FCHMOD => self.sys_fchmod(a[0], a[1] as u32),
            SYS_FCHOWN => self.sys_fchown(a[0], a[1] as u32, a[2] as u32),
            SYS_FCHOWNAT => self.sys_fchownat(a[0] as i64, a[1], a[2] as u32, a[3] as u32, a[4] as i32, mmu),
            SYS_FCHMODAT => self.sys_fchmodat(a[0] as i64, a[1], a[2] as u32, 0, mmu),
            SYS_FCHMODAT2 => self.sys_fchmodat(a[0] as i64, a[1], a[2] as u32, a[3] as i32, mmu),
            SYS_UTIMENSAT => self.sys_utimensat(a[0] as i64, a[1], a[2], a[3] as i32, mmu),
            SYS_STATX => self.sys_statx(a[0] as i64, a[1], a[2] as i32, a[3] as u32, a[4], mmu),
            // fsync/fdatasync: the scratch file system is already in memory, so there is nothing to flush.
            // An open descriptor (stdio or a scratch inode) returns 0; a closed or unknown one is EBADF.
            // A read-only descriptor is allowed, as on Linux; do not return EROFS.
            SYS_FSYNC | SYS_FDATASYNC => {
                if self.is_signalfd(a[0]) {
                    -EINVAL
                } else if self.is_fd_open(a[0]) {
                    0
                } else {
                    -EBADF
                }
            }
            SYS_STATFS => match read_path(a[0], mmu) {
                Ok(path) => match self.path_fs(&path) {
                    Some(fs) => self.write_statfs(fs, a[1], mmu),
                    None => -ENOENT,
                },
                Err(e) => e,
            },
            SYS_FSTATFS => match self.fd_fs(a[0]) {
                Some(fs) => self.write_statfs(fs, a[1], mmu),
                None => -EBADF,
            },
            SYS_GETDENTS64 => return self.sys_getdents64(a[0], a[1], a[2], mmu),
            SYS_FACCESSAT | 439 => self.sys_faccessat(a[0] as i64, a[1], a[2], mmu),
            SYS_GETCWD => self.sys_getcwd(a[0], a[1], mmu),
            SYS_CHDIR => self.sys_chdir(a[0], mmu),
            SYS_FCHDIR => match self.dir_path(a[0] as i64) {
                Ok(dir) => {
                    self.cwd = dir;
                    0
                }
                Err(e) => e,
            },
            SYS_SCHED_YIELD => 0,
            SYS_GETRUSAGE => sys_getrusage(a[0] as i32, a[1], mmu),
            SYS_GETTIMEOFDAY => self.sys_gettimeofday(a[0], a[1], mmu),
            SYS_NANOSLEEP => return self.sys_nanosleep(None, 0, a[0], a[1], mmu),
            SYS_CLOCK_NANOSLEEP => return self.sys_nanosleep(Some(a[0]), a[1], a[2], a[3], mmu),
            SYS_GETITIMER => self.sys_getitimer(a[0], a[1], mmu),
            SYS_SETITIMER => return self.sys_setitimer(a[0], a[1], a[2], mmu),
            SYS_GETPID | SYS_GETTID => i64::from(self.pid),
            SYS_GETPPID => i64::from(self.ppid),
            super::threads::SYS_PRCTL if matches!(a[0], PR_SET_CHILD_SUBREAPER | PR_GET_CHILD_SUBREAPER) => {
                self.sys_prctl_subreaper(a[0], a[1], mmu)
            }
            SYS_GETPGID => {
                // another guest process's group needs the task table, which this layer cannot see: ESRCH
                if a[0] as i32 == 0 || a[0] as i32 == self.pid as i32 {
                    i64::from(self.pgid)
                } else {
                    -ESRCH
                }
            }
            SYS_SETPGID => return self.sys_setpgid(a[0], a[1]),
            SYS_SETSID => self.sys_setsid(),
            SYS_SYSINFO => self.sys_sysinfo(a[0], mmu),
            // scheduler, priority and identity calls; pid arguments are `pid_t` (the low 32 bits, signed)
            118 => self.sys_sched_setscheduler(a[0] as i32, None, a[1], mmu),
            119 => self.sys_sched_setscheduler(a[0] as i32, Some(a[1] as i32), a[2], mmu),
            120 => match self.sched_target(a[0]) {
                Ok(()) => i64::from(self.sched_policy),
                Err(e) => e,
            },
            121 => self.sys_sched_getparam(a[0], a[1], mmu),
            125 | 126 => match a[0] as i32 {
                1 | 2 => {
                    if nr == 125 {
                        99
                    } else {
                        1
                    }
                }
                0 | 3 | 5 | 6 | 7 => 0,
                _ => -EINVAL,
            },
            140 => self.sys_setpriority(a[0] as i32, a[1] as i32, a[2] as i32),
            141 => match self.priority_target(a[0] as i32, a[1] as i32) {
                Ok(()) => 20 - i64::from(self.nice), // the kernel's return value, not the nice value
                Err(e) => e,
            },
            148 | 150 => {
                let id = if nr == 148 { UID } else { GID } as u32;
                let id = id.to_le_bytes();
                if a[..3].iter().all(|&p| mmu.write_bytes(p, &id).is_ok()) {
                    0
                } else {
                    -EFAULT
                }
            }
            153 => self.sys_times(a[0], mmu),
            156 => match a[0] as i32 {
                0 => i64::from(self.sid),
                p if i64::from(p) == i64::from(self.pid) => i64::from(self.sid),
                _ => -ESRCH,
            },
            SYS_GETUID | SYS_GETEUID => UID as i64,
            // setfsuid and setfsgid never fail: they return the previous id. The guest may change to its own ids only,
            // so that is always its one uid or gid.
            151 => UID as i64,
            152 => GID as i64,
            // the guest is an unprivileged user: it may "change" to its own ids only (setre[su]id and setre[s]gid
            // take -1 to keep one), and it is in no supplementary group
            146 => {
                if a[0] == UID {
                    0
                } else {
                    -EPERM
                }
            }
            144 => {
                if a[0] == GID {
                    0
                } else {
                    -EPERM
                }
            }
            // setregid 143 and setreuid 145 take two ids, setresuid 147 and setresgid 149 three
            143 | 145 | 147 | 149 => {
                let own = if matches!(nr, 145 | 147) { UID } else { GID } as u32;
                let ids = if nr < 147 { 2 } else { 3 };
                // `uid_t` and `gid_t` are the low 32 bits
                if a[..ids].iter().all(|&id| id as u32 == own || id as u32 == u32::MAX) {
                    0
                } else {
                    -EPERM
                }
            }
            158 => 0,
            // sockets between guest programs only, in memory: no host socket is ever opened (see `sockets.rs`)
            198 => self.sys_socket(a[0], a[1], a[2]),
            199 => self.sys_socketpair(a[0], a[1], a[2], a[3], mmu),
            200 => self.sys_bind(a[0], a[1], a[2], mmu),
            201 => self.sys_listen(a[0], a[1]),
            202 => self.sys_accept(a[0], a[1], a[2], 0, mmu),
            203 => self.sys_connect(a[0], a[1], a[2], mmu),
            // getsockname and getpeername
            204 | 205 => self.sys_sockname(a[0], a[1], a[2], nr == 205, mmu),
            242 => self.sys_accept(a[0], a[1], a[2], a[3], mmu),
            206 => return self.sys_sendto(a, mmu, out),
            207 => return self.sys_recvfrom(a, mmu),
            208 => match self.setsockopt_named(a[0], a[1], a[2], a[3], a[4], mmu) {
                Some(answer) => answer,
                None => self.sys_setsockopt(a[0], a[1], a[2], a[3], a[4], mmu),
            },
            209 => match self.getsockopt_named(a[0], a[1], a[2], a[3], a[4], mmu) {
                Some(answer) => answer,
                None => self.sys_getsockopt(a[0], a[1], a[2], a[3], a[4], mmu),
            },
            210 => match self.shutdown_unconnected(a[0], a[1]) {
                Some(answer) => answer,
                None => self.sys_shutdown(a[0], a[1]),
            },
            211 => return self.sys_sendmsg(a[0], a[1], a[2], mmu, out),
            212 => return self.sys_recvmsg(a[0], a[1], a[2], mmu),
            // sendfile(2) between two files copies; for anything else (pipes, terminals) EINVAL, which is what Linux
            // returns for descriptors it cannot splice, and callers such as busybox then copy with read/write
            71 => self.sys_sendfile(a[0], a[1], a[2], a[3], mmu),
            // madvise(2): MADV_DONTNEED gives back private anonymous pages; other advice values are no-ops.
            SYS_MADVISE => self.sys_madvise(a[0], a[1], a[2], mmu),
            SYS_MINCORE => self.sys_mincore(a[0], a[1], a[2], mmu),
            // mlock family: no swap exists, so validate flags/range coverage and succeed as no-ops (#1079).
            SYS_MLOCK | SYS_MUNLOCK => self.sys_mlock(a[0], a[1], 0, mmu),
            SYS_MLOCK2 => self.sys_mlock(a[0], a[1], a[2], mmu),
            SYS_MLOCKALL => sys_mlockall(a[0]),
            SYS_MUNLOCKALL => 0,
            SYS_FADVISE64 => self.sys_fadvise64(a[0], a[1], a[2], a[3]),
            SYS_GETGID | SYS_GETEGID => GID as i64,
            278 => self.sys_getrandom(a[0], a[1], a[2], mmu),
            // prlimit64(pid, resource, new_limit, old_limit): read or change this process's limits
            // (pid 0 or its own pid only). `old_limit`, when given, gets the values from before a
            // change, as on Linux.
            261 => {
                if a[0] != 0 && a[0] != PID {
                    -ESRCH
                } else if self.reported_rlimit(a[1]).is_none() {
                    -EINVAL
                } else if a[2] != 0 {
                    match (mmu.read_u64(a[2]), mmu.read_u64(a[2].saturating_add(8))) {
                        (Ok(cur), Ok(max)) => {
                            let old = self.reported_rlimit(a[1]).unwrap();
                            match self.set_rlimit(a[1], cur, max) {
                                0 if a[3] != 0 => write_rlimit(a[3], old, mmu),
                                r => r,
                            }
                        }
                        _ => -EFAULT,
                    }
                } else if a[3] != 0 {
                    write_rlimit(a[3], self.reported_rlimit(a[1]).unwrap(), mmu)
                } else {
                    0
                }
            }
            // getrlimit(resource, rlim)
            163 => match self.reported_rlimit(a[0]) {
                Some(limits) => write_rlimit(a[1], limits, mmu),
                None => -EINVAL,
            },
            // setrlimit(resource, rlim)
            164 => match (
                self.reported_rlimit(a[0]),
                mmu.read_u64(a[1]),
                mmu.read_u64(a[1].saturating_add(8)),
            ) {
                (None, _, _) => -EINVAL,
                (Some(_), Ok(cur), Ok(max)) => self.set_rlimit(a[0], cur, max),
                _ => -EFAULT,
            },
            SYS_CLOCK_GETTIME => self.sys_clock_gettime(a[0], a[1], mmu),
            SYS_CLOCK_GETRES => self.sys_clock_getres(a[0], a[1], mmu),
            SYS_UNAME => sys_uname(a[0], mmu),
            SYS_UMASK => std::mem::replace(&mut self.umask, a[0] as u32 & 0o777) as i64,
            SYS_MEMBARRIER => self.sys_membarrier(a[0] as i32, a[1] as u32),
            SYS_SCHED_SETAFFINITY | SYS_SCHED_GETAFFINITY if self.sched_target(a[0]).is_err() => -ESRCH,
            SYS_SCHED_SETAFFINITY => sys_sched_setaffinity(a[1], a[2], mmu),
            SYS_SCHED_GETAFFINITY => sys_sched_getaffinity(a[1], a[2], mmu),
            SYS_GETCPU => sys_getcpu(a[0], a[1], a[2], mmu),
            SYS_PIDFD_SEND_SIGNAL => return self.sys_pidfd_send_signal(a, mmu),
            SYS_PIDFD_OPEN => {
                return Outcome::PidFdOpen {
                    pid: a[0] as u32,
                    flags: a[1] as u32,
                };
            }
            // Thread clones are taken by the runner's `threads` module before dispatch; a fork-style one
            // becomes a second task. `clone3` stays ENOSYS so glibc falls back to `clone`.
            SYS_CLONE => match self.fork_spec(a) {
                Ok(spec) => return Outcome::Fork(spec),
                Err(e) => e,
            },
            SYS_CLONE3 => -ENOSYS,
            SYS_EXECVE => return self.sys_exec(a[0], a[1], a[2], AT_FDCWD, 0, mmu),
            // execveat(dirfd, path, argv, envp, flags)
            SYS_EXECVEAT => return self.sys_exec(a[1], a[2], a[3], a[0] as i64, a[4], mmu),
            SYS_WAIT4 => return self.sys_wait4(a, mmu),
            SYS_WAITID => return self.sys_waitid(a, mmu),
            SYS_EPOLL_CREATE1 => self.sys_epoll_create1(a[0]),
            SYS_EPOLL_CTL => self.sys_epoll_ctl(a, mmu, out),
            SYS_EPOLL_PWAIT => {
                let outcome = self.sys_epoll_pwait(a, mmu);
                return self.end_ready_wait(outcome);
            }
            _ => return Outcome::UnknownSyscall(describe_unimplemented(nr, &a)),
        };
        Outcome::Return(r)
    }

    /// `membarrier(cmd, flags)`. Guest threads run one at a time on one host thread, so every thread already sees
    /// the others' accesses in program order and a barrier has nothing to do. `SYNC_CORE` and `RSEQ` commands are
    /// not offered.
    fn sys_membarrier(&mut self, cmd: i32, flags: u32) -> i64 {
        const GLOBAL: i32 = 1;
        const GLOBAL_EXPEDITED: i32 = 2;
        const REGISTER_GLOBAL_EXPEDITED: i32 = 4;
        const PRIVATE_EXPEDITED: i32 = 8;
        const REGISTER_PRIVATE_EXPEDITED: i32 = 16;
        if flags != 0 {
            return -EINVAL;
        }
        match cmd {
            // QUERY: the mask of the commands below
            0 => i64::from(
                GLOBAL | GLOBAL_EXPEDITED | REGISTER_GLOBAL_EXPEDITED | PRIVATE_EXPEDITED | REGISTER_PRIVATE_EXPEDITED,
            ),
            GLOBAL | GLOBAL_EXPEDITED | REGISTER_GLOBAL_EXPEDITED => 0,
            PRIVATE_EXPEDITED if !self.membarrier_private => -EPERM,
            PRIVATE_EXPEDITED => 0,
            REGISTER_PRIVATE_EXPEDITED => {
                self.membarrier_private = true;
                0
            }
            _ => -EINVAL,
        }
    }

    fn sys_openat(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        let (dirfd, path_ptr, flags, mode) = (a[0] as i64, a[1], a[2] as u32, a[3] as u32);
        let tmpfile = flags & O_TMPFILE == O_TMPFILE;
        // `__O_TMPFILE` without `O_DIRECTORY`, or an `O_TMPFILE` that is not opened for writing, is refused first
        if flags & (O_TMPFILE & !O_DIRECTORY) != 0 && (!tmpfile || flags & O_ACCMODE == O_RDONLY) {
            return -EINVAL;
        }
        // Linux 6.4 and later refuse the pair before looking at the path
        if flags & O_CREAT != 0 && flags & O_DIRECTORY != 0 && !tmpfile {
            return -EINVAL;
        }
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if path_str.is_empty() {
            return -ENOENT;
        }
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let follow_last =
            (flags & O_NOFOLLOW == 0) && (!(flags & O_CREAT != 0 && flags & O_EXCL != 0) || path_str.ends_with('/'));
        let norm = match self.resolve_scratch_links(&norm, follow_last) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if self.is_under_exe_link(&norm) {
            return -ENOTDIR;
        }
        if self.is_exe_link(&norm) {
            return self.open_exe(flags, path_str.ends_with('/'));
        }
        if let Some(fd) = self.fd_link(&norm) {
            return self.open_fd_link(fd, flags);
        }
        if !self.is_allowed_path(&norm) {
            return if self.host_root.is_some() {
                self.open_host(&norm, flags)
            } else {
                -ENOENT
            };
        }
        let wants_dir = flags & O_DIRECTORY != 0;
        if norm == "/dev/null" || (norm.starts_with("/dev/") && self.is_fixed_node(&norm)) {
            if wants_dir {
                return -ENOTDIR;
            }
            let cloexec = flags & O_CLOEXEC != 0;
            return match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(match norm.as_str() {
                        "/dev/null" => 1,
                        "/dev/urandom" => URANDOM_INO,
                        "/dev/zero" => ZERO_INO,
                        _ => RANDOM_INO,
                    }),
                    offset: 0,
                    flags,
                    dir: None,
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            };
        }
        if norm == "/proc/self/auxv" || norm == "/proc/self/stat" {
            if wants_dir {
                return -ENOTDIR;
            }
            // the guest is root: /proc/self/stat opens for writing (its writes then fail), auxv does not
            if flags & O_ACCMODE != O_RDONLY && norm == "/proc/self/auxv" {
                return -EACCES;
            }
            let cloexec = flags & O_CLOEXEC != 0;
            return match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(if norm == "/proc/self/stat" { PROC_STAT_INO } else { 2 }),
                    offset: 0,
                    flags,
                    dir: None,
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            };
        }
        if tmpfile && (norm == "/tmp" || norm == "/var/tmp" || norm == "/dev/shm") {
            return self.open_tmpfile(flags, mode);
        }
        if norm == "/tmp" || norm == "/var/tmp" {
            if flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0 {
                return -EISDIR;
            }
            let cloexec = flags & O_CLOEXEC != 0;
            return match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(3),
                    offset: 0,
                    flags,
                    dir: Some(norm.clone()),
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            };
        }
        if norm == "/dev/shm" {
            if flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0 {
                return -EISDIR;
            }
            let cloexec = flags & O_CLOEXEC != 0;
            return match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(3),
                    offset: 0,
                    flags,
                    dir: Some(norm.clone()),
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            };
        }
        if norm == "/dev" {
            if flags & O_ACCMODE != O_RDONLY || flags & O_TRUNC != 0 {
                return -EISDIR;
            }
            let cloexec = flags & O_CLOEXEC != 0;
            return match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(3),
                    offset: 0,
                    flags,
                    dir: Some(norm.clone()),
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            };
        }
        let found_ino = self.dentries().get(&norm).copied();
        if let Some(ino) = found_ino {
            let is_symlink = matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Symlink(_)));
            if is_symlink {
                return if flags & O_CREAT != 0 && flags & O_EXCL != 0 {
                    -EEXIST
                } else {
                    -ELOOP
                };
            }
            let is_dir = matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory));
            if tmpfile && is_dir {
                return self.open_tmpfile(flags, mode);
            }
            if flags & O_CREAT != 0 && flags & O_EXCL != 0 && !tmpfile {
                return -EEXIST;
            }
            if is_dir {
                if flags & O_ACCMODE != O_RDONLY || flags & (O_TRUNC | O_CREAT) != 0 {
                    return -EISDIR;
                }
            } else if wants_dir {
                return -ENOTDIR;
            }
            if let Some(inode) = self.inodes_mut().get_mut(&ino)
                && let InodeKind::Regular(buf) = &mut inode.kind
                && flags & O_TRUNC != 0
                && (flags & O_ACCMODE == O_WRONLY || flags & O_ACCMODE == O_RDWR)
            {
                buf.clear();
                inode.times.wrote();
            }
            let cloexec = flags & O_CLOEXEC != 0;
            match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(ino),
                    offset: 0,
                    flags,
                    dir: is_dir.then_some(norm),
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            }
        } else {
            if flags & O_CREAT == 0 || tmpfile {
                return -ENOENT;
            }
            if let Err(e) = self.check_scratch_parent(&norm) {
                return e;
            }
            if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
                return -ENOSPC;
            }
            let ino = self.shared_files.next_ino.get();
            self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
            self.inodes_mut().insert(
                ino,
                Inode {
                    kind: InodeKind::Regular(Vec::new()),
                    ino,
                    mode: 0o100000 | (mode & 0o777 & !self.umask),
                    nlink: 1,
                    times: FileTimes::now(),
                },
            );
            self.entry_changed(&norm);
            self.dentries_mut().insert(norm, ino);
            let cloexec = flags & O_CLOEXEC != 0;
            match self.alloc_fd(
                OpenFile {
                    kind: FileKind::Inode(ino),
                    offset: 0,
                    flags,
                    dir: None,
                    listed: None,
                },
                cloexec,
                0,
            ) {
                Ok(fd) => fd as i64,
                Err(e) => e,
            }
        }
    }

    /// `open(dir, O_TMPFILE | O_RDWR)`: a nameless scratch file that disappears when its last descriptor closes
    fn open_tmpfile(&mut self, flags: u32, mode: u32) -> i64 {
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::Regular(Vec::new()),
                ino,
                mode: 0o100000 | (mode & 0o777 & !self.umask),
                nlink: 0,
                times: FileTimes::now(),
            },
        );
        let cloexec = flags & O_CLOEXEC != 0;
        match self.alloc_fd(
            OpenFile {
                kind: FileKind::Inode(ino),
                offset: 0,
                flags: flags & !O_TMPFILE,
                dir: None,
                listed: None,
            },
            cloexec,
            0,
        ) {
            Ok(fd) => fd as i64,
            Err(e) => {
                self.inodes_mut().remove(&ino);
                e
            }
        }
    }

    fn sys_memfd_create(&mut self, name_ptr: u64, flags: u32, mmu: &Memory) -> i64 {
        const MFD_CLOEXEC: u32 = 0x0001;
        const MFD_ALLOW_SEALING: u32 = 0x0002;
        const MFD_NOEXEC_SEAL: u32 = 0x0008;
        const MFD_EXEC: u32 = 0x0010;
        const ALLOWED_FLAGS: u32 = MFD_CLOEXEC | MFD_ALLOW_SEALING | MFD_NOEXEC_SEAL | MFD_EXEC;
        if flags & !ALLOWED_FLAGS != 0 {
            return -EINVAL;
        }
        if name_ptr == 0 {
            return -EFAULT;
        }
        let name = match read_path(name_ptr, mmu) {
            Ok(s) => s,
            Err(e) => return e,
        };
        if name.len() > 249 {
            return -EINVAL;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::Regular(Vec::new()),
                ino,
                mode: 0o100777,
                nlink: 0,
                times: FileTimes::now(),
            },
        );
        let cloexec = flags & MFD_CLOEXEC != 0;
        match self.alloc_fd(
            OpenFile {
                kind: FileKind::Inode(ino),
                offset: 0,
                flags: O_RDWR,
                dir: None,
                listed: None,
            },
            cloexec,
            0,
        ) {
            Ok(fd) => fd as i64,
            Err(e) => {
                self.inodes_mut().remove(&ino);
                e
            }
        }
    }

    /// The inode of the socket behind `fd`, and whether it is a datagram one.
    fn socket_of(&self, fd: u64) -> Result<(u64, bool), i64> {
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd));
        let ino = match file.ok_or(-EBADF)?.kind {
            FileKind::Inode(ino) => ino,
            _ => return Err(-ENOTSOCK),
        };
        match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Socket { dgram, .. }) => Ok((ino, dgram.is_some())),
            _ => Err(-ENOTSOCK),
        }
    }

    /// Takes the next datagram of socket `ino` into `bufs` (`(address, length)` pairs). What does not fit is
    /// dropped; `MSG_TRUNC` returns the full length and `MSG_PEEK` leaves the datagram queued.
    fn recv_datagram(&mut self, fd: u64, ino: u64, bufs: &[(u64, u64)], flags: u64, mmu: &mut Memory) -> i64 {
        let (got, _, fds) = self.recv_datagram_checked(fd, ino, bufs, flags, mmu);
        if flags & MSG_PEEK == 0
            && let Some(fds) = fds
        {
            for desc in fds {
                self.drop_desc(desc);
            }
        }
        got
    }

    /// Like `recv_datagram`, also reporting whether the datagram was truncated and returning any `SCM_RIGHTS`
    /// descriptors attached to that datagram.
    fn recv_datagram_checked(
        &mut self,
        fd: u64,
        ino: u64,
        bufs: &[(u64, u64)],
        flags: u64,
        mmu: &mut Memory,
    ) -> (i64, bool, Option<Vec<u64>>) {
        let waits = flags & MSG_DONTWAIT == 0 && self.is_blocking_stream(fd);
        let mut inodes = self.inodes_mut();
        let Some(InodeKind::Socket {
            rx,
            peer,
            dgram: Some(d),
            cmsg_fds,
            shut_rd,
            ..
        }) = inodes.get_mut(&ino).map(|i| &mut i.kind)
        else {
            return (-EBADF, false, None);
        };
        let Some(&len) = d.lens.front() else {
            // after `shutdown`, a receive that would wait ends with 0; one that must not wait is still `EAGAIN`
            return (if *shut_rd && waits { 0 } else { -EAGAIN }, false, None);
        };
        let message: Vec<u8> = rx.iter().take(len).copied().collect();
        let mut done = 0;
        for &(base, room) in bufs {
            let n = (len - done).min(room.min(MAX_IO_CALL) as usize);
            if mmu.write_bytes(base, &message[done..done + n]).is_err() {
                return (-EFAULT, false, None);
            }
            done += n;
        }
        let truncated = done < len;
        let fds = if flags & MSG_PEEK == 0 {
            rx.drain(..len);
            d.lens.pop_front();
            self.shared_files.wakes.writers(*peer);
            if cmsg_fds.front().is_some_and(|c| c.stream_off == 0) {
                cmsg_fds.pop_front().map(|c| c.fds)
            } else {
                None
            }
        } else {
            cmsg_fds.front().filter(|c| c.stream_off == 0).map(|c| c.fds.clone())
        };
        let ret = (if flags & MSG_TRUNC != 0 { len } else { done }) as i64;
        (ret, truncated, fds)
    }

    /// `sendto(fd, buf, len, flags, NULL, 0)` on a socketpair end, which is `send`.
    fn sys_sendto(&mut self, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> Outcome {
        if let Some(e) = self.unconnected_error(a[0], true) {
            return self.socket_sigpipe_after(a[0], e, a[3] & MSG_NOSIGNAL != 0);
        }
        if let Err(e) = self.socket_of(a[0]) {
            return Outcome::Return(e);
        }
        if a[3] & !(MSG_DONTWAIT | MSG_NOSIGNAL) != 0 {
            return Outcome::Unimplemented(format!("sendto flags {:#x}", a[3]));
        }
        if a[4] != 0 {
            match self.connected_domain(a[0]) {
                // a connected TCP socket ignores the address
                Some(sockets::AF_INET) => {}
                Some(_) => return Outcome::Return(-EISCONN),
                None => return Outcome::Unimplemented("sendto with a destination address".to_string()),
            }
        }
        // MSG_DONTWAIT: this one call must not wait
        let flags = u32::try_from(a[0])
            .ok()
            .and_then(|fd| Some((fd, self.file_of(fd)?.flags)));
        if let Some((fd, flags)) = flags.filter(|_| a[3] & MSG_DONTWAIT != 0) {
            desc_mut(&self.files, &mut self.descs_mut(), fd).unwrap().flags = flags | O_NONBLOCK;
        }
        let written = self.sys_write(a, mmu, out);
        if let Some((fd, flags)) = flags.filter(|_| a[3] & MSG_DONTWAIT != 0) {
            desc_mut(&self.files, &mut self.descs_mut(), fd).unwrap().flags = flags;
        }
        self.socket_sigpipe_after(a[0], written, a[3] & MSG_NOSIGNAL != 0)
    }

    /// `recvfrom(fd, buf, len, flags, addr, addrlen)` on a socketpair end; the peer has no address.
    fn sys_recvfrom(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let [fd, buf, len, flags, addr, addr_len] = a;
        if let Some(e) = self.unconnected_error(fd, false) {
            return Outcome::Return(e);
        }
        let (ino, datagram) = match self.socket_of(fd) {
            Ok(s) => s,
            Err(e) => return Outcome::Return(e),
        };
        let known = MSG_PEEK | MSG_DONTWAIT | MSG_NOSIGNAL | if datagram { MSG_TRUNC } else { 0 };
        if flags & !known != 0 {
            return Outcome::Unimplemented(format!("recvfrom flags {flags:#x}"));
        }
        let got = if datagram {
            self.recv_datagram(fd, ino, &[(buf, len)], flags, mmu)
        } else {
            self.recv_stream(ino, fd, buf, len.min(MAX_IO_CALL), flags, mmu)
        };
        if got >= 0 && addr != 0 && mmu.write_u32(addr_len, 0).is_err() {
            return Outcome::Return(-EFAULT);
        }
        Outcome::Return(got)
    }

    fn recv_stream(&mut self, ino: u64, fd: u64, buf: u64, len: u64, flags: u64, mmu: &mut Memory) -> i64 {
        let (rx_empty, closed, peek) = {
            let inodes = self.inodes();
            let Some(InodeKind::Socket {
                rx,
                rx_head,
                peer,
                shut_rd,
                cmsg_fds,
                ..
            }) = inodes.get(&ino).map(|i| &i.kind)
            else {
                return -EBADF;
            };
            let cap = stream_segment_limit(*rx_head, cmsg_fds).min(len as usize);
            let peek =
                (flags & MSG_PEEK != 0 && !rx.is_empty()).then(|| rx.iter().take(cap).copied().collect::<Vec<u8>>());
            (rx.is_empty(), *shut_rd || !inodes.contains_key(peer), peek)
        };
        // unlike `read`, an empty receive waits for data
        if len == 0 && rx_empty && !closed {
            return -EAGAIN;
        }
        if let Some(chunk) = peek {
            return match mmu.write_bytes(buf, &chunk) {
                Ok(()) => chunk.len() as i64,
                Err(_) => -EFAULT,
            };
        }
        self.sys_read(fd, buf, len, mmu)
    }

    /// `setsockopt(fd, level, optname, optval, optlen)` on a socketpair end.
    /// `SOL_SOCKET` options commonly used by Node/libuv are accepted after validating `optlen`/`optval`;
    /// `SO_REUSEPORT` returns `EOPNOTSUPP` on `AF_UNIX`, unknown/unsettable `SOL_SOCKET` options return
    /// `ENOPROTOOPT`, and other levels on `AF_UNIX` return `EOPNOTSUPP`.
    fn sys_setsockopt(&self, fd: u64, level: u64, optname: u64, optval: u64, optlen: u64, mmu: &Memory) -> i64 {
        if let Err(e) = self.socket_of(fd) {
            return e;
        }
        let len = optlen as i32;
        if len < 0 {
            return -EINVAL;
        }
        let len = len as usize;
        if level as i32 != 1 {
            return -EOPNOTSUPP;
        }
        if optname as i32 == 15 {
            // SO_REUSEPORT is not supported on AF_UNIX sockets.
            return -EOPNOTSUPP;
        }
        let min_len = match optname as i32 {
            // SO_REUSEADDR, SO_DONTROUTE, SO_BROADCAST, SO_SNDBUF, SO_RCVBUF, SO_KEEPALIVE,
            // SO_OOBINLINE, SO_PASSCRED, SO_RCVLOWAT, SO_SNDBUFFORCE, SO_RCVBUFFORCE
            2 | 5 | 6 | 7 | 8 | 9 | 10 | 16 | 18 | 32 | 33 => 4,
            // SO_LINGER
            13 => 8,
            // SO_RCVTIMEO / SO_SNDTIMEO (old and new)
            20 | 21 | 66 | 67 => 16,
            _ => return -ENOPROTOOPT,
        };
        if len < min_len {
            return -EINVAL;
        }
        let mut scratch = vec![0u8; min_len];
        if mmu.read_bytes(optval, &mut scratch).is_err() {
            return -EFAULT;
        }
        0
    }

    /// `getsockopt(fd, level, optname, optval, optlen)` on a socketpair end; supports `SOL_SOCKET`/`SO_TYPE`.
    fn sys_getsockopt(&self, fd: u64, level: u64, optname: u64, optval: u64, optlen: u64, mmu: &mut Memory) -> i64 {
        let (_, datagram) = match self.socket_of(fd) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let Ok(len) = mmu.read_u32(optlen) else {
            return -EFAULT;
        };
        if (len as i32) < 0 {
            return -EINVAL;
        }
        if level as i32 != 1 {
            return -EOPNOTSUPP;
        }
        let val = match optname as i32 {
            // SO_TYPE: SOCK_STREAM = 1, SOCK_DGRAM = 2
            3 => {
                if datagram {
                    2i32
                } else {
                    1i32
                }
            }
            _ => return -ENOPROTOOPT,
        };
        let bytes = val.to_le_bytes();
        let n = bytes.len().min(len as usize);
        if (n > 0 && mmu.write_bytes(optval, &bytes[..n]).is_err()) || mmu.write_u32(optlen, n as u32).is_err() {
            return -EFAULT;
        }
        0
    }

    /// `shutdown(fd, how)` on a socketpair end (`SHUT_RD = 0`, `SHUT_WR = 1`, `SHUT_RDWR = 2`).
    fn sys_shutdown(&mut self, fd: u64, how: u64) -> i64 {
        let (ino, datagram) = match self.socket_of(fd) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let (rd, wr) = match how as i32 {
            0 => (true, false),
            1 => (false, true),
            2 => (true, true),
            _ => return -EINVAL,
        };
        let mut inodes = self.inodes_mut();
        let (peer, tcp, had_wr) = match inodes.get_mut(&ino).map(|i| &mut i.kind) {
            Some(InodeKind::Socket {
                peer,
                shut_rd,
                shut_wr,
                meta,
                ..
            }) => {
                let had_wr = *shut_wr;
                *shut_rd |= rd;
                *shut_wr |= wr;
                (
                    *peer,
                    meta.as_ref().is_some_and(|m| m.domain == sockets::AF_INET),
                    had_wr,
                )
            }
            _ => return -EBADF,
        };
        // on a datagram pair the peer is not changed: it gets `EPIPE` when it sends to an end that no longer reads
        if !datagram
            && let Some(InodeKind::Socket { shut_rd, shut_wr, .. }) = inodes.get_mut(&peer).map(|i| &mut i.kind)
        {
            *shut_rd |= wr;
            // over TCP the peer is not told that this end stopped reading, and may go on sending
            *shut_wr |= rd && !tcp;
        }
        // only the peer is signalled, and only when it can read nothing more, which TCP tells it once
        self.shared_files.wakes.both_unsignalled(ino);
        if !datagram && wr && !(tcp && had_wr) {
            self.shared_files.wakes.hung_up(peer);
        } else if !datagram && (wr || !tcp) {
            self.shared_files.wakes.both_unsignalled(peer);
        }
        0
    }

    fn socket_sigpipe_after(&mut self, fd: u64, written: i64, no_signal: bool) -> Outcome {
        if no_signal || self.socket_of(fd).is_ok_and(|(_, dgram)| dgram) {
            self.reader_left = false;
            return Outcome::Return(written);
        }
        self.sigpipe_after(written)
    }

    /// Writes `data` to socket `fd` with `MSG_DONTWAIT` and `MSG_NOSIGNAL` semantics.
    fn send_socket_bytes(&mut self, fd: u64, data: &[u8], flags: u64, out: &mut dyn Output) -> Outcome {
        let fd_flags = u32::try_from(fd)
            .ok()
            .and_then(|fd32| Some((fd32, self.file_of(fd32)?.flags)));
        let Some((fd32, orig_flags)) = fd_flags else {
            return Outcome::Return(-EBADF);
        };
        if flags & MSG_DONTWAIT != 0 {
            desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().flags = orig_flags | O_NONBLOCK;
        }
        let written = self.write_waiting(fd32, data, out);
        if flags & MSG_DONTWAIT != 0 {
            desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().flags = orig_flags;
        }
        self.socket_sigpipe_after(fd, written, flags & MSG_NOSIGNAL != 0)
    }

    /// `sendmsg(fd, msg, flags)` on a socketpair end: gathers iovecs and optional `SCM_RIGHTS` fds.
    fn sys_sendmsg(&mut self, fd: u64, msg_ptr: u64, flags: u64, mmu: &mut Memory, out: &mut dyn Output) -> Outcome {
        if let Some(e) = self.unconnected_error(fd, true) {
            return self.socket_sigpipe_after(fd, e, flags & MSG_NOSIGNAL != 0);
        }
        let (ino, datagram) = match self.socket_of(fd) {
            Ok(s) => s,
            Err(e) => return Outcome::Return(e),
        };
        if flags & !(MSG_DONTWAIT | MSG_NOSIGNAL) != 0 {
            return Outcome::Unimplemented(format!("sendmsg flags {flags:#x}"));
        }
        let mut hdr = [0u8; 56];
        if mmu.read_bytes(msg_ptr, &mut hdr).is_err() {
            return Outcome::Return(-EFAULT);
        }
        let msg_name = u64::from_le_bytes(hdr[0..8].try_into().unwrap());
        let msg_namelen = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
        let msg_iov = u64::from_le_bytes(hdr[16..24].try_into().unwrap());
        let msg_iovlen = u64::from_le_bytes(hdr[24..32].try_into().unwrap());
        let msg_control = u64::from_le_bytes(hdr[32..40].try_into().unwrap());
        let msg_controllen = u64::from_le_bytes(hdr[40..48].try_into().unwrap());

        if msg_name != 0 && msg_namelen != 0 && self.connected_domain(fd) != Some(sockets::AF_INET) {
            if !datagram {
                return Outcome::Return(-EISCONN);
            }
            return Outcome::Unimplemented("sendmsg with a destination address".to_string());
        }
        if msg_iovlen > MAX_IOV {
            return Outcome::Return(-EINVAL);
        }
        let mut data = Vec::new();
        for i in 0..msg_iovlen {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(msg_iov.wrapping_add(i * 16)),
                mmu.read_u64(msg_iov.wrapping_add(i * 16 + 8)),
            ) else {
                return Outcome::Return(-EFAULT);
            };
            if len > MAX_IO_CALL || data.len() as u64 + len > MAX_IO_CALL {
                return Outcome::Return(-EINVAL);
            }
            let start = data.len();
            data.resize(start + len as usize, 0);
            if len > 0 && mmu.read_bytes(base, &mut data[start..]).is_err() {
                return Outcome::Return(-EFAULT);
            }
        }
        let peer = match self.inodes().get(&ino).map(|i| &i.kind) {
            Some(InodeKind::Socket { peer, .. }) => *peer,
            _ => return Outcome::Return(-EBADF),
        };
        // a blocked send that runs again with bytes already in: its descriptors went with the first of them, so they
        // are neither looked up nor counted again
        let retry = self.write_done.contains_key(&self.current_tid);
        let mut send_descs = Vec::new();
        if msg_controllen > 0 && !retry {
            if msg_controllen > 4096 {
                return Outcome::Return(-EINVAL);
            }
            let mut ctrl = vec![0u8; msg_controllen as usize];
            if mmu.read_bytes(msg_control, &mut ctrl).is_err() {
                return Outcome::Return(-EFAULT);
            }
            let mut off = 0usize;
            // what is left after the last header may be too short to hold another, which Linux ignores
            while off.saturating_add(16) <= ctrl.len() {
                let remaining = ctrl.len() - off;
                let cmsg_len_u64 = u64::from_le_bytes(ctrl[off..off + 8].try_into().unwrap());
                let cmsg_level = i32::from_le_bytes(ctrl[off + 8..off + 12].try_into().unwrap());
                let cmsg_type = i32::from_le_bytes(ctrl[off + 12..off + 16].try_into().unwrap());
                if cmsg_len_u64 < 16 || cmsg_len_u64 > remaining as u64 {
                    return Outcome::Return(-EINVAL);
                }
                let cmsg_len = cmsg_len_u64 as usize;
                // SOL_SOCKET = 1, SCM_RIGHTS = 1
                if cmsg_level != 1 || cmsg_type != 1 {
                    return Outcome::Return(-EINVAL);
                }
                let payload = &ctrl[off + 16..off + cmsg_len];
                if !payload.len().is_multiple_of(4) {
                    return Outcome::Return(-EINVAL);
                }
                if send_descs.len() + payload.len() / 4 > SCM_MAX_FD {
                    return Outcome::Return(-EINVAL);
                }
                for chunk in payload.chunks_exact(4) {
                    let pass_fd = i32::from_le_bytes(chunk.try_into().unwrap());
                    let Ok(pass_u32) = u32::try_from(pass_fd) else {
                        return Outcome::Return(-EBADF);
                    };
                    let Some(slot) = self.files.get(&pass_u32) else {
                        return Outcome::Return(-EBADF);
                    };
                    if self
                        .file_of(pass_u32)
                        .is_some_and(|f| f.kind == FileKind::Inode(ino) || f.kind == FileKind::Inode(peer))
                    {
                        return Outcome::Return(-EINVAL);
                    }
                    send_descs.push(slot.desc);
                }
                let step = cmsg_len.checked_add(7).map_or(usize::MAX, |n| n & !7);
                off = off.saturating_add(step);
            }
        }
        if !send_descs.is_empty() {
            let inflight: usize = self
                .inodes()
                .values()
                .filter_map(|i| match &i.kind {
                    InodeKind::Socket { cmsg_fds, .. } => Some(cmsg_fds.iter().map(|c| c.fds.len()).sum::<usize>()),
                    _ => None,
                })
                .sum();
            if inflight + send_descs.len() > MAX_INFLIGHT_FDS {
                return Outcome::Return(-ETOOMANYREFS);
            }
        }
        let peer_tail = match self.inodes().get(&peer).map(|i| &i.kind) {
            Some(InodeKind::Socket { rx, rx_head, .. }) => rx_head + rx.len() as u64,
            _ => 0,
        };
        let outcome = self.send_socket_bytes(fd, &data, flags, out);
        let first_chunk_written = !retry
            && (matches!(outcome, Outcome::Return(n) if n > 0 || (n == 0 && datagram))
                || (outcome == Outcome::Return(-EAGAIN) && self.write_done.contains_key(&self.current_tid)));
        if first_chunk_written && !send_descs.is_empty() {
            for &desc in &send_descs {
                self.ref_desc(desc);
            }
            if let Some(InodeKind::Socket {
                rx, rx_head, cmsg_fds, ..
            }) = self.inodes_mut().get_mut(&peer).map(|i| &mut i.kind)
            {
                if datagram {
                    if let Some(last) = cmsg_fds.back_mut() {
                        last.fds = send_descs;
                    } else {
                        cmsg_fds.push_back(CmsgFds {
                            stream_off: 0,
                            end: 0,
                            fds: send_descs,
                        });
                    }
                } else {
                    cmsg_fds.push_back(CmsgFds {
                        stream_off: peer_tail,
                        // what has gone in by now: a send that waits for room adds the rest later
                        end: *rx_head + rx.len() as u64,
                        fds: send_descs,
                    });
                }
            } else {
                for desc in send_descs {
                    self.drop_desc(desc);
                }
            }
        }
        outcome
    }

    /// `recvmsg(fd, msg, flags)` on a socketpair end: scatters into iovecs and delivers `SCM_RIGHTS` fds.
    fn sys_recvmsg(&mut self, fd: u64, msg_ptr: u64, flags: u64, mmu: &mut Memory) -> Outcome {
        if let Some(e) = self.unconnected_error(fd, false) {
            return Outcome::Return(e);
        }
        let (ino, datagram) = match self.socket_of(fd) {
            Ok(s) => s,
            Err(e) => return Outcome::Return(e),
        };
        let known = MSG_PEEK | MSG_DONTWAIT | MSG_NOSIGNAL | MSG_CMSG_CLOEXEC | if datagram { MSG_TRUNC } else { 0 };
        if flags & !known != 0 {
            return Outcome::Unimplemented(format!("recvmsg flags {flags:#x}"));
        }
        let mut hdr = [0u8; 56];
        if mmu.read_bytes(msg_ptr, &mut hdr).is_err() {
            return Outcome::Return(-EFAULT);
        }
        let msg_name = u64::from_le_bytes(hdr[0..8].try_into().unwrap());
        let msg_iov = u64::from_le_bytes(hdr[16..24].try_into().unwrap());
        let msg_iovlen = u64::from_le_bytes(hdr[24..32].try_into().unwrap());
        let msg_control = u64::from_le_bytes(hdr[32..40].try_into().unwrap());
        let msg_controllen = u64::from_le_bytes(hdr[40..48].try_into().unwrap());

        if msg_iovlen > MAX_IOV {
            return Outcome::Return(-EINVAL);
        }
        let mut bufs = Vec::with_capacity(msg_iovlen as usize);
        for i in 0..msg_iovlen {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(msg_iov.wrapping_add(i * 16)),
                mmu.read_u64(msg_iov.wrapping_add(i * 16 + 8)),
            ) else {
                return Outcome::Return(-EFAULT);
            };
            bufs.push((base, len));
        }

        let (got, truncated, pending_fds) = if datagram {
            self.recv_datagram_checked(fd, ino, &bufs, flags, mmu)
        } else {
            let (got, fds) = self.recv_stream_iov(ino, &bufs, flags, mmu);
            (got, false, fds)
        };
        if got < 0 {
            return Outcome::Return(got);
        }
        if msg_name != 0 && mmu.write_u32(msg_ptr + 8, 0).is_err() {
            if flags & MSG_PEEK == 0
                && let Some(descs) = pending_fds
            {
                for desc in descs {
                    self.drop_desc(desc);
                }
            }
            return Outcome::Return(-EFAULT);
        }

        let mut out_controllen = 0u64;
        let mut out_flags = if truncated { MSG_TRUNC as u32 } else { 0u32 };
        if let Some(descs) = pending_fds {
            let room_fds = if msg_control != 0 && msg_controllen >= 16 {
                ((msg_controllen - 16) / 4) as usize
            } else {
                0
            };
            let take = descs.len().min(room_fds);
            if take < descs.len() {
                out_flags |= MSG_CTRUNC as u32;
            }
            let cloexec = flags & MSG_CMSG_CLOEXEC != 0;
            let mut installed = Vec::with_capacity(take);
            for &desc in &descs[..take] {
                match self.install_fd(desc, cloexec, 0) {
                    Ok(new_fd) => installed.push(new_fd as i32),
                    Err(_) => {
                        out_flags |= MSG_CTRUNC as u32;
                        break;
                    }
                }
                // `install_fd` added its own ref; release the queue's ref if we popped it.
                if flags & MSG_PEEK == 0 {
                    self.drop_desc(desc);
                }
            }
            if flags & MSG_PEEK == 0 {
                for &desc in &descs[installed.len()..] {
                    self.drop_desc(desc);
                }
            }
            if !installed.is_empty() {
                let cmsg_len = 16 + installed.len() * 4;
                let mut cbuf = Vec::with_capacity(cmsg_len);
                cbuf.extend_from_slice(&(cmsg_len as u64).to_le_bytes());
                cbuf.extend_from_slice(&1i32.to_le_bytes()); // SOL_SOCKET
                cbuf.extend_from_slice(&1i32.to_le_bytes()); // SCM_RIGHTS
                for f in &installed {
                    cbuf.extend_from_slice(&f.to_le_bytes());
                }
                if mmu.write_bytes(msg_control, &cbuf).is_err() {
                    for f in installed {
                        self.close_fd(f as u32);
                    }
                    out_flags |= MSG_CTRUNC as u32;
                    out_controllen = 0;
                } else {
                    out_controllen = (((cmsg_len + 7) & !7) as u64).min(msg_controllen);
                }
            }
        }

        if mmu.write_u64(msg_ptr + 40, out_controllen).is_err() || mmu.write_u32(msg_ptr + 48, out_flags).is_err() {
            return Outcome::Return(-EFAULT);
        }
        Outcome::Return(got)
    }

    /// Reads stream socket bytes across `bufs`, respecting `SCM_RIGHTS` boundaries, `MSG_PEEK`, and `shutdown`.
    fn recv_stream_iov(
        &mut self,
        ino: u64,
        bufs: &[(u64, u64)],
        flags: u64,
        mmu: &mut Memory,
    ) -> (i64, Option<Vec<u64>>) {
        let mut total_want: usize = bufs
            .iter()
            .map(|&(_, l)| l.min(MAX_IO_CALL) as usize)
            .fold(0usize, usize::saturating_add)
            .min(MAX_IO_CALL as usize);
        let mut inodes = self.inodes_mut();
        let Some(InodeKind::Socket { peer, meta, .. }) = inodes.get(&ino).map(|i| &i.kind) else {
            return (-EBADF, None);
        };
        let unix = meta.as_ref().is_none_or(|m| m.domain != sockets::AF_INET);
        let peer = *peer;
        let peer_exists = inodes.contains_key(&peer);
        let Some(InodeKind::Socket {
            rx,
            rx_head,
            reset,
            shut_rd,
            cmsg_fds,
            ..
        }) = inodes.get_mut(&ino).map(|i| &mut i.kind)
        else {
            return (-EBADF, None);
        };
        if rx.is_empty() {
            if total_want == 0 && !*shut_rd && peer_exists {
                return (-EAGAIN, None);
            }
            if total_want == 0 {
                return (0, None);
            }
            if std::mem::take(reset) {
                return (-ECONNRESET, None);
            }
            return (if *shut_rd || !peer_exists { 0 } else { -EAGAIN }, None);
        }
        if total_want == 0 {
            return (0, None);
        }
        total_want = total_want.min(stream_segment_limit(*rx_head, cmsg_fds));
        let avail = rx.len().min(total_want);
        let chunk: Vec<u8> = rx.iter().take(avail).copied().collect();
        let mut done = 0usize;
        for &(base, len) in bufs {
            if done >= chunk.len() {
                break;
            }
            let n = (chunk.len() - done).min(len.min(MAX_IO_CALL) as usize);
            if n > 0 && mmu.write_bytes(base, &chunk[done..done + n]).is_err() {
                return (-EFAULT, None);
            }
            done += n;
        }
        let reached = cmsg_fds.front().is_some_and(|c| c.stream_off < *rx_head + done as u64);
        if flags & MSG_PEEK == 0 {
            let had = rx.len();
            rx.drain(..done);
            *rx_head += done as u64;
            self.socket_drained(peer, unix, had, rx.len());
        }
        let fds = match flags & MSG_PEEK {
            _ if !reached => None,
            0 => cmsg_fds.pop_front().map(|c| c.fds),
            _ => cmsg_fds.front().map(|c| c.fds.clone()),
        };
        (done as i64, fds)
    }

    fn sys_socketpair(&mut self, domain: u64, kind: u64, protocol: u64, sv: u64, mmu: &mut Memory) -> i64 {
        let kind = kind as u32;
        let flags = kind & !0xf;
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        if domain as u32 != 1 {
            // AF_INET and AF_INET6 exist but cannot make pairs
            return match (domain as u32, kind & 0xf, protocol as u32) {
                (2 | 10, _, 263..) => -EINVAL,
                (2 | 10, 1, 0 | 6) | (2 | 10, 2, 0 | 17) => -EOPNOTSUPP,
                (2 | 10, 1 | 2, _) => -EPROTONOSUPPORT,
                (2 | 10, _, _) => -ESOCKTNOSUPPORT,
                _ => -EAFNOSUPPORT,
            };
        }
        if protocol as u32 > 1 {
            return -EPROTONOSUPPORT;
        }
        // Linux makes an AF_UNIX SOCK_RAW (3) socket a datagram one
        let datagram = match kind & 0xf {
            1 => false,
            2 | 3 => true,
            _ => return -ESOCKTNOSUPPORT,
        };
        if self.scratch_inode_count() + 2 > MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        if self.files.len() + 2 > MAX_OPEN_FDS {
            return -EMFILE;
        }
        let first = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 2);
        for (ino, peer) in [(first, first + 1), (first + 1, first)] {
            let kind = InodeKind::Socket {
                rx: VecDeque::new(),
                rx_head: 0,
                peer,
                reset: false,
                shut_rd: false,
                shut_wr: false,
                dgram: datagram.then(Datagrams::default),
                cmsg_fds: VecDeque::new(),
                meta: None,
            };
            self.inodes_mut().insert(
                ino,
                Inode {
                    kind,
                    ino,
                    mode: 0o140777,
                    nlink: 0,
                    times: FileTimes::now(),
                },
            );
        }
        let mut fds = [0u32; 2];
        for i in 0..2 {
            let file = OpenFile {
                kind: FileKind::Inode(first + i as u64),
                offset: 0,
                flags: O_RDWR | (flags & O_NONBLOCK),
                dir: None,
                listed: None,
            };
            match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
                Ok(fd) => fds[i] = fd,
                Err(e) => {
                    if i == 1 {
                        self.close_fd(fds[0]);
                    }
                    self.inodes_mut().remove(&first);
                    self.inodes_mut().remove(&(first + 1));
                    return e;
                }
            }
        }
        let mut bytes = [0u8; 8];
        bytes[..4].copy_from_slice(&(fds[0] as i32).to_le_bytes());
        bytes[4..].copy_from_slice(&(fds[1] as i32).to_le_bytes());
        if mmu.write_bytes(sv, &bytes).is_err() {
            self.close_fd(fds[0]);
            self.close_fd(fds[1]);
            return -EFAULT;
        }
        0
    }

    fn sys_pipe2(&mut self, pipefd_ptr: u64, flags: u64, mmu: &mut Memory) -> i64 {
        if flags & !u64::from(O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        if self.files.len() + 2 > MAX_OPEN_FDS {
            return -EMFILE;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::Pipe(VecDeque::new()),
                ino,
                mode: 0o010600,
                nlink: 0,
                times: FileTimes::now(),
            },
        );
        let cloexec = (flags & u64::from(O_CLOEXEC)) != 0;
        let nonblock = (flags as u32) & O_NONBLOCK;
        let rfd = match self.alloc_fd(
            OpenFile {
                kind: FileKind::Inode(ino),
                offset: 0,
                flags: O_RDONLY | nonblock,
                dir: None,
                listed: None,
            },
            cloexec,
            0,
        ) {
            Ok(fd) => fd,
            Err(e) => {
                self.cleanup_inode(ino);
                return e;
            }
        };
        let wfd = match self.alloc_fd(
            OpenFile {
                kind: FileKind::Inode(ino),
                offset: 0,
                flags: O_WRONLY | nonblock,
                dir: None,
                listed: None,
            },
            cloexec,
            0,
        ) {
            Ok(fd) => fd,
            Err(e) => {
                self.close_fd(rfd);
                return e;
            }
        };
        let mut bytes = [0u8; 8];
        bytes[..4].copy_from_slice(&(rfd as i32).to_le_bytes());
        bytes[4..].copy_from_slice(&(wfd as i32).to_le_bytes());
        if mmu.write_bytes(pipefd_ptr, &bytes).is_err() {
            self.close_fd(rfd);
            self.close_fd(wfd);
            return -EFAULT;
        }
        0
    }

    fn sys_mkdirat(&mut self, dirfd: i64, path_ptr: u64, mode: u32, mmu: &Memory) -> i64 {
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !self.is_allowed_path(&norm) {
            if self.host_root.is_some() {
                if self.host_lookup(&norm, false).is_ok() {
                    return -EEXIST;
                }
                let parent = norm
                    .rsplit_once('/')
                    .map(|(p, _)| if p.is_empty() { "/" } else { p })
                    .unwrap_or("/");
                return match self.host_lookup(parent, true) {
                    Ok(real) => {
                        if real.is_dir() {
                            -EROFS
                        } else {
                            -ENOTDIR
                        }
                    }
                    Err(e) => e,
                };
            }
            return if norm == "/" || norm == "/var" {
                -EEXIST
            } else {
                -ENOENT
            };
        }
        if self.is_fixed_node(&norm) || norm == "/tmp" || norm == "/var/tmp" || self.dentries().contains_key(&norm) {
            return -EEXIST;
        }
        if let Err(e) = self.check_scratch_parent(&norm) {
            return e;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::Directory,
                ino,
                mode: 0o40000 | (mode & 0o777 & !self.umask),
                nlink: 2,
                times: FileTimes::now(),
            },
        );
        self.entry_changed(&norm);
        self.dentries_mut().insert(norm, ino);
        0
    }

    fn sys_unlinkat(&mut self, dirfd: i64, path_ptr: u64, flags: i32, mmu: &Memory) -> i64 {
        const AT_REMOVEDIR: i32 = 0x200;
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !self.is_allowed_path(&norm) {
            return if self.host_path(&norm).is_some() {
                -EROFS
            } else {
                -ENOENT
            };
        }
        if self.is_fixed_node(&norm) || norm == "/tmp" || norm == "/var/tmp" {
            return -EPERM;
        }
        let Some(&ino) = self.dentries().get(&norm) else {
            return -ENOENT;
        };
        let is_dir = matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory));
        if flags & AT_REMOVEDIR != 0 {
            if !is_dir {
                return -ENOTDIR;
            }
            let prefix = format!("{norm}/");
            if self.dentries().keys().any(|k| k.starts_with(&prefix)) {
                return -ENOTEMPTY;
            }
        } else if is_dir {
            return -EISDIR;
        }
        self.dentries_mut().remove(&norm);
        self.entry_changed(&norm);
        if let Some(inode) = self.inodes_mut().get_mut(&ino) {
            inode.nlink = if is_dir { 0 } else { inode.nlink.saturating_sub(1) };
        }
        self.cleanup_inode(ino);
        0
    }

    fn sys_symlinkat(&mut self, target_ptr: u64, newdirfd: i64, linkpath_ptr: u64, mmu: &Memory) -> i64 {
        let target = match read_path(target_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let link_raw = match read_path(linkpath_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(newdirfd, &link_raw) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !is_scratch_tree(&norm) {
            return -EROFS;
        }
        if norm == "/tmp" || norm == "/var/tmp" || self.dentries().contains_key(&norm) {
            return -EEXIST;
        }
        if link_raw.ends_with('/') {
            return -ENOENT;
        }
        let parent = norm
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("/");
        if parent != "/tmp" && parent != "/var/tmp" {
            let dentries = self.dentries();
            let inodes = self.inodes();
            match dentries.get(parent).and_then(|ino| inodes.get(ino)) {
                Some(inode) if matches!(inode.kind, InodeKind::Directory) => {}
                Some(_) => return -ENOTDIR,
                None => {
                    return if self.scratch_ancestor_not_dir(&norm) {
                        -ENOTDIR
                    } else {
                        -ENOENT
                    };
                }
            }
        }
        if self.dentries().len() >= MAX_SCRATCH_FILES + 4 {
            return -ENOSPC;
        }
        if self.total_scratch_bytes() + target.len() > MAX_TOTAL_SCRATCH_BYTES {
            return -ENOSPC;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::Symlink(target),
                ino,
                mode: 0o120777,
                nlink: 1,
                times: FileTimes::now(),
            },
        );
        self.entry_changed(&norm);
        self.dentries_mut().insert(norm, ino);
        0
    }

    fn sys_linkat(
        &mut self,
        olddirfd: i64,
        oldpath_ptr: u64,
        newdirfd: i64,
        newpath_ptr: u64,
        flags: i32,
        mmu: &Memory,
    ) -> i64 {
        const AT_SYMLINK_FOLLOW: i32 = 0x400;
        const AT_EMPTY_PATH_I32: i32 = 0x1000;
        if flags & !(AT_SYMLINK_FOLLOW | AT_EMPTY_PATH_I32) != 0 {
            return -EINVAL;
        }
        let old_raw = match read_path(oldpath_ptr, mmu) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let new_raw = match read_path(newpath_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let new_norm = match self.resolve(newdirfd, &new_raw) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let new_norm = match self.resolve_scratch_links(&new_norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let old_ino = if old_raw.is_empty() {
            if flags & AT_EMPTY_PATH_I32 == 0 {
                return -ENOENT;
            }
            let Ok(fd32) = u32::try_from(olddirfd) else {
                return -EBADF;
            };
            let Some(file) = self.file_of(fd32) else {
                return -EBADF;
            };
            let FileKind::Inode(ino) = file.kind else {
                return -EXDEV;
            };
            let inodes = self.inodes();
            let Some(inode) = inodes.get(&ino) else {
                return -EBADF;
            };
            match &inode.kind {
                InodeKind::HostFile(_) | InodeKind::HostDir(_) => {
                    return if !self.is_allowed_path(&new_norm) {
                        -EROFS
                    } else {
                        -EXDEV
                    };
                }
                InodeKind::Directory => return -EPERM,
                InodeKind::DevNull
                | InodeKind::ProcAuxv
                | InodeKind::ProcStat
                | InodeKind::Urandom
                | InodeKind::Zero => {
                    return if !is_scratch_tree(&new_norm) { -EROFS } else { -EXDEV };
                }
                InodeKind::Pipe(_)
                | InodeKind::Socket { .. }
                | InodeKind::Unconnected(_)
                | InodeKind::EventFd { .. } => return -EXDEV,
                InodeKind::Regular(_) | InodeKind::Symlink(_) | InodeKind::SocketFile(_) => {
                    if inode.nlink == 0 {
                        return -ENOENT;
                    }
                    if !is_scratch_tree(&new_norm) {
                        return if !self.is_allowed_path(&new_norm) {
                            -EXDEV
                        } else {
                            -EROFS
                        };
                    }
                    ino
                }
            }
        } else {
            let old_norm = match self.resolve(olddirfd, &old_raw) {
                Ok(n) => n,
                Err(e) => return e,
            };
            let old_norm = match self.resolve_scratch_links(&old_norm, flags & AT_SYMLINK_FOLLOW != 0) {
                Ok(n) => n,
                Err(e) => return e,
            };
            let old_scratch = is_scratch_tree(&old_norm);
            let new_scratch = is_scratch_tree(&new_norm);
            if !old_scratch {
                if !self.is_allowed_path(&old_norm)
                    && let Err(e) = self.host_lookup(&old_norm, flags & AT_SYMLINK_FOLLOW != 0)
                {
                    return e;
                }
                return if !new_scratch && !self.is_allowed_path(&old_norm) && !self.is_allowed_path(&new_norm) {
                    -EROFS
                } else {
                    -EXDEV
                };
            }
            if !new_scratch {
                let exists = old_norm == "/tmp" || old_norm == "/var/tmp" || self.dentries().contains_key(&old_norm);
                if !exists {
                    return if self.scratch_ancestor_not_dir(&old_norm) {
                        -ENOTDIR
                    } else {
                        -ENOENT
                    };
                }
                return -EXDEV;
            }
            if old_norm == "/tmp" || old_norm == "/var/tmp" {
                return -EPERM;
            }
            let Some(&ino) = self.dentries().get(&old_norm) else {
                return if self.scratch_ancestor_not_dir(&old_norm) {
                    -ENOTDIR
                } else {
                    -ENOENT
                };
            };
            if matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory)) {
                return -EPERM;
            }
            if old_raw.ends_with('/') {
                return -ENOTDIR;
            }
            ino
        };
        if new_norm == "/tmp" || new_norm == "/var/tmp" {
            return -EEXIST;
        }
        let new_parent = new_norm
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("/");
        if new_parent != "/tmp" && new_parent != "/var/tmp" {
            let dentries = self.dentries();
            let inodes = self.inodes();
            match dentries.get(new_parent).and_then(|ino| inodes.get(ino)) {
                Some(inode) if matches!(inode.kind, InodeKind::Directory) => {}
                Some(_) => return -ENOTDIR,
                None => {
                    return if self.scratch_ancestor_not_dir(&new_norm) {
                        -ENOTDIR
                    } else {
                        -ENOENT
                    };
                }
            }
        }
        if self.dentries().contains_key(&new_norm) {
            return -EEXIST;
        }
        if new_raw.ends_with('/') {
            return -ENOENT;
        }
        if self.dentries().len() >= MAX_SCRATCH_FILES + 4 {
            return -ENOSPC;
        }
        if let Some(inode) = self.inodes_mut().get_mut(&old_ino) {
            inode.nlink = inode.nlink.saturating_add(1);
        }
        self.entry_changed(&new_norm);
        self.dentries_mut().insert(new_norm, old_ino);
        0
    }

    /// A name added to or taken from a scratch directory moves that directory's date.
    fn entry_changed(&self, path: &str) {
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        let Some(ino) = self.dentries().get(parent).copied() else {
            return;
        };
        if let Some(directory) = self.inodes_mut().get_mut(&ino) {
            directory.times.wrote();
        }
    }

    fn scratch_ancestor_not_dir(&self, norm: &str) -> bool {
        let mut cur = norm;
        while let Some((parent, _)) = cur.rsplit_once('/') {
            if parent.is_empty() || parent == "/tmp" || parent == "/var/tmp" {
                break;
            }
            if let Some(&ino) = self.dentries().get(parent)
                && !matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory))
            {
                return true;
            }
            cur = parent;
        }
        false
    }

    fn sys_renameat2(
        &mut self,
        olddirfd: i64,
        oldpath_ptr: u64,
        newdirfd: i64,
        newpath_ptr: u64,
        flags: u32,
        mmu: &Memory,
    ) -> i64 {
        const RENAME_NOREPLACE: u32 = 1;
        const RENAME_EXCHANGE: u32 = 2;
        if flags & !(RENAME_NOREPLACE | RENAME_EXCHANGE) != 0 || flags == (RENAME_NOREPLACE | RENAME_EXCHANGE) {
            return -EINVAL;
        }
        let old_raw = match read_path(oldpath_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let new_raw = match read_path(newpath_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let old_norm = match self.resolve(olddirfd, &old_raw) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let old_norm = match self.resolve_scratch_links(&old_norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let new_norm = match self.resolve(newdirfd, &new_raw) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let new_norm = match self.resolve_scratch_links(&new_norm, false) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let old_scratch = is_scratch_tree(&old_norm);
        let new_scratch = is_scratch_tree(&new_norm);
        if !old_scratch && !new_scratch {
            if !self.is_allowed_path(&old_norm) {
                if let Err(e) = self.host_lookup(&old_norm, false) {
                    return e;
                }
                if !self.is_allowed_path(&new_norm) {
                    return -EROFS;
                }
                return -EXDEV;
            }
            return if old_norm == new_norm { -EROFS } else { -EXDEV };
        }
        if old_scratch != new_scratch {
            if old_scratch {
                let exists = old_norm == "/tmp" || old_norm == "/var/tmp" || self.dentries().contains_key(&old_norm);
                if !exists {
                    return if self.scratch_ancestor_not_dir(&old_norm) {
                        -ENOTDIR
                    } else {
                        -ENOENT
                    };
                }
            } else if !self.is_allowed_path(&old_norm)
                && let Err(e) = self.host_lookup(&old_norm, false)
            {
                return e;
            }
            return -EXDEV;
        }
        if old_norm == "/tmp" || old_norm == "/var/tmp" || new_norm == "/tmp" || new_norm == "/var/tmp" {
            return -EBUSY;
        }
        let Some(&old_ino) = self.dentries().get(&old_norm) else {
            return if self.scratch_ancestor_not_dir(&old_norm) {
                -ENOTDIR
            } else {
                -ENOENT
            };
        };
        let old_is_dir = matches!(self.inodes().get(&old_ino).map(|i| &i.kind), Some(InodeKind::Directory));
        if old_raw.ends_with('/') && !old_is_dir {
            return -ENOTDIR;
        }
        let new_parent = new_norm
            .rsplit_once('/')
            .map(|(p, _)| if p.is_empty() { "/" } else { p })
            .unwrap_or("/");
        if new_parent != "/tmp" && new_parent != "/var/tmp" {
            let dentries = self.dentries();
            let inodes = self.inodes();
            match dentries.get(new_parent).and_then(|ino| inodes.get(ino)) {
                Some(inode) if matches!(inode.kind, InodeKind::Directory) => {}
                Some(_) => return -ENOTDIR,
                None => {
                    return if self.scratch_ancestor_not_dir(&new_norm) {
                        -ENOTDIR
                    } else {
                        -ENOENT
                    };
                }
            }
        }
        if old_norm == new_norm {
            return if flags & RENAME_NOREPLACE != 0 { -EEXIST } else { 0 };
        }
        if flags & RENAME_EXCHANGE != 0 {
            let Some(&new_ino) = self.dentries().get(&new_norm) else {
                return -ENOENT;
            };
            let new_is_dir = matches!(self.inodes().get(&new_ino).map(|i| &i.kind), Some(InodeKind::Directory));
            if new_raw.ends_with('/') && !new_is_dir {
                return -ENOTDIR;
            }
            if is_strict_ancestor(&old_norm, &new_norm) || is_strict_ancestor(&new_norm, &old_norm) {
                return -EINVAL;
            }
            let old_dentries = std::mem::take(&mut *self.dentries_mut());
            for (k, ino) in old_dentries {
                let mapped = remap_path(&k, &old_norm, &new_norm)
                    .or_else(|| remap_path(&k, &new_norm, &old_norm))
                    .unwrap_or(k);
                self.dentries_mut().insert(mapped, ino);
            }
            self.entry_changed(&old_norm);
            self.entry_changed(&new_norm);
            if let Some(mapped) =
                remap_path(&self.cwd, &old_norm, &new_norm).or_else(|| remap_path(&self.cwd, &new_norm, &old_norm))
            {
                self.cwd = mapped;
            }
            for desc in self.descs_mut().values_mut() {
                if let Some(dir) = desc.dir.as_deref()
                    && let Some(mapped) =
                        remap_path(dir, &old_norm, &new_norm).or_else(|| remap_path(dir, &new_norm, &old_norm))
                {
                    desc.dir = Some(mapped);
                }
            }
            return 0;
        }
        if old_is_dir && is_strict_ancestor(&old_norm, &new_norm) {
            return -EINVAL;
        }
        let found_new_ino = self.dentries().get(&new_norm).copied();
        if let Some(new_ino) = found_new_ino {
            if flags & RENAME_NOREPLACE != 0 {
                return -EEXIST;
            }
            let new_is_dir = matches!(self.inodes().get(&new_ino).map(|i| &i.kind), Some(InodeKind::Directory));
            if new_raw.ends_with('/') && !new_is_dir {
                return -ENOTDIR;
            }
            if new_ino == old_ino {
                return 0;
            }
            if old_is_dir && !new_is_dir {
                return -ENOTDIR;
            }
            if !old_is_dir && new_is_dir {
                return -EISDIR;
            }
            if old_is_dir && new_is_dir {
                let prefix = format!("{new_norm}/");
                if self.dentries().keys().any(|k| k.starts_with(&prefix)) {
                    return -ENOTEMPTY;
                }
            }
            self.dentries_mut().remove(&new_norm);
            if let Some(inode) = self.inodes_mut().get_mut(&new_ino) {
                inode.nlink = if new_is_dir { 0 } else { inode.nlink.saturating_sub(1) };
            }
            self.cleanup_inode(new_ino);
        } else if new_raw.ends_with('/') && !old_is_dir {
            return -ENOTDIR;
        }
        let old_dentries = std::mem::take(&mut *self.dentries_mut());
        for (k, ino) in old_dentries {
            let mapped = remap_path(&k, &old_norm, &new_norm).unwrap_or(k);
            self.dentries_mut().insert(mapped, ino);
        }
        self.entry_changed(&old_norm);
        self.entry_changed(&new_norm);
        if let Some(mapped) = remap_path(&self.cwd, &old_norm, &new_norm) {
            self.cwd = mapped;
        }
        for desc in self.descs_mut().values_mut() {
            if let Some(dir) = desc.dir.as_deref()
                && let Some(mapped) = remap_path(dir, &old_norm, &new_norm)
            {
                desc.dir = Some(mapped);
            }
        }
        0
    }

    fn sys_read(&mut self, fd: u64, buf: u64, count: u64, mmu: &mut Memory) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_WRONLY {
            return -EBADF;
        }
        let file_kind = file.kind;
        let file_offset = file.offset;
        let blocking = file.flags & O_NONBLOCK == 0;
        let count = count.min(MAX_IO_CALL) as usize;
        match file_kind {
            FileKind::Stdin => {
                let off = file_offset as usize;
                if off >= self.stdin_data.len() {
                    return 0;
                }
                let avail = (self.stdin_data.len() - off).min(count);
                if mmu.write_bytes(buf, &self.stdin_data[off..off + avail]).is_err() {
                    return -EFAULT;
                }
                desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset += avail as u64;
                self.shared_files.wakes.stdin();
                avail as i64
            }
            FileKind::Stdout | FileKind::Stderr => -EBADF,
            // `sys_signalfd_read` takes these before any caller gets here
            FileKind::SignalFd(_) | FileKind::Epoll(_) => -EINVAL,
            FileKind::PidFd(_) => -EINVAL,
            FileKind::TimerFd(id) => self.timerfd_read(id, count as u64).map_or_else(
                |e| e,
                |ticks| {
                    if mmu.write_bytes(buf, &ticks.to_le_bytes()).is_err() {
                        -EFAULT
                    } else {
                        8
                    }
                },
            ),
            FileKind::Exe => {
                let Some(image) = &self.exe_image else {
                    return -EBADF;
                };
                let off = file_offset as usize;
                if off >= image.len() {
                    return 0;
                }
                let avail = (image.len() - off).min(count);
                if mmu.write_bytes(buf, &image[off..off + avail]).is_err() {
                    return -EFAULT;
                }
                desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset += avail as u64;
                avail as i64
            }
            FileKind::Inode(ino) => {
                let has_writers = self.pipe_has_writers(ino);
                // a datagram socket is served by `recv_datagram`, which borrows the inodes itself
                let is_dgram = matches!(
                    self.inodes().get(&ino).map(|i| &i.kind),
                    Some(InodeKind::Socket { dgram: Some(_), .. })
                );
                if is_dgram && count != 0 {
                    return self.recv_datagram(fd, ino, &[(buf, count as u64)], 0, mmu);
                }
                if let Some(data) = self.stream_bytes(ino, count) {
                    if mmu.write_bytes(buf, &data).is_err() {
                        return -EFAULT;
                    }
                    return count as i64;
                }
                let mut inodes = self.inodes_mut();
                let Some(inode) = inodes.get_mut(&ino) else {
                    return -EBADF;
                };
                match &mut inode.kind {
                    InodeKind::DevNull => 0,
                    InodeKind::ProcStat => {
                        let line = proc_stat_line(&self.exe, self.pid);
                        let off = file_offset as usize;
                        if off >= line.len() {
                            return 0;
                        }
                        let avail = (line.len() - off).min(count);
                        if mmu.write_bytes(buf, &line[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset += avail as u64;
                        avail as i64
                    }
                    InodeKind::ProcAuxv => {
                        let off = file_offset as usize;
                        if off >= self.auxv_data.len() {
                            return 0;
                        }
                        let avail = (self.auxv_data.len() - off).min(count);
                        if mmu.write_bytes(buf, &self.auxv_data[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset += avail as u64;
                        avail as i64
                    }
                    InodeKind::Regular(data) | InodeKind::HostFile(data) => {
                        let off = file_offset as usize;
                        if off >= data.len() {
                            return 0;
                        }
                        let avail = (data.len() - off).min(count);
                        if mmu.write_bytes(buf, &data[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset += avail as u64;
                        avail as i64
                    }
                    // served by `stream_bytes` before the inodes are borrowed
                    InodeKind::Urandom | InodeKind::Zero => unreachable!(),
                    InodeKind::Unconnected(u) => sockets::no_peer_error(u.meta.domain, false),
                    InodeKind::SocketFile(_) => -EBADF,
                    InodeKind::Socket {
                        rx,
                        rx_head,
                        peer,
                        reset,
                        shut_rd,
                        cmsg_fds,
                        meta,
                        ..
                    } => {
                        let peer = *peer;
                        if count == 0 {
                            return 0;
                        }
                        if rx.is_empty() {
                            if std::mem::take(reset) {
                                return -ECONNRESET;
                            }
                            return if *shut_rd || !inodes.contains_key(&peer) {
                                0
                            } else {
                                -EAGAIN
                            };
                        }
                        let cap = count.min(stream_segment_limit(*rx_head, cmsg_fds));
                        let n = cap.min(rx.len());
                        let chunk: Vec<u8> = rx.iter().take(n).copied().collect();
                        if mmu.write_bytes(buf, &chunk).is_err() {
                            return -EFAULT;
                        }
                        let had = rx.len();
                        rx.drain(..n);
                        *rx_head += n as u64;
                        let unix = meta.as_ref().is_none_or(|m| m.domain != sockets::AF_INET);
                        self.socket_drained(peer, unix, had, rx.len());
                        let drop_fds = if cmsg_fds.front().is_some_and(|c| c.stream_off < *rx_head) {
                            cmsg_fds.pop_front().map(|c| c.fds)
                        } else {
                            None
                        };
                        drop(inodes);
                        if let Some(fds) = drop_fds {
                            for desc in fds {
                                self.drop_desc(desc);
                            }
                        }
                        n as i64
                    }
                    InodeKind::Pipe(pipe_buf) => {
                        if count == 0 {
                            return 0;
                        }
                        // one that has to wait is not over yet
                        if !(pipe_buf.is_empty() && has_writers && blocking) {
                            self.shared_files.wakes.sigio.note(ino, Io::PipeRead);
                        }
                        if pipe_buf.is_empty() {
                            return if has_writers { -EAGAIN } else { 0 };
                        }
                        let n = count.min(pipe_buf.len());
                        let chunk: Vec<u8> = pipe_buf.iter().take(n).copied().collect();
                        if mmu.write_bytes(buf, &chunk).is_err() {
                            return -EFAULT;
                        }
                        let was_full = pipe_buf.len() + PIPE_BUF > MAX_PIPE_BYTES;
                        pipe_buf.drain(..n);
                        // a writer is woken only if it had no room
                        if was_full && pipe_buf.len() + PIPE_BUF <= MAX_PIPE_BYTES {
                            self.shared_files.wakes.writers(ino);
                        }
                        n as i64
                    }
                    InodeKind::EventFd {
                        count: counter,
                        semaphore,
                    } => {
                        if count < 8 {
                            return -EINVAL;
                        }
                        if *counter == 0 {
                            return -EAGAIN;
                        }
                        let value = if *semaphore { 1 } else { *counter };
                        if mmu.write_bytes(buf, &value.to_le_bytes()).is_err() {
                            return -EFAULT;
                        }
                        *counter -= value;
                        self.shared_files.wakes.writers(ino);
                        8
                    }
                    InodeKind::Directory | InodeKind::HostDir(_) => -EISDIR,
                    InodeKind::Symlink(_) => -EBADF,
                }
            }
        }
    }

    fn sys_pread64(&mut self, fd: u64, buf: u64, count: u64, offset: u64, mmu: &mut Memory) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_WRONLY {
            return -EBADF;
        }
        if offset > i64::MAX as u64 {
            return -EINVAL;
        }
        let count = count.min(MAX_IO_CALL) as usize;
        let off = offset as usize;
        match file.kind {
            FileKind::Stdin => {
                if off >= self.stdin_data.len() {
                    return 0;
                }
                let avail = (self.stdin_data.len() - off).min(count);
                if mmu.write_bytes(buf, &self.stdin_data[off..off + avail]).is_err() {
                    return -EFAULT;
                }
                avail as i64
            }
            FileKind::Stdout
            | FileKind::Stderr
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => -ESPIPE,
            FileKind::Exe => {
                let Some(image) = &self.exe_image else {
                    return -EBADF;
                };
                if off >= image.len() {
                    return 0;
                }
                let avail = (image.len() - off).min(count);
                if mmu.write_bytes(buf, &image[off..off + avail]).is_err() {
                    return -EFAULT;
                }
                avail as i64
            }
            FileKind::Inode(ino) => {
                if let Some(data) = self.stream_bytes(ino, count) {
                    if mmu.write_bytes(buf, &data).is_err() {
                        return -EFAULT;
                    }
                    return count as i64;
                }
                let inodes = self.inodes();
                let Some(inode) = inodes.get(&ino) else {
                    return -EBADF;
                };
                match &inode.kind {
                    InodeKind::DevNull => 0,
                    InodeKind::ProcStat => {
                        let line = proc_stat_line(&self.exe, self.pid);
                        if off >= line.len() {
                            return 0;
                        }
                        let avail = (line.len() - off).min(count);
                        if mmu.write_bytes(buf, &line[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        avail as i64
                    }
                    InodeKind::ProcAuxv => {
                        if off >= self.auxv_data.len() {
                            return 0;
                        }
                        let avail = (self.auxv_data.len() - off).min(count);
                        if mmu.write_bytes(buf, &self.auxv_data[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        avail as i64
                    }
                    InodeKind::Regular(data) | InodeKind::HostFile(data) => {
                        if off >= data.len() {
                            return 0;
                        }
                        let avail = (data.len() - off).min(count);
                        if mmu.write_bytes(buf, &data[off..off + avail]).is_err() {
                            return -EFAULT;
                        }
                        avail as i64
                    }
                    InodeKind::Pipe(_)
                    | InodeKind::Socket { .. }
                    | InodeKind::Unconnected(_)
                    | InodeKind::EventFd { .. } => -ESPIPE,
                    InodeKind::SocketFile(_) => -EBADF,
                    // served by `stream_bytes` before the inodes are borrowed
                    InodeKind::Urandom | InodeKind::Zero => unreachable!(),
                    InodeKind::Directory | InodeKind::HostDir(_) => -EISDIR,
                    InodeKind::Symlink(_) => -EBADF,
                }
            }
        }
    }

    fn sys_readv(&mut self, fd: u64, iov: u64, cnt: u64, mmu: &mut Memory) -> i64 {
        if cnt > MAX_IOV {
            return -EINVAL;
        }
        if let Some(FileKind::TimerFd(id)) = self.fd_kind(fd) {
            return self.timerfd_readv(id, iov, cnt, mmu);
        }
        // one `readv` of a socket is one receive, however many buffers it fills
        if let Ok((ino, datagram)) = self.socket_of(fd) {
            let mut bufs = Vec::new();
            for i in 0..cnt {
                let (Ok(base), Ok(len)) = (
                    mmu.read_u64(iov.wrapping_add(i * 16)),
                    mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
                ) else {
                    return -EFAULT;
                };
                bufs.push((base, len));
            }
            if bufs.iter().all(|&(_, len)| len == 0) {
                return 0;
            }
            if datagram {
                return self.recv_datagram(fd, ino, &bufs, 0, mmu);
            }
            let (got, fds) = self.recv_stream_iov(ino, &bufs, 0, mmu);
            for desc in fds.into_iter().flatten() {
                self.drop_desc(desc);
            }
            return got;
        }
        let mut total = 0i64;
        for i in 0..cnt {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(iov.wrapping_add(i * 16)),
                mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
            ) else {
                return -EFAULT;
            };
            if len == 0 {
                continue;
            }
            let n = self.sys_read(fd, base, len, mmu);
            if n < 0 {
                return if total > 0 { total } else { n };
            }
            total += n;
            // one `readv` of an eventfd reads its counter once
            if (n as u64) < len || self.is_eventfd(fd) {
                break;
            }
        }
        total
    }

    fn sys_write(&mut self, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> i64 {
        let (fd, buf, count) = (a[0], a[1], a[2].min(MAX_IO_CALL));
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        let mut data = vec![0u8; count as usize];
        if mmu.read_bytes(buf, &mut data).is_err() {
            return -EFAULT;
        }
        self.write_waiting(fd32, &data, out)
    }

    /// `write_data`, going on as Linux does when a blocking pipe or stream socket takes only part: the call answers
    /// `EAGAIN` to wait, and its retry puts in the rest, until all of it is in.
    fn write_waiting(&mut self, fd32: u32, data: &[u8], out: &mut dyn Output) -> i64 {
        let desc = self.files.get(&fd32).map(|f| f.desc);
        let done = match self.write_done.remove(&self.current_tid) {
            None => 0,
            // another thread gave the number to another file while the call waited: nothing more goes anywhere
            Some(blocked) if Some(blocked.desc) != desc => return blocked.done as i64,
            Some(blocked) => blocked.done.min(data.len()),
        };
        let n = self.write_data(fd32, &data[done..], out);
        let waits = self.is_blocking_stream(u64::from(fd32))
            && matches!(self.file_of(fd32).map(|f| f.kind), Some(FileKind::Inode(ino)) if matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(InodeKind::Pipe(_) | InodeKind::Socket { dgram: None, .. })
            ));
        if n < 0 {
            if done == 0 {
                return n;
            }
            if n == -EAGAIN && waits {
                self.block_write(desc, done);
                return n;
            }
            let is_dgram = matches!(
                self.file_of(fd32).map(|f| f.kind),
                Some(FileKind::Inode(ino)) if matches!(
                    self.inodes().get(&ino).map(|i| &i.kind),
                    Some(InodeKind::Socket { dgram: Some(_), .. })
                )
            );
            self.reader_left = n == -EPIPE && !is_dgram;
            return done as i64;
        }
        let total = done + n as usize;
        if waits && total < data.len() {
            self.block_write(desc, total);
            self.wrote_part |= n > 0;
            return -EAGAIN;
        }
        total as i64
    }

    fn block_write(&mut self, desc: Option<u64>, done: usize) {
        if let Some(desc) = desc {
            self.write_done.insert(self.current_tid, BlockedWrite { done, desc });
        }
    }

    /// The outcome of a `write`, `writev` or send. A blocked one that runs again may be refused before it reaches
    /// `write_waiting` (its descriptor closed, its buffer unmapped): it then answers what it had sent, and leaves
    /// nothing to be taken from the thread's next write.
    fn end_blocked_write(&mut self, outcome: Outcome) -> Outcome {
        if outcome != Outcome::Return(-EAGAIN)
            && let Some(blocked) = self.write_done.remove(&self.current_tid)
        {
            return Outcome::Return(blocked.done as i64);
        }
        outcome
    }

    /// Writes `data` to descriptor `fd32` at its file offset (or the end, with `O_APPEND`). Shared by `write`
    /// and `writev`, so both reach every kind of open file: standard output and error (also through a
    /// `dup`), `/dev/null` and scratch files.
    fn write_data(&mut self, fd32: u32, data: &[u8], out: &mut dyn Output) -> i64 {
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        let count = data.len() as u64;
        let blocking = file.flags & O_NONBLOCK == 0;
        match file.kind {
            FileKind::Stdin => -EBADF,
            FileKind::Exe => -EBADF,
            FileKind::Stdout => {
                out.write(1, data);
                count as i64
            }
            FileKind::Stderr => {
                out.write(2, data);
                count as i64
            }
            FileKind::TimerFd(_) | FileKind::SignalFd(_) | FileKind::Epoll(_) => -EINVAL,
            FileKind::PidFd(_) => -EINVAL,
            FileKind::Inode(ino) => {
                let is_append = file.flags & O_APPEND != 0;
                let cur_offset = file.offset;
                let total_scratch = self.total_scratch_bytes();
                let has_readers = self.pipe_has_readers(ino);
                let mut inodes = self.inodes_mut();
                let Some(inode) = inodes.get_mut(&ino) else {
                    return -EBADF;
                };
                match &mut inode.kind {
                    InodeKind::DevNull | InodeKind::Urandom | InodeKind::Zero => count as i64,
                    InodeKind::ProcAuxv => -EACCES,
                    // the guest is root, so the open worked; a proc file with no write handler says EINVAL
                    InodeKind::ProcStat => -EINVAL,
                    InodeKind::Unconnected(u) => sockets::no_peer_error(u.meta.domain, true),
                    InodeKind::SocketFile(_) => -EBADF,
                    InodeKind::Socket {
                        peer,
                        dgram,
                        shut_wr,
                        reset,
                        meta,
                        ..
                    } => {
                        let (peer, datagram, shut_wr) = (*peer, dgram.is_some(), *shut_wr);
                        let tcp = meta.as_ref().is_some_and(|m| m.domain == sockets::AF_INET);
                        if shut_wr {
                            if let Some(m) = meta {
                                m.broken = false;
                            }
                            return -EPIPE;
                        }
                        // a TCP connection that was reset says so once
                        if tcp && std::mem::take(reset) {
                            return -ECONNRESET;
                        }
                        if datagram && data.len() > MAX_DGRAM {
                            return -EMSGSIZE;
                        }
                        let Some(InodeKind::Socket {
                            rx,
                            dgram: queue,
                            cmsg_fds,
                            shut_rd: peer_shut_rd,
                            ..
                        }) = inodes.get_mut(&peer).map(|i| &mut i.kind)
                        else {
                            if !datagram {
                                // TCP takes the first send after the peer closed: the reset comes back after it
                                if let Some(InodeKind::Socket { meta: Some(m), .. }) =
                                    inodes.get_mut(&ino).map(|i| &mut i.kind)
                                    && m.domain == sockets::AF_INET
                                    && !std::mem::replace(&mut m.sent_to_closed, true)
                                {
                                    m.broken = true;
                                    self.shared_files.wakes.both(ino);
                                    return data.len() as i64;
                                }
                                if let Some(InodeKind::Socket { meta: Some(m), .. }) =
                                    inodes.get_mut(&ino).map(|i| &mut i.kind)
                                {
                                    m.broken = false;
                                }
                                return -EPIPE;
                            }
                            // Linux wakes the sender of a datagram it could not deliver, as it does one delivered
                            self.shared_files.wakes.writers(ino);
                            let Some(InodeKind::Socket { dgram: Some(own), .. }) =
                                inodes.get_mut(&ino).map(|i| &mut i.kind)
                            else {
                                return -EBADF;
                            };
                            return if std::mem::replace(&mut own.refused, true) {
                                -ENOTCONN
                            } else {
                                -ECONNREFUSED
                            };
                        };
                        if let Some(queue) = queue {
                            if *peer_shut_rd {
                                self.shared_files.wakes.writers(ino);
                                return -EPIPE;
                            }
                            if queue.lens.len() >= MAX_QUEUED_DGRAMS || rx.len() + data.len() > MAX_DGRAM {
                                self.shared_files.wakes.sigio.found_full(ino);
                                return -EAGAIN;
                            }
                            if total_scratch + data.len() > MAX_TOTAL_SCRATCH_BYTES {
                                return -ENOSPC;
                            }
                            rx.extend(data);
                            queue.lens.push_back(data.len());
                            cmsg_fds.push_back(CmsgFds {
                                stream_off: 0,
                                end: 0,
                                fds: Vec::new(),
                            });
                            self.shared_files.wakes.readers(peer);
                            return data.len() as i64;
                        }
                        if data.is_empty() {
                            return 0;
                        }
                        let avail = MAX_PIPE_BYTES.saturating_sub(rx.len());
                        if avail < room_needed(data.len(), false) {
                            self.shared_files.wakes.sigio.found_full(ino);
                            return -EAGAIN;
                        }
                        let n = data.len().min(avail);
                        if n < data.len() {
                            self.shared_files.wakes.sigio.found_full(ino);
                        }
                        if total_scratch + n > MAX_TOTAL_SCRATCH_BYTES {
                            return -ENOSPC;
                        }
                        rx.extend(&data[..n]);
                        self.shared_files.wakes.readers(peer);
                        n as i64
                    }
                    InodeKind::Directory | InodeKind::HostDir(_) => -EISDIR,
                    InodeKind::Symlink(_) => -EBADF,
                    InodeKind::HostFile(_) => -EBADF,
                    InodeKind::EventFd { count: counter, .. } => {
                        let Some(&add) = data.first_chunk::<8>() else {
                            return -EINVAL;
                        };
                        let add = u64::from_le_bytes(add);
                        if add == u64::MAX {
                            return -EINVAL;
                        }
                        // the counter stops at u64::MAX - 1; a blocking writer is not made to wait
                        if add >= u64::MAX - *counter {
                            return -EAGAIN;
                        }
                        *counter += add;
                        self.shared_files.wakes.readers(ino);
                        8
                    }
                    InodeKind::Pipe(pipe_buf) => {
                        // an empty write succeeds even with no reader
                        if data.is_empty() {
                            return 0;
                        }
                        if !has_readers {
                            return -EPIPE;
                        }
                        let avail = MAX_PIPE_BYTES.saturating_sub(pipe_buf.len());
                        let no_room = avail < room_needed(data.len(), true);
                        // one that has to wait is not over yet
                        if !(no_room && blocking) {
                            self.shared_files.wakes.sigio.note(ino, Io::PipeWrite);
                        }
                        if no_room {
                            return -EAGAIN;
                        }
                        let n = data.len().min(avail);
                        if total_scratch + n > MAX_TOTAL_SCRATCH_BYTES {
                            return -ENOSPC;
                        }
                        pipe_buf.extend(&data[..n]);
                        self.shared_files.wakes.readers(ino);
                        n as i64
                    }
                    InodeKind::Regular(content) => {
                        if count > 0 {
                            inode.times.wrote();
                        }
                        let write_at = if is_append { content.len() as u64 } else { cur_offset };
                        let Some(new_end) = write_at.checked_add(count) else {
                            return -EFBIG;
                        };
                        if new_end as usize > MAX_FILE_BYTES {
                            return -EFBIG;
                        }
                        let cur_len = content.len();
                        let growth = (new_end as usize).saturating_sub(cur_len);
                        if total_scratch + growth > MAX_TOTAL_SCRATCH_BYTES {
                            return -ENOSPC;
                        }
                        if (write_at as usize) > cur_len {
                            content.resize(write_at as usize, 0);
                        }
                        if (new_end as usize) > content.len() {
                            content.resize(new_end as usize, 0);
                        }
                        content[write_at as usize..new_end as usize].copy_from_slice(data);
                        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset = new_end;
                        count as i64
                    }
                }
            }
        }
    }

    fn sys_pwrite64(&mut self, fd: u64, buf: u64, count: u64, offset: u64, mmu: &mut Memory) -> i64 {
        let count = count.min(MAX_IO_CALL);
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        if offset > i64::MAX as u64 {
            return -EINVAL;
        }
        let mut data = vec![0u8; count as usize];
        if mmu.read_bytes(buf, &mut data).is_err() {
            return -EFAULT;
        }
        match file.kind {
            FileKind::Stdin => -EBADF,
            FileKind::Stdout
            | FileKind::Stderr
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => -ESPIPE,
            FileKind::Exe => -EBADF,
            FileKind::Inode(ino) => {
                let total_scratch = self.total_scratch_bytes();
                let mut inodes = self.inodes_mut();
                let Some(inode) = inodes.get_mut(&ino) else {
                    return -EBADF;
                };
                match &mut inode.kind {
                    InodeKind::DevNull | InodeKind::Urandom | InodeKind::Zero => count as i64,
                    InodeKind::ProcAuxv => -EACCES,
                    // the guest is root, so the open worked; a proc file with no write handler says EINVAL
                    InodeKind::ProcStat => -EINVAL,
                    InodeKind::Socket { .. } | InodeKind::Unconnected(_) | InodeKind::EventFd { .. } => -ESPIPE,
                    InodeKind::SocketFile(_) => -EBADF,
                    InodeKind::Directory | InodeKind::HostDir(_) => -EISDIR,
                    InodeKind::Symlink(_) => -EBADF,
                    InodeKind::HostFile(_) => -EBADF,
                    InodeKind::Pipe(_) => -ESPIPE,
                    InodeKind::Regular(content) => {
                        let write_at = offset;
                        let Some(new_end) = write_at.checked_add(count) else {
                            return -EFBIG;
                        };
                        if new_end as usize > MAX_FILE_BYTES {
                            return -EFBIG;
                        }
                        let cur_len = content.len();
                        let growth = (new_end as usize).saturating_sub(cur_len);
                        if total_scratch + growth > MAX_TOTAL_SCRATCH_BYTES {
                            return -ENOSPC;
                        }
                        if (write_at as usize) > cur_len {
                            content.resize(write_at as usize, 0);
                        }
                        if (new_end as usize) > content.len() {
                            content.resize(new_end as usize, 0);
                        }
                        content[write_at as usize..new_end as usize].copy_from_slice(&data);
                        if count > 0 {
                            inode.times.wrote();
                        }
                        count as i64
                    }
                }
            }
        }
    }

    fn sys_copy_file_range(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        self.copy_range(a[0], a[1], a[2], a[3], a[4], a[5], false, mmu)
    }

    /// `sendfile(out_fd, in_fd, offset*, count)`: the same copy as `copy_file_range` between two files, with the
    /// output at its own position and an optional input offset. Anything that is not a file (a pipe, a terminal)
    /// stays EINVAL so callers copy with read/write as before.
    fn sys_sendfile(&mut self, out_fd: u64, in_fd: u64, off_ptr: u64, count: u64, mmu: &mut Memory) -> i64 {
        self.copy_range(in_fd, off_ptr, out_fd, 0, count, 0, true, mmu)
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_range(
        &mut self,
        fd_in: u64,
        off_in_ptr: u64,
        fd_out: u64,
        off_out_ptr: u64,
        len: u64,
        flags: u64,
        sendfile: bool,
        mmu: &mut Memory,
    ) -> i64 {
        if flags != 0 {
            return -EINVAL;
        }
        let (Ok(in_fd32), Ok(out_fd32)) = (u32::try_from(fd_in), u32::try_from(fd_out)) else {
            return -EBADF;
        };
        let (Some(in_file), Some(out_file)) = (self.file_of(in_fd32), self.file_of(out_fd32)) else {
            return -EBADF;
        };
        // Check inode types before access-mode flags so a directory fd_out (opened O_RDONLY) yields EISDIR, not EBADF.
        // Cross-filesystem copy from --root (HostFile) to scratch (Regular) is allowed (Linux 5.3+, used by GNU cp).
        let in_ino = match in_file.kind {
            FileKind::Inode(ino) => match self.inodes().get(&ino).map(|i| &i.kind) {
                Some(InodeKind::Regular(_) | InodeKind::HostFile(_)) => ino,
                // sendfile reads through the page cache, which a directory has none of: EINVAL, not EISDIR
                Some(InodeKind::Directory | InodeKind::HostDir(_)) => return if sendfile { -EINVAL } else { -EISDIR },
                Some(_) => return -EINVAL,
                None => return -EBADF,
            },
            FileKind::Stdin
            | FileKind::Stdout
            | FileKind::Stderr
            | FileKind::Exe
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => {
                return -EINVAL;
            }
        };
        let out_ino = match out_file.kind {
            FileKind::Inode(ino) => match self.inodes().get(&ino).map(|i| &i.kind) {
                Some(InodeKind::Regular(_)) => ino,
                Some(InodeKind::Directory | InodeKind::HostDir(_)) => return -EISDIR,
                Some(InodeKind::HostFile(_)) => return -EBADF,
                Some(_) => return -EINVAL,
                None => return -EBADF,
            },
            FileKind::Stdin
            | FileKind::Stdout
            | FileKind::Stderr
            | FileKind::Exe
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => {
                return -EINVAL;
            }
        };
        if in_file.flags & O_ACCMODE == O_WRONLY || out_file.flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        if out_file.flags & O_APPEND != 0 {
            // copy_file_range says EBADF for an append-mode output, sendfile says EINVAL (checked on the chip)
            return if sendfile { -EINVAL } else { -EBADF };
        }
        let in_off = if off_in_ptr != 0 {
            let Ok(v) = mmu.read_u64(off_in_ptr) else {
                return -EFAULT;
            };
            if (v as i64) < 0 {
                return -EINVAL;
            }
            v
        } else {
            in_file.offset
        };
        let out_off = if off_out_ptr != 0 {
            let Ok(v) = mmu.read_u64(off_out_ptr) else {
                return -EFAULT;
            };
            if (v as i64) < 0 {
                return -EINVAL;
            }
            v
        } else {
            out_file.offset
        };
        if len == 0 {
            return 0;
        }
        let src_len = match &self.inodes()[&in_ino].kind {
            InodeKind::Regular(d) | InodeKind::HostFile(d) => d.len() as u64,
            _ => unreachable!(),
        };
        if in_off >= src_len {
            return 0;
        }
        let avail = src_len - in_off;
        let n = len.min(avail).min(MAX_IO_CALL);
        if in_off.checked_add(n).is_none_or(|end| end > i64::MAX as u64)
            || out_off.checked_add(n).is_none_or(|end| end > i64::MAX as u64)
        {
            return -EOVERFLOW;
        }
        // sendfile may copy a file onto itself, overlapping; copy_file_range may not
        if !sendfile && in_ino == out_ino && in_off < out_off.saturating_add(n) && out_off < in_off.saturating_add(n) {
            return -EINVAL;
        }
        let new_end = out_off + n;
        if new_end as usize > MAX_FILE_BYTES {
            return -EFBIG;
        }
        let total_scratch = self.total_scratch_bytes();
        let cur_out_len = match &self.inodes()[&out_ino].kind {
            InodeKind::Regular(d) => d.len(),
            _ => unreachable!(),
        };
        let growth = (new_end as usize).saturating_sub(cur_out_len);
        if total_scratch + growth > MAX_TOTAL_SCRATCH_BYTES {
            return -ENOSPC;
        }
        let copied = match &self.inodes()[&in_ino].kind {
            InodeKind::Regular(d) | InodeKind::HostFile(d) => d[in_off as usize..(in_off + n) as usize].to_vec(),
            _ => unreachable!(),
        };
        if off_in_ptr != 0 && mmu.write_u64(off_in_ptr, in_off + n).is_err() {
            return -EFAULT;
        }
        if off_out_ptr != 0 && mmu.write_u64(off_out_ptr, out_off + n).is_err() {
            if off_in_ptr != 0 {
                let _ = mmu.write_u64(off_in_ptr, in_off);
            }
            return -EFAULT;
        }
        if let Some(inode) = self.inodes_mut().get_mut(&out_ino)
            && let InodeKind::Regular(dst) = &mut inode.kind
        {
            if (new_end as usize) > dst.len() {
                dst.resize(new_end as usize, 0);
            }
            dst[out_off as usize..new_end as usize].copy_from_slice(&copied);
            inode.times.wrote();
        }
        if off_in_ptr == 0 {
            desc_mut(&self.files, &mut self.descs_mut(), in_fd32).unwrap().offset = in_off + n;
        }
        if off_out_ptr == 0 {
            desc_mut(&self.files, &mut self.descs_mut(), out_fd32).unwrap().offset = out_off + n;
        }
        n as i64
    }

    fn sys_fadvise64(&self, fd: u64, _offset: u64, len: u64, advice: u64) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if let FileKind::Inode(ino) = file.kind
            && matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Pipe(_)))
        {
            return -ESPIPE;
        }
        if (len as i64) < 0 || (advice as u32) > 5 {
            return -EINVAL;
        }
        0
    }

    fn sys_mincore(&self, addr: u64, length: u64, vec_ptr: u64, mmu: &mut Memory) -> i64 {
        if addr & (PAGE - 1) != 0 {
            return -EINVAL;
        }
        if length == 0 {
            return 0;
        }
        let aligned = align_up(length);
        if aligned == 0 || aligned < length || aligned > MAX_MMAP_CALL {
            return -ENOMEM;
        }
        let Some(end) = addr.checked_add(aligned) else {
            return -ENOMEM;
        };
        let mut out = Vec::with_capacity((aligned / PAGE) as usize);
        let mut page = addr;
        while page < end {
            if mmu.is_mapped(page) {
                out.push(1u8);
            } else if self.mappings.iter().any(|m| page >= m.start && page < m.end) {
                out.push(0u8);
            } else {
                return -ENOMEM;
            }
            page += PAGE;
        }
        if mmu.write_bytes(vec_ptr, &out).is_err() {
            return -EFAULT;
        }
        0
    }

    fn sys_sysinfo(&self, info_ptr: u64, mmu: &mut Memory) -> i64 {
        let mut buf = [0u8; 112];
        let freeram = TOTAL_RAM.saturating_sub(self.mmap_total);
        buf[0..8].copy_from_slice(&1i64.to_le_bytes()); // uptime
        buf[32..40].copy_from_slice(&TOTAL_RAM.to_le_bytes()); // totalram
        buf[40..48].copy_from_slice(&freeram.to_le_bytes()); // freeram
        buf[80..82].copy_from_slice(&1u16.to_le_bytes()); // procs
        buf[104..108].copy_from_slice(&1u32.to_le_bytes()); // mem_unit
        if mmu.write_bytes(info_ptr, &buf).is_err() {
            return -EFAULT;
        }
        0
    }

    fn sys_lseek(&mut self, fd: u64, offset: i64, whence: u64) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        let cur = file.offset as i64;
        let len = match file.kind {
            FileKind::Stdin => self.stdin_data.len() as i64,
            FileKind::Stdout | FileKind::Stderr => return -ESPIPE,
            FileKind::TimerFd(_) | FileKind::Epoll(_) => return 0,
            // `noop_llseek`, after the syscall's own check of `whence`
            FileKind::SignalFd(_) if whence > 4 => return -EINVAL,
            FileKind::SignalFd(_) => return 0,
            FileKind::PidFd(_) => return -ESPIPE,
            FileKind::Exe => self.exe_image.as_ref().map_or(0, |i| i.len()) as i64,
            FileKind::Inode(ino) => {
                let inodes = self.inodes();
                let Some(inode) = inodes.get(&ino) else {
                    return -EBADF;
                };
                match &inode.kind {
                    // Character devices answer SEEK_DATA/SEEK_HOLE with 0 and keep offset 0, as Linux does
                    InodeKind::DevNull if matches!(whence, SEEK_DATA | SEEK_HOLE) => return 0,
                    InodeKind::DevNull => 0,
                    InodeKind::Pipe(_) | InodeKind::Socket { .. } | InodeKind::Unconnected(_) => return -ESPIPE,
                    InodeKind::SocketFile(_) => return -EBADF,
                    InodeKind::Urandom | InodeKind::Zero | InodeKind::EventFd { .. } => return 0,
                    InodeKind::ProcAuxv => self.auxv_data.len() as i64,
                    // a proc file that is generated on read has no end to seek from
                    InodeKind::ProcStat if whence == 2 => return -EINVAL, // 2 is SEEK_END
                    InodeKind::ProcStat => 0,
                    InodeKind::Regular(d) | InodeKind::HostFile(d) => d.len() as i64,
                    InodeKind::Directory | InodeKind::HostDir(_) if matches!(whence, SEEK_DATA | SEEK_HOLE) => {
                        return -EINVAL;
                    }
                    InodeKind::Directory | InodeKind::HostDir(_) => 4096,
                    InodeKind::Symlink(_) => return -EINVAL,
                }
            }
        };
        let new_offset = match whence {
            0 => offset,
            1 => cur.checked_add(offset).unwrap_or(-1),
            2 => len.checked_add(offset).unwrap_or(-1),
            // Files are never sparse here: all of `[0, len)` is data and the only hole is the one at the end. A
            // negative offset is `ENXIO` too, as on the reference.
            SEEK_DATA | SEEK_HOLE => {
                if offset < 0 || offset >= len {
                    return -ENXIO;
                }
                if whence == SEEK_DATA { offset } else { len }
            }
            _ => return -EINVAL,
        };
        if new_offset < 0 {
            return -EINVAL;
        }
        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset = new_offset as u64;
        new_offset
    }

    fn sys_ftruncate(&mut self, fd: u64, length: u64) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_RDONLY {
            return -EINVAL;
        }
        let ino = match file.kind {
            FileKind::Inode(ino) => ino,
            _ => return -EINVAL,
        };
        if length as usize > MAX_FILE_BYTES {
            return -EFBIG;
        }
        let total_scratch = self.total_scratch_bytes();
        let mut inodes = self.inodes_mut();
        let Some(inode) = inodes.get_mut(&ino) else {
            return -EBADF;
        };
        let InodeKind::Regular(data) = &mut inode.kind else {
            return -EINVAL;
        };
        let cur_len = data.len();
        if length as usize > cur_len {
            let growth = length as usize - cur_len;
            if total_scratch + growth > MAX_TOTAL_SCRATCH_BYTES {
                return -ENOSPC;
            }
        }
        data.resize(length as usize, 0);
        inode.times.wrote();
        0
    }

    /// `truncate` is an open for writing, `ftruncate` and a close, so path errors match `openat`'s.
    fn sys_truncate(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        const AT_FDCWD: i64 = -100;
        if (a[1] as i64) < 0 {
            return -EINVAL;
        }
        let fd = self.sys_openat([AT_FDCWD as u64, a[0], u64::from(O_WRONLY), 0, 0, 0], mmu);
        if fd < 0 {
            return fd;
        }
        let ret = self.sys_ftruncate(fd as u64, a[1]);
        self.close_fd(fd as u32);
        ret
    }

    fn sys_fallocate(&mut self, fd: u64, mode: u64, offset: i64, len: i64) -> i64 {
        const KEEP_SIZE: u64 = 1;
        const PUNCH_HOLE: u64 = 2;
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        let (flags, kind) = (file.flags, file.kind);
        if offset < 0 || len <= 0 {
            return -EINVAL;
        }
        // Modes 0, KEEP_SIZE and PUNCH_HOLE|KEEP_SIZE; collapse, zero and insert range are refused.
        if !matches!(mode, 0 | KEEP_SIZE) && mode != PUNCH_HOLE | KEEP_SIZE {
            return -EOPNOTSUPP;
        }
        if flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        let FileKind::Inode(ino) = kind else { return -ENODEV };
        let total_scratch = self.total_scratch_bytes();
        let mut inodes = self.inodes_mut();
        let Some(inode) = inodes.get_mut(&ino) else {
            return -EBADF;
        };
        let data = match &mut inode.kind {
            InodeKind::Regular(data) => data,
            InodeKind::Pipe(_) => return -ESPIPE,
            _ => return -ENODEV,
        };
        let Some(end) = offset.checked_add(len) else {
            return -EFBIG;
        };
        if mode & PUNCH_HOLE != 0 {
            let stop = (end as u64).min(data.len() as u64) as usize;
            let start = (offset as u64).min(stop as u64) as usize;
            data[start..stop].fill(0);
            inode.times.wrote();
        } else if mode == 0 {
            if end as u64 > MAX_FILE_BYTES as u64 {
                return -EFBIG;
            }
            let growth = (end as usize).saturating_sub(data.len());
            if growth > 0 {
                if total_scratch + growth > MAX_TOTAL_SCRATCH_BYTES {
                    return -ENOSPC;
                }
                data.resize(end as usize, 0);
                inode.times.wrote();
            }
        }
        0
    }

    /// `CLOSE_RANGE_UNSHARE` has no effect: guest threads keep sharing one descriptor table.
    fn sys_close_range(&mut self, first: u32, last: u32, flags: u32) -> i64 {
        const UNSHARE: u32 = 2;
        const CLOEXEC: u32 = 4;
        if flags & !(UNSHARE | CLOEXEC) != 0 || first > last {
            return -EINVAL;
        }
        let fds: Vec<u32> = self
            .files
            .keys()
            .copied()
            .filter(|fd| (first..=last).contains(fd))
            .collect();
        for fd in fds {
            if flags & CLOEXEC == 0 {
                self.close_fd(fd);
            } else if let Some(slot) = self.files.get_mut(&fd) {
                slot.cloexec = true;
            }
        }
        0
    }

    /// `FIONBIO`, `FIOCLEX` and `FIONCLEX` act on any open descriptor. Every other request, the terminal queries
    /// among them, is answered "not a tty", so stdio libraries choose full buffering.
    fn sys_ioctl(&mut self, fd: u64, request: u64, arg: u64, mmu: &mut Memory) -> i64 {
        const FIONBIO: u32 = 0x5421;
        const FIOASYNC: u32 = 0x5452;
        const FIONCLEX: u32 = 0x5450;
        const FIOCLEX: u32 = 0x5451;
        if !self.is_fd_open(fd) {
            return -EBADF;
        }
        // the request is a 32-bit number to the kernel
        match request as u32 {
            request @ (FIOCLEX | FIONCLEX) => self.sys_fcntl(fd, 2, u64::from(request == FIOCLEX), mmu),
            FIONBIO => {
                let mut value = [0; 4];
                if mmu.read_bytes(arg, &mut value).is_err() {
                    return -EFAULT;
                }
                let Some(slot) = u32::try_from(fd).ok().and_then(|fd| self.files.get(&fd).copied()) else {
                    return -EBADF;
                };
                if let Some(f) = self.descs_mut().get_mut(&slot.desc) {
                    f.flags = if value == [0; 4] {
                        f.flags & !O_NONBLOCK
                    } else {
                        f.flags | O_NONBLOCK
                    };
                }
                0
            }
            // not under `--cpu=native`, which delivers no `SIGIO`
            FIOASYNC if !mmu.has_arena() => {
                let Ok(value) = mmu.read_u32(arg) else { return -EFAULT };
                if self.set_async(fd, value != 0) { 0 } else { -ENOTTY }
            }
            _ => -ENOTTY,
        }
    }

    /// Turns `O_ASYNC` on or off for the open file description of `fd`. `false`: it is not a socket or pipe, and
    /// was asked to change.
    fn set_async(&mut self, fd: u64, on: bool) -> bool {
        let Some(slot) = u32::try_from(fd).ok().and_then(|fd| self.files.get(&fd).copied()) else {
            return false;
        };
        let Some((kind, flags)) = self.descs().get(&slot.desc).map(|f| (f.kind, f.flags)) else {
            return false;
        };
        if on == (flags & O_ASYNC != 0) {
            return true;
        }
        let FileKind::Inode(ino) = kind else { return false };
        if !self.takes_async(ino) {
            return false;
        }
        if let Some(f) = self.descs_mut().get_mut(&slot.desc) {
            f.flags ^= O_ASYNC;
        }
        if on {
            self.shared_files.wakes.sigio.turn_on(ino, slot.desc);
        } else {
            self.shared_files.wakes.sigio.turn_off(ino, slot.desc);
        }
        true
    }

    fn takes_async(&self, ino: u64) -> bool {
        matches!(
            self.inodes().get(&ino).map(|i| &i.kind),
            Some(InodeKind::Pipe(_) | InodeKind::Socket { .. } | InodeKind::Unconnected(_))
        )
    }

    /// The owner `F_SETOWN` or `F_SETOWN_EX` asks for. Whether it exists is the runner's to say.
    pub(super) fn owner_asked(&self, cmd: u64, arg: u64, mmu: &Memory) -> Result<Option<Owner>, i64> {
        const F_OWNER_TID: i32 = 0;
        const F_OWNER_PID: i32 = 1;
        const F_OWNER_PGRP: i32 = 2;
        let (kind, id) = if cmd == F_SETOWN {
            let who = arg as i32;
            match who {
                i32::MIN => return Err(-EINVAL),
                who if who < 0 => (F_OWNER_PGRP, -who),
                who => (F_OWNER_PID, who),
            }
        } else {
            let mut owner = [0u8; 8];
            mmu.read_bytes(arg, &mut owner).map_err(|_| -EFAULT)?;
            let [kind, id] = [0, 4].map(|at| i32::from_le_bytes(std::array::from_fn(|i| owner[at + i])));
            (kind, id)
        };
        // one thread as the owner is not modelled: its process is, when it names that
        let another_thread = kind == F_OWNER_TID && id != 0 && id as u32 != self.pid;
        if !matches!(kind, F_OWNER_TID | F_OWNER_PID | F_OWNER_PGRP) || another_thread {
            return Err(-EINVAL);
        }
        let id = u32::try_from(id).map_err(|_| -ESRCH)?;
        // no id is no owner, but which kind it was is still answered
        Ok(match kind {
            F_OWNER_TID if id == 0 => None,
            F_OWNER_PGRP => Some(Owner::Group(id)),
            _ => Some(Owner::Process(id)),
        })
    }

    pub(super) fn set_owner(&mut self, fd: u64, owner: Option<Owner>) -> i64 {
        let Some(slot) = u32::try_from(fd).ok().and_then(|fd| self.files.get(&fd).copied()) else {
            return -EBADF;
        };
        self.shared_files.wakes.sigio.set_owner(slot.desc, owner);
        0
    }

    /// The inode of the stream socket behind `fd`, if that is what is there and `O_ASYNC` is on for it.
    pub(super) fn signalled_stream_socket(&self, fd: u64) -> Option<u64> {
        self.socket_of(fd)
            .ok()
            .filter(|&(ino, datagram)| !datagram && self.shared_files.wakes.sigio.is_on(ino))
            .map(|(ino, _)| ino)
    }

    pub(super) fn pgid(&self) -> u32 {
        self.pgid
    }

    pub(super) fn io_signals_pending(&self) -> bool {
        self.shared_files.wakes.sigio.pending()
    }

    /// The owners `SIGIO` is due since the last call, each with the socket whose sleeping reader takes the data
    /// instead. Any process answers for all of them.
    pub(super) fn take_io_signals(&self) -> Vec<(Owner, Option<u64>)> {
        let sigio = &self.shared_files.wakes.sigio;
        let mut due = Vec::new();
        for (ino, io) in sigio.take() {
            let pipe = matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Pipe(_)));
            // a pipe is told of every read and write, not of the wakes a socket is told of
            if matches!(
                (pipe, io),
                (true, Io::Arrived | Io::Room) | (false, Io::PipeRead | Io::PipeWrite)
            ) {
                continue;
            }
            for desc in sigio.descs(ino) {
                let Some(access) = self.descs().get(&desc).map(|f| f.flags & O_ACCMODE) else {
                    continue;
                };
                if (io == Io::PipeRead && access == O_RDONLY) || (io == Io::PipeWrite && access == O_WRONLY) {
                    continue;
                }
                if let Some(owner) = sigio.owner(desc) {
                    due.push((owner, matches!(io, Io::Arrived | Io::HungUp).then_some(ino)));
                }
            }
        }
        due
    }

    fn sys_fcntl(&mut self, fd: u64, cmd: u64, arg: u64, mmu: &mut Memory) -> i64 {
        const F_GETLK: u64 = 5;
        const F_OFD_GETLK: u64 = 36;
        const F_RDLCK: i16 = 0;
        const F_WRLCK: i16 = 1;
        const F_UNLCK: i16 = 2;
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(slot) = self.files.get(&fd32).copied() else {
            return -EBADF;
        };
        match cmd {
            // F_DUPFD and F_DUPFD_CLOEXEC: another descriptor for the same open file description
            0 | 1030 if arg >= u64::from(NOFILE_LIMIT) => -EINVAL,
            0 | 1030 => match self.install_fd(slot.desc, cmd == 1030, arg as u32) {
                Ok(new_fd) => new_fd as i64,
                Err(e) => e,
            },
            // F_GETFD and F_SETFD: the descriptor's own flag
            1 => i64::from(slot.cloexec),
            2 => {
                if let Some(f) = self.files.get_mut(&fd32) {
                    f.cloexec = (arg & 1) != 0;
                }
                0
            }
            // F_GETFL and F_SETFL: the shared open file description's status flags
            3 => self.descs().get(&slot.desc).map_or(-EBADF, |f| f.flags as i64),
            4 => {
                if let Some(f) = self.descs_mut().get_mut(&slot.desc) {
                    let settable = O_APPEND | O_NONBLOCK;
                    f.flags = (f.flags & !settable) | (arg as u32 & settable);
                }
                // as Linux, silently left as it was where there is no such thing
                if !mmu.has_arena() {
                    self.set_async(fd, arg as u32 & O_ASYNC != 0);
                }
                0
            }
            // F_GETOWN and F_GETOWN_EX (`F_SETOWN` and `F_SETOWN_EX` are answered by the runner)
            9 => match self.shared_files.wakes.sigio.owner(slot.desc) {
                Some(Owner::Process(pid)) => i64::from(pid),
                Some(Owner::Group(group)) => -i64::from(group),
                None => 0,
            },
            16 => {
                let (kind, id) = match self.shared_files.wakes.sigio.owner(slot.desc) {
                    Some(Owner::Process(pid)) => (1u32, pid),
                    Some(Owner::Group(group)) => (2, group),
                    None => (0, 0),
                };
                let mut owner = [0u8; 8];
                owner[..4].copy_from_slice(&kind.to_le_bytes());
                owner[4..].copy_from_slice(&id.to_le_bytes());
                if mmu.write_bytes(arg, &owner).is_err() {
                    return -EFAULT;
                }
                0
            }
            // F_SETSIG: no signal but `SIGIO` is sent for a socket or pipe
            10 if arg != 0 && matches!(self.fd_kind(fd), Some(FileKind::Inode(ino)) if self.takes_async(ino)) => -EINVAL,
            // F_GETLK / F_OFD_GETLK: single-process guest has no external conflicting locks, so report
            // F_UNLCK in struct flock.l_type (required by SQLite and other lock probes).
            F_GETLK | F_OFD_GETLK => {
                let mut flock = [0u8; 32];
                if mmu.read_bytes(arg, &mut flock).is_err() {
                    return -EFAULT;
                }
                let l_type = i16::from_le_bytes([flock[0], flock[1]]);
                let l_whence = i16::from_le_bytes([flock[2], flock[3]]);
                let l_pid = i32::from_le_bytes([flock[24], flock[25], flock[26], flock[27]]);
                if !matches!(l_type, F_RDLCK | F_WRLCK) || !(0..=2).contains(&l_whence) {
                    return -EINVAL;
                }
                if cmd == F_OFD_GETLK && l_pid != 0 {
                    return -EINVAL;
                }
                if mmu.write_bytes(arg, &F_UNLCK.to_le_bytes()).is_err() {
                    return -EFAULT;
                }
                0
            }
            // Every other command number that Linux defines in `include/uapi/asm-generic/fcntl.h` and
            // `include/uapi/linux/fcntl.h` is accepted as a no-op: a single-process guest holds no external
            // locks, and the current behaviour for these returned 0. A number Linux does not define answers
            // EINVAL, as a real kernel does.
            6       // F_SETLK
            | 7     // F_SETLKW
            | 8     // F_SETOWN, which the runner answers for an open descriptor
            | 10    // F_SETSIG
            | 11    // F_GETSIG
            | 15    // F_SETOWN_EX, likewise
            | 17    // F_GETOWNER_UIDS
            | 37    // F_OFD_SETLK
            | 38    // F_OFD_SETLKW
            | 1024  // F_SETLEASE
            | 1025  // F_GETLEASE
            | 1026  // F_NOTIFY
            | 1027  // F_DUPFD_QUERY
            | 1029  // F_CANCELLK
            | 1031  // F_SETPIPE_SZ
            | 1032  // F_GETPIPE_SZ
            | 1033  // F_ADD_SEALS
            | 1034  // F_GET_SEALS
            | 1035  // F_GET_RW_HINT
            | 1036  // F_SET_RW_HINT
            | 1037  // F_GET_FILE_RW_HINT
            | 1038 => 0, // F_SET_FILE_RW_HINT
            _ => -EINVAL,
        }
    }

    /// `flock`: shared and exclusive locks held by open file descriptions, so `dup` shares one and two `open`s of
    /// one file conflict. A conflict answers `EAGAIN`; without `LOCK_NB` the runner parks the thread and retries.
    fn sys_flock(&mut self, fd: u64, op: u64) -> i64 {
        const LOCK_SH: u32 = 1;
        const LOCK_EX: u32 = 2;
        const LOCK_UN: u32 = 8;
        const LOCK_MAND: u32 = 32;
        const O_PATH: u32 = 0o10_000_000;
        let op = op as u32;
        // the kernel's order: `LOCK_MAND` is ignored before anything else, a bad operation before a bad `fd`
        if op & LOCK_MAND != 0 {
            return 0;
        }
        let want = match op & !LOCK_NB {
            LOCK_SH => Some(false),
            LOCK_EX => Some(true),
            LOCK_UN => None,
            _ => return -EINVAL,
        };
        let Some(slot) = u32::try_from(fd).ok().and_then(|fd| self.files.get(&fd)).copied() else {
            return -EBADF;
        };
        let Some(file) = self.shared_files.descs.borrow().get(&slot.desc).cloned() else {
            return -EBADF;
        };
        if file.flags & O_PATH != 0 {
            return -EBADF;
        }
        let kind = file.kind;
        let Some(exclusive) = want else {
            self.flocks_mut().remove(&slot.desc);
            return 0;
        };
        if self.flocks().get(&slot.desc) == Some(&exclusive) {
            return 0;
        }
        // as on Linux, converting drops the old lock first, so a refused conversion leaves none
        self.flocks_mut().remove(&slot.desc);
        let conflict = self
            .flocks()
            .iter()
            .any(|(d, &ex)| (ex || exclusive) && self.descs().get(d).is_some_and(|f| f.kind == kind));
        if conflict {
            return -EAGAIN;
        }
        self.flocks_mut().insert(slot.desc, exclusive);
        0
    }

    /// `getrandom`: the guest's xorshift stream. It starts from host entropy unless the run is
    /// `--deterministic`, which uses a fixed seed so runs replay byte for byte. Accepts
    /// GRND_NONBLOCK|GRND_RANDOM|GRND_INSECURE; other bits are EINVAL.
    fn sys_getrandom(&mut self, buf: u64, len: u64, flags: u64, mmu: &mut Memory) -> i64 {
        if flags & !0x7 != 0 {
            return -EINVAL;
        }
        let n = len.min(MAX_GETRANDOM);
        let data = random_bytes(&self.shared_files.rng, n as usize);
        if mmu.write_bytes(buf, &data).is_err() {
            return -EFAULT;
        }
        n as i64
    }

    /// Whether a file has no readiness of its own, so that Linux calls it readable and writable, whatever its open mode.
    fn is_always_ready(&self, kind: FileKind) -> bool {
        match kind {
            FileKind::Exe => true,
            FileKind::Inode(ino) => matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(
                    InodeKind::Regular(_)
                        | InodeKind::Directory
                        | InodeKind::HostFile(_)
                        | InodeKind::HostDir(_)
                        | InodeKind::ProcAuxv
                        | InodeKind::ProcStat
                        | InodeKind::DevNull
                        | InodeKind::Urandom
                        | InodeKind::Zero
                )
            ),
            _ => false,
        }
    }

    /// Whether `fd` counts as ready in `select`'s read, write and except sets.
    fn select_ready(&self, fd: u32) -> [bool; 3] {
        let Some(f) = self.file_of(fd) else {
            return [false; 3];
        };
        // Linux reports an `O_PATH` descriptor as invalid, which `select` counts in all three sets
        if f.flags & O_PATH != 0 {
            return [true; 3];
        }
        if self.is_always_ready(f.kind) {
            return [true, true, false];
        }
        // the write end of a pipe nobody reads is in error, which `select` reports as readable too
        let broken_pipe = matches!(f.kind, FileKind::Inode(ino)
            if f.flags & O_ACCMODE == O_WRONLY && matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Pipe(_)))
                && !self.pipe_has_readers(ino));
        let socket = self.socket_poll_flags(u64::from(fd));
        [
            broken_pipe || self.is_fd_readable(u64::from(fd)) || socket & (0x0008 | 0x0010) != 0,
            self.is_fd_writable(u64::from(fd)) || socket & 0x0008 != 0,
            false,
        ]
    }

    /// The ready bits among the wanted ones, and how many there are (`select`'s return value).
    fn select_scan(&self, n: u32, want: &[Vec<u64>; 3]) -> ([Vec<u64>; 3], i64) {
        let mut ready = [
            vec![0u64; want[0].len()],
            vec![0; want[0].len()],
            vec![0; want[0].len()],
        ];
        let mut count = 0;
        for fd in 0..n {
            let (word, bit) = (fd as usize / 64, 1u64 << (fd % 64));
            if want.iter().all(|set| set[word] & bit == 0) {
                continue;
            }
            for (k, is_ready) in self.select_ready(fd).into_iter().enumerate() {
                if is_ready && want[k][word] & bit != 0 {
                    ready[k][word] |= bit;
                    count += 1;
                }
            }
        }
        (ready, count)
    }

    /// Nanoseconds until the first armed timerfd in the read set expires, or until a `SIGALRM` for a signalfd in it;
    /// an epoll instance in the set counts with the timers and signalfds it watches.
    fn select_next_timer(&mut self, n: u32, read: &[u64]) -> Option<u128> {
        let mut first: Option<u128> = None;
        for fd in 0..n {
            if read[fd as usize / 64] & (1 << (fd % 64)) == 0 {
                continue;
            }
            let kind = self.file_of(fd).map(|f| f.kind);
            if let Some(FileKind::SignalFd(id)) = kind {
                first = first.into_iter().chain(self.signalfd_alarm(id)).min();
            }
            if let Some(FileKind::Epoll(id)) = kind {
                first = first.into_iter().chain(self.epoll_next_timer(id)).min();
            }
            let Some(FileKind::TimerFd(id)) = kind else {
                continue;
            };
            self.timerfd_sync(id);
            let Some(expiry) = self.timerfds().get(&id).and_then(|t| t.next_expiry_ns) else {
                continue;
            };
            let wait = expiry.saturating_sub(self.timerfd_now(id));
            first = Some(first.map_or(wait, |f| f.min(wait)));
        }
        first
    }

    /// `pselect6`, which is what `select` and `pselect` are on AArch64. With nothing ready it returns `EAGAIN` and
    /// the runner makes the thread wait, under the call's signal mask until a handled signal ends it with `EINTR`.
    fn sys_pselect6(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let expired = std::mem::take(&mut self.wait_expired);
        let [nfds, read_ptr, write_ptr, except_ptr, tmo_ptr, sig_ptr] = a;
        let fail = |e: i64| Outcome::Return(-e);
        let (mut mask_ptr, mut mask_len) = (0, 0);
        if sig_ptr != 0 {
            let (Ok(p), Ok(l)) = (mmu.read_u64(sig_ptr), mmu.read_u64(sig_ptr.wrapping_add(8))) else {
                return fail(EFAULT);
            };
            (mask_ptr, mask_len) = (p, l);
        }
        let mut timeout: Option<u128> = None;
        if tmo_ptr != 0 {
            let (Ok(sec), Ok(nsec)) = (mmu.read_u64(tmo_ptr), mmu.read_u64(tmo_ptr.wrapping_add(8))) else {
                return fail(EFAULT);
            };
            if (sec as i64) < 0 || nsec >= 1_000_000_000 {
                return fail(EINVAL);
            }
            timeout = Some(u128::from(sec) * 1_000_000_000 + u128::from(nsec));
        }
        let mut mask = None;
        if mask_ptr != 0 {
            if mask_len != 8 {
                return fail(EINVAL);
            }
            let Ok(m) = mmu.read_u64(mask_ptr) else {
                return fail(EFAULT);
            };
            mask = Some(m);
        }
        let n = nfds as i32;
        if n < 0 {
            return fail(EINVAL);
        }
        // Linux looks no further than its descriptor table: 64 entries until a higher descriptor is opened, then
        // 256 or the next power of two. Bits past it are neither read nor written.
        let table = match self.files.keys().next_back() {
            Some(&high) if high >= 64 => (high + 1).next_power_of_two().max(256),
            _ => 64,
        };
        let n = (n as u32).min(table);
        let words = n.div_ceil(64) as usize;
        let ptrs = [read_ptr, write_ptr, except_ptr];
        let mut want = [vec![0u64; words], vec![0; words], vec![0; words]];
        for (set, &ptr) in want.iter_mut().zip(&ptrs) {
            for (i, word) in set.iter_mut().enumerate() {
                if ptr != 0 {
                    let Ok(v) = mmu.read_u64(ptr.wrapping_add(i as u64 * 8)) else {
                        return fail(EFAULT);
                    };
                    *word = v;
                }
            }
        }
        for fd in 0..n {
            let (word, bit) = (fd as usize / 64, 1u64 << (fd % 64));
            if want.iter().any(|set| set[word] & bit != 0) && !self.files.contains_key(&fd) {
                return fail(EBADF);
            }
        }
        let (mut ready, mut count) = self.select_scan(n, &want);
        let mut waited = 0;
        let mut ended = None;
        if count == 0 && timeout != Some(0) {
            ended = self.wait_for_ready(mask, false);
            if ended.is_none() {
                let timer = self.select_next_timer(n, &want[0]);
                if !expired {
                    self.wait_timed = timeout.is_some() || timer.is_some();
                    self.wait_for = timer.into_iter().chain(timeout).min();
                    return fail(EAGAIN);
                }
                // no other thread can run: the first of the timer, an alarm and the timeout ends the wait
                let alarm = self.alarm_ending_ready_wait();
                let timeout_left = timeout.map(|t| self.wait_left.map_or(t, |left| t.min(left)));
                let Some(wait) = timer.into_iter().chain(alarm).chain(timeout_left).min() else {
                    self.wait_timed = false;
                    return fail(EAGAIN);
                };
                if let Some(stop) = self.wait_on_clock(wait, "asked select to wait") {
                    return stop;
                }
                if let Some(stop) = self.alarm_before_rescan() {
                    return stop;
                }
                // with what went by while other threads ran
                waited = wait + timeout.zip(timeout_left).map_or(0, |(whole, left)| whole - left);
                (ready, count) = self.select_scan(n, &want);
                // the time has passed, so only a signal that ends this wait still counts: nothing starts it over
                if count == 0 {
                    ended = self.wait_for_ready(mask, false).filter(|end| *end != Outcome::Restart);
                }
            }
        }
        match ended {
            None => {
                for (set, &ptr) in ready.iter().zip(&ptrs) {
                    let bytes: Vec<u8> = set.iter().flat_map(|w| w.to_le_bytes()).collect();
                    if ptr != 0 && mmu.write_bytes(ptr, &bytes).is_err() {
                        return fail(EFAULT);
                    }
                }
            }
            // an interrupted call leaves the sets as they were and still reports the time left
            Some(Outcome::Return(e)) if e == -EINTR => {}
            Some(other) => return other,
        }
        // the raw system call leaves the time not slept in the timeout; Linux ignores a failure to write it
        if let Some(limit) = timeout.filter(|&t| t != 0) {
            let timed_out = count == 0 && ended.is_none();
            let left = if timed_out { 0 } else { limit.saturating_sub(waited) };
            let mut ts = [0u8; 16];
            ts[0..8].copy_from_slice(&((left / 1_000_000_000) as u64).to_le_bytes());
            ts[8..16].copy_from_slice(&((left % 1_000_000_000) as u64).to_le_bytes());
            let _ = mmu.write_bytes(tmo_ptr, &ts);
        }
        ended.unwrap_or(Outcome::Return(count))
    }

    /// `signalfd4(fd, mask, sizemask, flags)`, with the kernel's errno order: a new signalfd for `fd` -1, else a new
    /// mask for the one `fd` names, whose flags stay. `SIGKILL` and `SIGSTOP` leave the mask without a word.
    fn sys_signalfd4(&mut self, a: [u64; 6], mmu: &Memory) -> Outcome {
        let [fd, mask_ptr, size, flags, ..] = a;
        let fail = |e: i64| Outcome::Return(-e);
        if size != 8 {
            return fail(EINVAL);
        }
        let Ok(mask) = mmu.read_u64(mask_ptr) else {
            return fail(EFAULT);
        };
        let flags = flags as u32;
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return fail(EINVAL);
        }
        let mask = mask & !UNBLOCKABLE;
        let fd = fd as i32;
        if fd == -1 {
            let id = self.shared_files.next_desc.get();
            let file = OpenFile {
                kind: FileKind::SignalFd(id),
                offset: 0,
                flags: O_RDWR | flags & O_NONBLOCK,
                dir: None,
                listed: None,
            };
            return match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
                Ok(fd) => {
                    self.signalfds_mut().insert(id, Rc::new(Cell::new(mask)));
                    Outcome::Return(i64::from(fd))
                }
                Err(e) => Outcome::Return(e),
            };
        }
        let Some(file) = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)) else {
            return fail(EBADF);
        };
        if file.flags & O_PATH != 0 {
            return fail(EBADF);
        }
        let FileKind::SignalFd(id) = file.kind else {
            return fail(EINVAL);
        };
        let Some(shared) = self.signalfds().get(&id).cloned() else {
            return fail(EINVAL);
        };
        // Linux wakes only the caller's own reads. One of another process would sleep on with the new mask, which is
        // not modelled. The other references are the map's and this function's.
        let here = (self.sigwaits.values())
            .filter(|w| matches!(w, SigWait::Read(read) if Rc::ptr_eq(&read.mask, &shared)))
            .count();
        if Rc::strong_count(&shared) > here + 2 {
            return Outcome::Unimplemented("signalfd4 changing the mask under another process's blocked read".into());
        }
        shared.set(mask);
        self.wake_signalfds();
        Outcome::Return(i64::from(fd))
    }

    pub(super) fn is_signalfd(&self, fd: u64) -> bool {
        matches!(self.fd_kind(fd), Some(FileKind::SignalFd(_)))
    }

    /// Whether any process of the run has a signalfd open.
    pub(super) fn has_signalfds(&self) -> bool {
        !self.signalfds().is_empty()
    }

    /// Whether `read`, `readv` or `preadv2` of `fd` is a signalfd read: of a signalfd, or a blocked one running again.
    fn reads_signalfd(&self, fd: u64) -> bool {
        matches!(self.sigwaits.get(&self.current_tid), Some(SigWait::Read(_))) || self.is_signalfd(fd)
    }

    /// `read`, `readv` and `preadv2` of a signalfd. A blocked one that runs again keeps the file and the buffers it
    /// started with.
    fn sys_signalfd_read(&mut self, nr: u64, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        if let Some(SigWait::Read(read)) = self.sigwaits.get(&self.current_tid) {
            let read = read.clone();
            return self.signalfd_read(read, false, mmu);
        }
        match self.new_signalfd_read(nr, a, mmu) {
            Ok((read, nonblock)) => self.signalfd_read(read, nonblock, mmu),
            Err(result) => Outcome::Return(result),
        }
    }

    /// The buffers of a signalfd read and whether it may wait, or the result of one that ends here.
    fn new_signalfd_read(&self, nr: u64, a: [u64; 6], mmu: &Memory) -> Result<(SignalRead, bool), i64> {
        let [fd, buf, len, offset, _, rwf] = a;
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)).ok_or(-EBADF)?;
        let FileKind::SignalFd(id) = file.kind else {
            return Err(-EINVAL);
        };
        let mask = self.signalfds().get(&id).cloned().ok_or(-EINVAL)?;
        let mut nonblock = file.flags & O_NONBLOCK != 0;
        if nr == SYS_PREADV2 && offset != u64::MAX {
            return Err(if offset > i64::MAX as u64 { -EINVAL } else { -ESPIPE });
        }
        if nr == SYS_READ {
            // `vfs_read` checks the whole buffer before the file sees the call
            if !access_ok(buf, len) {
                return Err(-EFAULT);
            }
            let bufs = vec![(buf, len.min(MAX_IO_CALL))];
            return Ok((SignalRead { mask, bufs }, nonblock));
        }
        let (iov, cnt) = (buf, len);
        if cnt > MAX_IOV {
            return Err(-EINVAL);
        }
        let mut bufs = Vec::new();
        for i in 0..cnt {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(iov.wrapping_add(i * 16)),
                mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
            ) else {
                return Err(-EFAULT);
            };
            if (len as i64) < 0 {
                return Err(-EINVAL);
            }
            bufs.push((base, len));
        }
        // `import_iovec` checks every buffer's address, used or not; a single one is cut to `MAX_RW_COUNT` first
        if let [(_, len)] = bufs.as_mut_slice() {
            *len = (*len).min(MAX_RW_COUNT);
        }
        if !bufs.iter().all(|&(base, len)| access_ok(base, len)) {
            return Err(-EFAULT);
        }
        for (_, len) in &mut bufs {
            *len = (*len).min(MAX_IO_CALL);
        }
        // with no room at all `readv` returns 0, where `read` is `EINVAL`
        if bufs.iter().all(|&(_, len)| len == 0) {
            return Err(0);
        }
        if nr == SYS_PREADV2 {
            let rwf = rwf as u32;
            if rwf & !RWF_KNOWN != 0 {
                return Err(-EOPNOTSUPP);
            }
            if rwf & RWF_APPEND != 0 && rwf & RWF_NOAPPEND != 0 {
                return Err(-EINVAL);
            }
            nonblock |= rwf & RWF_NOWAIT != 0;
        }
        Ok((SignalRead { mask, bufs }, nonblock))
    }

    /// How long until a `SIGALRM` for the signalfd `id` ([`Process::alarm_for_signalfd`]).
    fn signalfd_alarm(&self, id: u64) -> Option<u128> {
        let mask = self.signalfds().get(&id)?.get();
        self.alarm_for_signalfd(mask)
    }

    /// A `select` or `epoll` wait may have been for a `SIGALRM` that a signalfd reads: fires it, so that the look
    /// that follows finds it. `Some` ends the call.
    pub(super) fn alarm_before_rescan(&mut self) -> Option<Outcome> {
        if !self.itimer_due() {
            return None;
        }
        Some(self.fire_itimer()).filter(|fired| *fired != Outcome::Return(0))
    }

    /// The mask of the signalfd that `desc` is, if it is one.
    fn signalfd_mask(&self, desc: u64) -> Option<u64> {
        let FileKind::SignalFd(id) = self.descs().get(&desc)?.kind else {
            return None;
        };
        self.signalfds().get(&id).map(|mask| mask.get())
    }

    /// The descriptors a `pollfd` array names; a negative one is skipped, as `poll` does.
    fn polled_fds<'a>(fds: u64, nfds: u64, mmu: &'a Memory) -> impl Iterator<Item = u32> + 'a {
        (0..nfds.min(u64::from(NOFILE_LIMIT)))
            .filter_map(move |i| u32::try_from(mmu.read_u64(fds.wrapping_add(i * 8)).ok()? as i32).ok())
    }

    /// The epoll instances whose readiness an `epoll_pwait`, `ppoll` or `pselect6` call asks about.
    fn epolls_asked(&self, nr: u64, a: [u64; 6], mmu: &Memory) -> Vec<u64> {
        let epoll = |fd: u32| match self.file_of(fd)?.kind {
            FileKind::Epoll(id) => Some(id),
            _ => None,
        };
        match nr {
            SYS_EPOLL_PWAIT => epoll(a[0] as u32).into_iter().collect(),
            SYS_PPOLL => Self::polled_fds(a[0], a[1], mmu).filter_map(epoll).collect(),
            _ => {
                let in_a_set = |fd: u32| {
                    let (at, bit) = (u64::from(fd / 64) * 8, 1u64 << (fd % 64));
                    i64::from(fd) < i64::from(a[0] as i32)
                        && [a[1], a[2], a[3]]
                            .iter()
                            .any(|&set| set != 0 && mmu.read_u64(set.wrapping_add(at)).is_ok_and(|w| w & bit != 0))
                };
                (self.files.keys().copied().filter(|&fd| in_a_set(fd)))
                    .filter_map(epoll)
                    .collect()
            }
        }
    }

    /// Linux keeps a list of an epoll instance's ready watches, filled when one is added or a signal is sent and pruned
    /// by whoever looks and cannot read it, where this layer asks afresh what the calling thread can read. `Some` says
    /// that the call asks about a signalfd for which the two answers may differ.
    fn epoll_signalfd_unmodelled(&self, nr: u64, a: [u64; 6], mmu: &Memory) -> Option<&'static str> {
        if !self.has_signalfds() {
            return None;
        }
        for id in self.epolls_asked(nr, a, mmu) {
            let mut epolls = self.epolls_mut();
            for w in epolls.get_mut(&id).into_iter().flatten() {
                if w.spent || w.events & EPOLLIN == 0 {
                    continue;
                }
                let Some(mask) = self.signalfd_mask(w.desc) else {
                    continue;
                };
                let ready = self.signalfd_ready(mask);
                if w.pid != self.pid {
                    // Linux also ties the watch to the signals of the process that added it
                    w.seen_elsewhere = true;
                    if ready {
                        return Some("epoll of a signalfd that another process added to it");
                    }
                } else if ready && w.seen_elsewhere {
                    return Some("epoll of a signalfd that another process has asked about");
                } else if ready && self.had_threads && !self.process_signal_pending(mask) {
                    return Some("epoll of a signalfd readable only by a signal sent to a thread");
                }
            }
        }
        None
    }

    /// Whether a `pollfd` array names a signalfd, or an epoll instance that watches one.
    fn polls_signalfd(&self, fds: u64, nfds: u64, mmu: &Memory) -> bool {
        Self::polled_fds(fds, nfds, mmu).any(|fd| match self.file_of(fd).map(|f| f.kind) {
            Some(FileKind::SignalFd(_)) => true,
            Some(FileKind::Epoll(id)) => {
                (self.epolls().get(&id)).is_some_and(|list| list.iter().any(|w| self.signalfd_mask(w.desc).is_some()))
            }
            _ => false,
        })
    }

    /// Whether every descriptor a `pollfd` array names is a signalfd.
    fn polls_only_signalfds(&self, fds: u64, nfds: u64, mmu: &Memory) -> bool {
        Self::polled_fds(fds, nfds, mmu).all(|fd| self.is_signalfd(fd.into()))
    }

    fn sys_epoll_create1(&mut self, flags: u64) -> i64 {
        if flags & !u64::from(O_CLOEXEC) != 0 {
            return -EINVAL;
        }
        let id = self.shared_files.next_desc.get();
        let file = OpenFile {
            kind: FileKind::Epoll(id),
            offset: 0,
            flags: O_RDWR,
            dir: None,
            listed: None,
        };
        match self.alloc_fd(file, flags != 0, 0) {
            Ok(fd) => {
                self.epolls_mut().insert(id, Vec::new());
                i64::from(fd)
            }
            Err(e) => e,
        }
    }

    /// The epoll instance behind `fd`, or the errno-style result for a descriptor that is not one.
    fn epoll_id(&self, fd: u32) -> Result<u64, i64> {
        match self.file_of(fd).map(|f| f.kind) {
            Some(FileKind::Epoll(id)) => Ok(id),
            Some(_) => Err(-EINVAL),
            None => Err(-EBADF),
        }
    }

    /// Whether Linux lets `epoll` watch a file of this kind; regular files and directories have no `poll`.
    fn epoll_can_watch(&self, kind: FileKind) -> bool {
        match kind {
            FileKind::Inode(ino) => matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(
                    InodeKind::Pipe(_)
                        | InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                        | InodeKind::EventFd { .. }
                )
            ),
            FileKind::PidFd(_) => true,
            _ => true,
        }
    }

    /// `epoll_ctl(epfd, op, fd, event)`. An epoll instance inside another is refused with `EINVAL` and a note
    /// rather than imitated badly.
    fn sys_epoll_ctl(&mut self, a: [u64; 6], mmu: &Memory, out: &mut dyn Output) -> i64 {
        const ADD: i32 = 1;
        const DEL: i32 = 2;
        const MOD: i32 = 3;
        let (epfd, op, fd, ptr) = (a[0] as u32, a[1] as i32, a[2] as u32, a[3]);
        let (mut events, mut data) = (0, 0);
        if op != DEL {
            // `struct epoll_event` on AArch64: 32 bits of events, 4 of padding, 64 of data
            let (Ok(e), Ok(d)) = (mmu.read_u64(ptr), mmu.read_u64(ptr.wrapping_add(8))) else {
                return -EFAULT;
            };
            (events, data) = (e as u32, d);
        }
        let (Some(ep), Some(slot)) = (self.file_of(epfd), self.files.get(&fd).copied()) else {
            return -EBADF;
        };
        let ep = ep.kind;
        let Some(target) = self.descs().get(&slot.desc).map(|f| f.kind) else {
            return -EBADF;
        };
        if !self.epoll_can_watch(target) {
            return -EPERM;
        }
        let FileKind::Epoll(id) = ep else { return -EINVAL };
        if target == ep {
            return -EINVAL;
        }
        if op != DEL && matches!(target, FileKind::Epoll(_)) {
            if !self.warned_epoll {
                self.warned_epoll = true;
                out.write(
                    2,
                    b"[run-elf] guest asked epoll to watch another epoll instance, which is not supported; epoll_ctl returned EINVAL\n",
                );
            }
            return -EINVAL;
        }
        if op != DEL {
            match target {
                FileKind::Inode(ino) => self.shared_files.wakes.watch(ino),
                FileKind::PidFd(pid) => self.shared_files.wakes.watch_pid(pid),
                _ => {}
            }
        }
        // entries whose open file description is gone were removed by the last close
        for list in self.epolls_mut().values_mut() {
            list.retain(|w| self.descs().contains_key(&w.desc));
        }
        let total: usize = self.epolls().values().map(Vec::len).sum();
        let mut epolls = self.epolls_mut();
        let Some(list) = epolls.get_mut(&id) else {
            return -EINVAL;
        };
        let at = list.iter().position(|w| w.fd == fd && w.desc == slot.desc);
        let watch = EpollWatch {
            pid: self.pid,
            seen_elsewhere: false,
            fd,
            desc: slot.desc,
            events,
            data,
            spent: false,
            seen: None,
        };
        match (op, at) {
            (ADD, Some(_)) => return -EEXIST,
            (ADD, None) if total >= MAX_EPOLL_WATCHES => return -ENOSPC,
            (ADD, None) => list.push(watch),
            (MOD, Some(_)) if events & EPOLLEXCLUSIVE != 0 => return -EINVAL,
            (MOD, Some(i)) => {
                list[i] = EpollWatch {
                    pid: list[i].pid,
                    ..watch
                }
            }
            (DEL, Some(i)) => {
                list.remove(i);
            }
            (MOD | DEL, None) => return -ENOENT,
            _ => return -EINVAL,
        }
        0
    }

    /// What `epoll` finds true of `fd`: `ppoll`'s answer, plus the hang-up and error bits of pipes and sockets.
    fn epoll_state(&self, fd: u32) -> u32 {
        let fd64 = u64::from(fd);
        if let Some(pidfd) = self.pidfd_poll(fd64) {
            // a pidfd: EPOLLIN|EPOLLRDNORM once the target exited, EPOLLHUP once reaped, never EPOLLOUT
            let mut r = 0;
            if pidfd & 0x001 != 0 {
                r |= EPOLLIN;
            }
            if pidfd & 0x040 != 0 {
                r |= EPOLLRDNORM;
            }
            if pidfd & 0x010 != 0 {
                r |= EPOLLHUP;
            }
            return r;
        }
        let mut r = 0;
        if self.is_fd_readable(fd64) {
            r |= EPOLLIN;
            if !self.is_timerfd(fd64) && !self.is_signalfd(fd64) {
                r |= EPOLLRDNORM;
            }
        }
        if self.is_fd_writable(fd64) {
            r |= EPOLLOUT | EPOLLWRNORM;
        }
        let socket = self.socket_poll_flags(fd64) as u32;
        r |= socket;
        if socket & EPOLLHUP != 0 {
            r |= EPOLLRDHUP;
        }
        if let Some(f) = self.file_of(fd)
            && let FileKind::Inode(ino) = f.kind
            && let Some(InodeKind::Pipe(buf)) = self.inodes().get(&ino).map(|i| &i.kind)
        {
            if f.flags & O_ACCMODE != O_WRONLY && !self.pipe_has_writers(ino) {
                r |= EPOLLHUP;
                if buf.is_empty() {
                    r &= !(EPOLLIN | EPOLLRDNORM);
                }
            }
            if f.flags & O_ACCMODE != O_RDONLY && !self.pipe_has_readers(ino) {
                r |= EPOLLERR;
            }
        }
        r
    }

    /// Whether an entry may report: a level-triggered one always, an edge-triggered one when it was just added or
    /// modified, or its file woke it since it last reported. A wake of the readers does not reach an entry that asks
    /// only to write, nor the other way round.
    fn woken(&self, w: &EpollWatch) -> bool {
        let Some(seen) = w.seen.filter(|_| w.events & EPOLLET != 0) else {
            return true;
        };
        let Some(kind) = self.descs().get(&w.desc).map(|f| f.kind) else {
            return false;
        };
        let (readers, writers) = match kind {
            FileKind::Inode(ino) => {
                let (readers, writers) = self.shared_files.wakes.of_inode(ino);
                // an end of a pipe opened one way waits only on that side's queue
                let pipe = matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Pipe(_)));
                match self.descs().get(&w.desc).map(|f| f.flags & O_ACCMODE) {
                    Some(O_RDONLY) if pipe => (readers, readers),
                    Some(O_WRONLY) if pipe => (writers, writers),
                    _ => (readers, writers),
                }
            }
            FileKind::TimerFd(id) => {
                let now = self.timerfd_now(id);
                let woke = |t: &TimerFdState| {
                    t.woke
                        .max(t.rearm.filter(|&(_, at)| now >= at).map_or(0, |(tick, _)| tick))
                };
                (self.timerfds().get(&id).map_or(0, woke), 0)
            }
            FileKind::SignalFd(_) => (self.signalled, 0),
            FileKind::PidFd(pid) => (self.shared_files.wakes.of_pid(pid), 0),
            FileKind::Stdin => (self.shared_files.wakes.of_stdin(), 0),
            FileKind::Stdout | FileKind::Stderr | FileKind::Exe | FileKind::Epoll(_) => (0, 0),
        };
        let reads = w.events & (EPOLLIN | EPOLLPRI | EPOLLRDNORM) != 0;
        let writes = w.events & (EPOLLOUT | EPOLLWRNORM) != 0;
        (readers > seen && (reads || !writes)) || (writers > seen && (writes || !reads))
    }

    /// Up to `max` ready entries of instance `id`, as (position in the list, events to report).
    fn epoll_scan(&self, id: u64, max: usize) -> Vec<(usize, u32)> {
        let epolls = self.epolls();
        let Some(list) = epolls.get(&id) else {
            return Vec::new();
        };
        // any descriptor of the watched description will do: the one it was added with may be closed
        let open: BTreeMap<u64, u32> = self.files.iter().map(|(&fd, f)| (f.desc, fd)).collect();
        list.iter()
            .enumerate()
            .filter(|(_, w)| !w.spent && self.woken(w))
            .filter_map(|(i, w)| {
                let got = self.epoll_state(*open.get(&w.desc)?) & (w.events | EPOLLERR | EPOLLHUP);
                (got != 0).then_some((i, got))
            })
            .take(max)
            .collect()
    }

    /// Nanoseconds until the first watched timer expires, if one is armed, or until a `SIGALRM` for a watched
    /// signalfd.
    fn epoll_next_timer(&mut self, id: u64) -> Option<u128> {
        // a timer wakes an edge-triggered watch that has reported only once it was set, read or re-armed since
        let armed = |w: &EpollWatch, t: u64| {
            let woke = self
                .timerfds()
                .get(&t)
                .map_or(0, |t| t.woke.max(t.rearm.map_or(0, |(tick, _)| tick)));
            w.seen
                .filter(|_| w.events & EPOLLET != 0)
                .is_none_or(|seen| woke > seen)
        };
        let timers: Vec<u64> = self
            .epolls()
            .get(&id)?
            .iter()
            .filter(|w| !w.spent && w.events & EPOLLIN != 0)
            .filter_map(|w| match self.descs().get(&w.desc)?.kind {
                FileKind::TimerFd(t) if armed(w, t) => Some(t),
                _ => None,
            })
            .collect();
        // a coming alarm is a new signal and wakes its signalfd; one already pending and unread does not queue again
        let alarm_pending = self.pending_set() & (1 << (SIGALRM - 1)) != 0;
        let mut first: Option<u128> = (self.epolls().get(&id)?.iter())
            .filter(|w| !w.spent && w.events & EPOLLIN != 0 && w.pid == self.pid && (self.woken(w) || !alarm_pending))
            .filter_map(|w| match self.descs().get(&w.desc)?.kind {
                FileKind::SignalFd(s) => self.signalfd_alarm(s),
                _ => None,
            })
            .min();
        for t in timers {
            self.timerfd_sync(t);
            let Some(expiry) = self.timerfds().get(&t).and_then(|s| s.next_expiry_ns) else {
                continue;
            };
            let wait = expiry.saturating_sub(self.timerfd_now(t));
            first = Some(first.map_or(wait, |f| f.min(wait)));
        }
        first
    }

    /// `epoll_pwait`, which is what `epoll_wait` is on AArch64. With nothing ready it returns `EAGAIN` and the runner
    /// makes the thread wait, under the call's signal mask until a handled signal ends it, as for `pselect6`.
    /// Ready entries are listed in the order they were added; one that has reported goes to the back, so a
    /// small `maxevents` cannot starve the rest. (Linux lists them in the order they became ready.)
    fn sys_epoll_pwait(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let expired = std::mem::take(&mut self.wait_expired);
        let [epfd, ptr, max, ms, mask_ptr, mask_len] = a;
        let fail = |e: i64| Outcome::Return(-e);
        let mut mask = None;
        if mask_ptr != 0 {
            if mask_len != 8 {
                return fail(EINVAL);
            }
            let Ok(m) = mmu.read_u64(mask_ptr) else {
                return fail(EFAULT);
            };
            mask = Some(m);
        }
        let max = max as i32;
        if max <= 0 || max > i32::MAX / 16 {
            return fail(EINVAL);
        }
        let id = match self.epoll_id(epfd as u32) {
            Ok(id) => id,
            Err(e) => return Outcome::Return(e),
        };
        let ms = ms as i32;
        let timeout = (ms >= 0).then(|| u128::from(ms.unsigned_abs()) * 1_000_000);
        let mut ready = self.epoll_scan(id, max as usize);
        if ready.is_empty() && timeout != Some(0) {
            if let Some(ended) = self.wait_for_ready(mask, true) {
                return ended;
            }
            let timer = self.epoll_next_timer(id);
            if !expired {
                self.wait_timed = timeout.is_some() || timer.is_some();
                self.wait_for = timer.into_iter().chain(timeout).min();
                return fail(EAGAIN);
            }
            // no other thread can run: the first of the timer, an alarm and the timeout ends the wait
            let alarm = self.alarm_ending_ready_wait();
            let timeout_left = timeout.map(|t| self.wait_left.map_or(t, |left| t.min(left)));
            let Some(wait) = timer.into_iter().chain(alarm).chain(timeout_left).min() else {
                self.wait_timed = false;
                return fail(EAGAIN);
            };
            if let Some(stop) = self.wait_on_clock(wait, "asked epoll to wait") {
                return stop;
            }
            if let Some(stop) = self.alarm_before_rescan() {
                return stop;
            }
            ready = self.epoll_scan(id, max as usize);
            if ready.is_empty()
                && let Some(ended) = self.wait_for_ready(mask, true).filter(|end| *end != Outcome::Restart)
            {
                return ended;
            }
        }
        let mut epolls = self.epolls_mut();
        let Some(list) = epolls.get_mut(&id) else {
            return fail(EINVAL);
        };
        let mut done = Vec::with_capacity(ready.len());
        for (n, &(i, got)) in ready.iter().enumerate() {
            let at = ptr.wrapping_add(n as u64 * 16);
            let w = list[i];
            if mmu.write_bytes(at, &got.to_le_bytes()).is_err()
                || mmu.write_bytes(at.wrapping_add(8), &w.data.to_le_bytes()).is_err()
            {
                // Linux reports the entries already copied, and EFAULT only when there are none
                if n == 0 {
                    return fail(EFAULT);
                }
                break;
            }
            done.push(i);
        }
        let mut moved: Vec<EpollWatch> = done.iter().rev().map(|&i| list.remove(i)).collect();
        moved.reverse();
        for w in &mut moved {
            w.spent = w.events & EPOLLONESHOT != 0;
            w.seen = Some(self.shared_files.wakes.now());
        }
        list.extend(moved);
        Outcome::Return(done.len() as i64)
    }

    /// What `ppoll` finds true of `fd`: what `epoll` finds, except that a file with no readiness of its own is always
    /// ready and an `O_PATH` descriptor is invalid.
    fn poll_state(&self, fd: u32) -> u32 {
        match self.file_of(fd) {
            Some(f) if f.flags & O_PATH != 0 => u32::from(POLLNVAL),
            Some(f) if self.is_always_ready(f.kind) => EPOLLIN | EPOLLOUT | EPOLLRDNORM | EPOLLWRNORM,
            Some(_) => self.epoll_state(fd),
            None => u32::from(POLLNVAL),
        }
    }

    /// The `revents` of each `(fd, events)` pair `ppoll` was given; an error or a hang-up is reported unasked.
    fn poll_scan(&self, polled: &[(i32, u16)]) -> Vec<u16> {
        let unasked = EPOLLERR | EPOLLHUP | u32::from(POLLNVAL);
        polled
            .iter()
            .map(|&(fd, events)| {
                u32::try_from(fd).map_or(0, |fd| (self.poll_state(fd) & (u32::from(events) | unasked)) as u16)
            })
            .collect()
    }

    /// Whether a `ppoll` with no timeout can wait for what it asks about: pipes, sockets and `eventfd`s, which only
    /// another thread or process changes, and no interval timer armed. Timed waits run out together and a `SIGALRM`
    /// with a handler ends no parked wait, so anything that depends on the clock still answers at once.
    fn waits_for_peers(&self, polled: &[(i32, u16)]) -> bool {
        // a negative descriptor is skipped, and none at all is a plain wait
        polled.iter().filter_map(|&(fd, _)| u32::try_from(fd).ok()).all(|fd| {
            let Some(FileKind::Inode(ino)) = self.file_of(fd).map(|f| f.kind) else {
                return false;
            };
            matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(
                    InodeKind::Pipe(_)
                        | InodeKind::EventFd { .. }
                        | InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                )
            )
        })
    }

    /// `ppoll`, which is what `poll` is on AArch64. With nothing ready and a timeout other than zero, on what
    /// `waits_for_peers` or on signalfds with none, it returns `EAGAIN` and the runner makes the thread wait, under the
    /// call's signal mask, until something is ready, the time runs out or a handled signal ends it with `EINTR`, as for
    /// `pselect6`. Otherwise it answers at once.
    fn sys_ppoll(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let expired = std::mem::take(&mut self.wait_expired);
        let [fds_ptr, nfds, tmo_ptr, sigmask_ptr, sigsetsize, _] = a;
        let fail = |e: i64| Outcome::Return(-e);
        if nfds > u64::from(NOFILE_LIMIT) {
            return fail(EINVAL);
        }
        let mut mask = None;
        if sigmask_ptr != 0 {
            if sigsetsize != 8 {
                return fail(EINVAL);
            }
            let Ok(m) = mmu.read_u64(sigmask_ptr) else {
                return fail(EFAULT);
            };
            mask = Some(m);
        }
        let mut timeout: Option<u128> = None;
        if tmo_ptr != 0 {
            let mut ts = [0u8; 16];
            if mmu.read_bytes(tmo_ptr, &mut ts).is_err() {
                return fail(EFAULT);
            }
            let sec = i64::from_le_bytes(ts[0..8].try_into().unwrap());
            let nsec = i64::from_le_bytes(ts[8..16].try_into().unwrap());
            if sec < 0 || !(0..1_000_000_000).contains(&nsec) {
                return fail(EINVAL);
            }
            timeout = Some(sec as u128 * 1_000_000_000 + nsec as u128);
        }
        let mut polled = Vec::with_capacity(nfds as usize);
        for i in 0..nfds {
            let mut buf = [0u8; 8];
            if fds_ptr
                .checked_add(i * 8)
                .is_none_or(|at| mmu.read_bytes(at, &mut buf).is_err())
            {
                return fail(EFAULT);
            }
            let fd = i32::from_le_bytes(buf[0..4].try_into().unwrap());
            polled.push((fd, u16::from_le_bytes(buf[4..6].try_into().unwrap())));
        }
        let mut revents = self.poll_scan(&polled);
        let mut ended = None;
        let mut waited = 0;
        // `pause()`: no descriptor and no timeout, so only a signal can end it
        let pause = nfds == 0 && tmo_ptr == 0;
        if revents.iter().all(|&r| r == 0) && timeout != Some(0) {
            // the one wait on a signalfd that is modelled is for signalfds alone, with no timeout and no interval timer
            let signalfd = self.polls_signalfd(fds_ptr, nfds, mmu);
            if signalfd && (tmo_ptr != 0 || self.itimer.is_some() || !self.polls_only_signalfds(fds_ptr, nfds, mmu)) {
                return Outcome::Unimplemented("ppoll that would wait for a signalfd".into());
            }
            if signalfd || self.waits_for_peers(&polled) {
                ended = self.wait_for_ready(mask, false);
                if ended.is_none() {
                    if !expired {
                        self.wait_timed = timeout.is_some();
                        self.wait_for = timeout;
                        return fail(EAGAIN);
                    }
                    // no other thread can run: an alarm or the timeout ends the wait, whichever is first
                    let alarm = self.alarm_ending_ready_wait();
                    let timeout_left = timeout.map(|t| self.wait_left.map_or(t, |left| t.min(left)));
                    let Some(wait) = alarm.into_iter().chain(timeout_left).min() else {
                        self.wait_timed = false;
                        return fail(EAGAIN);
                    };
                    if let Some(stop) = self.wait_on_clock(wait, "asked poll to wait") {
                        return stop;
                    }
                    if let Some(stop) = self.alarm_before_rescan() {
                        return stop;
                    }
                    // with what went by while other threads ran
                    waited = wait + timeout.zip(timeout_left).map_or(0, |(whole, left)| whole - left);
                    revents = self.poll_scan(&polled);
                    // the time has passed, so only a signal that ends this wait still counts: nothing starts it over
                    if revents.iter().all(|&r| r == 0) {
                        ended = self.wait_for_ready(mask, false).filter(|end| *end != Outcome::Restart);
                    }
                }
            }
        }
        // a handler that has run ends a `pause` for good, `SA_RESTART` or not
        if pause && matches!(ended, Some(Outcome::Restart)) {
            ended = Some(Outcome::Return(-EINTR));
        }
        match ended {
            // an interrupted call still says that nothing was ready
            None => {}
            Some(Outcome::Return(e)) if e == -EINTR => {}
            Some(other) => return other,
        }
        for (i, r) in revents.iter().enumerate() {
            if mmu.write_bytes(fds_ptr + i as u64 * 8 + 6, &r.to_le_bytes()).is_err() {
                return fail(EFAULT);
            }
        }
        let count = revents.iter().filter(|&&r| r != 0).count() as i64;
        // the raw system call leaves the time not slept in the timeout; Linux ignores a failure to write it
        if let Some(limit) = timeout.filter(|&t| t != 0) {
            let timed_out = count == 0 && ended.is_none();
            let left = if timed_out { 0 } else { limit.saturating_sub(waited) };
            let mut ts = [0u8; 16];
            ts[0..8].copy_from_slice(&((left / 1_000_000_000) as u64).to_le_bytes());
            ts[8..16].copy_from_slice(&((left % 1_000_000_000) as u64).to_le_bytes());
            let _ = mmu.write_bytes(tmo_ptr, &ts);
        }
        ended.unwrap_or(Outcome::Return(count))
    }

    #[allow(clippy::too_many_arguments)]
    /// The times a `stat` reports. Under `--deterministic` every file reads the virtual clock. Otherwise a file reads
    /// its own, and what has none of its own reads the time this run started.
    fn reported_times(&self, own: Option<FileTimes>) -> FileTimes {
        match self.deterministic_ticks {
            Some(ticks) => FileTimes::at((1_700_000_000 + (ticks / 1000) as i64, (ticks % 1000) as u32 * 1_000_000)),
            None => own.unwrap_or(FileTimes::at(self.started_at)),
        }
    }

    fn write_stat_meta(&self, statbuf: u64, m: StatMeta, mmu: &mut Memory) -> i64 {
        let mut b = [0u8; 128];
        b[0..8].copy_from_slice(&m.dev.to_le_bytes());
        b[8..16].copy_from_slice(&m.ino.to_le_bytes());
        b[16..20].copy_from_slice(&m.mode.to_le_bytes());
        b[20..24].copy_from_slice(&m.nlink.to_le_bytes());
        b[24..28].copy_from_slice(&(UID as u32).to_le_bytes());
        b[28..32].copy_from_slice(&(GID as u32).to_le_bytes());
        b[32..40].copy_from_slice(&m.rdev.to_le_bytes());
        b[48..56].copy_from_slice(&m.size.to_le_bytes());
        b[56..60].copy_from_slice(&4096i32.to_le_bytes());
        let blocks = (m.size.max(0) + 511) / 512;
        b[64..72].copy_from_slice(&blocks.to_le_bytes());
        let times = self.reported_times(m.times);
        for (off, (sec, nsec)) in [(72, times.atime), (88, times.mtime), (104, times.ctime)] {
            b[off..off + 8].copy_from_slice(&sec.to_le_bytes());
            b[off + 8..off + 16].copy_from_slice(&u64::from(nsec).to_le_bytes());
        }
        if mmu.write_bytes(statbuf, &b).is_err() {
            -EFAULT
        } else {
            0
        }
    }

    fn write_statx_meta(&self, statxbuf: u64, m: StatMeta, mmu: &mut Memory) -> i64 {
        let mut b = [0u8; 256];
        let size_u64 = m.size.max(0) as u64;
        let blocks = size_u64.div_ceil(512);
        let times = self.reported_times(m.times);
        b[0x00..0x04].copy_from_slice(&0x07ffu32.to_le_bytes()); // STATX_BASIC_STATS
        b[0x04..0x08].copy_from_slice(&4096u32.to_le_bytes()); // stx_blksize
        b[0x10..0x14].copy_from_slice(&m.nlink.to_le_bytes());
        b[0x14..0x18].copy_from_slice(&(UID as u32).to_le_bytes());
        b[0x18..0x1c].copy_from_slice(&(GID as u32).to_le_bytes());
        b[0x1c..0x1e].copy_from_slice(&(m.mode as u16).to_le_bytes());
        b[0x20..0x28].copy_from_slice(&m.ino.to_le_bytes());
        b[0x28..0x30].copy_from_slice(&size_u64.to_le_bytes());
        b[0x30..0x38].copy_from_slice(&blocks.to_le_bytes());
        // atime, ctime, mtime
        for (off, (sec, nsec)) in [(0x40, times.atime), (0x60, times.ctime), (0x70, times.mtime)] {
            b[off..off + 8].copy_from_slice(&sec.to_le_bytes());
            b[off + 8..off + 12].copy_from_slice(&nsec.to_le_bytes());
        }
        b[0x80..0x84].copy_from_slice(&(((m.rdev >> 8) & 0xfff) as u32).to_le_bytes());
        b[0x84..0x88].copy_from_slice(&((m.rdev & 0xff) as u32).to_le_bytes());
        b[0x8c..0x90].copy_from_slice(&(m.dev as u32).to_le_bytes());
        if mmu.write_bytes(statxbuf, &b).is_err() {
            -EFAULT
        } else {
            0
        }
    }

    /// The file system that guest path `path` is on, or `None` if nothing is there.
    fn path_fs(&self, path: &str) -> Option<GuestFs> {
        if path.is_empty() {
            return None;
        }
        let norm = self.resolve(AT_FDCWD, path).ok()?;
        let norm = self.resolve_scratch_links(&norm, true).ok()?;
        if norm == "/proc/self/auxv" || norm == "/proc/self/stat" {
            Some(GuestFs::Proc)
        } else if self.is_allowed_path(&norm) {
            let scratch = norm == "/dev/null"
                || norm == "/dev"
                || norm == "/tmp"
                || norm == "/var/tmp"
                || self.dentries().contains_key(&norm);
            scratch.then_some(GuestFs::Scratch)
        } else {
            self.host_path(&norm).map(|_| GuestFs::Root)
        }
    }

    /// The file system that descriptor `fd` is on, or `None` for a closed descriptor.
    fn fd_fs(&self, fd: u64) -> Option<GuestFs> {
        let file = self.file_of(u32::try_from(fd).ok()?)?;
        Some(match file.kind {
            FileKind::Stdin => GuestFs::Scratch,
            FileKind::Stdout | FileKind::Stderr => GuestFs::Terminal,
            FileKind::TimerFd(_) | FileKind::SignalFd(_) | FileKind::Epoll(_) => GuestFs::Scratch,
            FileKind::PidFd(_) => GuestFs::Scratch,
            FileKind::Exe => GuestFs::Root,
            FileKind::Inode(ino) => match self.inodes().get(&ino)?.kind {
                InodeKind::ProcAuxv | InodeKind::ProcStat => GuestFs::Proc,
                InodeKind::HostFile(_) | InodeKind::HostDir(_) => GuestFs::Root,
                InodeKind::Regular(_)
                | InodeKind::Pipe(_)
                | InodeKind::Socket { .. }
                | InodeKind::Unconnected(_)
                | InodeKind::SocketFile(_)
                | InodeKind::EventFd { .. }
                | InodeKind::DevNull
                | InodeKind::Urandom
                | InodeKind::Zero
                | InodeKind::Directory
                | InodeKind::Symlink(_) => GuestFs::Scratch,
            },
        })
    }

    /// `struct statfs` (120 bytes on arm64) for `fs`. The scratch area reports its own limits as a tmpfs; `--root`
    /// reports a read-only file system of unknown type (0) with no free space, because the host's type and sizes are
    /// not the guest's business and would differ between machines.
    fn write_statfs(&self, fs: GuestFs, buf: u64, mmu: &mut Memory) -> i64 {
        const TMPFS_MAGIC: u64 = 0x0102_1994;
        const PROC_SUPER_MAGIC: u64 = 0x9fa0;
        const DEVPTS_SUPER_MAGIC: u64 = 0x1cd1;
        // f_flags: ST_VALID is always set by Linux; then ST_RDONLY, ST_NOSUID, ST_NODEV, ST_NOEXEC
        const ST_VALID: u64 = 0x20;
        const ST_RDONLY: u64 = 1;
        const ST_NOSUID: u64 = 2;
        const ST_NODEV: u64 = 4;
        const ST_NOEXEC: u64 = 8;
        let block = PAGE;
        let (kind, blocks, free, files, free_files, flags) = match fs {
            GuestFs::Scratch => {
                let total = MAX_TOTAL_SCRATCH_BYTES as u64 / block;
                let used = (self.total_scratch_bytes() as u64).div_ceil(block);
                let count = self.scratch_inode_count() as u64;
                let max = MAX_SCRATCH_FILES as u64;
                (
                    TMPFS_MAGIC,
                    total,
                    total.saturating_sub(used),
                    max,
                    max.saturating_sub(count),
                    ST_NOSUID | ST_NODEV,
                )
            }
            GuestFs::Root => (0, 0, 0, 0, 0, ST_RDONLY | ST_NOSUID | ST_NODEV),
            GuestFs::Proc => (PROC_SUPER_MAGIC, 0, 0, 0, 0, ST_NOSUID | ST_NODEV | ST_NOEXEC),
            GuestFs::Terminal => (DEVPTS_SUPER_MAGIC, 0, 0, 0, 0, ST_NOSUID | ST_NOEXEC),
        };
        // f_type f_bsize f_blocks f_bfree f_bavail f_files f_ffree f_fsid f_namelen f_frsize f_flags f_spare[4]
        let words = [
            kind,
            block,
            blocks,
            free,
            free,
            files,
            free_files,
            0,
            255,
            block,
            flags | ST_VALID,
            0,
            0,
            0,
            0,
        ];
        let bytes = words.map(u64::to_le_bytes);
        if mmu.write_bytes(buf, bytes.as_flattened()).is_err() {
            -EFAULT
        } else {
            0
        }
    }

    fn stat_fd_meta(&self, fd: u64) -> Result<StatMeta, i64> {
        let Ok(fd32) = u32::try_from(fd) else {
            return Err(-EBADF);
        };
        let Some(file) = self.file_of(fd32) else {
            return Err(-EBADF);
        };
        match file.kind {
            FileKind::Stdin => Ok(StatMeta::new(1, 0, 0o100644, 1, 0, self.stdin_data.len() as i64)),
            FileKind::Stdout => Ok(StatMeta::new(2, 1, 0o20620, 1, 0x0501, 0)),
            FileKind::Stderr => Ok(StatMeta::new(2, 2, 0o20620, 1, 0x0501, 0)),
            FileKind::TimerFd(id) | FileKind::SignalFd(id) | FileKind::Epoll(id) => {
                Ok(StatMeta::new(7, id, 0o600, 1, 0, 0))
            }
            FileKind::PidFd(_) => Ok(StatMeta::new(7, 0, 0o600, 1, 0, 0)),
            FileKind::Exe => Ok(StatMeta::new(
                11,
                EXE_INO,
                0o100755,
                1,
                0,
                self.exe_image_len().unwrap_or(0) as i64,
            )),
            FileKind::Inode(ino) => {
                let inodes = self.inodes();
                let Some(inode) = inodes.get(&ino) else {
                    return Err(-EBADF);
                };
                let meta = match &inode.kind {
                    InodeKind::DevNull => Ok(StatMeta::new(5, 1, 0o20666, 1, 0x0103, 0)),
                    InodeKind::ProcAuxv => Ok(StatMeta::new(6, 2, 0o100444, 1, 0, self.auxv_data.len() as i64)),
                    InodeKind::ProcStat => Ok(StatMeta::new(6, PROC_STAT_INO, 0o100444, 1, 0, 0)),
                    InodeKind::Regular(d) => Ok(StatMeta::new(10, ino, inode.mode, inode.nlink, 0, d.len() as i64)),
                    InodeKind::HostFile(d) => Ok(StatMeta::new(11, inode.ino, inode.mode, 1, 0, d.len() as i64)),
                    InodeKind::Pipe(buf) => Ok(StatMeta::new(1, ino, inode.mode, 1, 0, buf.len() as i64)),
                    InodeKind::Urandom => Ok(random_meta(ino)),
                    InodeKind::Zero => Ok(ZERO_META),
                    InodeKind::Socket { .. } | InodeKind::Unconnected(_) => {
                        Ok(StatMeta::new(7, ino, inode.mode, 1, 0, 0))
                    }
                    InodeKind::SocketFile(_) => Ok(StatMeta::new(10, ino, inode.mode, inode.nlink, 0, 0)),
                    InodeKind::EventFd { .. } => Ok(StatMeta::new(7, ino, inode.mode, 1, 0, 0)),
                    InodeKind::Directory if file.dir.as_deref() == Some("/dev") => {
                        Ok(StatMeta::new(5, ino, 0o40755, 2, 0, 4096))
                    }
                    InodeKind::Directory => Ok(StatMeta::new(10, ino, inode.mode, inode.nlink, 0, 4096)),
                    InodeKind::Symlink(target) => {
                        Ok(StatMeta::new(10, ino, inode.mode, inode.nlink, 0, target.len() as i64))
                    }
                    InodeKind::HostDir(_) => Ok(StatMeta::new(11, inode.ino, inode.mode, 2, 0, 4096)),
                };
                // `/dev` is one with the scratch directory here, whose date moves with the files made in it
                if file.dir.as_deref() == Some("/dev") {
                    meta
                } else {
                    meta.map(|m: StatMeta| m.dated(inode.times))
                }
            }
        }
    }

    fn stat_at_meta(&self, dirfd: i64, path_ptr: u64, flags: i32, mmu: &mut Memory) -> Result<StatMeta, i64> {
        if flags as u64 & AT_EMPTY_PATH != 0 {
            let mut first = [0u8; 1];
            if mmu.read_bytes(path_ptr, &mut first).is_err() {
                return Err(-EFAULT);
            }
            if first[0] == 0 {
                return self.stat_fd_meta(dirfd as u64);
            }
        }
        let path_str = read_path(path_ptr, mmu)?;
        if path_str.is_empty() {
            return Err(-ENOENT);
        }
        let norm = self.resolve(dirfd, &path_str)?;
        let norm = self.resolve_scratch_links(&norm, flags & AT_SYMLINK_NOFOLLOW == 0 || path_str.ends_with('/'))?;
        if self.is_exe_link(&norm) && path_str.ends_with('/') {
            return Err(-ENOTDIR);
        }
        self.stat_norm(&norm, flags)
    }

    /// What `fstatat` with `flags` says about `norm`, a resolved absolute guest path.
    fn stat_norm(&self, norm: &str, flags: i32) -> Result<StatMeta, i64> {
        if self.is_under_exe_link(norm) {
            return Err(-ENOTDIR);
        }
        if self.is_exe_link(norm) {
            if flags & AT_SYMLINK_NOFOLLOW != 0 {
                return Ok(StatMeta::new(6, EXE_LINK_INO, 0o120777, 1, 0, 0));
            }
            let size = self.exe_image_len().ok_or(-ENOENT)?;
            return Ok(StatMeta::new(11, EXE_INO, 0o100755, 1, 0, size as i64));
        }
        if let Some(fd) = self.fd_link(norm) {
            let target = self.stat_fd_meta(u64::from(fd)).map_err(|_| -ENOENT)?;
            return Ok(if flags & AT_SYMLINK_NOFOLLOW != 0 {
                StatMeta::new(6, FD_LINK_INO + u64::from(fd), 0o120700, 1, 0, 64)
            } else {
                target
            });
        }
        if !self.is_allowed_path(norm) {
            let real = self.host_lookup(norm, flags & AT_SYMLINK_NOFOLLOW == 0)?;
            let Ok(meta) = std::fs::symlink_metadata(&real) else {
                return Err(-ENOENT);
            };
            let ino = host_ino(&meta);
            let (mode, nlink, size) = if meta.file_type().is_symlink() {
                let len = std::fs::read_link(&real).map_or(0, |t| t.to_string_lossy().len());
                (0o120777, 1, len as i64)
            } else if meta.is_dir() {
                (0o40000 | host_perm(&meta, 0o555), 2, 4096)
            } else {
                let len = self.guest_file(&real).map_or(meta.len(), |shown| shown.len() as u64);
                (0o100000 | host_perm(&meta, 0o444), 1, len as i64)
            };
            return Ok(StatMeta::new(11, ino, mode, nlink, 0, size).dated(FileTimes::of_host(&meta)));
        }
        if norm == "/dev/null" {
            return Ok(StatMeta::new(5, 1, 0o20666, 1, 0x0103, 0));
        }
        if norm == "/dev/urandom" {
            return Ok(random_meta(URANDOM_INO));
        }
        if norm == "/dev/random" {
            return Ok(random_meta(RANDOM_INO));
        }
        if norm == "/dev/zero" {
            return Ok(ZERO_META);
        }
        if norm == "/proc/self/auxv" {
            return Ok(StatMeta::new(6, 2, 0o100444, 1, 0, self.auxv_data.len() as i64));
        }
        if norm == "/proc/self/stat" {
            return Ok(StatMeta::new(6, PROC_STAT_INO, 0o100444, 1, 0, 0));
        }
        if norm == "/tmp" || norm == "/var/tmp" || norm == "/dev/shm" {
            let tmp = StatMeta::new(10, 3, 0o41777, 2, 0, 4096);
            return Ok(self.inodes().get(&3).map_or(tmp, |inode| {
                StatMeta::new(10, 3, inode.mode, inode.nlink, 0, 4096).dated(inode.times)
            }));
        }
        if norm == "/dev" {
            return Ok(StatMeta::new(5, 3, 0o40755, 2, 0, 4096));
        }
        if let Some(&ino) = self.dentries().get(norm)
            && let Some(inode) = self.inodes().get(&ino)
        {
            let size = match &inode.kind {
                InodeKind::Regular(d) => d.len() as i64,
                InodeKind::Directory => 4096,
                InodeKind::Symlink(target) => target.len() as i64,
                _ => 0,
            };
            return Ok(StatMeta::new(10, ino, inode.mode, inode.nlink, 0, size).dated(inode.times));
        }
        Err(-ENOENT)
    }

    fn sys_fstat(&self, fd: u64, statbuf: u64, mmu: &mut Memory) -> i64 {
        match self.stat_fd_meta(fd) {
            Ok(m) => self.write_stat_meta(statbuf, m, mmu),
            Err(e) => e,
        }
    }

    fn sys_newfstatat(&self, dirfd: i64, path_ptr: u64, statbuf: u64, flags: i32, mmu: &mut Memory) -> i64 {
        match self.stat_at_meta(dirfd, path_ptr, flags, mmu) {
            Ok(m) => self.write_stat_meta(statbuf, m, mmu),
            Err(e) => e,
        }
    }

    fn sys_statx(&self, dirfd: i64, path_ptr: u64, flags: i32, _mask: u32, statxbuf: u64, mmu: &mut Memory) -> i64 {
        match self.stat_at_meta(dirfd, path_ptr, flags, mmu) {
            Ok(m) => self.write_statx_meta(statxbuf, m, mmu),
            Err(e) => e,
        }
    }

    fn sys_utimensat(&self, dirfd: i64, path_ptr: u64, times_ptr: u64, flags: i32, mmu: &Memory) -> i64 {
        const UTIME_NOW: i64 = 0x3fff_ffff;
        const UTIME_OMIT: i64 = 0x3fff_fffe;
        if flags & !AT_SYMLINK_NOFOLLOW != 0 {
            return -EINVAL;
        }
        // access and modification time: `None` leaves one as it is
        let now = time_now();
        let mut wanted = [Some(now), Some(now)];
        if times_ptr != 0 {
            let mut raw = [0u8; 32];
            if mmu.read_bytes(times_ptr, &mut raw).is_err() {
                return -EFAULT;
            }
            for (slot, at) in wanted.iter_mut().zip([0, 16]) {
                let sec = i64::from_le_bytes(raw[at..at + 8].try_into().unwrap());
                let nsec = i64::from_le_bytes(raw[at + 8..at + 16].try_into().unwrap());
                *slot = match nsec {
                    UTIME_NOW => Some(now),
                    UTIME_OMIT => None,
                    0..1_000_000_000 => Some((sec, nsec as u32)),
                    _ => return -EINVAL,
                };
            }
        }
        if path_ptr == 0 {
            if flags != 0 {
                return -EINVAL;
            }
            return match self.fd_fs(dirfd as u64) {
                Some(GuestFs::Root | GuestFs::Proc) => -EROFS,
                Some(GuestFs::Scratch) => {
                    if let Some(FileKind::Inode(ino)) = self.file_of(dirfd as u32).map(|f| f.kind) {
                        self.set_times(ino, wanted);
                    }
                    0
                }
                Some(GuestFs::Terminal) => 0,
                None => -EBADF,
            };
        }
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, flags & AT_SYMLINK_NOFOLLOW == 0 || path_str.ends_with('/'))
        {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !self.is_allowed_path(&norm) {
            return match self.host_lookup(&norm, flags & AT_SYMLINK_NOFOLLOW == 0) {
                Ok(_) => -EROFS,
                Err(e) => e,
            };
        }
        if norm == "/proc/self/auxv" || norm == "/proc/self/stat" {
            return -EROFS;
        }
        if norm == "/dev/null" || norm == "/dev" {
            return 0;
        }
        let ino = if norm == "/tmp" || norm == "/var/tmp" {
            Some(3)
        } else {
            self.dentries().get(&norm).copied()
        };
        let Some(ino) = ino else {
            return -ENOENT;
        };
        self.set_times(ino, wanted);
        0
    }

    fn set_times(&self, ino: u64, [atime, mtime]: [Option<(i64, u32)>; 2]) {
        if atime.is_none() && mtime.is_none() {
            return;
        }
        if let Some(inode) = self.inodes_mut().get_mut(&ino) {
            inode.times.atime = atime.unwrap_or(inode.times.atime);
            inode.times.mtime = mtime.unwrap_or(inode.times.mtime);
            inode.times.changed();
        }
    }

    fn sys_fchmod(&mut self, fd: u64, mode: u32) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(kind) = self.file_of(fd32).map(|f| f.kind) else {
            return -EBADF;
        };
        match kind {
            FileKind::Stdin
            | FileKind::Stdout
            | FileKind::Stderr
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => 0,
            FileKind::Exe => -EROFS,
            FileKind::Inode(ino) => {
                let mut inodes = self.inodes_mut();
                let Some(inode) = inodes.get_mut(&ino) else {
                    return -EBADF;
                };
                match inode.kind {
                    InodeKind::HostFile(_) | InodeKind::HostDir(_) | InodeKind::ProcAuxv | InodeKind::ProcStat => {
                        -EROFS
                    }
                    InodeKind::DevNull | InodeKind::Urandom | InodeKind::Zero => 0,
                    InodeKind::Symlink(_) => -EOPNOTSUPP,
                    InodeKind::Regular(_)
                    | InodeKind::Directory
                    | InodeKind::Pipe(_)
                    | InodeKind::Socket { .. }
                    | InodeKind::Unconnected(_)
                    | InodeKind::SocketFile(_)
                    | InodeKind::EventFd { .. } => {
                        inode.mode = (inode.mode & !0o7777) | (mode & 0o7777);
                        inode.times.changed();
                        0
                    }
                }
            }
        }
    }

    /// `fchown(2)` for an unprivileged guest: the only ids it may give are its own (or -1, unchanged), so
    /// ownership never really changes. What does change is the mode: see `kill_suid_sgid`.
    fn sys_fchown(&mut self, fd: u64, uid: u32, gid: u32) -> i64 {
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(kind) = self.file_of(fd32).map(|f| f.kind) else {
            return -EBADF;
        };
        match kind {
            FileKind::Stdin
            | FileKind::Stdout
            | FileKind::Stderr
            | FileKind::TimerFd(_)
            | FileKind::SignalFd(_)
            | FileKind::Epoll(_)
            | FileKind::PidFd(_) => {
                if keeps_owner(uid, gid) {
                    0
                } else {
                    -EPERM
                }
            }
            FileKind::Exe => {
                if keeps_owner(uid, gid) {
                    0
                } else {
                    -EPERM
                }
            }
            FileKind::Inode(ino) => self.chown_inode(ino, uid, gid),
        }
    }

    fn chown_inode(&mut self, ino: u64, uid: u32, gid: u32) -> i64 {
        let mut inodes = self.inodes_mut();
        let Some(inode) = inodes.get_mut(&ino) else {
            return -EBADF;
        };
        if matches!(
            inode.kind,
            InodeKind::HostFile(_) | InodeKind::HostDir(_) | InodeKind::ProcAuxv | InodeKind::ProcStat
        ) {
            return -EROFS;
        }
        if !keeps_owner(uid, gid) {
            return -EPERM;
        }
        // Linux drops set-user-ID on every non-directory, and set-group-ID when the group may execute
        if !matches!(inode.kind, InodeKind::Directory) {
            inode.mode &= !0o4000;
            if inode.mode & 0o010 != 0 {
                inode.mode &= !0o2000;
            }
        }
        inode.times.changed();
        0
    }

    fn sys_fchownat(&mut self, dirfd: i64, path_ptr: u64, uid: u32, gid: u32, flags: i32, mmu: &Memory) -> i64 {
        const EMPTY_PATH: i32 = AT_EMPTY_PATH as i32;
        if flags & !(AT_SYMLINK_NOFOLLOW | EMPTY_PATH) != 0 {
            return -EINVAL;
        }
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() && flags & EMPTY_PATH == 0 => return -ENOENT,
            Ok(p) if p.is_empty() && dirfd != AT_FDCWD => return self.sys_fchown(dirfd as u64, uid, gid),
            Ok(p) if p.is_empty() => ".".to_string(),
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, flags & AT_SYMLINK_NOFOLLOW == 0 || path_str.ends_with('/'))
        {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !self.is_allowed_path(&norm) {
            return match self.host_lookup(&norm, flags & AT_SYMLINK_NOFOLLOW == 0) {
                Ok(_) => -EROFS,
                Err(e) => e,
            };
        }
        if norm == "/proc/self/auxv" || norm == "/proc/self/stat" {
            return -EROFS;
        }
        let found_ino = self.dentries().get(&norm).copied();
        if let Some(ino) = found_ino {
            // `file/` names a directory that is not there
            if path_str.ends_with('/')
                && !matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::Directory))
            {
                return -ENOTDIR;
            }
            return self.chown_inode(ino, uid, gid);
        }
        if matches!(
            norm.as_str(),
            "/dev/null" | "/dev/urandom" | "/dev/random" | "/dev/zero" | "/dev" | "/tmp" | "/var/tmp"
        ) {
            return if keeps_owner(uid, gid) { 0 } else { -EPERM };
        }
        -ENOENT
    }

    fn sys_fchmodat(&mut self, dirfd: i64, path_ptr: u64, mode: u32, flags: i32, mmu: &Memory) -> i64 {
        if flags & !AT_SYMLINK_NOFOLLOW != 0 {
            return -EINVAL;
        }
        let path_str = match read_path(path_ptr, mmu) {
            Ok(p) if p.is_empty() => return -ENOENT,
            Ok(p) => p,
            Err(e) => return e,
        };
        let norm = match self.resolve(dirfd, &path_str) {
            Ok(n) => n,
            Err(e) => return e,
        };
        let norm = match self.resolve_scratch_links(&norm, flags & AT_SYMLINK_NOFOLLOW == 0 || path_str.ends_with('/'))
        {
            Ok(n) => n,
            Err(e) => return e,
        };
        if !self.is_allowed_path(&norm) {
            return match self.host_lookup(&norm, flags & AT_SYMLINK_NOFOLLOW == 0) {
                Ok(_) => -EROFS,
                Err(e) => e,
            };
        }
        if norm == "/proc/self/auxv" || norm == "/proc/self/stat" {
            return -EROFS;
        }
        if matches!(
            norm.as_str(),
            "/dev/null" | "/dev/urandom" | "/dev/random" | "/dev/zero" | "/dev" | "/tmp" | "/var/tmp"
        ) {
            return 0;
        }
        if let Some(&ino) = self.dentries().get(&norm)
            && let Some(inode) = self.inodes_mut().get_mut(&ino)
        {
            if matches!(inode.kind, InodeKind::Symlink(_)) {
                return -EOPNOTSUPP;
            }
            inode.mode = (inode.mode & !0o7777) | (mode & 0o7777);
            inode.times.changed();
            0
        } else {
            -ENOENT
        }
    }

    fn sys_writev(&mut self, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> i64 {
        let (fd, iov, cnt) = (a[0], a[1], a[2]);
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        if file.flags & O_ACCMODE == O_RDONLY {
            return -EBADF;
        }
        if cnt > MAX_IOV {
            return -EINVAL;
        }
        // Gather every buffer first, so a bad iovec fails the whole call without writing anything.
        let mut data = Vec::new();
        for i in 0..cnt {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(iov.wrapping_add(i * 16)),
                mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
            ) else {
                return -EFAULT;
            };
            if len > MAX_IO_CALL || data.len() as u64 + len > MAX_IO_CALL {
                return -EINVAL;
            }
            let start = data.len();
            data.resize(start + len as usize, 0);
            if mmu.read_bytes(base, &mut data[start..]).is_err() {
                return -EFAULT;
            }
        }
        if data.is_empty() {
            return 0;
        }
        self.write_waiting(fd32, &data, out)
    }

    /// `preadv`: one positioned read per buffer. The file offset does not move.
    fn sys_preadv(&mut self, fd: u64, iov: u64, cnt: u64, offset: u64, mmu: &mut Memory) -> i64 {
        if offset > i64::MAX as u64 || cnt > MAX_IOV {
            return -EINVAL;
        }
        // an empty read first, for the descriptor's errors (EBADF, ESPIPE, EISDIR) even with no buffers
        let probe = self.sys_pread64(fd, 0, 0, offset, mmu);
        if probe < 0 {
            return probe;
        }
        let mut total = 0i64;
        for i in 0..cnt {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(iov.wrapping_add(i * 16)),
                mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
            ) else {
                return -EFAULT;
            };
            if len == 0 {
                continue;
            }
            let n = self.sys_pread64(fd, base, len, offset.saturating_add(total as u64), mmu);
            if n < 0 {
                return if total > 0 { total } else { n };
            }
            total += n;
            if (n as u64) < len {
                break;
            }
        }
        total
    }

    /// `pwritev`: `writev` at `offset` (at the end with `O_APPEND`, as on Linux), leaving the file offset.
    fn sys_pwritev(&mut self, fd: u64, iov: u64, cnt: u64, offset: u64, mmu: &mut Memory, out: &mut dyn Output) -> i64 {
        if offset > i64::MAX as u64 {
            return -EINVAL;
        }
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        let saved = file.offset;
        let unseekable = match file.kind {
            FileKind::Stdin => false,
            FileKind::Stdout | FileKind::Stderr | FileKind::TimerFd(_) | FileKind::Epoll(_) => true,
            FileKind::SignalFd(_) => true,
            FileKind::PidFd(_) => true,
            FileKind::Exe => false,
            FileKind::Inode(ino) => matches!(
                self.inodes().get(&ino).map(|i| &i.kind),
                Some(
                    InodeKind::Pipe(_)
                        | InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                        | InodeKind::EventFd { .. }
                )
            ),
        };
        if unseekable {
            return -ESPIPE;
        }
        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset = offset;
        let written = self.sys_writev([fd, iov, cnt, 0, 0, 0], mmu, out);
        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().offset = saved;
        written
    }

    /// `preadv2` and `pwritev2` (`write`): `preadv`/`pwritev` with `RWF_*` flags, or `readv`/`writev` at the file
    /// offset when the offset is -1. The high half of the offset (`a[4]`) is unused on 64-bit Linux.
    fn sys_preadv2(&mut self, write: bool, a: [u64; 6], mmu: &mut Memory, out: &mut dyn Output) -> i64 {
        let [fd, iov, cnt, offset, _, flags] = a;
        let flags = flags as u32;
        let at_cursor = offset == u64::MAX;
        if !at_cursor && offset > i64::MAX as u64 {
            return -EINVAL;
        }
        // Linux's order: the descriptor's errors, then the flags, and no flag check with nothing to move
        let Ok(fd32) = u32::try_from(fd) else { return -EBADF };
        let Some(file) = self.file_of(fd32) else {
            return -EBADF;
        };
        let (kind, old_flags) = (file.kind, file.flags);
        let (stream, is_eventfd, no_nowait) = match kind {
            FileKind::Inode(ino) => {
                let inodes = self.inodes();
                match inodes.get(&ino).map(|i| &i.kind) {
                    Some(
                        InodeKind::Pipe(_)
                        | InodeKind::Socket { .. }
                        | InodeKind::Unconnected(_)
                        | InodeKind::EventFd { .. },
                    ) => (
                        true,
                        matches!(inodes.get(&ino).map(|i| &i.kind), Some(InodeKind::EventFd { .. })),
                        false,
                    ),
                    Some(
                        InodeKind::Regular(_) | InodeKind::HostFile(_) | InodeKind::ProcAuxv | InodeKind::ProcStat,
                    ) => (false, false, true),
                    _ => (false, false, false),
                }
            }
            _ => (false, false, false),
        };
        if !at_cursor && (stream || matches!(kind, FileKind::Stdout | FileKind::Stderr | FileKind::TimerFd(_))) {
            return -ESPIPE;
        }
        let refused = if write { O_RDONLY } else { O_WRONLY };
        if old_flags & O_ACCMODE == refused {
            return -EBADF;
        }
        let mut set = old_flags;
        if flags & RWF_NOWAIT != 0 {
            set |= O_NONBLOCK;
        }
        if cnt <= MAX_IOV && iov_total(iov, cnt, mmu) > 0 {
            // an eventfd has no `write_iter`, so Linux takes only RWF_HIPRI there
            let hipri_only = write && is_eventfd;
            // as on tmpfs: a regular file cannot promise not to wait (see `no_nowait` above)
            if flags & !RWF_KNOWN != 0
                || (hipri_only && flags & !RWF_HIPRI != 0)
                || (no_nowait && flags & RWF_NOWAIT != 0)
            {
                return -EOPNOTSUPP;
            }
            if flags & RWF_APPEND != 0 && flags & RWF_NOAPPEND != 0 {
                return -EINVAL;
            }
            if flags & RWF_APPEND != 0 {
                set |= O_APPEND;
            } else if flags & RWF_NOAPPEND != 0 {
                set &= !O_APPEND;
            }
        }
        // RWF_APPEND and RWF_NOAPPEND are O_APPEND for this one call
        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().flags = set;
        let r = match (write, at_cursor) {
            (true, true) => self.sys_writev([fd, iov, cnt, 0, 0, 0], mmu, out),
            (true, false) => self.sys_pwritev(fd, iov, cnt, offset, mmu, out),
            (false, true) => self.sys_readv(fd, iov, cnt, mmu),
            (false, false) => self.sys_preadv(fd, iov, cnt, offset, mmu),
        };
        desc_mut(&self.files, &mut self.descs_mut(), fd32).unwrap().flags = old_flags;
        r
    }

    fn is_eventfd(&self, fd: u64) -> bool {
        let Some(file) = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)) else {
            return false;
        };
        matches!(file.kind, FileKind::Inode(ino)
            if matches!(self.inodes().get(&ino).map(|i| &i.kind), Some(InodeKind::EventFd { .. })))
    }

    fn sys_eventfd2(&mut self, initval: u32, flags: u32) -> i64 {
        const EFD_SEMAPHORE: u32 = 1;
        if flags & !(EFD_SEMAPHORE | O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        if self.scratch_inode_count() >= MAX_SCRATCH_FILES {
            return -ENOSPC;
        }
        if self.files.len() >= MAX_OPEN_FDS {
            return -EMFILE;
        }
        let ino = self.shared_files.next_ino.get();
        self.shared_files.next_ino.set(self.shared_files.next_ino.get() + 1);
        self.inodes_mut().insert(
            ino,
            Inode {
                kind: InodeKind::EventFd {
                    count: u64::from(initval),
                    semaphore: flags & EFD_SEMAPHORE != 0,
                },
                ino,
                mode: 0o600,
                nlink: 0,
                times: FileTimes::now(),
            },
        );
        let file = OpenFile {
            kind: FileKind::Inode(ino),
            offset: 0,
            flags: O_RDWR | (flags & O_NONBLOCK),
            dir: None,
            listed: None,
        };
        match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
            Ok(fd) => fd as i64,
            Err(e) => {
                self.cleanup_inode(ino);
                e
            }
        }
    }

    fn fd_kind(&self, fd: u64) -> Option<FileKind> {
        u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)).map(|f| f.kind)
    }

    fn is_timerfd(&self, fd: u64) -> bool {
        matches!(self.fd_kind(fd), Some(FileKind::TimerFd(_)))
    }

    /// The timer behind `fd`, which `timerfd_settime` and `timerfd_gettime` take as a C `int`: `EBADF` for a
    /// negative or closed one, `EINVAL` for a descriptor that is not a timerfd.
    fn timerfd_of(&self, fd: u64) -> Result<u64, i64> {
        let fd = fd as i32;
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)).ok_or(-EBADF)?;
        match file.kind {
            FileKind::TimerFd(id) => Ok(id),
            _ => Err(-EINVAL),
        }
    }

    /// `timerfd_create(clockid, flags)`; both arguments are C `int`s. Only `CLOCK_REALTIME`, `CLOCK_MONOTONIC`
    /// and `CLOCK_BOOTTIME` work; the two alarm clocks need `CAP_WAKE_ALARM`, which the guest does not have.
    fn sys_timerfd_create(&mut self, clockid: u64, flags: u64) -> i64 {
        let (clockid, flags) = (clockid as i32, flags as u32);
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return -EINVAL;
        }
        match clockid {
            0 | 1 | 7 => {}
            8 | 9 => return -EPERM,
            _ => return -EINVAL,
        }
        let id = self.shared_files.next_timerfd.get();
        self.shared_files
            .next_timerfd
            .set(self.shared_files.next_timerfd.get() + 1);
        self.timerfds_mut().insert(
            id,
            TimerFdState {
                clockid: clockid as u64,
                next_expiry_ns: None,
                interval_ns: 0,
                expirations: 0,
                woke: 0,
                rearm: None,
            },
        );
        let file = OpenFile {
            kind: FileKind::TimerFd(id),
            offset: 0,
            flags: O_RDWR | (flags & O_NONBLOCK),
            dir: None,
            listed: None,
        };
        match self.alloc_fd(file, flags & O_CLOEXEC != 0, 0) {
            Ok(fd) => fd as i64,
            Err(e) => {
                self.timerfds_mut().remove(&id);
                e
            }
        }
    }

    /// The current time of timer `id`'s clock in nanoseconds.
    fn timerfd_now(&self, id: u64) -> u128 {
        let clockid = self.timerfds().get(&id).map_or(1, |t| t.clockid);
        let (sec, nsec) = self.clock_now(clockid).unwrap_or((0, 0));
        u128::from(sec) * 1_000_000_000 + u128::from(nsec)
    }

    /// Counts the expirations that have passed (one for a one-shot timer, which then disarms; every interval
    /// that went by for a periodic one) into `expirations`.
    fn timerfd_sync(&mut self, id: u64) {
        let now = self.timerfd_now(id);
        let mut timerfds = self.timerfds_mut();
        let Some(t) = timerfds.get_mut(&id) else { return };
        let Some(expiry) = t.next_expiry_ns.filter(|&e| e <= now) else {
            return;
        };
        match (now - expiry).checked_div(t.interval_ns) {
            // one-shot: it fires once and disarms
            None => {
                t.expirations = t.expirations.saturating_add(1);
                t.next_expiry_ns = None;
            }
            Some(late) => {
                let n = 1 + late;
                t.expirations = t.expirations.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
                t.next_expiry_ns = Some(expiry + n * t.interval_ns);
            }
        }
    }

    /// Time left to the next expiry (zero when disarmed) and the interval, as `timerfd_gettime` reports them.
    fn timerfd_remaining(&self, id: u64) -> (u128, u128) {
        let now = self.timerfd_now(id);
        self.timerfds().get(&id).map_or((0, 0), |t| {
            (t.next_expiry_ns.map_or(0, |e| e.saturating_sub(now)), t.interval_ns)
        })
    }

    fn timerfd_readable(&self, id: u64) -> bool {
        let now = self.timerfd_now(id);
        self.timerfds()
            .get(&id)
            .is_some_and(|t| t.expirations > 0 || t.next_expiry_ns.is_some_and(|e| e <= now))
    }

    /// `timerfd_gettime(fd, curr_value)`: the descriptor is checked before the pointer.
    fn sys_timerfd_gettime(&mut self, fd: u64, curr: u64, mmu: &mut Memory) -> i64 {
        let id = match self.timerfd_of(fd) {
            Ok(id) => id,
            Err(e) => return e,
        };
        self.timerfd_sync(id);
        // Linux restarts an expired interval timer here, so it wakes its watchers again at the next expiry
        let now = self.timerfd_now(id);
        let tick = self.shared_files.wakes.next();
        if let Some(t) = self.timerfds_mut().get_mut(&id)
            && t.expirations > 0
            && let Some(next) = t.next_expiry_ns.filter(|_| t.interval_ns != 0)
        {
            // a restart whose time has come has woken the watchers, whether or not they have looked since
            if let Some((earlier, _)) = t.rearm.filter(|&(_, at)| now >= at) {
                t.woke = t.woke.max(earlier);
            }
            t.rearm = Some((tick, next));
        }
        let (value, interval) = self.timerfd_remaining(id);
        if mmu.write_bytes(curr, &itimerspec_bytes(value, interval)).is_err() {
            return -EFAULT;
        }
        0
    }

    /// `timerfd_settime(fd, flags, new_value, old_value)`. Linux reads `new_value` first (`EFAULT`), then checks
    /// the flags and times (`EINVAL`), then the descriptor; `old_value` is written last, so an unwritable one
    /// is `EFAULT` after the new timer is already armed. Setting a timer throws unread expirations away.
    fn sys_timerfd_settime(&mut self, fd: u64, flags: u64, new: u64, old: u64, mmu: &mut Memory) -> i64 {
        const TFD_TIMER_ABSTIME: u32 = 1;
        const TFD_SETTIME_FLAGS: u32 = 3; // TFD_TIMER_ABSTIME | TFD_TIMER_CANCEL_ON_SET
        let mut raw = [0u8; 32];
        if mmu.read_bytes(new, &mut raw).is_err() {
            return -EFAULT;
        }
        let field = |i: usize| i64::from_le_bytes(raw[i * 8..i * 8 + 8].try_into().unwrap());
        let (interval_sec, interval_nsec, value_sec, value_nsec) = (field(0), field(1), field(2), field(3));
        let valid = |sec: i64, nsec: i64| sec >= 0 && (0..1_000_000_000).contains(&nsec);
        let flags = flags as u32;
        if flags & !TFD_SETTIME_FLAGS != 0 || !valid(interval_sec, interval_nsec) || !valid(value_sec, value_nsec) {
            return -EINVAL;
        }
        let id = match self.timerfd_of(fd) {
            Ok(id) => id,
            Err(e) => return e,
        };
        self.timerfd_sync(id);
        let (old_value, old_interval) = self.timerfd_remaining(id);
        let now = self.timerfd_now(id);
        let to_ns = |sec: i64, nsec: i64| sec as u128 * 1_000_000_000 + nsec as u128;
        let value = to_ns(value_sec, value_nsec);
        if let Some(t) = self.timerfds_mut().get_mut(&id) {
            t.interval_ns = to_ns(interval_sec, interval_nsec);
            t.expirations = 0;
            t.woke = self.shared_files.wakes.next();
            t.rearm = None;
            t.next_expiry_ns = match value {
                0 => None,
                v if flags & TFD_TIMER_ABSTIME != 0 => Some(v),
                v => Some(now + v),
            };
        }
        if old != 0
            && mmu
                .write_bytes(old, &itimerspec_bytes(old_value, old_interval))
                .is_err()
        {
            return -EFAULT;
        }
        0
    }

    /// Takes the expirations of timer `id` for a read of `space` bytes: `EINVAL` under 8 bytes (checked first),
    /// `EAGAIN` while there are none. The count is gone even when the guest's buffer then turns out unwritable.
    fn timerfd_read(&mut self, id: u64, space: u64) -> Result<u64, i64> {
        if space < 8 {
            return Err(-EINVAL);
        }
        self.timerfd_sync(id);
        let at = self.shared_files.wakes.next();
        match self.timerfds_mut().get_mut(&id) {
            Some(t) if t.expirations > 0 => {
                t.woke = at;
                Ok(std::mem::take(&mut t.expirations))
            }
            Some(_) => Err(-EAGAIN),
            None => Err(-EBADF),
        }
    }

    /// `readv` of a timerfd: the 8-byte count is spread over the buffers. A total under 8 bytes is `EINVAL`
    /// (nothing at all is 0, as for any file), and a buffer past the eighth byte stays untouched.
    fn timerfd_readv(&mut self, id: u64, iov: u64, cnt: u64, mmu: &mut Memory) -> i64 {
        let mut bufs = Vec::new();
        let mut total = 0u64;
        for i in 0..cnt {
            let (Ok(base), Ok(len)) = (
                mmu.read_u64(iov.wrapping_add(i * 16)),
                mmu.read_u64(iov.wrapping_add(i * 16 + 8)),
            ) else {
                return -EFAULT;
            };
            bufs.push((base, len));
            total = total.saturating_add(len);
        }
        if total == 0 {
            return 0;
        }
        let ticks = match self.timerfd_read(id, total) {
            Ok(ticks) => ticks.to_le_bytes(),
            Err(e) => return e,
        };
        let mut done = 0usize;
        for (base, len) in bufs {
            let n = (len.min((8 - done) as u64)) as usize;
            if n > 0 && mmu.write_bytes(base, &ticks[done..done + n]).is_err() {
                return -EFAULT;
            }
            done += n;
        }
        8
    }

    /// Before a blocking read of an armed timerfd that has not expired: waits for the expiry, so the read that
    /// follows finds it. `--deterministic` moves the clock (whole milliseconds, rounded up) instead of waiting;
    /// otherwise the host sleeps, counted against `MAX_REAL_SLEEP_NS` as `nanosleep` is. `space` is the room
    /// the read has, since a read that fails with `EINVAL` waits for nothing. A disarmed timer is not waited
    /// for here: its read answers `EAGAIN` and the runner parks the thread (`is_blocking_stream`).
    fn timerfd_wait(&mut self, fd: u64, space: u64) -> Option<Outcome> {
        let file = u32::try_from(fd).ok().and_then(|fd| self.file_of(fd))?;
        let FileKind::TimerFd(id) = file.kind else { return None };
        if space < 8 || file.flags & O_NONBLOCK != 0 {
            return None;
        }
        let wait = self.timerfd_time_left(id)?;
        self.wait_on_clock(wait, "read a timerfd that expires in")
    }

    /// How long until timerfd `id` fires: `None` when it is disarmed or has already fired.
    fn timerfd_time_left(&mut self, id: u64) -> Option<u128> {
        self.timerfd_sync(id);
        let expiry = {
            let timerfds = self.timerfds();
            timerfds
                .get(&id)
                .and_then(|t| t.next_expiry_ns.filter(|_| t.expirations == 0))
        };
        Some(expiry?.saturating_sub(self.timerfd_now(id)))
    }

    /// When the timer fires, in guest monotonic nanoseconds, that the call `nr` would now sleep the host for: a
    /// blocking read of an armed timerfd, in real time. `--deterministic` moves the clock instead, which costs the
    /// other threads nothing.
    pub(super) fn timer_read_due(&mut self, nr: u64, a: &[u64; 6], mmu: &Memory) -> Option<u128> {
        if self.deterministic_ticks.is_some() {
            return None;
        }
        let space = match nr {
            SYS_READ => a[2],
            SYS_READV => iov_total(a[1], a[2], mmu),
            SYS_PREADV2 if a[3] == u64::MAX && a[5] as u32 & RWF_NOWAIT == 0 => iov_total(a[1], a[2], mmu),
            _ => return None,
        };
        let file = u32::try_from(a[0]).ok().and_then(|fd| self.file_of(fd))?;
        let FileKind::TimerFd(id) = file.kind else { return None };
        if space < 8 || file.flags & O_NONBLOCK != 0 {
            return None;
        }
        let left = self.timerfd_time_left(id).filter(|&left| left > 0)?;
        Some(self.clock_ns(1).saturating_add(left))
    }

    /// What a timed wait that begins now is measured from if other threads run on past its end. Under
    /// `--deterministic` the virtual clock stands still while a thread only computes, so each instruction retired from
    /// here on counts as a nanosecond, as it does for a signal wait.
    pub(super) fn wait_began(&self) -> u64 {
        self.retired_instructions
    }

    /// The monotonic time to compare a wait begun at `began` with.
    pub(super) fn wait_clock_ns(&self, began: u64) -> u128 {
        let computed = self
            .deterministic_ticks
            .map_or(0, |_| self.retired_instructions.saturating_sub(began));
        self.clock_ns(1) + u128::from(computed)
    }

    /// A wait that ended at `end` on the monotonic clock is over: the virtual clock shows no earlier time.
    pub(super) fn virtual_time_reaches(&mut self, end: u128) {
        if let Some(ticks) = &mut self.deterministic_ticks {
            *ticks = (*ticks).max(u64::try_from(end.div_ceil(1_000_000)).unwrap_or(u64::MAX));
        }
    }

    /// `wait` nanoseconds went by: moves the virtual clock, which each process has of its own under
    /// `--deterministic`. The host clock needs no help.
    pub(super) fn pass_virtual_time(&mut self, wait: u128) {
        if let Some(ticks) = &mut self.deterministic_ticks {
            *ticks = ticks.saturating_add(u64::try_from(wait.div_ceil(1_000_000)).unwrap_or(u64::MAX));
        }
    }

    /// Lets `wait` nanoseconds pass: the virtual clock moves under `--deterministic`, else the host sleeps.
    pub(super) fn wait_on_clock(&mut self, wait: u128, what: &str) -> Option<Outcome> {
        if self.deterministic_ticks.is_some() {
            self.pass_virtual_time(wait);
            return None;
        }
        let total = self.real_slept_ns.saturating_add(wait);
        if total > MAX_REAL_SLEEP_NS {
            return Some(Outcome::BudgetExhausted(format!(
                "real sleep limit: the guest {what} {}.{:09} s, which would bring this \
                 run's real sleep time past {} s (run with --deterministic to move the guest clock instead of waiting)",
                wait / 1_000_000_000,
                wait % 1_000_000_000,
                MAX_REAL_SLEEP_NS / 1_000_000_000
            )));
        }
        self.real_slept_ns = total;
        std::thread::sleep(std::time::Duration::from_nanos(wait as u64));
        None
    }

    fn sys_brk(&mut self, addr: u64, mmu: &mut Memory) -> i64 {
        if addr < self.brk_start || addr > self.brk_start + MAX_BRK_GROWTH {
            return self.brk_cur as i64; // Linux returns the unchanged break on failure.
        }
        let new_end = align_up(addr);
        if new_end > self.brk_mapped_end {
            mmu.map_untouched(
                self.brk_mapped_end,
                (new_end - self.brk_mapped_end) as usize,
                Permission::READ_WRITE,
            );
        } else if new_end < self.brk_mapped_end {
            mmu.unmap_range(new_end, (self.brk_mapped_end - new_end) as usize);
        }
        self.brk_mapped_end = new_end;
        self.brk_cur = addr;
        addr as i64
    }

    fn mapped_pages(mmu: &Memory, addr: u64, len: u64) -> u64 {
        let end = addr.saturating_add(len);
        mmu.regions_in(addr, end)
            .iter()
            .map(|&(s, e, _)| e.min(end).saturating_sub(s.max(addr)) / PAGE)
            .sum()
    }

    /// Merges each shared page with its file: bytes the guest stored go to the file, and the rest of the page takes
    /// the file's bytes. The bytes of the last page past the end of the file stay in memory only, as on Linux.
    pub(super) fn sync_shared(&mut self, mmu: &mut Memory) -> Result<(), String> {
        let mut inodes = self.shared_files.inodes.borrow_mut();
        for (&addr, page) in &mut self.shared_pages {
            // A file that is unlinked and closed is gone: nothing can look at it any more.
            let Some(inode) = inodes.get_mut(&page.ino) else {
                continue;
            };
            let InodeKind::Regular(data) = &mut inode.kind else {
                continue;
            };
            if data.len() != page.file_len {
                return Err("a file with a MAP_SHARED writable mapping changed size".into());
            }
            let mut shadow = page.file.shadow.borrow_mut();
            let len = shadow.len();
            if len == 0 {
                continue;
            }
            let Some(perm) = mmu.get_page(addr >> 12).map(|p| p.perm) else {
                continue;
            };
            let file = &mut data[page.offset..page.offset + len];
            let mut memory = [0u8; PAGE as usize];
            if !perm.read {
                mmu.protect_range(addr, PAGE as usize, Permission::READ_WRITE);
            }
            let read = mmu.read_bytes(addr, &mut memory[..len]);
            if !perm.read {
                mmu.protect_range(addr, PAGE as usize, perm);
            }
            read.map_err(|e| format!("syncing a MAP_SHARED mapping: {e}"))?;
            let memory = &memory[..len];
            if memory == &shadow[..] && file == &shadow[..] {
                continue;
            }
            for ((byte, &mem), &was) in file.iter_mut().zip(memory).zip(shadow.iter()) {
                if mem != was {
                    *byte = mem;
                    inode.times.wrote();
                }
            }
            shadow.copy_from_slice(file);
            if memory != file {
                if !perm.write {
                    mmu.protect_range(addr, PAGE as usize, Permission::READ_WRITE);
                }
                let written = mmu.write_bytes(addr, file);
                if !perm.write {
                    mmu.protect_range(addr, PAGE as usize, perm);
                }
                written.map_err(|e| format!("syncing a MAP_SHARED mapping: {e}"))?;
            }
        }
        Ok(())
    }

    /// `msync`: `dispatch` has already brought the file up to date, so only the errors are left.
    fn sys_msync(&self, addr: u64, len: u64, flags: u64, mmu: &Memory) -> i64 {
        if !addr.is_multiple_of(PAGE) || flags & !(MS_ASYNC | MS_INVALIDATE | MS_SYNC) != 0 {
            return -EINVAL;
        }
        if flags & MS_ASYNC != 0 && flags & MS_SYNC != 0 {
            return -EINVAL;
        }
        // Linux page-aligns with wrap-around, so a length near the top of the address space becomes 0.
        let len = len.wrapping_add(PAGE - 1) & !(PAGE - 1);
        match addr.checked_add(len) {
            Some(end) if len == 0 || self.covered(addr, end, mmu) => 0,
            _ => -ENOMEM,
        }
    }

    /// `mlock`, `munlock`, and `mlock2`: validate flags and page-rounded range coverage as a no-op
    /// (the emulator has no swap and does not enforce `RLIMIT_MEMLOCK`).
    fn sys_mlock(&self, addr: u64, len: u64, flags: u64, mmu: &Memory) -> i64 {
        if flags & !MLOCK_ONFAULT != 0 {
            return -EINVAL;
        }
        if len == 0 {
            return 0;
        }
        let start = addr & !(PAGE - 1);
        let off = addr & (PAGE - 1);
        let Some(with_off) = len.checked_add(off) else {
            return -EINVAL;
        };
        let Some(aligned) = with_off.checked_add(PAGE - 1).map(|v| v & !(PAGE - 1)) else {
            return -EINVAL;
        };
        let Some(end) = start.checked_add(aligned) else {
            return -EINVAL;
        };
        if self.covered(start, end, mmu) { 0 } else { -ENOMEM }
    }

    /// `mprotect` adding `PROT_WRITE` to shared pages: stops if their file has another mapping.
    fn allow_shared_stores(&mut self, addr: u64, len: u64) -> Result<(), String> {
        for (_, page) in self.shared_pages.range_mut(addr..addr.saturating_add(len)) {
            if self.mappings.iter().filter(|m| m.file == Some(page.ino)).count() > 1 {
                return Err("mprotect: PROT_WRITE on a MAP_SHARED mapping of a file with a second mapping".into());
            }
            page.writable = true;
        }
        Ok(())
    }

    fn count_mappings(&mut self) {
        let bytes = self.mappings.capacity() * std::mem::size_of::<Mapping>();
        self.mappings_charge = Charge::new(bytes as u64);
    }

    fn forget_mapping(&mut self, start: u64, end: u64) {
        self.shm_unmapped(start, end);
        self.shared_pages.retain(|&addr, _| addr < start || addr >= end);
        // Most new mappings overlap none: keep the list, rather than build a copy of it.
        if !self.mappings.iter().any(|m| m.start < end && m.end > start) {
            return;
        }
        let mut ranges = Vec::new();
        for &m in &self.mappings {
            if m.end <= start || m.start >= end {
                ranges.push(m);
            } else {
                if m.start < start {
                    ranges.push(Mapping {
                        start: m.start,
                        end: start,
                        private_anon: m.private_anon,
                        file: m.file,
                    });
                }
                if m.end > end {
                    ranges.push(Mapping {
                        start: end,
                        end: m.end,
                        private_anon: m.private_anon,
                        file: m.file,
                    });
                }
            }
        }
        self.mappings = ranges;
        self.count_mappings();
    }

    pub(super) fn covered(&self, start: u64, end: u64, mmu: &Memory) -> bool {
        let mut ranges: Vec<(u64, u64)> = self.mappings.iter().map(|m| (m.start, m.end)).collect();
        ranges.extend(mmu.regions_in(start, end).into_iter().map(|(s, e, _)| (s, e)));
        ranges.sort_unstable();
        let mut next = start;
        for (s, e) in ranges {
            if s > next {
                break;
            }
            next = next.max(e);
            if next >= end {
                return true;
            }
        }
        false
    }

    fn overlaps_mapping(&self, start: u64, end: u64, mmu: &Memory) -> bool {
        self.mappings.iter().any(|m| m.start < end && m.end > start) || !mmu.regions_in(start, end).is_empty()
    }

    fn accounted_bytes(&self, mmu: &Memory, start: u64, len: u64) -> u64 {
        self.mappings
            .iter()
            .map(|m| {
                let lo = m.start.max(start);
                let hi = m.end.min(start + len);
                if hi > lo {
                    Self::mapped_pages(mmu, lo, hi - lo) * PAGE
                } else {
                    0
                }
            })
            .sum()
    }

    fn sys_mmap(&mut self, a: [u64; 6], mmu: &mut Memory) -> Result<i64, String> {
        let (addr, len, prot, flags, fd, offset) = (a[0], a[1], a[2], a[3], a[4] as i64, a[5]);
        if !offset.is_multiple_of(PAGE) {
            return Ok(-EINVAL);
        }
        let is_file = flags & MAP_ANONYMOUS == 0;
        let open_file = if is_file {
            match u32::try_from(fd).ok().and_then(|fd| self.file_of(fd)) {
                Some(file) => Some((file.flags, file.kind)),
                None => return Ok(-EBADF),
            }
        } else {
            None
        };
        if len == 0 || len > u64::MAX - (PAGE - 1) || prot & !7 != 0 {
            return Ok(-EINVAL);
        }
        let len = align_up(len);
        let file_map = if let Some((file_flags, file_kind)) = open_file {
            match self.validate_file_mmap(file_flags, file_kind, offset, len, prot, flags) {
                Ok(spec) => Some(spec),
                Err(errno) => return Ok(errno),
            }
        } else {
            None
        };
        // A file mapping holds its bytes even while PROT_NONE, and so does a shared anonymous one, whose pages a
        // fork has to hand on; a private anonymous one is only a reservation.
        let shared_anon = file_map.is_none() && flags & MAP_SHARED != 0;
        let backed = if prot == 0 && file_map.is_none() && !shared_anon {
            0
        } else {
            len
        };
        if backed > MAX_MMAP_CALL {
            return Ok(-ENOMEM);
        }
        let fixed_noreplace = flags & MAP_FIXED_NOREPLACE != 0;
        let base = if flags & MAP_FIXED != 0 || fixed_noreplace {
            if addr % PAGE != 0 || addr < PAGE || addr.checked_add(len).is_none_or(|e| e > self.layout.stack_bottom()) {
                return Ok(-EINVAL);
            }
            if fixed_noreplace && self.overlaps_mapping(addr, addr + len, mmu) {
                return Ok(-EEXIST);
            }
            addr
        } else {
            // Hints are advisory. Never overlap a live reservation or a fixed mapping.
            let hint = addr & !(PAGE - 1);
            let from = if hint >= self.layout.mmap_base
                && hint.checked_add(len).is_some_and(|e| e <= self.layout.mmap_limit)
            {
                hint
            } else {
                self.mmap_next
            };
            let Some(base) = self.free_span(from, len, None, mmu) else {
                return Ok(-ENOMEM);
            };
            base
        };
        // Pages wholly past the end of the file are reserved but hold nothing (see `Memory::map_past_eof`).
        let in_file = match file_map {
            Some((ino, ..)) => {
                let size = match self.inodes().get(&ino).map(|inode| &inode.kind) {
                    Some(InodeKind::Regular(data) | InodeKind::HostFile(data)) => data.len() as u64,
                    _ => 0,
                };
                align_up(size.saturating_sub(offset)).min(len)
            }
            None => len,
        };
        let backed = backed.min(in_file);
        let old = self.accounted_bytes(mmu, base, len);
        if self.mmap_total.saturating_sub(old) + backed > MAX_MMAP_TOTAL {
            return Ok(-ENOMEM);
        }
        // Each mapping is its own copy, so two of one file would not see each other's stores.
        if let Some((ino, _, _, shared)) = file_map {
            let end = base + len;
            let stores_elsewhere = self
                .shared_pages
                .iter()
                .any(|(&at, p)| p.ino == ino && p.writable && (at < base || at >= end));
            let mapped_elsewhere = self
                .mappings
                .iter()
                .any(|m| m.file == Some(ino) && (m.start < base || m.end > end));
            if stores_elsewhere || shared && prot & PROT_WRITE != 0 && mapped_elsewhere {
                return Err(format!(
                    "mmap of file descriptor {fd}: a second mapping of a file with a MAP_SHARED writable mapping"
                ));
            }
        }
        mmu.unmap_range(base, len as usize);
        self.forget_mapping(base, base + len);
        // Two shared mappings of one file in one process keep a copy each, merged through the file alone.
        let mapped_here = file_map.is_some_and(|(ino, ..)| self.shared_pages.values().any(|p| p.ino == ino));
        self.mappings.push(Mapping {
            start: base,
            end: base + len,
            private_anon: file_map.is_none() && flags & MAP_SHARED == 0,
            file: file_map.map(|(ino, ..)| ino),
        });
        self.count_mappings();
        if let Some((ino, start, end, shared)) = file_map {
            let bytes: Vec<u8> = match self.inodes().get(&ino).map(|inode| &inode.kind) {
                Some(InodeKind::Regular(data) | InodeKind::HostFile(data)) => data[start..end].to_vec(),
                _ => Vec::new(),
            };
            mmu.map_range(base, in_file as usize, Permission::READ_WRITE);
            mmu.write_bytes(base, &bytes)
                .map_err(|e| format!("mmap: copying the file: {e}"))?;
            if shared {
                let file_len = match self.inodes().get(&ino).map(|inode| &inode.kind) {
                    Some(InodeKind::Regular(data)) => data.len(),
                    _ => 0,
                };
                let mut chunks = bytes.chunks(PAGE as usize);
                // The pages past the end of the file share one empty copy.
                let past_end = FilePage::new(&[]);
                self.shared_files
                    .file_pages
                    .borrow_mut()
                    .retain(|_, page| page.strong_count() > 0);
                for at in (0..len).step_by(PAGE as usize) {
                    let file = match chunks.next() {
                        Some(chunk) => {
                            let file = if mapped_here {
                                FilePage::new(chunk)
                            } else {
                                self.file_page(ino, offset + at, chunk)
                            };
                            mmu.share_page(base + at, file.frame.clone());
                            file
                        }
                        None => past_end.clone(),
                    };
                    self.shared_pages.insert(
                        base + at,
                        SharedPage {
                            ino,
                            offset: (offset + at) as usize,
                            writable: prot & PROT_WRITE != 0,
                            file_len,
                            file,
                            _entry: Charge::page_entry(),
                        },
                    );
                }
            }
            mmu.protect_range(base, in_file as usize, protection(prot));
            mmu.map_past_eof(base + in_file, len - in_file, protection(prot));
        } else if backed != 0 {
            if shared_anon {
                mmu.map_range(base, len as usize, protection(prot));
                for at in (0..len).step_by(PAGE as usize) {
                    mmu.share_page(base + at, SharedFrame::new());
                }
            } else {
                mmu.map_untouched(base, len as usize, protection(prot));
            }
        }
        self.mmap_total = self.mmap_total.saturating_sub(old) + backed;
        self.mmap_next = self.mmap_next.max(base + len);
        Ok(base as i64)
    }

    /// The page of file `ino` at `offset` that a process already maps, or a new one that holds `bytes`.
    fn file_page(&self, ino: u64, offset: u64, bytes: &[u8]) -> Rc<FilePage> {
        let mut pages = self.shared_files.file_pages.borrow_mut();
        let mapped = pages.get(&(ino, offset)).and_then(Weak::upgrade);
        if let Some(page) = mapped.filter(|page| page.shadow.borrow().len() == bytes.len()) {
            return page;
        }
        let page = FilePage::new(bytes);
        pages.insert((ino, offset), Rc::downgrade(&page));
        page
    }

    /// Validates a file-backed `mmap` request after `offset` alignment, `fd` lookup, and `len` page-alignment,
    /// returning `(ino, start, end, shared)` into the inode's byte slice. The mapping is a snapshot copy
    /// (which is what `MAP_PRIVATE` promises; read-only `MAP_SHARED` uses the same copy and does not see later
    /// writes; pages past the end of the file raise `SIGBUS`). `shared` marks a `MAP_SHARED` mapping of a descriptor
    /// open for writing, which `sync_shared` keeps coherent with the file.
    fn validate_file_mmap(
        &self,
        file_flags: u32,
        file_kind: FileKind,
        offset: u64,
        len: u64,
        prot: u64,
        flags: u64,
    ) -> Result<(u64, usize, usize, bool), i64> {
        // Linux's do_mmap order: mapping type/flags, offset overflow, access mode, then mappable file kind.
        let kind = flags & MAP_TYPE;
        if kind != MAP_SHARED && kind != MAP_PRIVATE && kind != MAP_SHARED_VALIDATE {
            return Err(-EINVAL);
        }
        if kind == MAP_SHARED_VALIDATE && flags & !(MAP_TYPE | MAP_FIXED | MAP_FIXED_NOREPLACE) != 0 {
            return Err(-EOPNOTSUPP);
        }
        if offset > (i64::MAX as u64).saturating_sub(len) {
            return Err(-EOVERFLOW);
        }
        let access = file_flags & O_ACCMODE;
        let shared_write = kind != MAP_PRIVATE && prot & PROT_WRITE != 0;
        if access == O_WRONLY || shared_write && access != O_RDWR {
            return Err(-EACCES);
        }
        let FileKind::Inode(ino) = file_kind else {
            return Err(-ENODEV);
        };
        let size = match self.inodes().get(&ino).map(|inode| &inode.kind) {
            Some(InodeKind::Regular(data) | InodeKind::HostFile(data)) => data.len() as u64,
            _ => return Err(-ENODEV),
        };
        let (start, end) = (offset.min(size) as usize, offset.saturating_add(len).min(size) as usize);
        Ok((ino, start, end, kind != MAP_PRIVATE && access == O_RDWR))
    }

    fn sys_mprotect(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        let (addr, len, prot) = (a[0], a[1], a[2]);
        if addr % PAGE != 0 || prot & !7 != 0 || len > u64::MAX - (PAGE - 1) {
            return -EINVAL;
        }
        let len = align_up(len);
        let Some(end) = addr.checked_add(len) else {
            return -ENOMEM;
        };
        if len == 0 {
            return 0;
        }
        if !self.covered(addr, end, mmu) {
            return -ENOMEM;
        }
        if prot & PROT_WRITE != 0 && self.shm_read_only_in(addr, len) {
            return -EACCES;
        }
        let old = Self::mapped_pages(mmu, addr, len) * PAGE;
        if prot != 0 {
            let additional = len - old - mmu.past_eof_bytes(addr, len);
            if len > MAX_MMAP_CALL || self.mmap_total + additional > MAX_MMAP_TOTAL {
                return -ENOMEM;
            }
            mmu.commit_range(addr, len as usize, protection(prot));
            self.mmap_total += additional;
        } else {
            mmu.protect_range(addr, len as usize, Permission::NONE);
        }
        0
    }

    fn sys_munmap(&mut self, addr: u64, len: u64, mmu: &mut Memory) -> i64 {
        if !addr.is_multiple_of(PAGE) || len == 0 || len > u64::MAX - (PAGE - 1) {
            return -EINVAL;
        }
        let len = align_up(len);
        if addr < PAGE || addr.checked_add(len).is_none_or(|e| e > self.layout.stack_bottom()) {
            return -EINVAL;
        }
        let freed = self.accounted_bytes(mmu, addr, len);
        mmu.unmap_range(addr, len as usize);
        self.forget_mapping(addr, addr + len);
        self.mmap_total = self.mmap_total.saturating_sub(freed);
        0
    }

    /// `mremap(old, old_len, new_len, flags)` for anonymous read/write mappings, as musl's
    /// `realloc` of large blocks uses it. Shrinking is in place. Growing moves the block
    /// (MREMAP_MAYMOVE) to fresh address space and copies the contents; without MAYMOVE, or
    /// with MREMAP_FIXED, growth fails with ENOMEM/EINVAL so callers fall back to copying.
    fn sys_mremap(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        let (old, old_len, new_len, flags) = (a[0], a[1], a[2], a[3]);
        if !old.is_multiple_of(PAGE) || old_len == 0 || new_len == 0 || flags & !MREMAP_MAYMOVE != 0 {
            return -EINVAL;
        }
        // Linux: a length that page-aligns past the top of the address space is EINVAL (PAGE_ALIGN wraps to 0)
        if old_len > u64::MAX - (PAGE - 1) || new_len > u64::MAX - (PAGE - 1) {
            return -EINVAL;
        }
        let (old_len, new_len) = (align_up(old_len), align_up(new_len));
        // musl pthread_getattr_np probes the main stack with a non-moving
        // growth request, stopping when it reaches an unmapped page.
        if old >= self.layout.stack_bottom()
            && old.checked_add(old_len).is_some_and(|e| e <= self.layout.stack_top)
            && flags == 0
            && new_len > old_len
            && Self::mapped_pages(mmu, old, old_len) * PAGE == old_len
        {
            return -ENOMEM;
        }
        if old < self.layout.mmap_base
            || old.checked_add(old_len).is_none_or(|e| e > self.layout.stack_bottom())
            || Self::mapped_pages(mmu, old, old_len) * PAGE != old_len
        {
            return -EFAULT;
        }
        if new_len == old_len {
            return old as i64;
        }
        if new_len < old_len {
            let freed = old_len - new_len;
            // Give back only bytes this process charged. A `brk` page in the mmap window was
            // never charged, so subtracting the whole tail would underflow the budget.
            let charged = self.accounted_bytes(mmu, old + new_len, freed).min(self.mmap_total);
            mmu.unmap_range(old + new_len, freed as usize);
            self.forget_mapping(old + new_len, old + old_len);
            self.mmap_total -= charged;
            return old as i64;
        }
        // Linux moves a `brk` vma with `MREMAP_MAYMOVE`. Those pages are not in the mmap ledger,
        // so only the charged overlap is released; the moved block is then charged in full.
        let charged = self.accounted_bytes(mmu, old, old_len).min(self.mmap_total);
        let rest = self.mmap_total - charged;
        if flags & MREMAP_MAYMOVE == 0
            || new_len > MAX_MMAP_CALL
            || rest.checked_add(new_len).is_none_or(|total| total > MAX_MMAP_TOTAL)
        {
            return -ENOMEM;
        }
        let Some(base) = self.free_span(self.mmap_next, new_len, Some((old, old + old_len)), mmu) else {
            return -ENOMEM;
        };
        // An execute-only mapping still moves: the kernel remaps its pages without reading them.
        let perms = mmu.regions_in(old, old + old_len);
        if !perms.iter().all(|(.., p)| p.read) && !perms.iter().all(|(.., p)| p.execute) {
            return -EFAULT;
        }
        let file = self
            .mappings
            .iter()
            .find(|m| m.start <= old && old < m.end)
            .and_then(|m| m.file);
        self.forget_mapping(old, old + old_len);
        self.mappings.push(Mapping {
            start: base,
            end: base + new_len,
            private_anon: true,
            file,
        });
        self.count_mappings();
        self.mmap_next = base + new_len;
        mmu.map_untouched(base, new_len as usize, Permission::READ_WRITE);
        mmu.move_bytes(old, base, old_len);
        self.mmap_total = rest + new_len;
        base as i64
    }

    /// The first span of `len` bytes at or above `from` that meets no reservation and none of `also`,
    /// or `None` when the window ends first.
    fn span_from(&self, from: u64, len: u64, also: &[(u64, u64)]) -> Option<u64> {
        let mut base = from;
        loop {
            let end = base.checked_add(len).filter(|&e| e <= self.layout.mmap_limit)?;
            let taken = self
                .mappings
                .iter()
                .map(|m| (m.start, m.end))
                .chain(also.iter().copied())
                .filter(|&(s, e)| s < end && e > base)
                .map(|(_, e)| e)
                .max();
            match taken {
                Some(e) => base = e,
                None => return Some(base),
            }
        }
    }

    /// A free span for a new or moved mapping: at or above `from`, and once nothing is left there,
    /// from the bottom of the window, so that freed addresses are used again. That second search also
    /// keeps clear of pages mapped without a reservation. `source` is the span a `mremap` moves from.
    fn free_span(&self, from: u64, len: u64, source: Option<(u64, u64)>, mmu: &Memory) -> Option<u64> {
        self.span_from(from, len, source.as_slice()).or_else(|| {
            let mut taken: Vec<_> = mmu.regions().into_iter().map(|(s, e, _)| (s, e)).collect();
            taken.extend(source);
            self.span_from(self.layout.mmap_base, len, &taken)
        })
    }

    /// `madvise(addr, len, advice)`: `MADV_DONTNEED` gives back private anonymous pages (`MAP_PRIVATE |
    /// MAP_ANONYMOUS` and the `brk` heap), which then read as zeros; file-backed/shared mappings and other advice
    /// values are left intact.
    fn sys_madvise(&mut self, addr: u64, len: u64, advice: u64, mmu: &mut Memory) -> i64 {
        if !addr.is_multiple_of(PAGE) || len > u64::MAX - (PAGE - 1) {
            return -EINVAL;
        }
        let aligned = align_up(len);
        let Some(end) = addr.checked_add(aligned) else {
            return -EINVAL;
        };
        if advice != MADV_DONTNEED || aligned == 0 {
            return 0;
        }
        let mut ranges: Vec<(u64, u64)> = self
            .mappings
            .iter()
            .filter(|m| m.private_anon && m.start < end && m.end > addr)
            .map(|m| (m.start.max(addr), m.end.min(end)))
            .collect();
        if self.brk_mapped_end > self.brk_start && self.brk_start < end && self.brk_mapped_end > addr {
            ranges.push((self.brk_start.max(addr), self.brk_mapped_end.min(end)));
        }
        for (lo, hi) in ranges {
            mmu.discard_range(lo, hi - lo);
        }
        0
    }

    /// Whether a `pid_t` argument names the caller: 0, its process id or the calling thread's id.
    fn is_caller(&self, pid: i32) -> bool {
        pid == 0 || pid == self.pid as i32 || pid == self.current_tid as i32
    }

    /// The pid argument of the scheduler queries and affinity calls: the caller, or pid 1, the first process,
    /// which a forked child is answered about with its own values (`docs/LIMITS.md`).
    fn sched_target(&self, pid: u64) -> Result<(), i64> {
        match pid as i32 {
            p if p < 0 => Err(-EINVAL),
            p if self.is_caller(p) || p == PID as i32 => Ok(()),
            _ => Err(-ESRCH),
        }
    }

    /// The `which`/`who` pair of `getpriority`/`setpriority`: this process, its group, or its user.
    fn priority_target(&self, which: i32, who: i32) -> Result<(), i64> {
        let own = match which {
            0 => return self.sched_target(who as u64).map_err(|_| -ESRCH),
            1 => self.pgid as i32,
            2 => UID as i32,
            _ => return Err(-EINVAL),
        };
        if who == 0 || who == own { Ok(()) } else { Err(-ESRCH) }
    }

    fn sys_sched_getparam(&self, pid: u64, param: u64, mmu: &mut Memory) -> i64 {
        if param == 0 || (pid as i32) < 0 {
            return -EINVAL;
        }
        if let Err(e) = self.sched_target(pid) {
            return e;
        }
        if mmu.write_bytes(param, &0i32.to_le_bytes()).is_err() {
            -EFAULT
        } else {
            0
        }
    }

    /// `sched_setscheduler`, and with no `policy` `sched_setparam`, which keeps the one in force. As for an
    /// unprivileged Linux process whose `RLIMIT_RTPRIO` and `RLIMIT_NICE` are 0: it may move between
    /// `SCHED_OTHER`, `SCHED_BATCH` and `SCHED_IDLE`, but not out of `SCHED_IDLE`, not to a real-time
    /// policy, and it may not clear `SCHED_RESET_ON_FORK` (`EPERM`).
    fn sys_sched_setscheduler(&mut self, pid: i32, policy: Option<i32>, param: u64, mmu: &Memory) -> i64 {
        if policy.is_some_and(|p| p < 0) || param == 0 || pid < 0 {
            return -EINVAL;
        }
        let mut priority = [0u8; 4];
        if mmu.read_bytes(param, &mut priority).is_err() {
            return -EFAULT;
        }
        if !self.is_caller(pid) {
            return -ESRCH;
        }
        let priority = i32::from_le_bytes(priority);
        let new = policy.unwrap_or(self.sched_policy);
        let (old_base, new_base) = (self.sched_policy & !SCHED_RESET_ON_FORK, new & !SCHED_RESET_ON_FORK);
        let realtime = matches!(new_base, SCHED_FIFO | SCHED_RR);
        // SCHED_DEADLINE is refused too: its parameters come from `sched_setattr` and are zero here
        if !(realtime || matches!(new_base, SCHED_OTHER | SCHED_BATCH | SCHED_IDLE))
            || !(0..=99).contains(&priority)
            || realtime != (priority != 0)
        {
            return -EINVAL;
        }
        let leaves_idle = old_base == SCHED_IDLE && new_base != SCHED_IDLE;
        let clears_reset = self.sched_policy & !new & SCHED_RESET_ON_FORK != 0;
        if realtime || leaves_idle || clears_reset {
            return -EPERM;
        }
        self.sched_policy = new;
        0
    }

    /// `setpriority`: an unprivileged guest may only keep or raise its nice value (`EACCES` otherwise).
    fn sys_setpriority(&mut self, which: i32, who: i32, nice: i32) -> i64 {
        if let Err(e) = self.priority_target(which, who) {
            return e;
        }
        let nice = nice.clamp(-20, 19);
        if nice < self.nice {
            return -EACCES;
        }
        self.nice = nice;
        0
    }

    /// `times`: all CPU time counts as user time and there are no children; the result and the fields are in
    /// ticks of 1/100 s.
    fn sys_times(&self, buf: u64, mmu: &mut Memory) -> i64 {
        let ticks = |clk| self.clock_now(clk).map_or(0, |(s, ns)| s * 100 + ns / 10_000_000);
        if buf != 0 {
            let mut tms = [0u8; 32];
            tms[..8].copy_from_slice(&ticks(2).to_le_bytes());
            if mmu.write_bytes(buf, &tms).is_err() {
                return -EFAULT;
            }
        }
        ticks(1) as i64
    }

    /// The current time of clock `clk` (`CLOCK_REALTIME` 0, `MONOTONIC` 1, the CPU-time clocks 2 and 3,
    /// `MONOTONIC_RAW` 4, the coarse forms of 0 and 1 as 5 and 6, `BOOTTIME` 7) as seconds and nanoseconds,
    /// without advancing the deterministic clock. A coarse clock reads the same time as its fine one.
    fn clock_now(&self, clk: u64) -> Option<(u64, u64)> {
        let clk = match clk {
            0..=4 | 7 => clk,
            CLOCK_REALTIME_COARSE => 0,
            CLOCK_MONOTONIC_COARSE => 1,
            _ => return None,
        };
        Some(if let Some(ticks) = self.deterministic_ticks {
            if matches!(clk, 2 | 3) {
                (
                    self.retired_instructions / 1_000_000_000,
                    self.retired_instructions % 1_000_000_000,
                )
            } else {
                let epoch = if clk == 0 { 1_700_000_000 } else { 0 };
                (epoch + ticks / 1000, (ticks % 1000) * 1_000_000)
            }
        } else {
            match clk {
                0 => {
                    let d = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default();
                    (d.as_secs(), d.subsec_nanos() as u64)
                }
                1 | 4 | 7 => {
                    let d = self.started.elapsed() + std::time::Duration::from_secs(1000);
                    (d.as_secs(), d.subsec_nanos() as u64)
                }
                2 | 3 => {
                    let d = self.started.elapsed();
                    (d.as_secs(), d.subsec_nanos() as u64)
                }
                _ => unreachable!(),
            }
        })
    }

    /// The guest's clock `clk` (0: real time, 1: monotonic) in nanoseconds.
    pub(super) fn clock_ns(&self, clk: u64) -> u128 {
        self.clock_now(clk)
            .map_or(0, |(sec, nsec)| u128::from(sec) * 1_000_000_000 + u128::from(nsec))
    }

    fn sys_clock_gettime(&mut self, clk: u64, ts: u64, mmu: &mut Memory) -> i64 {
        let Some((sec, nsec)) = self.clock_now(clk) else {
            return -EINVAL;
        };
        let mut buf = [0u8; 16];
        buf[..8].copy_from_slice(&sec.to_le_bytes());
        buf[8..].copy_from_slice(&nsec.to_le_bytes());
        if mmu.write_bytes(ts, &buf).is_err() {
            -EFAULT
        } else {
            if let Some(ticks) = &mut self.deterministic_ticks
                && !matches!(clk, 2 | 3)
            {
                *ticks = ticks.saturating_add(1);
            }
            0
        }
    }

    fn sys_clock_getres(&mut self, clk: u64, res: u64, mmu: &mut Memory) -> i64 {
        if self.clock_now(clk).is_none() {
            return -EINVAL;
        }
        if res == 0 {
            return 0;
        }
        // 1 ns, or one timer tick for a coarse clock (AArch64 Linux's default HZ is 250)
        let ns: u64 = if matches!(clk, CLOCK_REALTIME_COARSE | CLOCK_MONOTONIC_COARSE) {
            4_000_000
        } else {
            1
        };
        let mut buf = [0u8; 16];
        buf[8..].copy_from_slice(&ns.to_le_bytes());
        if mmu.write_bytes(res, &buf).is_err() {
            -EFAULT
        } else {
            0
        }
    }

    /// `nanosleep(req, rem)` (`clk` None) and `clock_nanosleep(clk, flags, req, rem)`. With `--deterministic`
    /// the wall and monotonic clocks jump ahead by the sleep (whole milliseconds, rounded up) instead of waiting;
    /// otherwise the host sleeps, up to `MAX_REAL_SLEEP_NS` in total per run; a sleep past that stops the run
    /// (`Outcome::BudgetExhausted`) without waiting. `TIMER_ABSTIME` sleeps until that time on `clk`. An `alarm`
    /// or `setitimer` signal that has an effect cuts the sleep short (`EINTR`), and a relative sleep then reports
    /// the time left in `rem`.
    fn sys_nanosleep(&mut self, clk: Option<u64>, flags: u64, req: u64, rem: u64, mmu: &mut Memory) -> Outcome {
        const TIMER_ABSTIME: u64 = 1;
        // Linux cannot sleep on a coarse clock, and says so before it reads the request
        if matches!(clk, Some(CLOCK_REALTIME_COARSE | CLOCK_MONOTONIC_COARSE)) {
            return Outcome::Return(-EOPNOTSUPP);
        }
        let (Ok(sec), Ok(nsec)) = (mmu.read_u64(req), mmu.read_u64(req.wrapping_add(8))) else {
            return Outcome::Return(-EFAULT);
        };
        if (sec as i64) < 0 || nsec >= 1_000_000_000 {
            return Outcome::Return(-EINVAL);
        }
        let mut ns = u128::from(sec) * 1_000_000_000 + u128::from(nsec);
        if let Some(clk) = clk {
            if matches!(clk, 2 | 3) {
                return Outcome::Return(-EINVAL); // sleeping on the calling thread's own CPU-time clock
            }
            let Some((now_s, now_ns)) = self.clock_now(clk) else {
                return Outcome::Return(-EINVAL);
            };
            if flags & TIMER_ABSTIME != 0 {
                ns = ns.saturating_sub(u128::from(now_s) * 1_000_000_000 + u128::from(now_ns));
            }
        }
        // beside other threads or processes the sleep is a wait, so that they run meanwhile
        if self.beside || self.is_asleep(self.current_tid) {
            return self.sleep_beside(ns, if flags & TIMER_ABSTIME == 0 { rem } else { 0 }, mmu);
        }
        if let Some(wait) = self.itimer_interrupts_within(ns) {
            if let Err(stop) = self.wait_ns(wait) {
                return stop;
            }
            let outcome = self.fire_itimer();
            if outcome != Outcome::Return(0) {
                return outcome;
            }
            if rem != 0 && flags & TIMER_ABSTIME == 0 {
                let left = ns - wait;
                if mmu.write_u64(rem, (left / 1_000_000_000) as u64).is_err()
                    || mmu
                        .write_u64(rem.wrapping_add(8), (left % 1_000_000_000) as u64)
                        .is_err()
                {
                    return Outcome::Return(-EFAULT);
                }
            }
            return Outcome::Return(-EINTR);
        }
        match self.wait_ns(ns) {
            Ok(()) => Outcome::Return(0),
            Err(stop) => stop,
        }
    }

    /// `rt_sigsuspend(mask, sigsetsize)`: waits under `mask` until a handled signal, then answers `EINTR`; the
    /// thread's own mask comes back once the handler's frame is built (`end_ready_wait`). `EAGAIN` asks the runner to
    /// make the thread wait and run the call again.
    fn sys_rt_sigsuspend(&mut self, mask_ptr: u64, size: u64, mmu: &Memory) -> Outcome {
        let expired = std::mem::take(&mut self.wait_expired);
        if size != 8 {
            return Outcome::Return(-EINVAL);
        }
        let Ok(mask) = mmu.read_u64(mask_ptr) else {
            return Outcome::Return(-EFAULT);
        };
        let mut ended = self.wait_for_ready(Some(mask), false);
        if ended.is_none() {
            // an interval timer is what can still end the wait when no thread can run
            let alarm = self.alarm_ending_ready_wait();
            self.wait_timed = alarm.is_some();
            self.wait_for = alarm;
            if expired && let Some(wait) = alarm {
                if let Some(stop) = self.wait_on_clock(wait, "asked rt_sigsuspend to wait") {
                    return stop;
                }
                ended = self
                    .alarm_before_rescan()
                    .or_else(|| self.wait_for_ready(Some(mask), false));
            }
        }
        match ended {
            // the call is never started again: a signal whose handler this thread runs ends it
            Some(Outcome::Restart) => Outcome::Return(-EINTR),
            Some(outcome) => outcome,
            None => Outcome::Return(-EAGAIN),
        }
    }

    /// `pause()` (a `ppoll` of nothing with no timeout) while a timer is due to interrupt it. `sys_ppoll` waits
    /// when no timer is armed; with an armed one that cannot interrupt, the call still returns at once.
    fn pause_for_alarm(&mut self) -> Outcome {
        let Some(wait) = self.itimer_interrupts_within(u128::MAX) else {
            return Outcome::Return(0);
        };
        if let Err(stop) = self.wait_ns(wait) {
            return stop;
        }
        match self.fire_itimer() {
            Outcome::Return(0) => Outcome::Return(-EINTR),
            other => other,
        }
    }

    /// Lets `ns` nanoseconds pass: the deterministic clock jumps, otherwise the host sleeps.
    fn wait_ns(&mut self, ns: u128) -> Result<(), Outcome> {
        if let Some(ticks) = &mut self.deterministic_ticks {
            *ticks = ticks.saturating_add(ns.div_ceil(1_000_000) as u64);
        } else {
            let total = self.real_slept_ns.saturating_add(ns);
            if total > MAX_REAL_SLEEP_NS {
                return Err(Outcome::BudgetExhausted(format!(
                    "real sleep limit: the guest asked to sleep {}.{:09} s, which would bring this run's real \
                     sleep time past {} s (run with --deterministic to move the guest clock instead of waiting)",
                    ns / 1_000_000_000,
                    ns % 1_000_000_000,
                    MAX_REAL_SLEEP_NS / 1_000_000_000
                )));
            }
            self.real_slept_ns = total;
            std::thread::sleep(std::time::Duration::from_nanos(ns as u64));
        }
        Ok(())
    }

    /// The clock `ITIMER_REAL` runs on. With `--deterministic` it is the virtual clock plus one nanosecond per
    /// retired instruction, so a busy loop that makes no system call still reaches its alarm.
    pub(super) fn itimer_now(&self) -> u128 {
        match self.deterministic_ticks {
            Some(ticks) => u128::from(ticks) * 1_000_000 + u128::from(self.retired_instructions),
            None => self.started.elapsed().as_nanos(),
        }
    }

    /// How long until an armed `ITIMER_REAL` fires.
    pub(super) fn itimer_wait(&self) -> Option<u128> {
        let timer = self.itimer.as_ref()?;
        Some(timer.deadline.saturating_sub(self.itimer_now()))
    }

    /// How long until the timer fires, if that is within `ns` and its `SIGALRM` would do something now: one that is
    /// blocked or ignored interrupts nothing.
    fn itimer_interrupts_within(&self, ns: u128) -> Option<u128> {
        let timer = self.itimer.as_ref()?;
        let wait = timer.deadline.saturating_sub(self.itimer_now());
        (wait <= ns && self.signal_would_act(super::signals::SIGALRM)).then_some(wait)
    }

    /// Whether an `alarm`/`setitimer` expiry is due.
    pub(super) fn itimer_due(&self) -> bool {
        self.itimer.as_ref().is_some_and(|t| t.deadline <= self.itimer_now())
    }

    /// Raises `SIGALRM` for a due timer and re-arms a periodic one; expiries missed meanwhile count once, as a
    /// pending standard signal does. `Return(0)` unless the signal's default action ends the run.
    pub(super) fn fire_itimer(&mut self) -> Outcome {
        let now = self.itimer_now();
        rearm(&mut self.itimer, now);
        self.send_timer_signal(SIGALRM)
    }

    /// The process's threads retired `instructions` more.
    pub(super) fn ran(&mut self, instructions: usize) {
        self.cpu_ns += instructions as u128;
    }

    /// Raises `SIGVTALRM` or `SIGPROF` for a CPU-time timer that is due, re-arming as [`Process::fire_itimer`] does.
    pub(super) fn fire_cpu_timer(&mut self) -> Option<Outcome> {
        let now = self.cpu_ns;
        let due = |timer: &Option<ITimer>| timer.as_ref().is_some_and(|t| t.deadline <= now);
        let which = self.cpu_timers.iter().position(due)?;
        rearm(&mut self.cpu_timers[which], now);
        Some(self.send_timer_signal([SIGVTALRM, SIGPROF][which]))
    }

    /// The `(interval, value)` pair `getitimer` reports, in nanoseconds. An armed timer never reads as zero.
    fn itimer_read(&self, which: u64) -> (u128, u128) {
        let (timer, now) = match which {
            ITIMER_REAL => (&self.itimer, self.itimer_now()),
            _ => (&self.cpu_timers[which as usize - 1], self.cpu_ns),
        };
        match timer {
            Some(t) => (t.interval, t.deadline.saturating_sub(now).max(1000)),
            None => (0, 0),
        }
    }

    fn write_itimer(&self, addr: u64, (interval, value): (u128, u128), mmu: &mut Memory) -> i64 {
        for (i, ns) in [interval, value].into_iter().enumerate() {
            let us = ns.div_ceil(1000);
            let at = addr.wrapping_add(i as u64 * 16);
            if mmu.write_u64(at, (us / 1_000_000) as u64).is_err()
                || mmu.write_u64(at.wrapping_add(8), (us % 1_000_000) as u64).is_err()
            {
                return -EFAULT;
            }
        }
        0
    }

    fn sys_getitimer(&mut self, which: u64, curr: u64, mmu: &mut Memory) -> i64 {
        let which = u64::from(which as u32);
        if which > 2 {
            return -EINVAL;
        }
        self.write_itimer(curr, self.itimer_read(which), mmu)
    }

    /// `setitimer(which, new, old)`.
    fn sys_setitimer(&mut self, which: u64, new: u64, old: u64, mmu: &mut Memory) -> Outcome {
        let which = u64::from(which as u32);
        let mut ns = [0u128; 2];
        if new != 0 {
            let mut words = [0u64; 4];
            for (i, word) in words.iter_mut().enumerate() {
                let Ok(v) = mmu.read_u64(new.wrapping_add(i as u64 * 8)) else {
                    return Outcome::Return(-EFAULT);
                };
                *word = v;
            }
            for (i, pair) in words.chunks_exact(2).enumerate() {
                if (pair[0] as i64) < 0 || pair[1] >= 1_000_000 {
                    return Outcome::Return(-EINVAL);
                }
                ns[i] = u128::from(pair[0]) * 1_000_000_000 + u128::from(pair[1]) * 1000;
            }
        }
        if which > 2 {
            return Outcome::Return(-EINVAL);
        }
        let [interval, value] = ns;
        let before = self.itimer_read(which);
        let (timer, now) = match which {
            ITIMER_REAL => {
                let now = self.itimer_now();
                (&mut self.itimer, now)
            }
            _ => (&mut self.cpu_timers[which as usize - 1], self.cpu_ns),
        };
        *timer = (value != 0).then(|| ITimer {
            deadline: now + value,
            interval,
        });
        Outcome::Return(if old != 0 {
            self.write_itimer(old, before, mmu)
        } else {
            0
        })
    }

    fn sys_gettimeofday(&mut self, tv: u64, _tz: u64, mmu: &mut Memory) -> i64 {
        if tv == 0 {
            return 0;
        }
        let (sec, nsec) = if let Some(ticks) = self.deterministic_ticks {
            let epoch = 1_700_000_000u64;
            (epoch + ticks / 1000, (ticks % 1000) * 1_000_000)
        } else {
            let d = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (d.as_secs(), d.subsec_nanos() as u64)
        };
        let usec = nsec / 1000;
        let mut buf = [0u8; 16];
        buf[..8].copy_from_slice(&sec.to_le_bytes());
        buf[8..].copy_from_slice(&usec.to_le_bytes());
        if mmu.write_bytes(tv, &buf).is_err() {
            -EFAULT
        } else {
            if let Some(ticks) = &mut self.deterministic_ticks {
                *ticks = ticks.saturating_add(1);
            }
            0
        }
    }
}

/// Size of the AArch64 Linux `struct rusage`: two `timeval`s (`ru_utime`, `ru_stime`, 16 bytes each) then
/// fourteen 8-byte longs (`ru_maxrss` .. `ru_nivcsw`).
const RUSAGE_SIZE: usize = 2 * 16 + 14 * 8;

/// The wait status of a continued child (`WIFCONTINUED`).
const CONTINUED_STATUS: i32 = 0xffff;

/// Size of the AArch64 Linux `siginfo_t`.
const SIGINFO_SIZE: usize = 128;
/// `si_signo` of a child state change.
const SIGCHLD: i32 = 17;
const SIGCONT: i32 = 18;
/// `si_code` of a `SIGCHLD` siginfo for a child that exited normally.
const CLD_EXITED: i32 = 1;
/// `si_code` of a `SIGCHLD` siginfo for a child killed by a signal.
const CLD_KILLED: i32 = 2;
/// `si_code` of a `SIGCHLD` siginfo for a child killed by a signal that dumped core.
const CLD_DUMPED: i32 = 3;

/// Linux's `eligible_child` clone check, shared by `wait4` and `waitid`: with `__WALL` (`WALL`) every
/// child is eligible; otherwise a child is eligible only when its `clone` exit signal is `SIGCHLD` (a
/// normal child) and `__WCLONE` (`WCLONE`) is clear, or it is not `SIGCHLD` (a "clone" child, exit
/// signal 0 included) and `__WCLONE` is set. The check is about the child's own exit signal, so a
/// child reparented to init is `SIGCHLD` again and waits normally (`reparent_leader`).
fn clone_child_matches(child: &Child, options: u32) -> bool {
    if options & WALL != 0 {
        return true;
    }
    (child.exit_signal != super::signals::SIGCHLD) == (options & WCLONE != 0)
}

/// Linux's 128-byte `SIGCHLD` `siginfo_t` for a child a wait reports: `si_code`/`si_status` decoded from the raw
/// wait status, and the `_sigchld` fields at their arm64 offsets (`si_pid` 16, `si_uid` 20, `si_status` 24);
/// everything else is zero. A normal exit (`code << 8`) is `CLD_EXITED` with the exit code, a signal death (the
/// signal number, core-dump bit 0x80) is `CLD_KILLED`/`CLD_DUMPED` with the signal, a stop (`sig << 8 | 0x7f`) is
/// `CLD_STOPPED` and a continue (`0xffff`) `CLD_CONTINUED`.
fn child_siginfo(pid: u32, status: i32) -> [u8; SIGINFO_SIZE] {
    let (code, si_status) = if status == CONTINUED_STATUS {
        (CLD_CONTINUED, SIGCONT)
    } else if status & 0xff == 0x7f {
        (CLD_STOPPED, status >> 8)
    } else if status & 0x7f == 0 {
        (CLD_EXITED, status >> 8)
    } else if status & 0x80 != 0 {
        (CLD_DUMPED, status & 0x7f)
    } else {
        (CLD_KILLED, status & 0x7f)
    };
    let mut info = [0u8; SIGINFO_SIZE];
    info[0..4].copy_from_slice(&SIGCHLD.to_le_bytes());
    info[8..12].copy_from_slice(&code.to_le_bytes());
    info[16..20].copy_from_slice(&(pid as i32).to_le_bytes());
    info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
    info[24..28].copy_from_slice(&si_status.to_le_bytes());
    info
}

/// `getrusage(who, usage)` for `RUSAGE_SELF` (0) and `RUSAGE_CHILDREN` (-1). The guest keeps no resource
/// accounting and never has waited-for children, so every field is zero: the answer is the same on every run.
/// `who` is a C `int`: only the low 32 bits of x0 count, so `mov w0, #-1` (x0 = `0xffff_ffff`) is `RUSAGE_CHILDREN`.
/// Any other `who` (including `RUSAGE_THREAD`) is `-EINVAL`; `who` is checked before the pointer, as Linux does.
fn sys_getrusage(who: i32, usage: u64, mmu: &mut Memory) -> i64 {
    if who != 0 && who != -1 {
        return -EINVAL;
    }
    if mmu.write_bytes(usage, &[0u8; RUSAGE_SIZE]).is_err() {
        -EFAULT
    } else {
        0
    }
}

fn sys_uname(buf: u64, mmu: &mut Memory) -> i64 {
    let fields = ["Linux", "ounce-core", "6.1.0-ounce-core", "#1 SMP", "aarch64", "(none)"];
    let mut data = vec![0u8; 65 * 6];
    for (i, f) in fields.iter().enumerate() {
        data[i * 65..i * 65 + f.len()].copy_from_slice(f.as_bytes());
    }
    if mmu.write_bytes(buf, &data).is_err() {
        -EFAULT
    } else {
        0
    }
}

/// Setting affinity on a 1-CPU machine. The mask must be a multiple of 8 and include CPU 0 (the only
/// online CPU); requesting a mask without CPU 0 returns -EINVAL.
fn sys_sched_setaffinity(len: u64, mask: u64, mmu: &Memory) -> i64 {
    if len < 8 || !len.is_multiple_of(8) {
        return -EINVAL;
    }
    let mut buf = [0u8; 8];
    if mmu.read_bytes(mask, &mut buf).is_err() {
        return -EFAULT;
    }
    let mask_val = u64::from_le_bytes(buf);
    if (mask_val & 1) == 0 {
        return -EINVAL;
    }
    0
}

/// The guest sees one CPU. Like the kernel, the mask is one `unsigned long` (8 bytes,
/// CPU 0 set), `len` must hold it and be a multiple of 8, and the return value is the
/// number of bytes written. musl's `sysconf(_SC_NPROCESSORS_ONLN)` asks this at startup.
fn sys_sched_getaffinity(len: u64, mask: u64, mmu: &mut Memory) -> i64 {
    if len < 8 || !len.is_multiple_of(8) {
        return -EINVAL;
    }
    if mmu.write_bytes(mask, &1u64.to_le_bytes()).is_err() {
        -EFAULT
    } else {
        8
    }
}

/// Reports CPU 0 and NUMA node 0. tcache is unused in modern Linux.
fn sys_getcpu(cpu_ptr: u64, node_ptr: u64, _tcache: u64, mmu: &mut Memory) -> i64 {
    if cpu_ptr != 0 && mmu.write_u32(cpu_ptr, 0).is_err() {
        return -EFAULT;
    }
    if node_ptr != 0 && mmu.write_u32(node_ptr, 0).is_err() {
        return -EFAULT;
    }
    0
}

const RLIMIT_CPU: u64 = 0;
const RLIMIT_FSIZE: u64 = 1;
const RLIMIT_DATA: u64 = 2;
const RLIMIT_STACK: u64 = 3;
const RLIMIT_CORE: u64 = 4;
const RLIMIT_NPROC: u64 = 6;
const RLIMIT_NOFILE: u64 = 7;
const RLIMIT_MEMLOCK: u64 = 8;
const RLIMIT_AS: u64 = 9;
const RLIM_INFINITY: u64 = u64::MAX;
/// What `RLIMIT_MEMLOCK` reports: enough for ordinary mlock use, not the host's number.
const MEMLOCK_LIMIT: u64 = 65536;

/// Writes an `rlimit` / `rlimit64` (two `u64`s, current then maximum).
fn write_rlimit(ptr: u64, (cur, max): (u64, u64), mmu: &mut Memory) -> i64 {
    if mmu.write_u64(ptr, cur).is_err() || mmu.write_u64(ptr.saturating_add(8), max).is_err() {
        -EFAULT
    } else {
        0
    }
}

/// `mlockall(flags)`: validates Linux's flag rules as a no-op (no swap exists).
fn sys_mlockall(flags: u64) -> i64 {
    if flags == 0 || flags & !(MCL_CURRENT | MCL_FUTURE | MCL_ONFAULT) != 0 || flags == MCL_ONFAULT {
        -EINVAL
    } else {
        0
    }
}

/// AArch64 Linux name for a syscall number, for the unimplemented-syscall diagnosis only.
/// A name here does not mean the call is implemented. Numbers follow Linux's generic syscall table
/// (`common` and `64`, plus `renameat`, `rlimit` and `memfd_secret`).
pub fn syscall_name(nr: u64) -> Option<&'static str> {
    Some(match nr {
        17 => "getcwd",
        19 => "eventfd2",
        20 => "epoll_create1",
        21 => "epoll_ctl",
        22 => "epoll_pwait",
        23 => "dup",
        24 => "dup3",
        25 => "fcntl",
        26 => "inotify_init1",
        27 => "inotify_add_watch",
        28 => "inotify_rm_watch",
        29 => "ioctl",
        34 => "mkdirat",
        35 => "unlinkat",
        36 => "symlinkat",
        37 => "linkat",
        38 => "renameat",
        43 => "statfs",
        44 => "fstatfs",
        45 => "truncate",
        46 => "ftruncate",
        47 => "fallocate",
        48 => "faccessat",
        49 => "chdir",
        50 => "fchdir",
        51 => "chroot",
        52 => "fchmod",
        53 => "fchmodat",
        54 => "fchownat",
        55 => "fchown",
        56 => "openat",
        57 => "close",
        59 => "pipe2",
        61 => "getdents64",
        62 => "lseek",
        63 => "read",
        64 => "write",
        65 => "readv",
        66 => "writev",
        67 => "pread64",
        68 => "pwrite64",
        69 => "preadv",
        70 => "pwritev",
        286 => "preadv2",
        287 => "pwritev2",
        71 => "sendfile",
        72 => "pselect6",
        73 => "ppoll",
        74 => "signalfd4",
        76 => "splice",
        78 => "readlinkat",
        79 => "newfstatat",
        80 => "fstat",
        81 => "sync",
        82 => "fsync",
        83 => "fdatasync",
        85 => "timerfd_create",
        86 => "timerfd_settime",
        87 => "timerfd_gettime",
        88 => "utimensat",
        93 => "exit",
        94 => "exit_group",
        95 => "waitid",
        96 => "set_tid_address",
        98 => "futex",
        99 => "set_robust_list",
        100 => "get_robust_list",
        101 => "nanosleep",
        113 => "clock_gettime",
        114 => "clock_getres",
        115 => "clock_nanosleep",
        118 => "sched_setparam",
        119 => "sched_setscheduler",
        120 => "sched_getscheduler",
        121 => "sched_getparam",
        122 => "sched_setaffinity",
        123 => "sched_getaffinity",
        124 => "sched_yield",
        129 => "kill",
        130 => "tkill",
        131 => "tgkill",
        132 => "sigaltstack",
        133 => "rt_sigsuspend",
        134 => "rt_sigaction",
        135 => "rt_sigprocmask",
        136 => "rt_sigpending",
        137 => "rt_sigtimedwait",
        138 => "rt_sigqueueinfo",
        139 => "rt_sigreturn",
        143 => "setregid",
        144 => "setgid",
        145 => "setreuid",
        146 => "setuid",
        147 => "setresuid",
        148 => "getresuid",
        149 => "setresgid",
        150 => "getresgid",
        151 => "setfsuid",
        152 => "setfsgid",
        154 => "setpgid",
        155 => "getpgid",
        156 => "getsid",
        157 => "setsid",
        158 => "getgroups",
        160 => "uname",
        163 => "getrlimit",
        164 => "setrlimit",
        165 => "getrusage",
        166 => "umask",
        167 => "prctl",
        168 => "getcpu",
        169 => "gettimeofday",
        172 => "getpid",
        173 => "getppid",
        174 => "getuid",
        175 => "geteuid",
        176 => "getgid",
        177 => "getegid",
        178 => "gettid",
        179 => "sysinfo",
        194 => "shmget",
        195 => "shmctl",
        196 => "shmat",
        197 => "shmdt",
        198 => "socket",
        199 => "socketpair",
        200 => "bind",
        201 => "listen",
        202 => "accept",
        203 => "connect",
        204 => "getsockname",
        205 => "getpeername",
        206 => "sendto",
        207 => "recvfrom",
        208 => "setsockopt",
        209 => "getsockopt",
        210 => "shutdown",
        211 => "sendmsg",
        212 => "recvmsg",
        214 => "brk",
        215 => "munmap",
        216 => "mremap",
        220 => "clone",
        221 => "execve",
        222 => "mmap",
        223 => "fadvise64",
        226 => "mprotect",
        227 => "msync",
        228 => "mlock",
        229 => "munlock",
        230 => "mlockall",
        231 => "munlockall",
        232 => "mincore",
        233 => "madvise",
        235 => "mbind",
        236 => "get_mempolicy",
        237 => "set_mempolicy",
        242 => "accept4",
        260 => "wait4",
        261 => "prlimit64",
        267 => "syncfs",
        276 => "renameat2",
        277 => "seccomp",
        278 => "getrandom",
        279 => "memfd_create",
        280 => "bpf",
        281 => "execveat",
        282 => "userfaultfd",
        283 => "membarrier",
        284 => "mlock2",
        285 => "copy_file_range",
        291 => "statx",
        293 => "rseq",
        424 => "pidfd_send_signal",
        425 => "io_uring_setup",
        426 => "io_uring_enter",
        427 => "io_uring_register",
        434 => "pidfd_open",
        435 => "clone3",
        436 => "close_range",
        437 => "openat2",
        439 => "faccessat2",
        440 => "process_madvise",
        444 => "landlock_create_ruleset",
        445 => "landlock_add_rule",
        446 => "landlock_restrict_self",
        447 => "memfd_secret",
        449 => "futex_waitv",
        450 => "set_mempolicy_home_node",
        452 => "fchmodat2",
        454 => "futex_wake",
        455 => "futex_wait",
        456 => "futex_requeue",
        462 => "mseal",
        _ => return None,
    })
}

fn describe_unimplemented(nr: u64, a: &[u64; 6]) -> String {
    let name = syscall_name(nr).map(|n| format!(" ({n})")).unwrap_or_default();
    format!(
        "unimplemented Linux syscall {nr}{name}; args x0..x5 = {:#x}, {:#x}, {:#x}, {:#x}, {:#x}, {:#x}",
        a[0], a[1], a[2], a[3], a[4], a[5]
    )
}

fn protection(prot: u64) -> Permission {
    Permission {
        // AArch64: a writable page is also readable; `PROT_EXEC` alone is execute-only.
        read: prot & (PROT_READ | PROT_WRITE) != 0,
        write: prot & PROT_WRITE != 0,
        execute: prot & PROT_EXEC != 0,
    }
}

fn read_path(ptr: u64, mmu: &Memory) -> Result<String, i64> {
    let mut bytes = Vec::new();
    for i in 0..4096 {
        let mut b = [0u8; 1];
        if mmu.read_bytes(ptr.wrapping_add(i), &mut b).is_err() {
            return Err(-EFAULT);
        }
        if b[0] == 0 {
            let s = std::str::from_utf8(&bytes).map_err(|_| -ENOENT)?;
            return Ok(s.to_string());
        }
        bytes.push(b[0]);
    }
    Err(-ENAMETOOLONG)
}

/// The most `#!` scripts one `execve` follows (Linux's `binfmt` recursion limit): an interpreter that is
/// itself a script counts, and the next one is `ELOOP`.
const MAX_SCRIPT_DEPTH: usize = 5;

/// Reads the first line of a `#!` file the way Linux's `binfmt_script` does: the first 256 bytes must hold
/// the newline (a shorter file ends the line at its end), blanks around the line are dropped, the
/// interpreter is the first word and everything after it is one optional argument. An empty interpreter,
/// a line that does not fit and non-UTF-8 text are `ENOEXEC`.
pub(super) fn parse_shebang(image: &[u8]) -> Result<(String, Option<String>), i64> {
    const LINE_MAX: usize = 256;
    let window = &image[..image.len().min(LINE_MAX)];
    let end = match window.iter().position(|&b| b == b'\n') {
        Some(i) => i,
        None if image.len() > LINE_MAX => return Err(-ENOEXEC),
        None => window.len(),
    };
    let line = std::str::from_utf8(&window[2..end]).map_err(|_| -ENOEXEC)?;
    let blank = |c: char| c == ' ' || c == '\t';
    let line = line.trim_matches(blank);
    let (interp, rest) = match line.find(blank) {
        Some(i) => (&line[..i], line[i..].trim_start_matches(blank)),
        None => (line, ""),
    };
    if interp.is_empty() {
        return Err(-ENOEXEC);
    }
    Ok((interp.to_string(), (!rest.is_empty()).then(|| rest.to_string())))
}

/// The NUL-terminated strings an `argv`/`envp` vector points at; a NULL vector is empty, as on Linux. Bounded
/// like the kernel's argument space: a vector that never ends is `E2BIG`.
fn read_string_vec(ptr: u64, mmu: &Memory) -> Result<Vec<String>, i64> {
    const MAX_ARG_STRINGS: usize = 1 << 16;
    if ptr == 0 {
        return Ok(Vec::new());
    }
    let mut strings = Vec::new();
    for i in 0..MAX_ARG_STRINGS {
        let p = mmu.read_u64(ptr.wrapping_add((i as u64) * 8)).map_err(|_| -EFAULT)?;
        if p == 0 {
            return Ok(strings);
        }
        strings.push(read_path(p, mmu)?);
    }
    Err(-E2BIG)
}

/// Looks up guest path `norm` under the host directory `root` as if `root` were the guest's `/` (a chroot). Each
/// component is examined without following it; a symlink's text is resolved again from `root` (an absolute target)
/// or from the link's directory (a relative one), and `..` never climbs above `root`, so nothing outside `root` can
/// be reached. The host never resolves a path itself. `follow_last` says whether a final symlink is followed (stat,
/// open) or returned (lstat, readlink). Errors: `ENOENT`, `ENOTDIR` for a non-directory in the middle, `ELOOP`
/// after 40 symlinks, `EACCES` when the host refuses to look.
fn lookup_in_root(root: &std::path::Path, norm: &str, follow_last: bool) -> Result<std::path::PathBuf, i64> {
    let parts = |text: &str| {
        text.split('/')
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let mut todo: std::collections::VecDeque<String> = parts(norm).into();
    let mut done: Vec<String> = Vec::new();
    let mut links = 0;
    let host = |done: &[String]| done.iter().fold(root.to_path_buf(), |p, c| p.join(c));
    let errno = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            -EACCES
        } else {
            -ENOENT
        }
    };
    while let Some(comp) = todo.pop_front() {
        match comp.as_str() {
            "." => continue,
            ".." => {
                done.pop();
                continue;
            }
            _ => {}
        }
        let here = host(&done).join(&comp);
        let meta = std::fs::symlink_metadata(&here).map_err(errno)?;
        if meta.file_type().is_symlink() && (follow_last || !todo.is_empty()) {
            links += 1;
            if links > 40 {
                return Err(-ELOOP);
            }
            let target = std::fs::read_link(&here).map_err(errno)?.to_string_lossy().into_owned();
            if target.starts_with('/') {
                done.clear();
            }
            for c in parts(&target).into_iter().rev() {
                todo.push_front(c);
            }
            continue;
        }
        if !todo.is_empty() && !meta.is_dir() {
            return Err(-ENOTDIR);
        }
        done.push(comp);
    }
    Ok(host(&done))
}

/// Reads guest path `path` from under the host directory `root`, with the `--root` sandbox rules and the same
/// 256 MiB size limit as a guest `open`.
pub fn read_under_root(root: &std::path::Path, path: &str) -> std::io::Result<Vec<u8>> {
    let not_found = || std::io::Error::new(std::io::ErrorKind::NotFound, format!("{path} is not under the root"));
    let real = lookup_in_root(&root.canonicalize()?, &normalize_path(path), true).map_err(|_| not_found())?;
    let meta = std::fs::metadata(&real)?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{path} is not a regular file"),
        ));
    }
    if meta.len() > MAX_HOST_FILE {
        return Err(std::io::Error::other(format!(
            "{path} is larger than {} MiB",
            MAX_HOST_FILE >> 20
        )));
    }
    let file = std::fs::File::open(&real)?;
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_HOST_FILE + 1), &mut data)?;
    if data.len() as u64 > MAX_HOST_FILE {
        return Err(std::io::Error::other(format!(
            "{path} is larger than {} MiB",
            MAX_HOST_FILE >> 20
        )));
    }
    Ok(data)
}

/// The first line of a passwd or group file whose third field, the id in both, is `id`: the entry a lookup by id
/// finds.
fn entry_for(file: &[u8], id: u64) -> Option<&[u8]> {
    file.split(|&b| b == b'\n')
        .filter(|line| !line.starts_with(b"#"))
        .find(|line| {
            let field = line.split(|&b| b == b':').nth(2);
            field.is_some_and(|field| std::str::from_utf8(field).is_ok_and(|f| f.parse() == Ok(id)))
        })
}

/// The `HOME` of a guest run with `--root` and no environment: the home directory that the tree's `/etc/passwd` gives
/// the guest's uid, else `/tmp`, which is also the home in the line added to a file with no entry.
pub(super) fn guest_home(root: &std::path::Path) -> String {
    let passwd = read_under_root(root, "/etc/passwd").unwrap_or_default();
    entry_for(&passwd, UID)
        .and_then(|line| line.split(|&b| b == b':').nth(5))
        .and_then(|home| std::str::from_utf8(home).ok())
        .filter(|home| !home.is_empty())
        .unwrap_or("/tmp")
        .to_string()
}

fn normalize_path(raw: &str) -> String {
    let mut parts = Vec::new();
    for p in raw.split('/') {
        if p.is_empty() || p == "." {
            continue;
        }
        if p == ".." {
            parts.pop();
        } else {
            parts.push(p);
        }
    }
    format!("/{}", parts.join("/"))
}

/// No guest file has extended attributes, and none can be given one: `listxattr` reports an empty list and
/// `getxattr` `ENODATA`; `setxattr` and `removexattr` are `EROFS` under the read-only `--root`, and in the scratch
/// area `EOPNOTSUPP` and `ENODATA`.
fn xattr_result(nr: u64, fs: GuestFs) -> i64 {
    match (nr, fs) {
        (5..=7 | 14..=16, GuestFs::Root) => -EROFS,
        (5..=7, _) => -EOPNOTSUPP,
        (11..=13, _) => 0,
        _ => -ENODATA,
    }
}

fn host_ino(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::ino(meta)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        0
    }
}

/// The inode number the host's directory listing gives an entry.
fn host_entry_ino(entry: &std::fs::DirEntry) -> u64 {
    #[cfg(unix)]
    {
        std::os::unix::fs::DirEntryExt::ino(entry)
    }
    #[cfg(not(unix))]
    {
        let _ = entry;
        0
    }
}

/// The host entry's permission bits, as a read-only mount shows them; `fallback` where the host has none.
fn host_perm(meta: &std::fs::Metadata, fallback: u32) -> u32 {
    #[cfg(unix)]
    {
        let _ = fallback;
        std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        fallback
    }
}

fn is_scratch_tree(path: &str) -> bool {
    path == "/tmp"
        || path.starts_with("/tmp/")
        || path == "/var/tmp"
        || path.starts_with("/var/tmp/")
        || path == "/dev/shm"
        || path.starts_with("/dev/shm/")
}

fn is_strict_ancestor(parent: &str, child: &str) -> bool {
    child.strip_prefix(parent).is_some_and(|rest| rest.starts_with('/'))
}

fn remap_path(path: &str, from: &str, to: &str) -> Option<String> {
    if path == from {
        Some(to.to_string())
    } else {
        path.strip_prefix(from)
            .and_then(|s| s.strip_prefix('/'))
            .map(|rest| format!("{to}/{rest}"))
    }
}

/// The next `n` bytes of the guest's xorshift random stream (whole 8-byte steps, cut to `n`).
fn random_bytes(rng: &Cell<u64>, n: usize) -> Vec<u8> {
    let mut data = Vec::with_capacity(n + 7);
    while data.len() < n {
        let mut x = rng.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        rng.set(x);
        data.extend_from_slice(&x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes());
    }
    data.truncate(n);
    data
}

#[cfg(test)]
mod mmap_limit_tests {
    use super::*;

    /// Mappings that take no memory still stop at the limit, whichever call makes them.
    #[test]
    fn the_mmap_total_is_limited() {
        let mut proc = Process::new_deterministic(0x10_0000);
        let mut mem = Memory::new();
        let anon = |len, prot| [0, len, prot, MAP_PRIVATE | MAP_ANONYMOUS, u64::MAX, 0];
        let reserved = proc.sys_mmap(anon(2 * PAGE, 0), &mut mem).unwrap() as u64;
        proc.mmap_total = MAX_MMAP_TOTAL - PAGE;
        assert_eq!(proc.sys_mmap(anon(2 * PAGE, 3), &mut mem), Ok(-ENOMEM));
        assert_eq!(proc.sys_mprotect([reserved, 2 * PAGE, 3, 0, 0, 0], &mut mem), -ENOMEM);
        let last = proc.sys_mmap(anon(PAGE, 3), &mut mem).unwrap();
        assert!(last > 0);
        assert_eq!(
            proc.sys_mremap([last as u64, PAGE, 2 * PAGE, MREMAP_MAYMOVE, 0, 0], &mut mem),
            -ENOMEM
        );
        assert_eq!(proc.sys_mmap(anon(PAGE, 3), &mut mem), Ok(-ENOMEM));
        assert_eq!(proc.sys_munmap(last as u64, PAGE, &mut mem), 0);
        assert!(proc.sys_mmap(anon(PAGE, 3), &mut mem).unwrap() > 0);
    }
}

#[cfg(test)]
mod normalize_path_tests {
    use super::normalize_path;

    #[test]
    fn root_and_empty_inputs_collapse_to_slash() {
        for raw in ["", "/", "///", ".", "/./.", "/.//."] {
            assert_eq!(normalize_path(raw), "/", "raw={raw:?}");
        }
    }

    #[test]
    fn dot_dot_pops_preceding_segments() {
        assert_eq!(normalize_path("/a/b/../c"), "/a/c");
        assert_eq!(normalize_path("/a/b/../../c"), "/c");
        assert_eq!(normalize_path("/a/b/.."), "/a");
    }

    #[test]
    fn excess_dot_dot_clamps_at_root() {
        assert_eq!(normalize_path("/.."), "/");
        assert_eq!(normalize_path("/../../../etc/passwd"), "/etc/passwd");
        assert_eq!(normalize_path("../etc/passwd"), "/etc/passwd");
        assert_eq!(normalize_path("/a/../../b/../c"), "/c");
    }

    #[test]
    fn slashes_and_non_special_dot_names_are_preserved_cleanly() {
        assert_eq!(normalize_path("a//b/./c/"), "/a/b/c");
        assert_eq!(normalize_path("/a/.../..foo/bar.."), "/a/.../..foo/bar..");
    }
}
