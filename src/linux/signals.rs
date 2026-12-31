//! Linux AArch64 signal delivery: synchronous SIGSEGV, SIGBUS, SIGILL and SIGTRAP, and signals raised with
//! `tkill`/`tgkill`, `kill` or `rt_sigqueueinfo`. Frames follow the Linux UAPI rt_sigframe/ucontext layout; guest handlers may return or
//! siglongjmp away.
use super::syscalls::{
    E2BIG, EAGAIN, EBADF, EFAULT, EINTR, EINVAL, ENOMEM, EPERM, EPIPE, ESRCH, Outcome, Process, UID,
};
use crate::cpu::{Cpu, CpuError, CpuRegisters, Instruction};
use crate::mmu::{Memory, MemoryError, Permission};
use std::cell::Cell;
use std::rc::Rc;

/// What became of a fault the engine reported.
pub(super) enum SyncFault {
    /// A guest handler now runs.
    Delivered,
    /// Not a guest fault, or `SIGSEGV`/`SIGTRAP` with no usable handler: the runner reports it as a CPU stop.
    NotDelivered,
    /// `SIGILL` or `SIGBUS` that no handler takes: the process dies of that signal, status `128 + signal`.
    Fatal(i32),
}

const FRAME_SIZE: u64 = 4688;
/// `sigaltstack` modes and flags (`ss_flags`).
const SS_ONSTACK: u64 = 1;
const SS_DISABLE: u64 = 2;
const SS_AUTODISARM: u64 = 1 << 31;
/// Smallest alternate stack, `MINSIGSTKSZ` of arm64 Linux (checked on the Apple M3: 5119 is `ENOMEM`, 5120 works).
const MINSIGSTKSZ: u64 = 5120;
/// `si_code` of a signal sent with `tkill`/`tgkill`.
const SI_TKILL: i32 = -6;
/// `si_code` of a signal sent with `kill`.
const SI_USER: i32 = 0;
/// `si_code` of the kernel's own `SIGALRM`.
const SI_KERNEL: i32 = 128;
const SIGPIPE: u64 = 13;
pub(super) const SIGALRM: u64 = 14;
pub(super) const SIGVTALRM: u64 = 26;
pub(super) const SIGPROF: u64 = 27;
pub(super) const SIGCHLD: u64 = 17;
const SIGKILL: u64 = 9;
const SIGCONT: u64 = 18;
/// `si_code` for a child that a stop signal stopped (`CLD_STOPPED`).
pub(super) const CLD_STOPPED: i32 = 5;
/// `si_code` for a stopped child that `SIGCONT` resumed (`CLD_CONTINUED`).
pub(super) const CLD_CONTINUED: i32 = 6;
/// `si_code` for a child that exited normally (`CLD_EXITED`).
pub(super) const CLD_EXITED: i32 = 1;
/// `si_code` for a child killed by a signal (`CLD_KILLED`).
pub(super) const CLD_KILLED: i32 = 2;
/// Most real-time signals held for delivery before `EAGAIN`, in place of `RLIMIT_SIGPENDING`.
const SIGNAL_QUEUE_LIMIT: usize = 1024;
/// `SIGKILL` and `SIGSTOP`, which no mask, disposition or wait set can hold.
pub(super) const UNBLOCKABLE: u64 = 1 << 8 | 1 << 18;
/// `sa_flags`: the interrupted call runs again after the handler.
const SA_RESTART: u64 = 0x1000_0000;
/// Bytes of one `struct signalfd_siginfo`.
const SSI_SIZE: u64 = 128;
/// The synchronous signals `SIGILL`, `SIGTRAP`, `SIGBUS`, `SIGFPE`, `SIGSEGV` and `SIGSYS`, dequeued before the
/// other signals of the same queue.
const SYNCHRONOUS: u64 = 1 << 3 | 1 << 4 | 1 << 6 | 1 << 7 | 1 << 10 | 1 << 30;
/// Signals whose default action dumps core (`SIGQUIT`, `SIGABRT`, `SIGXCPU`, `SIGXFSZ` and the synchronous ones)
/// or stops (`SIGTSTP`, `SIGTTIN`, `SIGTTOU`). A wait for one takes it even from a thread that does not block it,
/// where the default action of any other fatal signal ends the process first.
const WAIT_BEATS_DEFAULT: u64 = SYNCHRONOUS | 1 << 2 | 1 << 5 | 1 << 23 | 1 << 24 | 1 << 19 | 1 << 20 | 1 << 21;

/// A change that job control made to a process, which its parent is told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JobEvent {
    /// This stop signal stopped it.
    Stopped(u64),
    /// `SIGCONT` resumed it.
    Continued,
}

/// One signal waiting to be delivered. As in Linux there are two queues, the thread's own (`tkill`, `tgkill`) and
/// the process's (`kill`, `rt_sigqueueinfo`). Each holds a standard signal at most once and a real-time signal once
/// per send, and the thread's queue is emptied first.
#[derive(Clone)]
pub(super) struct PendingSignal {
    sig: u64,
    /// `Some(tid)` for `tkill`/`tgkill`, `None` for process-directed signals.
    target_tid: Option<u32>,
    /// The first 48 bytes of the `siginfo` that `rt_sigqueueinfo` or `pidfd_send_signal` gave.
    info: Option<[u8; 48]>,
}

/// A thread blocked until there is a signal for it to take, or one whose wait a handled signal ends.
#[derive(Clone)]
pub(super) enum SigWait {
    /// `rt_sigtimedwait`
    Timed {
        set: u64,
        /// When it times out, on the `ITIMER_REAL` clock; `None` waits for ever.
        deadline: Option<u128>,
    },
    /// A blocking `read` of a signalfd.
    Read(SignalRead),
    /// A `read`, `write` or `flock` with nothing to do yet, which takes no signal.
    Io,
    /// A `nanosleep` that other processes run beside.
    Sleep {
        /// When it ends, on the `ITIMER_REAL` clock.
        deadline: u128,
        /// The `--deterministic` clock once it is over.
        end_ticks: u64,
    },
    /// A `pselect6`, `epoll_pwait` or signalfd `ppoll` with nothing ready, which takes no signal. The call's mask is in
    /// force while it waits; `saved` is the thread's own.
    Ready { saved: u64 },
}

/// A `read`, `readv` or `preadv2` of a signalfd.
#[derive(Clone)]
pub(super) struct SignalRead {
    /// The mask of the open file, which `signalfd4` may change while the read waits.
    pub(super) mask: Rc<Cell<u64>>,
    /// The buffers, as (address, length).
    pub(super) bufs: Vec<(u64, u64)>,
}

impl SigWait {
    /// The signals the call takes.
    fn set(&self) -> u64 {
        match self {
            Self::Timed { set, .. } => *set,
            Self::Read(read) => read.mask.get(),
            Self::Io | Self::Ready { .. } | Self::Sleep { .. } => 0,
        }
    }

    fn deadline(&self) -> Option<u128> {
        match self {
            Self::Timed { deadline, .. } => *deadline,
            Self::Sleep { deadline, .. } => Some(*deadline),
            Self::Read(_) | Self::Io | Self::Ready { .. } => None,
        }
    }
}

/// Which members of `siginfo_t`'s union are filled (`siginfo_layout` in `kernel/signal.c`).
#[derive(Clone, Copy)]
enum Layout {
    Kill,
    Timer,
    Poll,
    Fault,
    FaultMceerr,
    Child,
    Queued,
    Sys,
}

fn siginfo_layout(sig: i32, code: i32) -> Layout {
    if code <= SI_USER || code >= SI_KERNEL {
        return match code {
            -2 => Layout::Timer, // SI_TIMER
            -5 => Layout::Poll,  // SI_SIGIO
            ..0 => Layout::Queued,
            _ => Layout::Kill,
        };
    }
    // the signals with codes of their own, up to the last one each has
    let own = match sig {
        4 => Some((11, Layout::Fault)),
        5 => Some((6, Layout::Fault)),
        7 if code >= 4 => Some((5, Layout::FaultMceerr)),
        7 => Some((5, Layout::Fault)),
        8 => Some((15, Layout::Fault)),
        11 => Some((10, Layout::Fault)),
        17 => Some((6, Layout::Child)),
        29 => Some((6, Layout::Poll)),
        31 => Some((2, Layout::Sys)),
        _ => None,
    };
    match own {
        Some((last, layout)) if code <= last => layout,
        _ if code <= 6 => Layout::Poll,
        _ => Layout::Kill,
    }
}

/// `struct signalfd_siginfo` from the start of a `siginfo_t`, as `signalfd_copyinfo` fills it: the members that the
/// layout has, zero elsewhere.
fn signalfd_siginfo(info: &[u8; 48]) -> [u8; SSI_SIZE as usize] {
    let word = |at: usize| i32::from_le_bytes(info[at..at + 4].try_into().unwrap());
    let mut out = [0u8; SSI_SIZE as usize];
    let mut put = |to: usize, from: usize, len: usize| out[to..to + len].copy_from_slice(&info[from..from + len]);
    put(0, 0, 12); // signo, errno, code
    match siginfo_layout(word(0), word(8)) {
        Layout::Kill => {
            put(12, 16, 4); // pid
            put(16, 20, 4); // uid
        }
        Layout::Timer => {
            put(24, 16, 4); // tid
            put(32, 20, 4); // overrun
            put(44, 24, 4); // int
            put(48, 24, 8); // ptr
        }
        Layout::Poll => {
            put(28, 16, 4); // band
            put(20, 24, 4); // fd
        }
        Layout::Fault => put(72, 16, 8), // addr
        Layout::FaultMceerr => {
            put(72, 16, 8); // addr
            put(80, 24, 2); // addr_lsb
        }
        Layout::Child => {
            put(12, 16, 4); // pid
            put(16, 20, 4); // uid
            put(40, 24, 4); // status
            put(56, 32, 8); // utime
            put(64, 40, 8); // stime
        }
        Layout::Queued => {
            put(12, 16, 4); // pid
            put(16, 20, 4); // uid
            put(44, 24, 4); // int
            put(48, 24, 8); // ptr
        }
        Layout::Sys => {
            put(88, 16, 8); // call_addr
            put(84, 24, 4); // syscall
            put(96, 28, 4); // arch
        }
    }
    out
}

/// Writes `data` at byte `at` of the buffers taken one after another; false on a bad address.
fn scatter(mmu: &mut Memory, bufs: &[(u64, u64)], mut at: u64, mut data: &[u8]) -> bool {
    for &(base, len) in bufs {
        if at >= len {
            at -= len;
            continue;
        }
        let n = data.len().min((len - at) as usize);
        if mmu.write_bytes(base.wrapping_add(at), &data[..n]).is_err() {
            return false;
        }
        data = &data[n..];
        at = 0;
        if data.is_empty() {
            break;
        }
    }
    true
}

const MC: u64 = 128 + 176;
const FP: u64 = MC + 288;
/// `SVE_MAGIC`: the `sve_context` record of a signal frame.
const SVE_MAGIC: u32 = 0x5356_4501;

/// `SVE_SIG_CONTEXT_SIZE`: the header, Z0..Z31, P0..P15 and FFR for a vector length of `vl` bytes, rounded up to 16.
fn sve_record_size(vl: u64) -> u64 {
    (16 + 32 * vl + 17 * (vl / 8)).next_multiple_of(16)
}

/// The `siginfo_t` the kernel fills for `kill`: `SI_USER`, the sender's pid and uid (the union starts at byte 16,
/// after the 12-byte header and its padding).
pub(super) fn kill_info(sig: i32, from: u32) -> [u8; 48] {
    let mut info = [0u8; 48];
    info[0..4].copy_from_slice(&sig.to_le_bytes());
    info[8..12].copy_from_slice(&SI_USER.to_le_bytes());
    info[16..20].copy_from_slice(&from.to_le_bytes());
    info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
    info
}

/// The `siginfo` of a `SIGIO` for a file's owner: from the kernel, with no sender.
pub(super) fn io_info() -> [u8; 48] {
    const SI_KERNEL: i32 = 0x80;
    let mut info = [0u8; 48];
    info[0..4].copy_from_slice(&29i32.to_le_bytes());
    info[8..12].copy_from_slice(&SI_KERNEL.to_le_bytes());
    info
}

impl Process {
    /// Linux's `on_sig_stack`: `sp` is inside the alternate stack, `base < sp <= base + size`. A stack armed with
    /// `SS_AUTODISARM` is never "on", as the kernel counts delivery onto it as disarming it.
    fn on_alt_stack(&self, sp: u64) -> bool {
        let [base, flags, size] = self.alt_stack;
        flags & SS_AUTODISARM == 0 && sp > base && sp - base <= size
    }

    /// The `ss_flags` that `sigaltstack` reports for the stack at `sp`: `SS_DISABLE` with no stack, `SS_ONSTACK` while on
    /// it, and the stored `SS_AUTODISARM` bit.
    fn alt_stack_report_flags(&self, sp: u64) -> u64 {
        let [_, flags, size] = self.alt_stack;
        let state = if size == 0 {
            SS_DISABLE
        } else if self.on_alt_stack(sp) {
            SS_ONSTACK
        } else {
            0
        };
        state | flags & SS_AUTODISARM
    }

    /// The change half of Linux's `do_sigaltstack`, with the stack pointer `sp` in force. The stored flags are the
    /// caller's `ss_flags` as given; a disabled stack has no pointer and no size.
    fn change_alt_stack(&mut self, ss: [u64; 3], sp: u64) -> i64 {
        if self.on_alt_stack(sp) {
            return -EPERM;
        }
        let mode = ss[1] & !SS_AUTODISARM;
        if !matches!(mode, 0 | SS_ONSTACK | SS_DISABLE) {
            return -EINVAL;
        }
        if self.alt_stack == ss {
            return 0;
        }
        self.alt_stack = if mode == SS_DISABLE {
            [0, ss[1], 0]
        } else if ss[2] < MINSIGSTKSZ {
            return -ENOMEM;
        } else {
            ss
        };
        0
    }

    /// `sigaltstack(ss, old_ss)`, in the kernel's order: read `ss` (`EFAULT`), change the stack, and only then write
    /// `old_ss`, so a failing change leaves it untouched and a bad `old_ss` fails after the change took effect.
    pub(super) fn sys_sigaltstack(&mut self, a: [u64; 6], mmu: &mut Memory) -> i64 {
        let new = if a[0] != 0 {
            let (Ok(sp), Ok(flags), Ok(size)) = (
                mmu.read_u64(a[0]),
                mmu.read_u32(a[0].wrapping_add(8)),
                mmu.read_u64(a[0].wrapping_add(16)),
            ) else {
                return -EFAULT;
            };
            Some([sp, u64::from(flags), size])
        } else {
            None
        };
        let old = [
            self.alt_stack[0],
            self.alt_stack_report_flags(self.cur_sp),
            self.alt_stack[2],
        ];
        if let Some(ss) = new {
            let r = self.change_alt_stack(ss, self.cur_sp);
            if r != 0 {
                return r;
            }
        }
        if a[1] != 0 {
            for (i, word) in old.into_iter().enumerate() {
                if mmu.write_u64(a[1].wrapping_add(i as u64 * 8), word).is_err() {
                    return -EFAULT;
                }
            }
        }
        0
    }

    /// Registers a newly cloned thread: inherits the creator's signal mask and starts with
    /// `sigaltstack` disabled (`SS_DISABLE`), matching Linux 6.18.65.
    pub(super) fn register_thread(&mut self, tid: u32) {
        self.thread_sigstate.insert(tid, (self.signal_mask, [0, SS_DISABLE, 0]));
        self.had_threads = true;
    }

    /// Saves the outgoing thread's `(signal_mask, alt_stack)` and loads `tid`'s state.
    pub(super) fn switch_thread(&mut self, tid: u32) {
        if tid == self.current_tid {
            return;
        }
        let prev = self.current_tid;
        self.thread_sigstate.insert(prev, (self.signal_mask, self.alt_stack));
        let (mask, alt) = self.thread_sigstate.remove(&tid).unwrap_or((0, [0, SS_DISABLE, 0]));
        self.signal_mask = mask;
        self.alt_stack = alt;
        self.current_tid = tid;
    }

    /// Drops a dead thread's saved signal state and thread-directed pending signals. If the dead
    /// thread was active, loads `next_tid` without re-saving `dead_tid`.
    pub(super) fn retire_thread(&mut self, dead_tid: u32, next_tid: u32) {
        self.signals.retain(|p| p.target_tid != Some(dead_tid));
        self.sigwaits.remove(&dead_tid);
        self.write_done.remove(&dead_tid);
        if dead_tid == self.current_tid {
            let (mask, alt) = self
                .thread_sigstate
                .remove(&next_tid)
                .unwrap_or((0, [0, SS_DISABLE, 0]));
            self.signal_mask = mask;
            self.alt_stack = alt;
            self.current_tid = next_tid;
        } else {
            self.thread_sigstate.remove(&dead_tid);
        }
    }

    fn is_live_tid(&self, tid: u32) -> bool {
        tid == self.current_tid || self.thread_sigstate.contains_key(&tid)
    }

    fn mask_of(&self, tid: u32) -> u64 {
        if tid == self.current_tid {
            self.signal_mask
        } else {
            self.thread_sigstate.get(&tid).map_or(0, |s| s.0)
        }
    }

    fn any_thread_unblocked(&self, sig: u64) -> bool {
        let bit = 1u64 << (sig - 1);
        self.signal_mask & bit == 0 || self.thread_sigstate.values().any(|&(mask, _)| mask & bit == 0)
    }

    /// `tgkill(tgid, tid, sig)` and `tkill(tid, sig)` aimed at a live thread of this process.
    /// Signals are queued directly to the target thread's queue and mask; a blocked signal stays
    /// pending until that thread unblocks it via `rt_sigprocmask`.
    pub(super) fn sys_tgkill(&mut self, a: [u64; 6]) -> Outcome {
        if (a[0] as i64) <= 0 {
            return Outcome::Return(-EINVAL);
        }
        if a[0] != u64::from(self.pid) {
            return Outcome::Return(-ESRCH);
        }
        self.sys_tkill([a[1], a[2], 0, 0, 0, 0])
    }

    pub(super) fn sys_tkill(&mut self, a: [u64; 6]) -> Outcome {
        if (a[0] as i64) <= 0 || a[1] > 64 {
            return Outcome::Return(-EINVAL);
        }
        let Some(tid) = u32::try_from(a[0]).ok().filter(|&t| self.is_live_tid(t)) else {
            return Outcome::Return(-ESRCH);
        };
        if a[1] == 0 {
            return Outcome::Return(0);
        }
        self.send_signal(a[1], Some(tid), None)
    }

    /// `kill(pid, sig)`: its own pid and `0` (its process group) name it and take the self path.
    /// A positive pid that is not its own is another guest process: the runner resolves it against
    /// the task table ([`Outcome::Kill`]), because the syscall layer cannot see other tasks; the
    /// sig's validity is checked there, after the pid, as the kernel's errno order shows. Process
    /// groups are not modelled: `-1` (every process but the caller) and every other negative pid
    /// stay `ESRCH`, as before.
    pub(super) fn sys_kill(&mut self, a: [u64; 6]) -> Outcome {
        let (pid, sig) = (a[0] as i32, a[1] as i32);
        if pid != 0 && pid != self.pid as i32 {
            if pid < 0 {
                return Outcome::Return(-ESRCH);
            }
            return Outcome::Kill {
                pid: pid as u32,
                sig: sig as u64,
                info: Some(kill_info(sig, self.pid)),
            };
        }
        if !(0..=64).contains(&sig) {
            return Outcome::Return(-EINVAL);
        }
        if sig == 0 {
            return Outcome::Return(0);
        }
        self.send_signal(sig as u64, None, None)
    }

    /// Reads and validates a 48-byte user `siginfo_t` for `rt_sigqueueinfo` and `pidfd_send_signal`,
    /// replacing `si_signo` with `sig`. Rejects nonzero tail bytes for unknown `si_code` values and
    /// refuses kernel/`kill`/`tkill` codes aimed at another process.
    fn read_user_siginfo(&self, ptr: u64, sig: i32, target_pid: i32, mmu: &Memory) -> Result<[u8; 48], Outcome> {
        let mut info = [0u8; 48];
        if mmu.read_bytes(ptr, &mut info).is_err() {
            return Err(Outcome::Return(-EFAULT));
        }
        info[0..4].copy_from_slice(&sig.to_le_bytes());
        let code = i32::from_le_bytes(info[8..12].try_into().unwrap());
        // For an `si_code` the kernel has no layout for, the rest of the 128 bytes must be zero.
        if !matches!(code, -7..=0 | -60) {
            let mut tail = [0u8; 80];
            if mmu.read_bytes(ptr.wrapping_add(48), &mut tail).is_err() {
                return Err(Outcome::Return(-EFAULT));
            }
            if tail != [0; 80] {
                // which positive codes have a layout depends on the signal and the kernel version
                return Err(if code > 0 {
                    Outcome::Unimplemented(format!("siginfo with si_code {code} and data past byte 48 of siginfo"))
                } else {
                    Outcome::Return(-E2BIG)
                });
            }
        }
        // only a process itself may claim to be the kernel, `kill` or `tkill`
        if (code >= 0 || code == SI_TKILL) && target_pid != self.pid as i32 {
            return Err(Outcome::Return(-EPERM));
        }
        Ok(info)
    }

    /// `rt_sigqueueinfo(pid, sig, info)`, as `sigqueue` calls it, aimed at the guest itself. The handler gets the
    /// caller's `siginfo` with `si_signo` replaced. Errors are checked in the kernel's order.
    pub(super) fn sys_rt_sigqueueinfo(&mut self, a: [u64; 6], mmu: &Memory) -> Outcome {
        let (pid, sig) = (a[0] as i32, a[1] as i32);
        let info = match self.read_user_siginfo(a[2], sig, pid, mmu) {
            Ok(info) => info,
            Err(outcome) => return outcome,
        };
        // unlike `kill`, `0` is not the caller's process group here; a positive pid that is not
        // its own is another guest process, which the runner resolves against the task table
        // ([`Outcome::Kill`]), the sig's validity checked there after the pid
        if pid != self.pid as i32 {
            if pid > 0 {
                return Outcome::Kill {
                    pid: pid as u32,
                    sig: sig as u64,
                    info: Some(info),
                };
            }
            return Outcome::Return(-ESRCH);
        }
        if !(0..=64).contains(&sig) {
            return Outcome::Return(-EINVAL);
        }
        if sig == 0 {
            return Outcome::Return(0);
        }
        self.send_signal(sig as u64, None, Some(info))
    }

    /// `pidfd_send_signal(pidfd, sig, info, flags)` (syscall 424): sends `sig` to the process
    /// referenced by `pidfd`. Only `flags == 0` is supported (thread-group signal). Error order
    /// matches Linux 6.18.65: `flags` (`EINVAL`), `pidfd` (`EBADF`), `sig` (`EINVAL`), then
    /// `info` validation (`EFAULT`/`E2BIG`/`EPERM`).
    pub(super) fn sys_pidfd_send_signal(&mut self, a: [u64; 6], mmu: &Memory) -> Outcome {
        let (pidfd, sig, infop, flags) = (a[0] as u32 as i32, a[1] as u32 as i32, a[2], a[3] as u32);
        if flags != 0 {
            return Outcome::Return(-EINVAL);
        }
        let Some(target_pid) = (pidfd >= 0)
            .then(|| self.pidfd_target(u64::from(pidfd as u32)))
            .flatten()
        else {
            return Outcome::Return(-EBADF);
        };
        if !(0..=64).contains(&sig) {
            return Outcome::Return(-EINVAL);
        }
        let info = if infop == 0 {
            let mut info = [0u8; 48];
            info[0..4].copy_from_slice(&sig.to_le_bytes());
            info[8..12].copy_from_slice(&SI_USER.to_le_bytes());
            info[16..20].copy_from_slice(&self.pid.to_le_bytes());
            info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
            info
        } else {
            match self.read_user_siginfo(infop, sig, target_pid as i32, mmu) {
                Ok(info) => info,
                Err(outcome) => return outcome,
            }
        };
        if target_pid == self.pid {
            if sig == 0 {
                return Outcome::Return(0);
            }
            return self.send_signal(sig as u64, None, if infop == 0 { None } else { Some(info) });
        }
        Outcome::Kill {
            pid: target_pid,
            sig: sig as u64,
            info: Some(info),
        }
    }

    /// Queues `sig` (1 to 64) and acts on it if it is not blocked.
    fn send_signal(&mut self, sig: u64, target_tid: Option<u32>, info: Option<[u8; 48]>) -> Outcome {
        self.prepare_signal(sig);
        let queued = self.signals.iter().any(|p| p.sig == sig && p.target_tid == target_tid);
        let full = sig >= 32 && self.signals.iter().filter(|p| p.sig >= 32).count() >= SIGNAL_QUEUE_LIMIT;
        // over the limit Linux refuses `tkill` and `sigqueue`; a `kill` succeeds and the signal is pending once
        if full && (target_tid.is_some() || info.is_some()) {
            return Outcome::Return(-EAGAIN);
        }
        if !queued || (sig >= 32 && !full) {
            self.signals.push(PendingSignal { sig, target_tid, info });
            self.wake_signalfds();
        }
        self.deliver_pending().unwrap_or(Outcome::Return(0))
    }

    /// The outcome of a write that returned `written`. As on Linux, a write that found no reader sends `SIGPIPE` to the
    /// writing thread, and is `EPIPE` if the process lives to see it.
    pub(super) fn sigpipe_after(&mut self, written: i64) -> Outcome {
        if !std::mem::take(&mut self.reader_left) && written != -EPIPE {
            return Outcome::Return(written);
        }
        let mut info = [0u8; 48];
        info[0..4].copy_from_slice(&(SIGPIPE as i32).to_le_bytes());
        info[8..12].copy_from_slice(&SI_USER.to_le_bytes());
        info[16..20].copy_from_slice(&self.pid.to_le_bytes());
        info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
        match self.send_signal(SIGPIPE, Some(self.current_tid), Some(info)) {
            Outcome::Return(_) => Outcome::Return(written),
            ended => ended,
        }
    }

    /// Queues `sig` (1 to 64) on this process from another guest process — a cross-task `kill` or
    /// `rt_sigqueueinfo` the runner resolved here — with the queue rules of [`Process::send_signal`]:
    /// process-directed, a standard signal stays pending once, a real-time signal queues per send,
    /// and a full real-time queue refuses `sigqueue` (`info`) but not `kill`. `info` is the sender's
    /// `siginfo` (the first 48 bytes), delivered with the signal at this process's next syscall
    /// boundary unless its disposition ends the process first. Returns the errno the sender gets
    /// (`0` once the signal is pending); acting on it is the caller's job, so the disposition can
    /// remove this task from the runner's table.
    pub(super) fn queue_foreign_signal(&mut self, sig: u64, info: Option<[u8; 48]>) -> i64 {
        self.prepare_signal(sig);
        let queued = self.signals.iter().any(|p| p.sig == sig && p.target_tid.is_none());
        let full = sig >= 32 && self.signals.iter().filter(|p| p.sig >= 32).count() >= SIGNAL_QUEUE_LIMIT;
        if full && info.is_some() {
            // over the limit Linux refuses `sigqueue`; a `kill` succeeds and the signal is pending once
            return -EAGAIN;
        }
        if !queued || (sig >= 32 && !full) {
            self.signals.push(PendingSignal {
                sig,
                target_tid: None,
                info,
            });
            self.wake_signalfds();
        }
        0
    }

    /// What sending `sig` does at once, blocked, ignored or handled, as Linux's `prepare_signal` does: a stop
    /// signal drops a pending `SIGCONT`, and `SIGCONT` drops pending stop signals and resumes a stopped process.
    fn prepare_signal(&mut self, sig: u64) {
        if matches!(sig, 19..=22) {
            self.signals.retain(|p| p.sig != SIGCONT);
        } else if sig == SIGCONT {
            self.signals.retain(|p| !matches!(p.sig, 19..=22));
            if std::mem::take(&mut self.stopped) {
                self.job_event = Some(JobEvent::Continued);
            }
        }
    }

    /// Whether the parent of a child that stops or resumes gets `SIGCHLD`: not with `SIG_IGN` or `SA_NOCLDSTOP`.
    pub(super) fn wants_child_stop_signal(&self) -> bool {
        const SA_NOCLDSTOP: u64 = 1;
        let action = &self.sigactions[SIGCHLD as usize];
        let handler = u64::from_le_bytes(action[0..8].try_into().unwrap());
        let flags = u64::from_le_bytes(action[8..16].try_into().unwrap());
        handler != 1 && flags & SA_NOCLDSTOP == 0
    }

    /// Whether `sig` sent now would run a handler or take a default action that ends the process.
    pub(super) fn signal_would_act(&self, sig: u64) -> bool {
        let handler = u64::from_le_bytes(self.sigactions[sig as usize][0..8].try_into().unwrap());
        handler != 1 && self.any_thread_unblocked(sig)
    }

    /// The signal of an expired interval timer: process-wide, `si_code` `SI_KERNEL`, no sender.
    pub(super) fn send_timer_signal(&mut self, sig: u64) -> Outcome {
        let mut info = [0u8; 48];
        info[0..4].copy_from_slice(&(sig as i32).to_le_bytes());
        info[8..12].copy_from_slice(&SI_KERNEL.to_le_bytes());
        self.send_signal(sig, None, Some(info))
    }

    /// Queues the exit signal of a child that just exited (`clone`'s low byte: what glibc's `fork`
    /// passes as `SIGCHLD`), process-directed as Linux sends it, with `si_pid` the child,
    /// `si_status` `status` masked to a byte as `wait4` reports it (the exit code for `CLD_EXITED`,
    /// the killing signal for `CLD_KILLED`), and the given `si_code`. A byte of 0 (or past 64)
    /// queues nothing. The 48-byte siginfo is synthesised here and reused through the `info` path
    /// in `deliver_raised`, which writes it over the frame it pushes; a standard signal already
    /// pending stays pending once, as in Linux. The disposition decides later, at the next syscall
    /// boundary: default and `SIG_IGN` drop it in `deliver_pending`, a blocked signal stays
    /// pending, a handler is framed there.
    pub(super) fn queue_child_exit_signal(&mut self, exit_signal: u64, child_pid: u32, status: i32, code: i32) {
        if !(1..=64).contains(&exit_signal) {
            return;
        }
        self.prepare_signal(exit_signal);
        if exit_signal < 32
            && self
                .signals
                .iter()
                .any(|p| p.sig == exit_signal && p.target_tid.is_none())
        {
            return;
        }
        let mut info = [0u8; 48];
        info[0..4].copy_from_slice(&(exit_signal as i32).to_le_bytes());
        info[8..12].copy_from_slice(&code.to_le_bytes());
        info[16..20].copy_from_slice(&child_pid.to_le_bytes());
        info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
        info[24..28].copy_from_slice(&(status & 0xff).to_le_bytes());
        self.signals.push(PendingSignal {
            sig: exit_signal,
            target_tid: None,
            info: Some(info),
        });
        self.wake_signalfds();
    }

    /// The pending signals visible to the current thread as a mask (bit `n - 1`), combining its
    /// own queue with the process-directed queue.
    pub(super) fn pending_set(&self) -> u64 {
        self.signals
            .iter()
            .filter(|p| p.target_tid.is_none() || p.target_tid == Some(self.current_tid))
            .fold(0, |set, p| set | 1 << (p.sig - 1))
    }

    /// Fast check for whether any pending signal can be acted on now (for `current_tid`, or as a
    /// process-wide default/ignored action on any unblocked thread).
    pub(super) fn has_deliverable_signal(&self) -> bool {
        if self.signals.is_empty() {
            return false;
        }
        // a stopped process runs nothing; only `SIGKILL` still reaches it
        if self.stopped {
            return self.signals.iter().any(|p| p.sig == SIGKILL);
        }
        self.signals.iter().any(|p| {
            let bit = 1u64 << (p.sig - 1);
            let handler = u64::from_le_bytes(self.sigactions[p.sig as usize][0..8].try_into().unwrap());
            // no handler is entered while this thread waits, or for a signal that a wait is due to take
            if handler > 1 && (self.sigwaits.contains_key(&self.current_tid) || self.held_for_waiter(p).is_some()) {
                return false;
            }
            if handler <= 1 && self.waiter_keeps(p) {
                return false;
            }
            match p.target_tid {
                Some(tid) if tid == self.current_tid => (!self.signal_mask | UNBLOCKABLE) & bit != 0,
                Some(tid) if handler <= 1 => (!self.mask_of(tid) | UNBLOCKABLE) & bit != 0,
                Some(_) => false,
                None if handler <= 1 => (UNBLOCKABLE & bit != 0) || self.any_thread_unblocked(p.sig),
                None => !self.signal_mask & bit != 0,
            }
        })
    }

    /// The signal the current thread would take next among those in `allowed`: its thread queue
    /// first, then the lowest number, then the oldest.
    fn next_signal_for_current(&self, allowed: u64) -> Option<usize> {
        (0..self.signals.len())
            .filter(|&i| {
                let p = &self.signals[i];
                (p.target_tid.is_none() || p.target_tid == Some(self.current_tid))
                    && allowed & (1 << (p.sig - 1)) != 0
                    && self.held_for_waiter(p).is_none()
            })
            .min_by_key(|&i| (self.signals[i].target_tid.is_none(), self.signals[i].sig, i))
    }

    /// The tail of Linux's `do_sigaction`: once `sig` is set to `SIG_IGN`, or to `SIG_DFL` where the default action is
    /// ignore (`SIGCHLD`, `SIGCONT`, `SIGURG`, `SIGWINCH`), what is pending for it is dropped, blocked or not, with
    /// its queued `siginfo`. A later handler or `SIG_DFL` then finds nothing to deliver.
    pub(super) fn discard_pending_if_ignored(&mut self, sig: u64) {
        let handler = u64::from_le_bytes(self.sigactions[sig as usize][0..8].try_into().unwrap());
        if handler == 1 || (handler == 0 && matches!(sig, 17 | 18 | 23 | 28)) {
            self.signals.retain(|p| p.sig != sig);
        }
    }

    /// Acts on pending unblocked signals whose disposition is ignore or default (`SIG_DFL`/`SIG_IGN`).
    /// A default action that terminates the process is [`Outcome::Signalled`]: the runner ends the
    /// guest with status `128 + signal`, and a forked child's parent reaps the signal's number as
    /// its wait status. A default stop action sets [`Process::stopped`] and leaves the rest pending until
    /// `SIGCONT` or `SIGKILL`. Caught handlers stay pending for [`Process::deliver_raised`], which skips
    /// signals targeted at another thread until that thread runs.
    pub(super) fn deliver_pending(&mut self) -> Option<Outcome> {
        loop {
            let idx = self.signals.iter().position(|p| {
                if self.stopped && p.sig != SIGKILL {
                    return false;
                }
                let bit = 1u64 << (p.sig - 1);
                let handler = u64::from_le_bytes(self.sigactions[p.sig as usize][0..8].try_into().unwrap());
                if handler > 1 || self.waiter_keeps(p) {
                    return false;
                }
                match p.target_tid {
                    Some(tid) => (!self.mask_of(tid) | UNBLOCKABLE) & bit != 0,
                    None => (UNBLOCKABLE & bit != 0) || self.any_thread_unblocked(p.sig),
                }
            })?;
            let sig = self.signals[idx].sig;
            let handler = u64::from_le_bytes(self.sigactions[sig as usize][0..8].try_into().unwrap());
            let target = self.signals[idx].target_tid;
            if handler == 1 || matches!(sig, 17 | 18 | 23 | 28) {
                self.signals
                    .retain(|p| p.sig != sig || (target.is_some() && p.target_tid != target));
                continue;
            }
            self.signals.retain(|p| p.sig != sig);
            if matches!(sig, 19..=22) {
                self.stopped = true;
                self.job_event = Some(JobEvent::Stopped(sig));
                return None;
            }
            return Some(Outcome::Signalled(sig));
        }
    }

    /// Enters the guest handler of every pending, unblocked signal eligible for the current thread.
    /// Call it once the syscall's result is in `x0` (or before resuming a switched thread): each
    /// frame saves the registers as they are and uses the current thread's `signal_mask` and
    /// `alt_stack`. As in the kernel, the lowest number is framed first, so the highest runs first.
    pub(super) fn deliver_raised(&mut self, cpu: &mut Cpu, mmu: &mut Memory) -> Option<Outcome> {
        let outcome = self.frame_raised(cpu, mmu);
        // no handler's frame took the mask that an interrupted wait left to be restored: it comes back now
        if let Some(mask) = self.restore_mask.take() {
            self.signal_mask = mask;
        }
        outcome
    }

    fn frame_raised(&mut self, cpu: &mut Cpu, mmu: &mut Memory) -> Option<Outcome> {
        loop {
            if let Some(outcome) = self.deliver_pending() {
                return Some(outcome);
            }
            // handlers are entered once the process is continued
            if self.stopped {
                return None;
            }
            // the thread is about to run its wait again, which decides what ends it
            if self.sigwaits.contains_key(&self.current_tid) {
                return None;
            }
            let next = self.next_signal_for_current(!self.signal_mask)?;
            let PendingSignal {
                sig,
                target_tid,
                info: queued,
            } = self.signals.remove(next);
            // siginfo's `_kill` member is {si_pid, si_uid}
            let sender = u64::from(self.pid) | UID << 32;
            let pc = cpu.regs.pc;
            let code = if target_tid.is_some() { SI_TKILL } else { SI_USER };
            if !self.push_signal_frame(sig, code as u32, sender, 0, None, pc, cpu, mmu)
                // siginfo is at the new stack pointer
                || queued.is_some_and(|info| mmu.write_bytes(cpu.regs.sp, &info).is_err())
            {
                return Some(Outcome::Unimplemented(format!(
                    "no writable stack for the handler of signal {sig} (tgkill)"
                )));
            }
        }
    }

    /// Ends the current thread's wait for a handled signal: with `EINTR`, or with `SA_RESTART` to run the call again
    /// after the handler. The flags of the handler that is framed first decide, as in the kernel.
    fn interrupted(&mut self) -> Outcome {
        self.sigwaits.remove(&self.current_tid);
        // a write part way answers what went in, and is not run again
        if let Some(blocked) = self.write_done.remove(&self.current_tid) {
            return Outcome::Return(blocked.done as i64);
        }
        let restart = self.next_signal_for_current(!self.signal_mask).is_some_and(|i| {
            let action = self.sigactions[self.signals[i].sig as usize];
            u64::from_le_bytes(action[8..16].try_into().unwrap()) & SA_RESTART != 0
        });
        if restart {
            Outcome::Restart
        } else {
            Outcome::Return(-EINTR)
        }
    }

    /// A `read`, `write` or `flock` found nothing to do and is about to wait, again perhaps. `None` lets it wait, as
    /// a wait that a signal ends; otherwise a handled signal, or what the alarm did, ends it now.
    pub(super) fn wait_for_io(&mut self) -> Option<Outcome> {
        let tid = self.current_tid;
        let nothing_can_run = std::mem::take(&mut self.wait_expired);
        self.sigwaits.insert(tid, SigWait::Io);
        if nothing_can_run && let Some(stop) = self.pass_time_in_wait(tid) {
            return Some(stop);
        }
        if self.itimer_due() {
            let fired = self.fire_itimer();
            if fired != Outcome::Return(0) {
                return Some(fired);
            }
        }
        self.wait_interrupted(tid).then(|| self.interrupted())
    }

    /// A `read`, `write` or `flock` got its answer: whatever wait it was in is over.
    pub(super) fn end_io_wait(&mut self) {
        if matches!(self.sigwaits.get(&self.current_tid), Some(SigWait::Io)) {
            self.sigwaits.remove(&self.current_tid);
        }
    }

    /// `rt_sigtimedwait(set, info, timeout, sigsetsize)`, behind `sigwait`, `sigwaitinfo` and `sigtimedwait`, with
    /// the kernel's errno order. A call that has to wait answers [`Outcome::WaitForSignal`]: the runner blocks the
    /// thread and runs the call again once [`Process::signal_wait_ready`] says so, or once no guest task can run.
    pub(super) fn sys_rt_sigtimedwait(&mut self, a: [u64; 6], mmu: &mut Memory) -> Outcome {
        let tid = self.current_tid;
        let nothing_can_run = std::mem::take(&mut self.wait_expired);
        if !self.sigwaits.contains_key(&tid) {
            match self.read_sigwait(a, mmu) {
                Ok(wait) => self.sigwaits.insert(tid, wait),
                Err(e) => return Outcome::Return(-e),
            };
        }
        if nothing_can_run && let Some(stop) = self.pass_time_in_wait(tid) {
            return stop;
        }
        // a due alarm fires before the wait looks at the queues: time may just have passed here, or another
        // process's polls may have run this thread for it (`signal_wait_ready`)
        if self.itimer_due() {
            let fired = self.fire_itimer();
            if fired != Outcome::Return(0) {
                return fired;
            }
        }
        let result = if let Some(i) = self.next_dequeued_signal(tid, self.sigwaits[&tid].set()) {
            self.take_signal(i, a[1], mmu)
        } else if self.wait_interrupted(tid) {
            -EINTR
        } else if self.sigwaits[&tid].deadline().is_some_and(|d| d <= self.itimer_now()) {
            -EAGAIN
        } else {
            return Outcome::WaitForSignal;
        };
        self.sigwaits.remove(&tid);
        Outcome::Return(result)
    }

    /// The arguments of a new `rt_sigtimedwait`, or the errno.
    fn read_sigwait(&self, a: [u64; 6], mmu: &Memory) -> Result<SigWait, i64> {
        if a[3] != 8 {
            return Err(EINVAL);
        }
        let set = mmu.read_u64(a[0]).map_err(|_| EFAULT)?;
        let mut deadline = None;
        if a[2] != 0 {
            let (Ok(sec), Ok(nsec)) = (mmu.read_u64(a[2]), mmu.read_u64(a[2].wrapping_add(8))) else {
                return Err(EFAULT);
            };
            if (sec as i64) < 0 || nsec >= 1_000_000_000 {
                return Err(EINVAL);
            }
            let timeout = u128::from(sec) * 1_000_000_000 + u128::from(nsec);
            deadline = Some(self.itimer_now() + timeout);
        }
        Ok(SigWait::Timed {
            set: set & !UNBLOCKABLE,
            deadline,
        })
    }

    /// A sleep of `ns` while other threads or processes run: the thread waits, as in an `rt_sigtimedwait` of no signals, until
    /// the time has passed or a handled signal ends it with `EINTR`, writing the time left to `rem` (0: nowhere).
    pub(super) fn sleep_beside(&mut self, ns: u128, rem: u64, mmu: &mut Memory) -> Outcome {
        let tid = self.current_tid;
        let nothing_can_run = std::mem::take(&mut self.wait_expired);
        let asleep = self.sigwaits.get(&tid);
        let waited = matches!(asleep, Some(SigWait::Sleep { .. }));
        // `ns` counts only when the sleep begins: an absolute one asks for less each time it is run again
        let (deadline, end_ticks) = match asleep {
            Some(&SigWait::Sleep { deadline, end_ticks }) => (deadline, end_ticks),
            _ => {
                let deadline = self.itimer_now().saturating_add(ns);
                let whole = u64::try_from(ns.div_ceil(1_000_000)).unwrap_or(u64::MAX);
                let end_ticks = self.deterministic_ticks.unwrap_or(0).saturating_add(whole);
                self.sigwaits.insert(tid, SigWait::Sleep { deadline, end_ticks });
                (deadline, end_ticks)
            }
        };
        if nothing_can_run && let Some(stop) = self.pass_time_in_wait(tid) {
            return stop;
        }
        if self.itimer_due() {
            let fired = self.fire_itimer();
            if fired != Outcome::Return(0) {
                return fired;
            }
        }
        let left = deadline.saturating_sub(self.itimer_now());
        if left == 0 {
            self.sigwaits.remove(&tid);
            self.slept = waited;
            // other processes' instructions count towards the end; this guest clock still shows the whole sleep
            if let Some(ticks) = &mut self.deterministic_ticks {
                *ticks = (*ticks).max(end_ticks);
            }
            return Outcome::Return(0);
        }
        if self.wait_interrupted(tid) {
            self.sigwaits.remove(&tid);
            if rem != 0
                && (mmu.write_u64(rem, (left / 1_000_000_000) as u64).is_err()
                    || mmu
                        .write_u64(rem.wrapping_add(8), (left % 1_000_000_000) as u64)
                        .is_err())
            {
                return Outcome::Return(-EFAULT);
            }
            return Outcome::Return(-EINTR);
        }
        Outcome::WaitForSignal
    }

    /// Whether thread `tid` is in a sleep that waits: the process has to finish that call.
    pub(super) fn is_asleep(&self, tid: u32) -> bool {
        matches!(self.sigwaits.get(&tid), Some(SigWait::Sleep { .. }))
    }

    /// Runs a `read` of a signalfd: takes as many of the mask's pending signals as the buffers have room for, one
    /// `signalfd_siginfo` each, with no handler run. With none to take, a blocking read answers
    /// [`Outcome::WaitForSignal`], as `rt_sigtimedwait` does, until there is one or a handler is due. The handler
    /// ends the read with `EINTR`, or with `SA_RESTART` has it run again afterwards ([`Outcome::Restart`]).
    pub(super) fn signalfd_read(&mut self, read: SignalRead, nonblock: bool, mmu: &mut Memory) -> Outcome {
        let tid = self.current_tid;
        let nothing_can_run = std::mem::take(&mut self.wait_expired);
        let room = read.bufs.iter().map(|&(_, len)| len).sum::<u64>() / SSI_SIZE;
        if room == 0 {
            return Outcome::Return(-EINVAL);
        }
        // the wait stands while the call runs, so that an alarm it would take counts as ending it
        self.sigwaits.insert(tid, SigWait::Read(read.clone()));
        if nothing_can_run && let Some(stop) = self.pass_time_in_wait(tid) {
            return stop;
        }
        if self.itimer_due() {
            let fired = self.fire_itimer();
            if fired != Outcome::Return(0) {
                return fired;
            }
        }
        let (mut taken, mut fault) = (0, false);
        while taken < room {
            let Some(i) = self.next_dequeued_signal(tid, read.mask.get()) else {
                break;
            };
            // as in Linux, a signal whose record cannot be written is gone too
            let (_, info) = self.dequeue_signal(i);
            if !scatter(mmu, &read.bufs, taken * SSI_SIZE, &signalfd_siginfo(&info)) {
                fault = true;
                break;
            }
            taken += 1;
        }
        let result = if taken > 0 {
            (taken * SSI_SIZE) as i64
        } else if fault {
            -EFAULT
        } else if nonblock {
            -EAGAIN
        } else if self.wait_interrupted(tid) {
            return self.interrupted();
        } else {
            return Outcome::WaitForSignal;
        };
        self.sigwaits.remove(&tid);
        Outcome::Return(result)
    }

    /// For a `pselect6`, `ppoll` or `epoll_pwait` that found nothing ready and has time left: puts the call's
    /// `mask` in force, once however often the call runs again, and says how a signal ends the wait, if one does.
    pub(super) fn wait_for_ready(&mut self, mask: Option<u64>, epoll: bool) -> Option<Outcome> {
        let tid = self.current_tid;
        let entering = !matches!(self.sigwaits.get(&tid), Some(SigWait::Ready { .. }));
        let mut woken = false;
        if entering {
            let saved = self.signal_mask;
            let during = mask.map_or(saved, |m| m & !UNBLOCKABLE);
            // Linux's `ep_poll` returns for any pending signal, also one that is then ignored; `select` starts over
            woken = epoll
                && self.signals.iter().any(|p| {
                    let handler = u64::from_le_bytes(self.sigactions[p.sig as usize][0..8].try_into().unwrap());
                    saved & !during & (1 << (p.sig - 1)) != 0
                        && p.target_tid.is_none_or(|t| t == tid)
                        && (handler == 1 || handler == 0 && matches!(p.sig, 17 | 18 | 23 | 28))
                });
            self.signal_mask = during;
            self.sigwaits.insert(tid, SigWait::Ready { saved });
        }
        if let Some(outcome) = self.deliver_pending() {
            return Some(outcome);
        }
        if let Some(outcome) = self.alarm_before_rescan() {
            return Some(outcome);
        }
        if woken || self.wait_interrupted(tid) {
            return Some(Outcome::Return(-EINTR));
        }
        // A handled signal that another thread is due to take and has not (one in `futex` cannot) runs here. On entry
        // Linux would end this wait with it too; later it would not, so the call runs again after the handler.
        self.next_signal_for_current(!self.signal_mask).map(|_| {
            if entering {
                Outcome::Return(-EINTR)
            } else {
                Outcome::Restart
            }
        })
    }

    /// Once a `pselect6` or `epoll_pwait` has an answer, its mask goes: at once, or, when a signal ended the wait,
    /// after the handlers are picked under it, the first frame saving the thread's own (`restore_saved_sigmask`).
    pub(super) fn end_ready_wait(&mut self, outcome: Outcome) -> Outcome {
        if outcome != Outcome::Return(-EAGAIN)
            && let Some(&SigWait::Ready { saved }) = self.sigwaits.get(&self.current_tid)
        {
            self.sigwaits.remove(&self.current_tid);
            if matches!(outcome, Outcome::Restart) || outcome == Outcome::Return(-EINTR) {
                self.restore_mask = Some(saved);
            } else {
                self.signal_mask = saved;
            }
        }
        outcome
    }

    /// How long until `ITIMER_REAL` fires, if its `SIGALRM` would then end the current thread's `pselect6` or
    /// `epoll_pwait`, or the process.
    pub(super) fn alarm_ending_ready_wait(&self) -> Option<u128> {
        self.alarm_ending_a_wait()
            .filter(|_| self.alarm_waiter() == Some(self.current_tid))
    }

    /// Whether a signalfd with `mask` is readable by the current thread.
    pub(super) fn signalfd_ready(&self, mask: u64) -> bool {
        self.next_dequeued_signal(self.current_tid, mask).is_some()
    }

    /// Whether a signal in `mask` is pending for the process as a whole, which every thread's signalfd can read.
    pub(super) fn process_signal_pending(&self, mask: u64) -> bool {
        self.signals
            .iter()
            .any(|p| p.target_tid.is_none() && mask & (1 << (p.sig - 1)) != 0)
    }

    /// How long until `ITIMER_REAL` fires, if its `SIGALRM` then ends a `select` or `epoll` wait on a signalfd with
    /// `mask`: every thread blocks it, so it stays to be read, or its default action ends the process.
    pub(super) fn alarm_for_signalfd(&self, mask: u64) -> Option<u128> {
        let bit = 1u64 << (SIGALRM - 1);
        let by_default = self.sigactions[SIGALRM as usize][0..8] == [0; 8];
        (mask & bit != 0 && (by_default || self.chosen_thread(SIGALRM, None).is_none()))
            .then(|| self.itimer_wait())
            .flatten()
    }

    /// What the current thread is blocked in, for the deadlock report.
    pub(super) fn signal_wait_name(&self) -> &'static str {
        match self.sigwaits.get(&self.current_tid) {
            Some(SigWait::Read(_)) => "to read a signalfd",
            Some(SigWait::Sleep { .. }) => "in nanosleep",
            _ => "in sigtimedwait",
        }
    }

    /// The thread a pending signal goes to, as Linux's `complete_signal` picks it: the one it was sent to, else the
    /// first in creation order (the leader first) that does not block it or is waiting for it in `rt_sigtimedwait`
    /// (which unblocks what it waits for, as a signalfd does not).
    fn chosen_thread(&self, sig: u64, target_tid: Option<u32>) -> Option<u32> {
        let bit = 1u64 << (sig - 1);
        target_tid.or_else(|| {
            // tids only grow, so the lowest is the oldest
            (self.thread_sigstate.keys().copied().chain([self.current_tid]))
                .filter(|&t| {
                    self.mask_of(t) & bit == 0
                        || matches!(self.sigwaits.get(&t), Some(SigWait::Timed { set, .. }) if set & bit != 0)
                })
                .min()
        })
    }

    fn waits_for(&self, tid: u32, bit: u64) -> bool {
        self.sigwaits.get(&tid).is_some_and(|w| w.set() & bit != 0)
    }

    /// The thread blocked for signals that a pending signal is for, so that no other thread takes it.
    fn held_for_waiter(&self, p: &PendingSignal) -> Option<u32> {
        if self.sigwaits.is_empty() {
            return None;
        }
        self.chosen_thread(p.sig, p.target_tid)
            .filter(|t| self.sigwaits.contains_key(t))
    }

    /// Whether a wait keeps `p` from its default or ignored disposition: the thread waits for it and blocks it
    /// (the kernel's `real_blocked`), or it is a signal that a wait takes anyway.
    fn waiter_keeps(&self, p: &PendingSignal) -> bool {
        let bit = 1u64 << (p.sig - 1);
        self.held_for_waiter(p).is_some_and(|t| {
            let by_default = self.sigactions[p.sig as usize][0..8] == [0; 8];
            self.waits_for(t, bit) && (self.mask_of(t) & bit != 0 || by_default && WAIT_BEATS_DEFAULT & bit != 0)
        })
    }

    /// The queue index of the signal in `set` that `tid` takes next, by `rt_sigtimedwait` or from a signalfd: from
    /// its own queue first, a synchronous one first, then the lowest number, then the oldest. A process signal that
    /// another thread is due to take is left to it.
    fn next_dequeued_signal(&self, tid: u32, set: u64) -> Option<usize> {
        (0..self.signals.len())
            .filter(|&i| {
                let p = &self.signals[i];
                set & (1 << (p.sig - 1)) != 0 && self.chosen_thread(p.sig, p.target_tid).is_none_or(|t| t == tid)
            })
            .min_by_key(|&i| {
                let p = &self.signals[i];
                (p.target_tid.is_none(), SYNCHRONOUS & (1 << (p.sig - 1)) == 0, p.sig, i)
            })
    }

    /// Whether `tid` is due to run a handler for a signal it is not waiting for, which ends its wait with `EINTR`.
    fn wait_interrupted(&self, tid: u32) -> bool {
        let Some(wait) = self.sigwaits.get(&tid) else {
            return false;
        };
        let shut = wait.set() | self.mask_of(tid);
        self.signals.iter().any(|p| {
            shut & (1 << (p.sig - 1)) == 0
                && u64::from_le_bytes(self.sigactions[p.sig as usize][0..8].try_into().unwrap()) > 1
                && self.chosen_thread(p.sig, p.target_tid) == Some(tid)
        })
    }

    /// Takes pending signal `i` off its queue, so that no handler runs for it, and returns it with the first 48
    /// bytes of its `siginfo_t`.
    fn dequeue_signal(&mut self, i: usize) -> (u64, [u8; 48]) {
        let PendingSignal {
            sig,
            target_tid,
            info: queued,
        } = self.signals.remove(i);
        let info = queued.unwrap_or_else(|| {
            let code = if target_tid.is_some() { SI_TKILL } else { SI_USER };
            let mut info = [0u8; 48];
            info[0..4].copy_from_slice(&(sig as i32).to_le_bytes());
            info[8..12].copy_from_slice(&code.to_le_bytes());
            info[16..20].copy_from_slice(&self.pid.to_le_bytes());
            info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
            info
        });
        (sig, info)
    }

    /// Dequeues pending signal `i` for `rt_sigtimedwait` and writes its `siginfo_t`: all 128 bytes, as the kernel
    /// does. The signal is gone even if `info_ptr` is bad.
    fn take_signal(&mut self, i: usize, info_ptr: u64, mmu: &mut Memory) -> i64 {
        let (sig, sent) = self.dequeue_signal(i);
        if info_ptr != 0 {
            let mut info = [0u8; 128];
            info[0..48].copy_from_slice(&sent);
            if mmu.write_bytes(info_ptr, &info).is_err() {
                return -EFAULT;
            }
        }
        sig as i64
    }

    pub(super) fn has_signal_waiters(&self) -> bool {
        !self.sigwaits.is_empty()
    }

    /// Whether the blocked `rt_sigtimedwait` or signalfd `read` of `tid` has something to return now, or a signal
    /// ends its blocked `pselect6` or `epoll_pwait`.
    pub(super) fn signal_wait_ready(&self, tid: u32) -> bool {
        self.sigwaits.get(&tid).is_some_and(|wait| {
            self.next_dequeued_signal(tid, wait.set()).is_some()
                || self.wait_interrupted(tid)
                || wait.deadline().is_some_and(|d| d <= self.itimer_now())
                || self.alarm_ending_a_wait() == Some(0) && self.alarm_waiter() == Some(tid)
        })
    }

    /// How long until `ITIMER_REAL` fires, if its `SIGALRM` would then end a signal wait or the process. One that
    /// every thread blocks and no signalfd read takes, or that a thread stuck in another call would have to handle,
    /// ends nothing.
    fn alarm_ending_a_wait(&self) -> Option<u128> {
        let wait = self.itimer_wait()?;
        let bit = 1u64 << (SIGALRM - 1);
        let handler = u64::from_le_bytes(self.sigactions[SIGALRM as usize][0..8].try_into().unwrap());
        let ends = match self.chosen_thread(SIGALRM, None) {
            Some(thread) if self.sigwaits.contains_key(&thread) => {
                handler != 1 || self.waits_for(thread, bit) && self.mask_of(thread) & bit != 0
            }
            Some(_) => handler == 0,
            // every thread blocks it: only a signalfd read can have it in its set
            None => self.sigwaits.values().any(|w| w.set() & bit != 0),
        };
        ends.then_some(wait)
    }

    /// The waiting thread to run for a `SIGALRM` that ends a wait: the one it goes to, or the signalfd reader that
    /// takes it, else any, when it goes to a thread that does not wait and its default action ends the process.
    fn alarm_waiter(&self) -> Option<u32> {
        let bit = 1u64 << (SIGALRM - 1);
        match self.chosen_thread(SIGALRM, None) {
            Some(thread) => Some(thread).filter(|t| self.sigwaits.contains_key(t)),
            None => self.sigwaits.keys().copied().find(|&t| self.waits_for(t, bit)),
        }
        .or_else(|| self.sigwaits.keys().next().copied())
    }

    /// For when no guest task can run: how long until time alone ends a signal wait here, and the waiting thread to
    /// run so that it passes. That is the shortest timeout, or `SIGALRM` when the alarm comes no later.
    pub(super) fn first_wait_that_time_ends(&self) -> Option<(u128, u32)> {
        let now = self.itimer_now();
        let timeout = (self.sigwaits.iter())
            .filter_map(|(&t, w)| Some((w.deadline()?.saturating_sub(now), t)))
            .min();
        if let Some(alarm) = self.alarm_ending_a_wait()
            && timeout.is_none_or(|(left, _)| alarm <= left)
        {
            return self.alarm_waiter().map(|t| (alarm, t));
        }
        timeout
    }

    /// With nothing else able to run, lets time pass to the first of `tid`'s timeout and a `SIGALRM` that ends a
    /// wait. `Some` ends the run: more real sleep than a run may have.
    fn pass_time_in_wait(&mut self, tid: u32) -> Option<Outcome> {
        let now = self.itimer_now();
        let (timeout, what) = match self.sigwaits.get(&tid)? {
            SigWait::Timed { deadline, .. } => (deadline.map(|d| d.saturating_sub(now)), "asked sigtimedwait to wait"),
            SigWait::Read(_) => (None, "asked a signalfd read to wait"),
            SigWait::Io => (None, "asked a blocked read or write to wait"),
            SigWait::Sleep { deadline, .. } => (Some(deadline.saturating_sub(now)), "asked to sleep"),
            // `pselect6` and `epoll_pwait` let their own time pass
            SigWait::Ready { .. } => return None,
        };
        let wait = timeout.into_iter().chain(self.alarm_ending_a_wait()).min()?;
        self.wait_on_clock(wait, what)
    }

    /// Turns the fault the engine reported at `pc` into the signal Linux raises for it, using the same
    /// frame for all of them:
    /// - an access to unmapped or protected memory: `SIGSEGV` (`SEGV_MAPERR`/`SEGV_ACCERR`, `si_addr` = address);
    /// - an exclusive or acquire/release access crossing a 16-byte block: `SIGBUS` with `BUS_ADRALN` and
    ///   `si_addr` = address (`arch/arm64/mm/fault.c`,
    ///   `do_alignment_fault`);
    /// - an access to a page of a file mapping wholly past the end of the file: `SIGBUS` with `BUS_ADRERR`;
    /// - an UNDEFINED encoding or an EL0 access to a system register Linux does not expose: `SIGILL` with
    ///   `ILL_ILLOPC` and `si_addr` = the faulting PC (`arch/arm64/kernel/traps.c`, `do_el0_undef`; `do_el0_sys`
    ///   falls back to it);
    /// - a `BRK`: `SIGTRAP` with `TRAP_BRKPT` and `si_addr` = the PC, which stays on the `BRK`
    ///   (`arch/arm64/kernel/debug-monitors.c`, `send_user_sigtrap`).
    ///
    /// `SIGILL` and `SIGBUS` are forced signals: with no handler, or with the signal ignored or blocked, the
    /// kernel resets the action to default and the process dies, so those return [`SyncFault::Fatal`].
    /// `SIGSEGV` without a handler stays [`SyncFault::NotDelivered`] (reported as a memory fault), and so does
    /// `SIGTRAP` (reported as a breakpoint stop).
    pub(super) fn deliver_fault(&mut self, cpu: &mut Cpu, mmu: &mut Memory, pc: u64) -> SyncFault {
        // Re-step a clone to learn why the instruction failed. Only guest faults become signals, never
        // unimplemented instructions or an engine disagreement. Preserve fault state.
        let mut probe = Cpu::new();
        probe.regs = cpu.regs.clone();
        probe.regs.pc = pc;
        probe.exclusive = cpu.exclusive;
        probe.linux_user = cpu.linux_user;
        let Some(mut snapshot) = mmu.fault_snapshot() else {
            return SyncFault::NotDelivered;
        };
        let (sig, addr, code) = match probe.step(&mut snapshot) {
            // A file page past EOF holds no bytes, so the engine reports it as unmapped.
            Err(CpuError::Memory(MemoryError::Unmapped { addr })) if mmu.is_bus_page(addr) => (7, addr, 2), // BUS_ADRERR
            Err(CpuError::Memory(MemoryError::Unmapped { addr })) => (
                11u64,
                addr,
                if self.covered(addr, addr.saturating_add(1), mmu) {
                    2u32
                } else {
                    1u32
                },
            ),
            Err(CpuError::Memory(MemoryError::PermissionDenied { addr, .. })) => (11, addr, 2u32),
            Err(CpuError::Memory(MemoryError::Misaligned { addr, .. })) => (7, addr, 1), // BUS_ADRALN
            Err(CpuError::Undefined { .. } | CpuError::IllegalSystemRegister { .. }) => (4, pc, 1), // ILL_ILLOPC
            Err(CpuError::Breakpoint { .. }) => (5, pc, 1),                              // TRAP_BRKPT
            _ => return SyncFault::NotDelivered,
        };
        self.deliver_classified_fault(sig, code, addr, pc, None, cpu, mmu)
    }

    /// Delivers an already-classified synchronous fault `(sig, code, addr)` at `pc` to a guest signal
    /// handler by building the UAPI `rt_sigframe` on the guest stack and redirecting `cpu` to the handler.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn deliver_classified_fault(
        &mut self,
        sig: u64,
        code: u32,
        addr: u64,
        pc: u64,
        insn_word: Option<u32>,
        cpu: &mut Cpu,
        mmu: &mut Memory,
    ) -> SyncFault {
        let handler = u64::from_le_bytes(self.sigactions[sig as usize][0..8].try_into().unwrap());
        if handler <= 1 || self.signal_mask & (1 << (sig - 1)) != 0 {
            return if matches!(sig, 5 | 11) {
                SyncFault::NotDelivered
            } else {
                SyncFault::Fatal(sig as i32)
            };
        }
        // esr_context (`setup_sigframe`: present whenever `fault_code` is set; SIGILL from `arm64_notify_die` has
        // none). The alignment-fault ESR: EC 0x24 (data abort from a lower EL), IL, DFSC 0x21, plus WnR (bit 6)
        // when the instruction is a store.
        let esr = (sig == 7 && code == 1).then(|| {
            let is_store = insn_word.or_else(|| mmu.peek_u32(pc)).is_some_and(|w| {
                matches!(
                    crate::cpu::decoder::decode(w),
                    Instruction::LoadStoreExclusive { is_load: false, .. }
                        | Instruction::LoadStoreExclusivePair { is_load: false, .. }
                        | Instruction::LoadStoreRcpc { is_load: false, .. }
                )
            });
            0x24u64 << 26 | 1 << 25 | (is_store as u64) << 6 | 0x21
        });
        // fault_address: the faulting address, but 0 for SIGILL and SIGTRAP (as seen on hardware).
        let fault_address = if matches!(sig, 4 | 5) { 0 } else { addr };
        if self.push_signal_frame(sig, code, addr, fault_address, esr, pc, cpu, mmu) {
            SyncFault::Delivered
        } else {
            SyncFault::NotDelivered
        }
    }

    /// Writes the `rt_sigframe` for `sig` and points `cpu` at its handler; `pc` is where `rt_sigreturn` resumes.
    /// `info` is the first word of siginfo's union. `false`: the stack cannot take the frame.
    #[allow(clippy::too_many_arguments)]
    fn push_signal_frame(
        &mut self,
        sig: u64,
        code: u32,
        info: u64,
        fault_address: u64,
        esr: Option<u64>,
        pc: u64,
        cpu: &mut Cpu,
        mmu: &mut Memory,
    ) -> bool {
        let action = self.sigactions[sig as usize];
        let handler = u64::from_le_bytes(action[0..8].try_into().unwrap());
        let bit = 1u64 << (sig - 1);
        let flags = u64::from_le_bytes(action[8..16].try_into().unwrap());
        let alt = self.alt_stack;
        // `sigsp`: SA_ONSTACK moves to the top of an enabled alternate stack unless `sp` is already on it
        let top = if flags & 0x08000000 != 0 && alt[2] != 0 && !self.on_alt_stack(cpu.regs.sp) {
            alt[0].saturating_add(alt[2])
        } else {
            cpu.regs.sp
        };
        // As `get_sigframe`: a 16-byte frame record {fp, lr} sits at the top and the rt_sigframe below it.
        let Some(record) = top.checked_sub(16).map(|v| v & !15) else {
            return false;
        };
        let Some(frame) = record.checked_sub(FRAME_SIZE) else {
            return false;
        };
        let mut data = vec![0u8; FRAME_SIZE as usize];
        let put =
            |data: &mut [u8], off: u64, v: u64| data[off as usize..off as usize + 8].copy_from_slice(&v.to_le_bytes());
        put(&mut data, 0, sig);
        data[8..12].copy_from_slice(&code.to_le_bytes());
        put(&mut data, 16, info);
        put(&mut data, 128 + 16, alt[0]);
        put(&mut data, 128 + 24, alt[1]); // `__save_altstack` stores the flags as stored, not SS_ONSTACK
        put(&mut data, 128 + 32, alt[2]);
        put(
            &mut data,
            128 + 40,
            self.restore_mask.take().unwrap_or(self.signal_mask),
        );
        put(&mut data, MC, fault_address);
        for i in 0..31 {
            put(&mut data, MC + 8 + i * 8, cpu.regs.x[i as usize]);
        }
        put(&mut data, MC + 256, cpu.regs.sp);
        put(&mut data, MC + 264, pc);
        put(&mut data, MC + 272, cpu.regs.pstate.to_bits() as u64);
        put(&mut data, FP, 0x210_46508001); // fpsimd_context header: size=528
        put(&mut data, FP + 8, cpu.regs.fpsr as u64 | (cpu.regs.fpcr as u64) << 32);
        for i in 0..32 {
            data[(FP + 16) as usize + i * 16..(FP + 16) as usize + (i + 1) * 16]
                .copy_from_slice(&cpu.regs.v[i].to_le_bytes());
        }
        if let Some(esr) = esr {
            put(&mut data, FP + 528, 0x4553_5201 | 16 << 32); // ESR_MAGIC, size 16
            put(&mut data, FP + 536, esr);
        }
        // sve_context, after any esr_context, when there is SVE state the fpsimd_context cannot hold: a predicate or
        // FFR bit, or a Z bit above V. A program that has set none gets the frame of a CPU without SVE, which is what
        // `AT_HWCAP` tells it this is. Z0..Z31, P0..P15 and FFR.
        if cpu.regs.has_sve_state() {
            let sve = FP + 528 + if esr.is_some() { 16 } else { 0 };
            let vl = cpu.regs.vl_bytes();
            put(&mut data, sve, u64::from(SVE_MAGIC) | sve_record_size(vl) << 32);
            data[(sve + 8) as usize..(sve + 10) as usize].copy_from_slice(&(vl as u16).to_le_bytes());
            let (vl, pl) = (vl as usize, vl as usize / 8);
            for i in 0..32 {
                let [low, high] = cpu.regs.read_z(i as u8);
                let z = &mut data[sve as usize + 16 + i * vl..][..vl];
                z[..16].copy_from_slice(&low.to_le_bytes());
                z[16..].copy_from_slice(&high.to_le_bytes()[..vl - 16]);
            }
            for i in 0..16 {
                data[sve as usize + 16 + 32 * vl + i * pl..][..pl]
                    .copy_from_slice(&cpu.regs.read_p(i as u8).to_le_bytes()[..pl]);
            }
            data[sve as usize + 16 + 32 * vl + 16 * pl..][..pl].copy_from_slice(&cpu.regs.ffr().to_le_bytes()[..pl]);
        }
        if mmu.write_bytes(frame, &data).is_err()
            || mmu.write_u64(record, cpu.regs.x[29]).is_err()
            || mmu.write_u64(record + 8, cpu.regs.x[30]).is_err()
        {
            return false;
        }
        if !mmu.is_mapped(self.layout.trampoline) {
            mmu.map_range(self.layout.trampoline, 4096, Permission::READ_WRITE_EXECUTE);
            mmu.write_u32(self.layout.trampoline, 0xd2801168).unwrap(); // mov x8, #139
            mmu.write_u32(self.layout.trampoline + 4, 0xd4000001).unwrap(); // svc #0
        }
        self.signal_mask |= u64::from_le_bytes(action[24..32].try_into().unwrap());
        if flags & 0x40000000 == 0 {
            self.signal_mask |= bit;
        }
        if flags & 0x80000000 != 0 {
            self.sigactions[sig as usize] = [0; 32];
        }
        if alt[1] & SS_AUTODISARM != 0 {
            // the frame holds the armed stack; sigreturn re-arms it
            self.alt_stack = [0, SS_DISABLE, 0];
        }
        cpu.regs.pstate.btype = 0;
        cpu.regs.sp = frame;
        cpu.regs.pc = handler;
        cpu.regs.x[0] = sig;
        cpu.regs.x[29] = record;
        if flags & 4 != 0 {
            // SA_SIGINFO: only then do x1 and x2 point at siginfo and ucontext (`setup_rt_frame`).
            cpu.regs.x[1] = frame;
            cpu.regs.x[2] = frame + 128;
        }
        cpu.regs.x[30] = if flags & 0x04000000 != 0 {
            u64::from_le_bytes(action[16..24].try_into().unwrap())
        } else {
            self.layout.trampoline
        };
        true
    }

    pub(super) fn signal_return(&mut self, cpu: &mut Cpu, mmu: &Memory) -> Result<(), MemoryError> {
        let frame = cpu.regs.sp;
        if !frame.is_multiple_of(16) || frame.checked_add(FRAME_SIZE).is_none() {
            return Err(MemoryError::Unmapped { addr: frame });
        }
        let mut regs = cpu.regs.clone();
        for i in 0..31 {
            regs.x[i] = mmu.read_u64(frame + MC + 8 + i as u64 * 8)?;
        }
        regs.sp = mmu.read_u64(frame + MC + 256)?;
        regs.pc = mmu.read_u64(frame + MC + 264)?;
        regs.pstate.set_bits(mmu.read_u64(frame + MC + 272)? as u32);
        regs.fpsr = mmu.read_u32(frame + FP + 8)?;
        regs.fpcr = mmu.read_u32(frame + FP + 12)?;
        for i in 0..32 {
            let mut v = [0; 16];
            mmu.read_bytes(frame + FP + 16 + i as u64 * 16, &mut v)?;
            regs.v[i] = u128::from_le_bytes(v);
        }
        restore_sve(&mut regs, mmu, frame + FP, frame + FRAME_SIZE)?;
        self.signal_mask = mmu.read_u64(frame + 128 + 40)? & !(1 << 8 | 1 << 18);
        // `restore_altstack`: the saved stack goes back through `do_sigaltstack`, whose errors it squashes
        let saved = [
            mmu.read_u64(frame + 128 + 16)?,
            u64::from(mmu.read_u32(frame + 128 + 24)?),
            mmu.read_u64(frame + 128 + 32)?,
        ];
        self.change_alt_stack(saved, regs.sp);
        cpu.regs = regs;
        Ok(())
    }
}

/// `restore_sve_fpsimd_context`: V comes from the fpsimd_context; the bits of Z above it and the predicates from the
/// sve_context found among the records in `at..end`. With no such record, or only its header, they are zero: what
/// they were if no record was written, and otherwise unspecified by Linux.
fn restore_sve(regs: &mut CpuRegisters, mmu: &Memory, mut at: u64, end: u64) -> Result<(), MemoryError> {
    let vl = regs.vl_bytes();
    (regs.v_hi, regs.p, regs.p_hi) = ([0; 32], [0; 16], [0; 16]);
    regs.set_ffr(0);
    while at + 8 <= end {
        let magic = mmu.read_u32(at)?;
        let size = u64::from(mmu.read_u32(at + 4)?);
        if magic == 0 || size < 8 || !size.is_multiple_of(16) || size > end - at {
            break;
        }
        if magic == SVE_MAGIC && size >= sve_record_size(vl) {
            if vl > 16 {
                for i in 0..32 {
                    let mut high = [0; 16];
                    mmu.read_bytes(at + 16 + i as u64 * vl + 16, &mut high[..vl as usize - 16])?;
                    regs.v_hi[i] = u128::from_le_bytes(high);
                }
            }
            for i in 0..16 {
                let mut p = [0; 4];
                mmu.read_bytes(at + 16 + 32 * vl + i * (vl / 8), &mut p[..vl as usize / 8])?;
                regs.write_p(i as u8, u32::from_le_bytes(p));
            }
            let mut ffr = [0; 4];
            mmu.read_bytes(at + 16 + 32 * vl + 16 * (vl / 8), &mut ffr[..vl as usize / 8])?;
            regs.set_ffr(u32::from_le_bytes(ffr));
            break;
        }
        at += size;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::registers::VL_BYTES_256;

    #[test]
    fn ffr_survives_a_handler_that_overwrites_it() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        set_sigaction(&mut proc, 4, 0x40_8000, 4, 0, 0);
        for vl in [16, VL_BYTES_256] {
            let mut cpu = Cpu::new();
            cpu.regs.set_vl_bytes(vl);
            cpu.regs.sp = 0x10_8000;
            cpu.regs.set_ffr(0x0137); // no predicate is set: FFR alone must bring the record
            let result = proc.deliver_classified_fault(4, 1, 0x40_2000, 0x40_2000, None, &mut cpu, &mut mmu);
            assert!(matches!(result, SyncFault::Delivered));
            let pl = u64::from(vl) / 8;
            let ffr_at = cpu.regs.sp + FP + 528 + 16 + 32 * u64::from(vl) + 16 * pl;
            assert_eq!(mmu.read_u16(ffr_at).unwrap(), 0x0137, "vl {vl}");

            cpu.regs.set_ffr(0xFFFF);
            proc.signal_return(&mut cpu, &mmu).unwrap();
            assert_eq!(cpu.regs.ffr(), 0x0137, "vl {vl}");
        }
    }

    #[test]
    fn predicates_survive_a_handler_that_overwrites_them() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.p = std::array::from_fn(|i| 0x1000 + i as u16);
        cpu.regs.v[7] = 0x1122_3344;
        set_sigaction(&mut proc, 4, 0x40_8000, 4, 0, 0);

        let result = proc.deliver_classified_fault(4, 1, 0x40_2000, 0x40_2000, None, &mut cpu, &mut mmu);
        assert!(matches!(result, SyncFault::Delivered));
        let record = cpu.regs.sp + FP + 528;
        assert_eq!(mmu.read_u32(record).unwrap(), SVE_MAGIC);
        assert_eq!(mmu.read_u32(record + 4).unwrap(), 576);

        cpu.regs.p = [0xffff; 16];
        cpu.regs.v[7] = 0;
        proc.signal_return(&mut cpu, &mmu).unwrap();
        assert_eq!(cpu.regs.p, std::array::from_fn(|i| 0x1000 + i as u16));
        assert_eq!(cpu.regs.v[7], 0x1122_3344);

        // with no predicate set there is no record, and the handler's predicates do not leak back
        cpu.regs.p = [0; 16];
        cpu.regs.sp = 0x10_8000;
        let result = proc.deliver_classified_fault(4, 1, 0x40_2000, 0x40_2000, None, &mut cpu, &mut mmu);
        assert!(matches!(result, SyncFault::Delivered));
        assert_eq!(mmu.read_u32(cpu.regs.sp + FP + 528).unwrap(), 0);
        cpu.regs.p = [0xffff; 16];
        proc.signal_return(&mut cpu, &mmu).unwrap();
        assert_eq!(cpu.regs.p, [0; 16]);
    }

    #[test]
    fn a_256_bit_frame_restores_the_upper_halves_and_predicates() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.set_vl_bytes(VL_BYTES_256);
        cpu.regs.sp = 0x10_8000;
        cpu.regs.write_z(3, [0x1111, 0x2222]);
        cpu.regs.write_p(5, 0x8000_0001);
        set_sigaction(&mut proc, 4, 0x40_8000, 4, 0, 0);

        let result = proc.deliver_classified_fault(4, 1, 0x40_2000, 0x40_2000, None, &mut cpu, &mut mmu);
        assert!(matches!(result, SyncFault::Delivered));
        let record = cpu.regs.sp + FP + 528;
        assert_eq!(mmu.read_u32(record + 4).unwrap(), 1120);
        assert_eq!(mmu.read_u64(record + 16 + 3 * 32 + 16).unwrap(), 0x2222);
        assert_eq!(mmu.read_u32(record + 16 + 32 * 32 + 5 * 4).unwrap(), 0x8000_0001);

        cpu.regs.write_z(3, [7, 7]);
        cpu.regs.write_p(5, u32::MAX);
        proc.signal_return(&mut cpu, &mmu).unwrap();
        assert_eq!(cpu.regs.read_z(3), [0x1111, 0x2222]);
        assert_eq!(cpu.regs.read_p(5), 0x8000_0001);
    }

    fn set_sigaction(proc: &mut Process, sig: usize, handler: u64, flags: u64, restorer: u64, mask: u64) {
        let mut entry = [0u8; 32];
        entry[0..8].copy_from_slice(&handler.to_le_bytes());
        entry[8..16].copy_from_slice(&flags.to_le_bytes());
        entry[16..24].copy_from_slice(&restorer.to_le_bytes());
        entry[24..32].copy_from_slice(&mask.to_le_bytes());
        proc.sigactions[sig] = entry;
    }

    #[test]
    fn classified_fault_round_trips_through_signal_return() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.x[5] = 0x1234_5678_9abc_def0;
        cpu.regs.x[29] = 0x10_7f00;
        cpu.regs.x[30] = 0x40_1000;
        cpu.regs.pc = 0x40_2000;
        proc.signal_mask = 0b10;

        // SA_SIGINFO (4) with sa_mask = 0b100; no SA_RESTORER so trampoline is used.
        set_sigaction(&mut proc, 11, 0x40_8000, 4, 0, 0b100);
        let result = proc.deliver_classified_fault(11, 1, 0xdead_beef, 0x40_2000, None, &mut cpu, &mut mmu);
        assert!(matches!(result, SyncFault::Delivered));
        assert_eq!(cpu.regs.pc, 0x40_8000);
        assert_eq!(cpu.regs.x[0], 11);
        assert_eq!(cpu.regs.x[1], cpu.regs.sp);
        assert_eq!(cpu.regs.x[2], cpu.regs.sp + 128);
        assert_eq!(cpu.regs.x[30], proc.layout.trampoline);
        assert_eq!(proc.signal_mask, 0b10 | 0b100 | (1 << 10));

        proc.signal_return(&mut cpu, &mmu).unwrap();
        assert_eq!(cpu.regs.pc, 0x40_2000);
        assert_eq!(cpu.regs.sp, 0x10_8000);
        assert_eq!(cpu.regs.x[5], 0x1234_5678_9abc_def0);
        assert_eq!(cpu.regs.x[29], 0x10_7f00);
        assert_eq!(cpu.regs.x[30], 0x40_1000);
        assert_eq!(proc.signal_mask, 0b10);
    }

    #[test]
    fn missing_handler_returns_fatal_for_sigill_sigbus_and_not_delivered_for_sigsegv() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;

        assert!(matches!(
            proc.deliver_classified_fault(4, 1, 0x40_1000, 0x40_1000, None, &mut cpu, &mut mmu),
            SyncFault::Fatal(4)
        ));
        assert!(matches!(
            proc.deliver_classified_fault(7, 1, 0x10_0001, 0x40_1004, None, &mut cpu, &mut mmu),
            SyncFault::Fatal(7)
        ));
        assert!(matches!(
            proc.deliver_classified_fault(11, 1, 0, 0x40_1008, None, &mut cpu, &mut mmu),
            SyncFault::NotDelivered
        ));
        // SIGTRAP with no handler, ignored, or blocked: the breakpoint stop, as before
        for (handler, mask) in [(0, 0), (1, 0), (0x40_8000, 1 << 4)] {
            set_sigaction(&mut proc, 5, handler, 0, 0, 0);
            proc.signal_mask = mask;
            assert!(matches!(
                proc.deliver_classified_fault(5, 1, 0x40_100c, 0x40_100c, None, &mut cpu, &mut mmu),
                SyncFault::NotDelivered
            ));
        }
    }

    fn siginfo_u32(mmu: &Memory, sp: u64, byte_off: u64) -> u32 {
        mmu.read_u32(sp + byte_off).unwrap()
    }

    #[test]
    fn child_exit_signal_runs_the_handler_with_child_pid_and_status() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.pc = 0x40_2000;
        // SA_SIGINFO handler for SIGCHLD
        set_sigaction(&mut proc, 17, 0x40_8000, 4, 0, 0);

        proc.queue_child_exit_signal(SIGCHLD, 2, 42, CLD_EXITED);
        assert_eq!(proc.pending_set(), 1 << 16, "SIGCHLD is pending");
        // a second child exit before delivery coalesces, as a standard signal does
        proc.queue_child_exit_signal(SIGCHLD, 3, 7, CLD_EXITED);
        assert_eq!(proc.signals.len(), 1);

        assert_eq!(proc.deliver_raised(&mut cpu, &mut mmu), None);
        assert_eq!(cpu.regs.pc, 0x40_8000, "the handler runs");
        assert_eq!(cpu.regs.x[0], 17);
        assert_eq!(cpu.regs.x[1], cpu.regs.sp, "SA_SIGINFO: x1 is the siginfo");
        let sp = cpu.regs.sp;
        assert_eq!(siginfo_u32(&mmu, sp, 0), 17, "si_signo");
        assert_eq!(siginfo_u32(&mmu, sp, 4), 0, "si_errno");
        assert_eq!(siginfo_u32(&mmu, sp, 8), CLD_EXITED as u32, "si_code");
        assert_eq!(siginfo_u32(&mmu, sp, 16), 2, "si_pid is the child");
        assert_eq!(siginfo_u32(&mmu, sp, 20), UID as u32, "si_uid");
        assert_eq!(siginfo_u32(&mmu, sp, 24), 42, "si_status is the exit code");
        assert_eq!(proc.pending_set(), 0);
    }

    /// A child killed by a signal (`CLD_KILLED`): the parent's exit signal carries the signal
    /// number as `si_status`, the status `wait4` reports for the same death.
    #[test]
    fn child_kill_signal_carries_cld_killed_and_the_signal() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.pc = 0x40_2000;
        set_sigaction(&mut proc, 17, 0x40_8000, 4, 0, 0);

        proc.queue_child_exit_signal(SIGCHLD, 2, 15, CLD_KILLED);
        assert_eq!(proc.pending_set(), 1 << 16, "SIGCHLD is pending");
        assert_eq!(proc.deliver_raised(&mut cpu, &mut mmu), None);
        let sp = cpu.regs.sp;
        assert_eq!(siginfo_u32(&mmu, sp, 0), 17, "si_signo");
        assert_eq!(siginfo_u32(&mmu, sp, 8), CLD_KILLED as u32, "si_code");
        assert_eq!(siginfo_u32(&mmu, sp, 16), 2, "si_pid is the child");
        assert_eq!(siginfo_u32(&mmu, sp, 24), 15, "si_status is the signal");
        assert_eq!(proc.pending_set(), 0);
    }

    #[test]
    fn default_and_ignored_sigchld_are_dropped() {
        for handler in [0u64, 1] {
            let mut proc = Process::new(0x20_0000);
            set_sigaction(&mut proc, 17, handler, 0, 0, 0);
            proc.queue_child_exit_signal(SIGCHLD, 2, 42, CLD_EXITED);
            assert_eq!(proc.pending_set(), 1 << 16, "handler {handler}: queued");
            // the syscall boundary drops a default-ignore / SIG_IGN SIGCHLD, as Linux does
            assert_eq!(proc.deliver_pending(), None, "handler {handler}");
            assert_eq!(proc.pending_set(), 0, "handler {handler}: dropped");
        }
        // a clone exit-signal byte of 0 queues nothing
        let mut proc = Process::new(0x20_0000);
        proc.queue_child_exit_signal(0, 2, 42, CLD_EXITED);
        assert_eq!(proc.pending_set(), 0);
    }

    #[test]
    fn blocked_sigchld_stays_pending_until_unblocked() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.pc = 0x40_2000;
        set_sigaction(&mut proc, 17, 0x40_8000, 4, 0, 0);
        proc.signal_mask = 1 << 16;

        proc.queue_child_exit_signal(SIGCHLD, 2, 42, CLD_EXITED);
        assert_eq!(proc.deliver_raised(&mut cpu, &mut mmu), None);
        assert_eq!(cpu.regs.pc, 0x40_2000, "blocked: the handler does not run");
        assert_eq!(proc.pending_set(), 1 << 16, "blocked: still pending");

        proc.signal_mask = 0;
        assert_eq!(proc.deliver_raised(&mut cpu, &mut mmu), None);
        assert_eq!(cpu.regs.pc, 0x40_8000, "unblocked: the handler runs");
        assert_eq!(siginfo_u32(&mmu, cpu.regs.sp, 24), 42);
    }

    /// A signal queued from another process (a cross-task `kill`/`rt_sigqueueinfo`) follows the
    /// queue rules of `send_signal` — a standard signal stays pending once — and its sender's
    /// `siginfo` reaches the handler framed at the next syscall boundary.
    #[test]
    fn foreign_signals_queue_once_and_deliver_with_the_sender_siginfo() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;
        cpu.regs.pc = 0x40_2000;
        // a SA_SIGINFO handler for SIGUSR1
        set_sigaction(&mut proc, 10, 0x40_8000, 4, 0, 0);

        // the sender's siginfo: SI_QUEUE, sender pid 2
        let mut info = [0u8; 48];
        info[0..4].copy_from_slice(&10i32.to_le_bytes());
        info[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        info[16..20].copy_from_slice(&2u32.to_le_bytes());
        info[20..24].copy_from_slice(&(UID as u32).to_le_bytes());
        assert_eq!(proc.queue_foreign_signal(10, Some(info)), 0);
        // a second send of the same standard signal does not queue twice
        assert_eq!(proc.queue_foreign_signal(10, None), 0);
        assert_eq!(proc.signals.len(), 1);
        assert_eq!(proc.pending_set(), 1 << 9);

        assert_eq!(proc.deliver_raised(&mut cpu, &mut mmu), None);
        assert_eq!(cpu.regs.pc, 0x40_8000, "the handler runs");
        let sp = cpu.regs.sp;
        assert_eq!(siginfo_u32(&mmu, sp, 0), 10, "si_signo");
        assert_eq!(siginfo_u32(&mmu, sp, 8), (-1i32) as u32, "si_code SI_QUEUE");
        assert_eq!(siginfo_u32(&mmu, sp, 16), 2, "si_pid is the sender");
        assert_eq!(siginfo_u32(&mmu, sp, 20), UID as u32, "si_uid");
        assert_eq!(proc.pending_set(), 0);
    }

    /// Over the real-time queue limit a foreign `sigqueue` is refused with `EAGAIN`, while a
    /// foreign `kill` still queues the signal once, exactly as `send_signal` answers.
    #[test]
    fn foreign_real_time_signals_respect_the_queue_limit() {
        let mut proc = Process::new(0x20_0000);
        for sig in 32..32 + SIGNAL_QUEUE_LIMIT as u64 {
            assert_eq!(proc.queue_foreign_signal(sig, Some([0u8; 48])), 0, "sig {sig}");
        }
        let next = 32 + SIGNAL_QUEUE_LIMIT as u64;
        assert_eq!(proc.queue_foreign_signal(next, Some([0u8; 48])), -EAGAIN);
        assert_eq!(proc.queue_foreign_signal(next, None), 0);
        assert_eq!(
            proc.signals.iter().filter(|p| p.sig >= 32).count(),
            SIGNAL_QUEUE_LIMIT + 1
        );
    }

    /// The kernel's `copy_siginfo_to_user` writes all 128 bytes of `siginfo_t`, zero after the first 48
    /// (seen on `x86_64` Linux 6.18; `qemu-aarch64` 8.2.2 leaves the rest of the buffer alone).
    #[test]
    fn sigtimedwait_writes_the_whole_siginfo() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x1000, Permission::READ_WRITE);
        mmu.write_bytes(0x10_0100, &[0xaa; 136]).unwrap();
        mmu.write_u64(0x10_0000, 1 << 9).unwrap();
        proc.signal_mask = 1 << 9;
        assert_eq!(proc.sys_kill([0, 10, 0, 0, 0, 0]), Outcome::Return(0));
        let got = proc.sys_rt_sigtimedwait([0x10_0000, 0x10_0100, 0, 8, 0, 0], &mut mmu);
        assert_eq!(got, Outcome::Return(10));
        let mut info = [0u8; 136];
        mmu.read_bytes(0x10_0100, &mut info).unwrap();
        assert_eq!(info[0..4], 10i32.to_le_bytes(), "si_signo");
        assert_eq!(info[24..128], [0; 104], "zero to the end of siginfo_t");
        assert_eq!(info[128..], [0xaa; 8], "nothing past it");
    }

    /// Two threads wait for the same process signal: the one Linux's `complete_signal` would pick, the
    /// first in creation order, takes it, whichever of them looks first.
    #[test]
    fn a_process_signal_goes_to_the_first_waiter_in_creation_order() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x1000, Permission::READ_WRITE);
        mmu.write_u64(0x10_0000, 1 << 9).unwrap();
        proc.signal_mask = 1 << 9;
        let leader = proc.current_tid;
        proc.register_thread(leader + 1);
        let wait = [0x10_0000, 0, 0, 8, 0, 0];
        for tid in [leader + 1, leader] {
            proc.switch_thread(tid);
            assert_eq!(proc.sys_rt_sigtimedwait(wait, &mut mmu), Outcome::WaitForSignal);
        }
        proc.switch_thread(leader + 1);
        assert_eq!(proc.sys_kill([0, 10, 0, 0, 0, 0]), Outcome::Return(0));
        assert!(
            !proc.signal_wait_ready(leader + 1),
            "the sender's own wait does not take it"
        );
        assert!(proc.signal_wait_ready(leader));
        assert_eq!(proc.sys_rt_sigtimedwait(wait, &mut mmu), Outcome::WaitForSignal);
        proc.switch_thread(leader);
        assert_eq!(proc.sys_rt_sigtimedwait(wait, &mut mmu), Outcome::Return(10));
    }

    /// A timeout that nothing else can end is real time, so it counts against the run's sleep limit.
    #[test]
    fn a_sigtimedwait_past_the_real_sleep_limit_stops_the_run() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x1000, Permission::READ_WRITE);
        mmu.write_u64(0x10_0000, 1 << 9).unwrap();
        mmu.write_u64(0x10_0008, 7200).unwrap(); // tv_sec
        let wait = [0x10_0000, 0, 0x10_0008, 8, 0, 0];
        assert_eq!(proc.sys_rt_sigtimedwait(wait, &mut mmu), Outcome::WaitForSignal);
        proc.wait_expired = true;
        assert!(matches!(
            proc.sys_rt_sigtimedwait(wait, &mut mmu),
            Outcome::BudgetExhausted(why) if why.starts_with("real sleep limit")
        ));
    }

    #[test]
    fn sa_resethand_clears_handler_after_delivery() {
        let mut proc = Process::new(0x20_0000);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_0000, 0x8000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x10_8000;

        set_sigaction(&mut proc, 4, 0x40_8000, 0x8000_0000, 0, 0);
        assert!(matches!(
            proc.deliver_classified_fault(4, 1, 0x40_1000, 0x40_1000, None, &mut cpu, &mut mmu),
            SyncFault::Delivered
        ));
        assert_eq!(proc.sigactions[4], [0u8; 32]);
    }
}
