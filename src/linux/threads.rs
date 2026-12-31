//! Guest threads for the Linux runner. One host thread runs every guest thread in turn: a thread runs until it
//! blocks in `futex` or on an empty pipe or socket, yields, exits, or uses up a fixed slice of instructions, then the next runnable thread in
//! creation order runs. The schedule depends only on retired instructions, so it is the same on every run (and
//! the engines agree on the output of any program without data races).
//!
//! A thread is its `CpuRegisters` (which include `TPIDR_EL0`); memory, files and signal handlers are the
//! process's. As on Linux, a futex is its address and whether the call passed `FUTEX_PRIVATE_FLAG`, so a private
//! wake does not reach a shared wait; the wakes of `CLONE_CHILD_CLEARTID` and the robust list are shared ones. A
//! shared futex on a `MAP_SHARED` page is the page's, so it is the same one in every process that maps the page.

use super::syscalls::{PR_GET_CHILD_SUBREAPER, PR_SET_CHILD_SUBREAPER};
use crate::cpu::interpreter::Cpu;
use crate::cpu::registers::CpuRegisters;
use crate::mmu::memory::{Charge, Memory, SharedFrame};
use std::rc::Rc;

pub const SYS_FUTEX: u64 = 98;
pub const SYS_EXIT: u64 = 93;
pub const SYS_SET_TID_ADDRESS: u64 = 96;
pub const SYS_SCHED_YIELD: u64 = 124;
pub const SYS_GETTID: u64 = 178;
pub const SYS_CLONE: u64 = 220;
pub const SYS_PRCTL: u64 = 167;
const SYS_SET_ROBUST_LIST: u64 = 99;
pub const SYS_GET_ROBUST_LIST: u64 = 100;
const PR_SET_PDEATHSIG: u64 = 1;
const PR_GET_PDEATHSIG: u64 = 2;
const PR_SET_NAME: u64 = 15;
const PR_GET_NAME: u64 = 16;

const CLONE_VM: u64 = 0x100;
const CLONE_FS: u64 = 0x200;
const CLONE_FILES: u64 = 0x400;
const CLONE_SIGHAND: u64 = 0x800;
pub const CLONE_THREAD: u64 = 0x1_0000;
const CLONE_SYSVSEM: u64 = 0x4_0000;
const CLONE_SETTLS: u64 = 0x8_0000;
const CLONE_PARENT_SETTID: u64 = 0x10_0000;
const CLONE_CHILD_CLEARTID: u64 = 0x20_0000;
const CLONE_DETACHED: u64 = 0x40_0000;
const CLONE_CHILD_SETTID: u64 = 0x100_0000;
/// What `pthread_create` passes: a thread in this process sharing everything.
const THREAD_SHARE: u64 = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM;
const THREAD_OPTIONAL: u64 =
    CLONE_SETTLS | CLONE_PARENT_SETTID | CLONE_CHILD_CLEARTID | CLONE_CHILD_SETTID | CLONE_DETACHED;

const FUTEX_WAIT: u64 = 0;
const FUTEX_WAKE: u64 = 1;
const FUTEX_REQUEUE: u64 = 3;
const FUTEX_CMP_REQUEUE: u64 = 4;
const FUTEX_WAKE_OP: u64 = 5;
const FUTEX_LOCK_PI: u64 = 6;
const FUTEX_UNLOCK_PI: u64 = 7;
const FUTEX_TRYLOCK_PI: u64 = 8;
const FUTEX_WAIT_BITSET: u64 = 9;
const FUTEX_WAKE_BITSET: u64 = 10;
const FUTEX_LOCK_PI2: u64 = 13;
const FUTEX_CLOCK_REALTIME: u64 = 256;
/// A private futex and a shared one on the same word are two futexes: neither wakes the other's waiters
const FUTEX_PRIVATE_FLAG: u64 = 128;
/// `FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME`, which are not part of the operation
const FUTEX_OP_FLAGS: u64 = FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME;

/// The bits of a robust or PI futex word: the owner's tid, and two flags.
const FUTEX_WAITERS: u32 = 0x8000_0000;
const FUTEX_OWNER_DIED: u32 = 0x4000_0000;
const FUTEX_TID_MASK: u32 = 0x3FFF_FFFF;
/// `sizeof(struct robust_list_head)`: `list.next`, `futex_offset`, `list_op_pending`.
pub const ROBUST_LIST_HEAD_SIZE: u64 = 24;
/// The most entries one walk follows, so that a looping list ends (Linux's `ROBUST_LIST_LIMIT`).
const ROBUST_LIST_LIMIT: u32 = 2048;

const EPERM: i64 = 1;
const EAGAIN: i64 = 11;
/// Most guest threads alive at once (the main thread included); `clone` beyond it is `EAGAIN`.
pub const MAX_LIVE_THREADS: usize = 4096;

/// Host bytes charged for one thread: its record and saved registers.
const THREAD_RECORD_BYTES: u64 = 1024;
const EFAULT: i64 = 14;
const EINVAL: i64 = 22;
const EDEADLK: i64 = 35;
const ENOSYS: i64 = 38;
const ETIMEDOUT: i64 = 110;

/// Instructions a thread runs before the next runnable one gets the CPU.
pub const QUANTUM: usize = 20_000;

/// A woken thread that finds the futex word changed, and sleeps on it again, on the same value, within this many
/// instructions got nowhere: the lock was taken again. An engine that counts no instructions (the native one) never
/// says so.
const RETRY_TURN: usize = 2_000;
/// After this many such wakes in a row, the next wake that reaches the thread hands it the CPU.
const SHUT_OUT_WAKES: u32 = 64;

/// What names a futex, as Linux's `union futex_key` does.
#[derive(Clone)]
enum Key {
    /// A private futex, or a shared one on memory that no other process can map.
    Local { addr: u64, private: bool },
    /// A shared futex on a `MAP_SHARED` page.
    Shared { frame: Rc<SharedFrame>, offset: u64 },
}

impl Key {
    fn of(addr: u64, private: bool, mmu: &Memory) -> Self {
        match mmu.shared_frame(addr) {
            Some(frame) if !private => Self::Shared {
                frame: frame.clone(),
                offset: addr % 4096,
            },
            _ => Self::Local { addr, private },
        }
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local { addr, private }, Self::Local { addr: a, private: p }) => (addr, private) == (a, p),
            (Self::Shared { frame, offset }, Self::Shared { frame: f, offset: o }) => {
                Rc::ptr_eq(frame, f) && offset == o
            }
            _ => false,
        }
    }
}

/// What a woken thread needs to tell whether it was woken to a lock that was taken again before it could run.
struct Woken {
    key: Key,
    /// The value it had slept on.
    slept_on: u32,
    /// The word's address and what the waker left in it; `None` once the thread, given the CPU, has found it changed.
    left: Option<(u64, u32)>,
}

struct Wait {
    addr: u64,
    key: Key,
    /// What the word had to hold for a `FUTEX_WAIT` to begin.
    val: u32,
    bitset: u32,
    timed: bool,
    /// Set for a `FUTEX_LOCK_PI` waiter.
    pi: Option<PiWait>,
}

impl Wait {
    /// Whether this waits on the futex that `key` names.
    fn is_on(&self, key: &Key) -> bool {
        self.key == *key
    }
}

/// A shared futex wake that did not find all it may wake in its own process: the runner looks in the others.
pub(super) struct RemoteWake {
    key: Key,
    count: u32,
    bitset: u32,
    /// `FUTEX_REQUEUE` moves waiters that are left over, which is not done across processes.
    requeue: bool,
}

/// A PI futex is one owner and its waiters. Linux keeps that in a `pi_state` while anybody waits; here each
/// waiter carries it.
#[derive(Clone, Copy)]
struct PiWait {
    /// The thread that holds the lock: the same for every waiter on one address, and always a live thread.
    owner: u32,
    /// The waiters get the lock in the order they asked for it.
    order: u64,
}

/// The checks Linux's `get_futex_key` makes: the word is aligned, and a shared futex has to be mapped.
fn key_error(addr: u64, private: bool, mmu: &Memory) -> Option<i64> {
    if !addr.is_multiple_of(4) {
        return Some(-EINVAL);
    }
    (!private && mmu.read_u32(addr).is_err()).then_some(-EFAULT)
}

/// The timeout of a futex call that takes one: the time, and the clock it is absolute on (`None`: a duration).
/// `Err` is the negated errno Linux gives for a timeout it cannot read or use.
pub fn futex_timeout(a: &[u64; 6], mmu: &Memory) -> Result<Option<(u128, Option<u64>)>, i64> {
    let op = a[1] & !FUTEX_OP_FLAGS;
    if !matches!(op, FUTEX_WAIT | FUTEX_WAIT_BITSET | FUTEX_LOCK_PI | FUTEX_LOCK_PI2) || a[3] == 0 {
        return Ok(None);
    }
    let (Ok(sec), Ok(nsec)) = (mmu.read_u64(a[3]), mmu.read_u64(a[3].wrapping_add(8))) else {
        return Err(-EFAULT);
    };
    if (sec as i64) < 0 || nsec >= 1_000_000_000 {
        return Err(-EINVAL);
    }
    let realtime = op == FUTEX_LOCK_PI || a[1] & FUTEX_CLOCK_REALTIME != 0;
    let clock = (op != FUTEX_WAIT).then_some(u64::from(!realtime));
    Ok(Some((u128::from(sec) * 1_000_000_000 + u128::from(nsec), clock)))
}

struct Thread {
    tid: u32,
    /// The thread's registers while it is not running (the running thread's live in `Cpu::regs`).
    regs: Option<Box<CpuRegisters>>,
    clear_child_tid: u64,
    /// `set_robust_list`'s head in guest memory; 0: none.
    robust_list: u64,
    wait: Option<Wait>,
    /// Blocked reading an empty pipe or socket; it retries once another syscall may have changed one.
    io_blocked: bool,
    /// The blocked call has a timeout, which expires once no thread can run.
    io_timed: bool,
    /// While a read is blocked: the socket with `O_ASYNC` on that it fell asleep on, whose data then raises no
    /// `SIGIO`, or `Some(None)` if it was no such socket.
    reading: Option<Option<u64>>,
    /// That happened: the retried call must stop waiting.
    io_expired: bool,
    /// When a timed futex wait ends, in guest monotonic nanoseconds; meaningful while `wait` is timed.
    futex_deadline: Option<u128>,
    /// The `FUTEX_WAKE` that woke this thread; kept until it next gives up the CPU or its turn is over.
    woken_on: Option<Woken>,
    /// Wakes in a row after which it went straight back to sleep on that futex.
    shut_out: u32,
    /// When a timed select or epoll wait ends, kept while its call is tried again.
    io_deadline: Option<u128>,
    /// What the deadline above is measured from when other threads run on past it (`Process::wait_began`).
    wait_began: u64,
    /// When the timer fires whose read this thread has put off, so that others run first.
    timer_due: Option<u128>,
    /// Blocked in `wait4` for a child of its process: another task's exit wakes it.
    waiting_child: bool,
    /// Blocked in `rt_sigtimedwait` or a signalfd read (the string says which): only a signal, a timeout or a timer
    /// ends that (`wake_signal_waiters`).
    waiting_signal: Option<&'static str>,
    /// Blocked in a `CLONE_VFORK` clone until this child execs or exits (Linux's `wait_for_vfork_done`).
    vfork_child: Option<u32>,
    /// `prctl(PR_SET_NAME)`: at most 15 bytes, NUL-padded as the kernel keeps `comm`
    name: [u8; 16],
    /// `prctl(PR_SET_PDEATHSIG)`: what it is sent when the thread that made its process ends; 0: nothing
    pdeath_signal: u32,
    /// Counts this record and its saved registers in `guest_bytes`.
    _record: Charge,
}

impl Thread {
    fn runnable(&self) -> bool {
        self.wait.is_none()
            && !self.io_blocked
            && !self.waiting_child
            && self.waiting_signal.is_none()
            && self.vfork_child.is_none()
    }

    /// Ends this thread's timed wait if it ends no later than `now`, and returns that end: a futex wait returns
    /// `-ETIMEDOUT`, a select or epoll wait stops waiting (`io_expired`, so its retried call times out).
    fn end_wait_due_by(&mut self, now: u128) -> Option<u128> {
        if self.wait.as_ref().is_some_and(|w| w.timed) {
            let end = self.futex_deadline.unwrap_or(0);
            (end <= now).then(|| {
                self.wait = None;
                if let Some(r) = self.regs.as_mut() {
                    r.write_x(0, (-ETIMEDOUT) as u64);
                }
                end
            })
        } else {
            let end = self.io_deadline.unwrap_or(0);
            (self.io_blocked && self.io_timed && end <= now).then(|| {
                self.io_blocked = false;
                self.io_expired = true;
                end
            })
        }
    }
}

/// What a thread syscall did.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Not a thread syscall: hand it to `Process::dispatch`.
    NotMine,
    /// Return this value to the calling thread, which keeps running.
    Return(i64),
    /// A PI futex names an owner that is no thread of this process: the runner knows whether another process has it.
    /// `try_only` is `FUTEX_TRYLOCK_PI`, which does not wait.
    PiOwnerElsewhere { tid: u32, try_only: bool },
    /// The calling thread blocked, yielded or exited and another thread now runs.
    Switched,
    /// The last thread exited: the process exits with this status.
    ProcessExit(i32),
    /// No thread can run and none can ever be woken.
    Deadlock(String),
}

pub struct Threads {
    /// The process id: the main thread's tid, and the leader whose exit status `wait` reports.
    pid: u32,
    list: Vec<Thread>,
    current: usize,
    next_tid: u32,
    /// The exit status of the thread-group leader, which `wait` reports once every thread is gone.
    leader_status: Option<i32>,
    /// The seeded scheduler's splitmix64 state; `None` keeps the creation-order round-robin.
    rng: Option<u64>,
    /// PI waits begun so far.
    pi_waits: u64,
    /// Wakes that the other processes may have waiters for.
    elsewhere: Vec<RemoteWake>,
    /// Instructions the running thread has executed since it was given the CPU, system calls and all.
    turn: usize,
    /// Threads that ended while the process went on, not looked at yet (`take_ended`)
    ended: Vec<u32>,
}

impl Default for Threads {
    fn default() -> Self {
        Self::new(1)
    }
}

impl Threads {
    pub fn new(pid: u32) -> Self {
        Threads {
            list: vec![Thread {
                tid: pid,
                regs: None,
                clear_child_tid: 0,
                robust_list: 0,
                wait: None,
                io_blocked: false,
                io_timed: false,
                reading: None,
                io_expired: false,
                futex_deadline: None,
                woken_on: None,
                shut_out: 0,
                io_deadline: None,
                wait_began: 0,
                timer_due: None,
                waiting_child: false,
                waiting_signal: None,
                vfork_child: None,
                name: [0; 16],
                pdeath_signal: 0,
                _record: Charge::new(THREAD_RECORD_BYTES),
            }],
            current: 0,
            next_tid: pid + 1,
            leader_status: None,
            pid,
            rng: None,
            pi_waits: 0,
            elsewhere: Vec::new(),
            ended: Vec::new(),
            turn: 0,
        }
    }

    /// Chooses the next runnable thread from a seed instead of creation order: the same seed always
    /// replays the same interleaving, and a different seed explores a different one. Without a seed
    /// the scheduler stays exactly as it was.
    pub fn set_seed(&mut self, seed: u64) {
        self.rng = Some(seed);
    }

    /// The threads of a child made by `clone` without `CLONE_THREAD`: exactly one, the calling thread as
    /// the child's leader, with the caller's registers and `x0 = 0`. `stack` (0: unchanged), `tls` and
    /// `clear_child_tid` are the clone arguments that shape the child, `name` the caller's `comm`.
    pub fn forked(pid: u32, cpu: &Cpu, name: [u8; 16], stack: u64, tls: Option<u64>, clear_child_tid: u64) -> Self {
        let mut regs = Box::new(cpu.regs.clone());
        regs.write_x(0, 0);
        if stack != 0 {
            regs.sp = stack;
        }
        if let Some(tls) = tls {
            regs.tpidr_el0 = tls;
        }
        Threads {
            list: vec![Thread {
                tid: pid,
                regs: Some(regs),
                clear_child_tid,
                robust_list: 0,
                wait: None,
                io_blocked: false,
                io_timed: false,
                reading: None,
                io_expired: false,
                futex_deadline: None,
                woken_on: None,
                shut_out: 0,
                io_deadline: None,
                wait_began: 0,
                timer_due: None,
                waiting_child: false,
                waiting_signal: None,
                vfork_child: None,
                name,
                pdeath_signal: 0,
                _record: Charge::new(THREAD_RECORD_BYTES),
            }],
            current: 0,
            next_tid: pid + 1,
            leader_status: None,
            pid,
            rng: None,
            pi_waits: 0,
            elsewhere: Vec::new(),
            ended: Vec::new(),
            turn: 0,
        }
    }

    /// Thread ids and pids come from one space, as on Linux: processes that share memory put them side by side
    /// in lock words. The runner passes the first id no process has had, and reads it back.
    pub fn raise_next_tid(&mut self, floor: u32) {
        self.next_tid = self.next_tid.max(floor);
    }

    pub fn next_tid(&self) -> u32 {
        self.next_tid
    }

    /// Whether a wake may have waiters in other processes ([`Threads::take_remote_wakes`]).
    pub fn has_remote_wakes(&self) -> bool {
        !self.elsewhere.is_empty()
    }

    pub(super) fn take_remote_wakes(&mut self) -> Vec<RemoteWake> {
        std::mem::take(&mut self.elsewhere)
    }

    /// Carries out in this process what is left of `wake`, which another process made, after `woken` waiters.
    /// Returns how many it woke.
    pub(super) fn wake_remote(&mut self, wake: &RemoteWake, woken: u32) -> Result<u32, String> {
        let more = self.wake(&wake.key, wake.count - woken, wake.bitset, None);
        if wake.requeue
            && self
                .list
                .iter()
                .any(|t| t.wait.as_ref().is_some_and(|w| w.is_on(&wake.key)))
        {
            return Err("FUTEX_REQUEUE of another process's waiters".into());
        }
        Ok(more)
    }

    /// Wakes `key`'s waiters here, and notes that other processes may have more when the futex is shared and
    /// `count` is not used up. Returns how many it woke here.
    fn wake_key(&mut self, key: &Key, count: u32, bitset: u32, left: Option<u32>) -> u32 {
        let woken = self.wake(key, count, bitset, left);
        if matches!(key, Key::Shared { .. }) && woken < count {
            self.elsewhere.push(RemoteWake {
                key: key.clone(),
                count: count - woken,
                bitset,
                requeue: false,
            });
        }
        woken
    }

    /// Whether any thread could run now (for the runner's task switch).
    pub fn has_runnable(&self) -> bool {
        self.list.iter().any(Thread::runnable)
    }

    /// Saves the running thread's registers before the runner leaves this task.
    ///
    /// `cpu` holds the current thread's registers only while its saved slot is empty (a switch took
    /// them). When a thread exits leaving every other thread blocked, `exit_thread` reports `Deadlock` with
    /// the dead thread's registers still in `cpu` and `current` already pointing at a blocked thread whose
    /// registers were saved when it blocked; saving then would overwrite that thread's state (saved pc/sp)
    /// with the dead thread's, and it would resume inside the dead thread's exit path.
    pub fn save_running(&mut self, cpu: &Cpu) {
        let thread = &mut self.list[self.current];
        if thread.regs.is_none() {
            thread.regs = Some(Box::new(cpu.regs.clone()));
            thread.woken_on = None;
        }
    }

    /// When the soonest timed wait in this task ends, and whether a futex wait ends then. A timed wait whose end
    /// was not recorded counts as due.
    pub fn next_deadline(&self) -> Option<(u128, bool)> {
        let ends = self.list.iter().filter_map(|t| {
            if t.wait.as_ref().is_some_and(|w| w.timed) {
                Some((t.futex_deadline.unwrap_or(0), true))
            } else {
                (t.io_blocked && t.io_timed).then(|| (t.io_deadline.unwrap_or(0), false))
            }
        });
        ends.min_by_key(|&(at, futex)| (at, !futex))
    }

    /// Records when the futex wait that thread `tid` has just asked for ends, and when it began.
    pub fn set_futex_deadline(&mut self, tid: u32, deadline: Option<u128>, began: u64) {
        if let Some(t) = self.list.iter_mut().find(|t| t.tid == tid) {
            t.futex_deadline = deadline;
            t.wait_began = began;
        }
    }

    /// When the running thread's select or epoll wait ends.
    pub fn io_deadline(&self) -> Option<u128> {
        self.list[self.current].io_deadline
    }

    /// The running thread's select or epoll asks to wait until `deadline`; a call tried again keeps its first end.
    pub fn bound_io_deadline(&mut self, deadline: u128, began: u64) {
        let thread = &mut self.list[self.current];
        if thread.io_deadline.is_none() {
            thread.wait_began = began;
        }
        thread.io_deadline = Some(thread.io_deadline.map_or(deadline, |first| first.min(deadline)));
    }

    /// The running thread's call finished without waiting.
    pub fn clear_io_deadline(&mut self) {
        self.list[self.current].io_deadline = None;
    }

    /// The running thread's call would sleep the host until its timer fires at `due` (`None`: the call sleeps for no
    /// timer). True when another thread has work, or a timer read that is due sooner: it runs first, and this one
    /// tries its read again later.
    pub fn put_off_timer_read(&mut self, due: Option<u128>) -> bool {
        let current = self.current;
        let waits = due.is_some_and(|due| {
            self.list
                .iter()
                .enumerate()
                .any(|(i, t)| i != current && t.runnable() && t.timer_due.is_none_or(|other| other < due))
        });
        self.list[current].timer_due = due.filter(|_| waits);
        waits
    }

    /// No guest task can run: ends the timed waits of this task that end soonest, and the first thread so woken
    /// becomes current.
    pub fn expire_timed_waits(&mut self) -> bool {
        let Some((due, _)) = self.next_deadline() else {
            return false;
        };
        let mut expired = None;
        for (i, t) in self.list.iter_mut().enumerate() {
            if t.end_wait_due_by(due).is_some() {
                expired.get_or_insert(i);
            }
        }
        match expired {
            Some(i) => {
                self.current = i;
                true
            }
            None => false,
        }
    }

    /// Ends the timed waits whose time has come though other threads can still run: Linux does not hold a timeout
    /// back for them. `clock` gives the time to compare a wait with, from when it began. Returns the latest end among
    /// the waits ended.
    pub fn expire_due_waits(&mut self, clock: impl Fn(u64) -> u128) -> Option<u128> {
        let timed = |t: &&mut Thread| t.wait.as_ref().is_some_and(|w| w.timed) || t.io_blocked && t.io_timed;
        (self.list.iter_mut())
            .filter(timed)
            .filter_map(|t| t.end_wait_due_by(clock(t.wait_began)))
            .max()
    }

    /// Enters this task at its first runnable thread at or after `current` (wrapping), loading its
    /// registers. The runner enters a task this way rather than at `current` itself: `current` may
    /// name a thread that blocked (a futex wait that a later task switch left pending), which must
    /// not be resumed. False when no thread of the task can run.
    pub fn enter_first_runnable(&mut self, cpu: &mut Cpu) -> bool {
        matches!(self.resume(self.current, cpu), Step::Switched)
    }

    /// The current thread's name (`comm`), which a forked child inherits.
    pub fn current_name(&self) -> [u8; 16] {
        self.list[self.current].name
    }

    /// How many instructions the running thread may execute before the scheduler looks again. Asked before it runs
    /// them, so this is where a woken thread's word is first looked at.
    pub fn slice(&mut self, budget_left: u64, mmu: &Memory) -> usize {
        self.look_at_woken_word(mmu);
        let cap = if self.list.len() > 1 { QUANTUM } else { 200_000 };
        budget_left.min(cap as u64) as usize
    }

    pub fn current_tid(&self) -> u32 {
        self.list[self.current].tid
    }

    /// A word still as the waker left it was neither taken nor used before the woken thread got the CPU, so sleeping on
    /// it again is not being shut out: a parker or a condition variable does that.
    fn look_at_woken_word(&mut self, mmu: &Memory) {
        let me = &mut self.list[self.current];
        // taken: the word is compared once, before the thread has run and can have written it
        if let Some((addr, left)) = me.woken_on.as_mut().and_then(|w| w.left.take())
            && mmu.read_u32(addr).is_ok_and(|now| now == left)
        {
            me.woken_on = None;
        }
    }

    /// Whether only one guest thread exists.
    #[cfg(test)]
    pub fn is_single(&self) -> bool {
        self.list.len() == 1
    }

    /// `execve` in this process: the calling thread takes over the leader's identity (`gettid` is the
    /// pid again, as Linux's `de_thread` makes it) and every other thread is gone, however it was
    /// blocked (futex, I/O, a child wait or a vfork wait): Linux kills them all, and here their table
    /// entries, saved registers and waits are dropped with them. Their `clear_child_tid` words are not
    /// zeroed first: on Linux that write lands in the old address space `exec` is discarding, so it is
    /// unobservable in the new image. The caller has walked their robust lists (`release_robust_lists`),
    /// whose writes can be seen by another process. The state exec clears (a `clear_child_tid` address,
    /// a robust list, a futex or I/O wait, `comm`) starts over. Tids are never reused, so
    /// the next id handed out stays above every one given so far. The caller has already put the new
    /// image's entry in the registers.
    pub fn exec_reset(&mut self) {
        let old = self.list[self.current].tid;
        self.next_tid = self.next_tid.max(old.saturating_add(1));
        // the exec'ing thread's own, which Linux keeps
        let pdeath_signal = self.list[self.current].pdeath_signal;
        self.list = vec![Thread {
            tid: self.pid,
            regs: None,
            clear_child_tid: 0,
            robust_list: 0,
            wait: None,
            io_blocked: false,
            io_timed: false,
            reading: None,
            io_expired: false,
            futex_deadline: None,
            woken_on: None,
            shut_out: 0,
            io_deadline: None,
            wait_began: 0,
            timer_due: None,
            waiting_child: false,
            waiting_signal: None,
            vfork_child: None,
            name: [0; 16],
            pdeath_signal,
            _record: Charge::new(THREAD_RECORD_BYTES),
        }];
        self.current = 0;
        self.leader_status = None;
    }

    /// Whether `tid` names a live thread of this process (for `tkill`/`tgkill`).
    pub fn is_live(&self, tid: u64) -> bool {
        self.list.iter().any(|t| u64::from(t.tid) == tid)
    }

    /// The robust list head of thread `tid` (0: the running one), or `None` when this process has no such thread.
    /// A leader that exited while other threads run still answers, with no list.
    pub fn robust_list_of(&self, tid: u32) -> Option<u64> {
        if tid == 0 {
            return Some(self.list[self.current].robust_list);
        }
        match self.list.iter().find(|t| t.tid == tid) {
            Some(t) => Some(t.robust_list),
            None => (tid == self.pid).then_some(0),
        }
    }

    /// What the kernel does with every thread's robust list when the process exits, is killed or execs.
    pub fn release_robust_lists(&mut self, mmu: &mut Memory) {
        for i in 0..self.list.len() {
            self.release_robust_list(i, mmu);
        }
    }

    /// Walks the robust list of the thread at `index`, which is exiting, and drops the registration.
    fn release_robust_list(&mut self, index: usize, mmu: &mut Memory) {
        let head = std::mem::take(&mut self.list[index].robust_list);
        if head != 0 {
            // as on Linux, a fault or a misaligned futex word ends the walk and nobody is told
            let _ = self.walk_robust_list(head, self.list[index].tid, mmu);
        }
    }

    /// Linux's `exit_robust_list`: every listed futex that thread `tid` still owns is marked `FUTEX_OWNER_DIED`.
    /// Bit 0 of a list pointer says that the entry it leads to is a PI futex.
    fn walk_robust_list(&mut self, head: u64, tid: u32, mmu: &mut Memory) -> Option<()> {
        let split = |pointer: u64| (pointer & !1, pointer & 1 != 0);
        let (mut entry, mut pi) = split(mmu.read_u64(head).ok()?);
        let offset = mmu.read_u64(head.wrapping_add(8)).ok()?;
        let (pending, pending_pi) = split(mmu.read_u64(head.wrapping_add(16)).ok()?);
        for _ in 0..ROBUST_LIST_LIMIT {
            if entry == head {
                break;
            }
            // read before the word is marked: whoever takes the lock next may link the entry elsewhere
            let next = mmu.read_u64(entry).ok();
            if entry != pending {
                self.mark_owner_died(entry.wrapping_add(offset), tid, pi, false, mmu)?;
            }
            (entry, pi) = split(next?);
        }
        if pending != 0 {
            self.mark_owner_died(pending.wrapping_add(offset), tid, pending_pi, true, mmu)?;
        }
        Some(())
    }

    /// Linux's `handle_futex_death` for the futex word at `addr`. `pending` marks the lock or unlock that was
    /// under way (`list_op_pending`).
    fn mark_owner_died(&mut self, addr: u64, tid: u32, pi: bool, pending: bool, mmu: &mut Memory) -> Option<()> {
        if !addr.is_multiple_of(4) {
            return None;
        }
        let word = mmu.read_u32(addr).ok()?;
        let owner = word & FUTEX_TID_MASK;
        // an unlock or a woken waiter cut off before the wake reached the next one
        if pending && !pi && owner == 0 {
            // the kernel's own wakes are shared ones
            self.wake_key(&Key::of(addr, false, mmu), 1, u32::MAX, None);
        } else if owner == tid {
            mmu.write_u32(addr, (word & FUTEX_WAITERS) | FUTEX_OWNER_DIED).ok()?;
            if !pi && word & FUTEX_WAITERS != 0 {
                self.wake_key(&Key::of(addr, false, mmu), 1, u32::MAX, None);
            }
        }
        Some(())
    }

    /// Handles the thread syscalls; anything else is `Step::NotMine`.
    pub fn syscall(&mut self, nr: u64, a: [u64; 6], cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        match nr {
            SYS_CLONE if a[0] & CLONE_THREAD != 0 => self.clone_thread(a, cpu, mmu),
            SYS_FUTEX => self.futex(a, cpu, mmu),
            SYS_GETTID => Step::Return(i64::from(self.current_tid())),
            SYS_SET_TID_ADDRESS => {
                self.list[self.current].clear_child_tid = a[0];
                Step::Return(i64::from(self.current_tid()))
            }
            // the head is the thread's; `Process::dispatch` checks the length and answers the call
            SYS_SET_ROBUST_LIST => {
                if a[1] == ROBUST_LIST_HEAD_SIZE {
                    self.list[self.current].robust_list = a[0];
                }
                Step::NotMine
            }
            // a pid that names no thread of this process is the runner's: it sees the other processes
            SYS_GET_ROBUST_LIST => match self.robust_list_of(a[0] as u32) {
                Some(head) => Step::Return(put_robust_list(head, a[1], a[2], mmu)),
                None => Step::NotMine,
            },
            SYS_SCHED_YIELD if self.list.len() > 1 => {
                cpu.regs.write_x(0, 0);
                self.switch_from_current(cpu)
            }
            SYS_EXIT => self.exit_thread(a[0] as i32, cpu, mmu),
            // the subreaper options are the process's, not a thread's
            SYS_PRCTL if matches!(a[0], PR_SET_CHILD_SUBREAPER | PR_GET_CHILD_SUBREAPER) => Step::NotMine,
            SYS_PRCTL => self.prctl(a, mmu),
            _ => Step::NotMine,
        }
    }

    /// Whether the process has a thread besides the running one.
    pub fn has_others(&self) -> bool {
        self.list.len() > 1
    }

    /// Counts `n` instructions to the running thread's turn.
    pub fn count_turn(&mut self, n: usize) {
        self.turn = self.turn.saturating_add(n);
    }

    /// Takes the CPU from a thread whose turn is over. Each system call starts a new slice, so without this a thread
    /// that makes calls often would never reach the end of one, and would keep the CPU from the others.
    pub fn end_long_turn(&mut self, cpu: &mut Cpu) {
        if self.turn >= QUANTUM {
            self.turn = 0;
            // also when no other thread can run, and this one keeps the CPU
            self.list[self.current].woken_on = None;
            self.preempt(cpu);
        }
    }

    /// Preemption at the end of a slice: the next runnable thread, if there is another, takes over.
    pub fn preempt(&mut self, cpu: &mut Cpu) {
        if self.runnable_count() > 1 {
            let _ = self.switch_from_current(cpu);
        }
    }

    fn runnable_count(&self) -> usize {
        self.list.iter().filter(|t| t.runnable()).count()
    }

    /// The running thread found nothing to read on a blocking descriptor. The caller has already pointed `pc`
    /// back at the `svc`.
    pub fn block_on_io(&mut self, cpu: &mut Cpu, timed: bool) -> Step {
        self.list[self.current].io_blocked = true;
        self.list[self.current].io_timed = timed;
        self.switch_from_current(cpu)
    }

    /// Whether thread `tid` is waiting for a descriptor, a lock or a timeout.
    pub fn is_io_blocked(&self, tid: u32) -> bool {
        self.list.iter().any(|t| t.tid == tid && t.io_blocked)
    }

    /// The running thread found no exited child in `wait4` while its children still run. The caller has
    /// already pointed `pc` back at the `svc`; a child's exit wakes the thread and the call retries.
    pub fn block_on_wait(&mut self, cpu: &mut Cpu) -> Step {
        self.list[self.current].waiting_child = true;
        self.switch_from_current(cpu)
    }

    /// The running thread has to wait in `rt_sigtimedwait` or a signalfd read, named by `call` for the deadlock
    /// report. The caller has already pointed `pc` back at the `svc`.
    pub fn block_on_signal(&mut self, cpu: &mut Cpu, call: &'static str) -> Step {
        self.list[self.current].waiting_signal = Some(call);
        self.switch_from_current(cpu)
    }

    /// Lets every thread blocked for a signal whose call `ready` says can now return run it again. A `pselect6` or
    /// `epoll_pwait` that a signal ends is one too, blocked as for I/O.
    pub fn wake_signal_waiters(&mut self, ready: impl Fn(u32) -> bool) {
        for t in self.list.iter_mut() {
            if (t.waiting_signal.is_some() || t.io_blocked) && ready(t.tid) {
                t.waiting_signal = None;
                t.io_blocked = false;
            }
        }
    }

    /// No guest task can run: `tid`, blocked for a signal or in a wait that a signal ends, becomes current and runs
    /// its call again, which lets the time pass (`take_expired` tells it). False when `tid` is not so blocked.
    pub fn expire_signal_wait(&mut self, tid: u32) -> bool {
        let Some(i) = (self.list.iter()).position(|t| t.tid == tid && (t.waiting_signal.is_some() || t.io_blocked))
        else {
            return false;
        };
        self.list[i].waiting_signal = None;
        self.list[i].io_blocked = false;
        self.list[i].io_expired = true;
        self.current = i;
        true
    }

    /// A child of this process exited: every thread blocked in `wait4` may find it now.
    pub fn wake_child_waiters(&mut self) {
        for t in self.list.iter_mut() {
            t.waiting_child = false;
        }
    }

    /// The running thread cloned with `CLONE_VFORK`: it sleeps until `child` execs or exits, as Linux's
    /// `wait_for_vfork_done` does. Another thread of the process may still run.
    pub fn block_on_vfork(&mut self, child: u32, cpu: &mut Cpu) -> Step {
        self.list[self.current].vfork_child = Some(child);
        self.switch_from_current(cpu)
    }

    /// `child` exec'd or exited: a thread of this process waiting on it may run again.
    pub fn wake_vfork_waiters(&mut self, child: u32) {
        for t in self.list.iter_mut() {
            if t.vfork_child == Some(child) {
                t.vfork_child = None;
            }
        }
    }

    /// Whether the running thread's timed wait has just run out.
    pub fn take_expired(&mut self) -> bool {
        std::mem::take(&mut self.list[self.current].io_expired)
    }

    /// Whether the running thread's call left it blocked in a read, and if so what socket it fell asleep on. A call
    /// run again to find it still has nothing keeps the first answer.
    pub fn set_reading(&mut self, blocked: bool, socket: impl FnOnce() -> Option<u64>) {
        let thread = &mut self.list[self.current];
        thread.reading = blocked.then(|| thread.reading.unwrap_or_else(socket));
    }

    pub fn sleeps_reading(&self, ino: u64) -> bool {
        self.list.iter().any(|t| t.reading == Some(Some(ino)))
    }

    /// A syscall ran that may have changed a pipe or socket: every blocked reader gets to try again.
    pub fn io_changed(&mut self) {
        for t in self.list.iter_mut() {
            t.io_blocked = false;
        }
    }

    fn clone_thread(&mut self, a: [u64; 6], cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        let (flags, stack, ptid, tls, ctid) = (a[0], a[1], a[2], a[3], a[4]);
        // only the low byte (the exit signal) may differ from what pthread_create passes
        if flags & THREAD_SHARE != THREAD_SHARE || flags & !(THREAD_SHARE | THREAD_OPTIONAL | 0xFF) != 0 {
            return Step::Return(-EINVAL);
        }
        // a bounded number of live threads, as under a process or thread limit on Linux (EAGAIN), so a guest that
        // creates threads in a loop cannot exhaust host memory
        if self.list.len() >= MAX_LIVE_THREADS {
            return Step::Return(-EAGAIN);
        }
        // Tids are handed out once and never reused. Past `u32::MAX` there is no new id;
        // `next_tid += 1` would panic in an overflow-checked build after a guest had created
        // that many threads (live threads stay under the cap because exited ones are removed).
        let Some(next_tid) = self.next_tid.checked_add(1) else {
            return Step::Return(-EAGAIN);
        };
        let tid = self.next_tid;
        if flags & CLONE_PARENT_SETTID != 0 && mmu.write_u32(ptid, tid).is_err() {
            return Step::Return(-EFAULT);
        }
        if flags & CLONE_CHILD_SETTID != 0 && mmu.write_u32(ctid, tid).is_err() {
            return Step::Return(-EFAULT);
        }
        self.next_tid = next_tid;
        let mut regs = Box::new(cpu.regs.clone());
        regs.write_x(0, 0);
        if stack != 0 {
            regs.sp = stack;
        }
        if flags & CLONE_SETTLS != 0 {
            regs.tpidr_el0 = tls;
        }
        let name = self.list[self.current].name;
        self.list.push(Thread {
            tid,
            regs: Some(regs),
            clear_child_tid: if flags & CLONE_CHILD_CLEARTID != 0 { ctid } else { 0 },
            robust_list: 0,
            wait: None,
            io_blocked: false,
            io_timed: false,
            reading: None,
            io_expired: false,
            futex_deadline: None,
            woken_on: None,
            shut_out: 0,
            io_deadline: None,
            wait_began: 0,
            timer_due: None,
            waiting_child: false,
            waiting_signal: None,
            vfork_child: None,
            name,
            pdeath_signal: 0,
            _record: Charge::new(THREAD_RECORD_BYTES),
        });
        Step::Return(i64::from(tid))
    }

    /// The threads that ended since the last look, their process going on.
    pub fn take_ended(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.ended)
    }

    /// A thread that lives: the one that takes over the children of one that ended.
    pub fn first_tid(&self) -> u32 {
        self.list[0].tid
    }

    /// What the threads asked to be sent when the thread that made their process ends.
    pub fn pdeath_signals(&self) -> impl Iterator<Item = u32> + '_ {
        self.list.iter().map(|t| t.pdeath_signal).filter(|&sig| sig != 0)
    }

    /// `prctl` on the calling thread's name and parent-death signal; other options are not supported (EINVAL).
    fn prctl(&mut self, a: [u64; 6], mmu: &mut Memory) -> Step {
        let me = &mut self.list[self.current];
        let name = &mut me.name;
        match a[0] {
            PR_SET_PDEATHSIG => {
                if a[1] > 64 {
                    return Step::Return(-EINVAL);
                }
                me.pdeath_signal = a[1] as u32;
                Step::Return(0)
            }
            PR_GET_PDEATHSIG => match mmu.write_u32(a[1], me.pdeath_signal) {
                Ok(()) => Step::Return(0),
                Err(_) => Step::Return(-EFAULT),
            },
            PR_SET_NAME => {
                let mut new = [0u8; 16];
                for (i, b) in new.iter_mut().take(15).enumerate() {
                    match mmu.read_u8(a[1].wrapping_add(i as u64)) {
                        Ok(0) => break,
                        Ok(c) => *b = c,
                        Err(_) => return Step::Return(-EFAULT),
                    }
                }
                *name = new;
                Step::Return(0)
            }
            PR_GET_NAME => match mmu.write_bytes(a[1], name) {
                Ok(()) => Step::Return(0),
                Err(_) => Step::Return(-EFAULT),
            },
            _ => Step::Return(-EINVAL),
        }
    }

    fn futex(&mut self, a: [u64; 6], cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        let (addr, op, val, timeout, addr2, val3) = (a[0], a[1] & !FUTEX_OP_FLAGS, a[2] as u32, a[3], a[4], a[5]);
        let private = a[1] & FUTEX_PRIVATE_FLAG != 0;
        match op {
            FUTEX_LOCK_PI | FUTEX_LOCK_PI2 | FUTEX_TRYLOCK_PI | FUTEX_UNLOCK_PI => self.pi_futex(op, a, cpu, mmu),
            FUTEX_WAIT | FUTEX_WAIT_BITSET => {
                let bitset = if op == FUTEX_WAIT { u32::MAX } else { val3 as u32 };
                if bitset == 0 {
                    return Step::Return(-EINVAL);
                }
                if let Some(e) = key_error(addr, private, mmu) {
                    return Step::Return(e);
                }
                match mmu.read_u32(addr) {
                    Err(_) => Step::Return(-EFAULT),
                    Ok(v) if v != val => Step::Return(-EAGAIN),
                    Ok(_) => {
                        let key = Key::of(addr, private, mmu);
                        let me = &mut self.list[self.current];
                        let got_nowhere = me
                            .woken_on
                            .as_ref()
                            .is_some_and(|w| w.left.is_none() && w.key == key && w.slept_on == val)
                            && (1..RETRY_TURN).contains(&self.turn);
                        me.shut_out = if got_nowhere { me.shut_out + 1 } else { 0 };
                        me.wait = Some(Wait {
                            addr,
                            key,
                            val,
                            bitset,
                            timed: timeout != 0,
                            pi: None,
                        });
                        // the value a waker leaves behind; a timeout replaces it with -ETIMEDOUT
                        cpu.regs.write_x(0, 0);
                        self.switch_from_current(cpu)
                    }
                }
            }
            FUTEX_WAKE | FUTEX_WAKE_BITSET => {
                let bitset = if op == FUTEX_WAKE { u32::MAX } else { val3 as u32 };
                if bitset == 0 {
                    return Step::Return(-EINVAL);
                }
                if let Some(e) = key_error(addr, private, mmu) {
                    return Step::Return(e);
                }
                let key = Key::of(addr, private, mmu);
                if self.has_pi_waiter(&key) {
                    return Step::Return(-EINVAL);
                }
                // a thread that wakes others got somewhere itself
                let me = &mut self.list[self.current];
                me.woken_on = None;
                me.shut_out = 0;
                let shut_out = self.list.iter().position(|t| {
                    t.shut_out >= SHUT_OUT_WAKES
                        && t.wait.as_ref().is_some_and(|w| w.is_on(&key) && w.bitset & bitset != 0)
                });
                // for the woken thread to compare with what it finds there
                let left = mmu.read_u32(addr).ok();
                let woken = self.wake_key(&key, val, bitset, left);
                // Linux has other CPUs, where a woken thread can get in before the waker takes the lock again. One
                // that never has is given the CPU here; a seeded schedule picks for itself.
                match shut_out
                    .filter(|&i| self.rng.is_none() && !self.has_remote_wakes() && self.list[i].wait.is_none())
                {
                    Some(next) => {
                        // it has had its turn: it is shut out again only after as many wakes as before
                        self.list[next].shut_out = 0;
                        cpu.regs.write_x(0, u64::from(woken));
                        self.list[self.current].regs = Some(Box::new(cpu.regs.clone()));
                        self.resume(next, cpu)
                    }
                    None => Step::Return(i64::from(woken)),
                }
            }
            FUTEX_REQUEUE | FUTEX_CMP_REQUEUE => {
                if let Some(e) = key_error(addr, private, mmu).or_else(|| key_error(addr2, private, mmu)) {
                    return Step::Return(e);
                }
                if op == FUTEX_CMP_REQUEUE {
                    match mmu.read_u32(addr) {
                        Err(_) => return Step::Return(-EFAULT),
                        Ok(v) if v != val3 as u32 => return Step::Return(-EAGAIN),
                        Ok(_) => {}
                    }
                }
                let key = Key::of(addr, private, mmu);
                if self.has_pi_waiter(&key) {
                    return Step::Return(-EINVAL);
                }
                let to = Key::of(addr2, private, mmu);
                // the timeout argument carries the requeue limit
                let woken = self.wake(&key, val, u32::MAX, None);
                let mut moved = 0u32;
                for t in self.list.iter_mut() {
                    if moved == timeout as u32 {
                        break;
                    }
                    if let Some(w) = t.wait.as_mut().filter(|w| w.is_on(&key)) {
                        w.addr = addr2;
                        w.key = to.clone();
                        moved += 1;
                    }
                }
                if matches!(key, Key::Shared { .. }) {
                    self.elsewhere.push(RemoteWake {
                        key,
                        count: val - woken,
                        bitset: u32::MAX,
                        requeue: moved < timeout as u32,
                    });
                }
                Step::Return(i64::from(woken + if op == FUTEX_CMP_REQUEUE { moved } else { 0 }))
            }
            FUTEX_WAKE_OP => {
                if let Some(e) = key_error(addr, private, mmu).or_else(|| key_error(addr2, private, mmu)) {
                    return Step::Return(e);
                }
                let val3 = val3 as u32;
                let op_raw = (val3 >> 28) & 0xf;
                let cmp = (val3 >> 24) & 0xf;
                let oparg_raw = (((val3 << 8) as i32) >> 20) as u32;
                let oparg = if op_raw & 8 != 0 {
                    1u32.wrapping_shl(oparg_raw & 31)
                } else {
                    oparg_raw
                };
                let cmparg = ((val3 << 20) as i32) >> 20;
                let oldval = match mmu.read_u32(addr2) {
                    Ok(v) => v,
                    Err(_) => return Step::Return(-EFAULT),
                };
                let newval = match op_raw & 7 {
                    0 => oparg,
                    1 => oldval.wrapping_add(oparg),
                    2 => oldval | oparg,
                    3 => oldval & !oparg,
                    4 => oldval ^ oparg,
                    _ => return Step::Return(-ENOSYS),
                };
                if mmu.write_u32(addr2, newval).is_err() {
                    return Step::Return(-EFAULT);
                }
                let old_i = oldval as i32;
                // Linux 6.18.65 writes `newval` before validating `cmp`.
                let wake2 = match cmp {
                    0 => old_i == cmparg,
                    1 => old_i != cmparg,
                    2 => old_i < cmparg,
                    3 => old_i <= cmparg,
                    4 => old_i > cmparg,
                    5 => old_i >= cmparg,
                    _ => return Step::Return(-ENOSYS),
                };
                let (key, key2) = (Key::of(addr, private, mmu), Key::of(addr2, private, mmu));
                if self.has_pi_waiter(&key) || wake2 && self.has_pi_waiter(&key2) {
                    return Step::Return(-EINVAL);
                }
                let nr_wake = (val as i32).max(0) as u32;
                let nr_wake2 = (timeout as u32 as i32).max(0) as u32;
                let woken1 = self.wake_key(&key, nr_wake, u32::MAX, None);
                let woken2 = if wake2 {
                    self.wake_key(&key2, nr_wake2, u32::MAX, None)
                } else {
                    0
                };
                Step::Return(i64::from(woken1.saturating_add(woken2)))
            }
            _ => Step::Return(-ENOSYS),
        }
    }

    fn has_pi_waiter(&self, key: &Key) -> bool {
        (self.list.iter()).any(|t| t.wait.as_ref().is_some_and(|w| w.is_on(key) && w.pi.is_some()))
    }

    /// `FUTEX_LOCK_PI`, `LOCK_PI2`, `TRYLOCK_PI` and `UNLOCK_PI`, checked in Linux's order. There are no thread
    /// priorities here, so there is nothing to inherit: what is left of PI is the owner in the futex word, the
    /// hand-over to the longest waiter, and the error codes.
    fn pi_futex(&mut self, op: u64, a: [u64; 6], cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        let (addr, timeout) = (a[0], a[3]);
        let private = a[1] & FUTEX_PRIVATE_FLAG != 0;
        let locks_with_timeout = op == FUTEX_LOCK_PI || op == FUTEX_LOCK_PI2;
        if locks_with_timeout && timeout != 0 {
            let (Ok(sec), Ok(nsec)) = (mmu.read_u64(timeout), mmu.read_u64(timeout.wrapping_add(8))) else {
                return Step::Return(-EFAULT);
            };
            if (sec as i64) < 0 || nsec >= 1_000_000_000 {
                return Step::Return(-EINVAL);
            }
        }
        if op != FUTEX_LOCK_PI2 && a[1] & FUTEX_CLOCK_REALTIME != 0 {
            return Step::Return(-ENOSYS);
        }
        if op == FUTEX_UNLOCK_PI {
            return Step::Return(self.unlock_pi(addr, private, mmu));
        }
        let key = Key::of(addr, private, mmu);
        if !addr.is_multiple_of(4) {
            return Step::Return(-EINVAL);
        }
        let Ok(word) = mmu.read_u32(addr) else {
            return Step::Return(-EFAULT);
        };
        let me = self.current_tid();
        if word & FUTEX_TID_MASK == me {
            return Step::Return(-EDEADLK);
        }
        let waiter = (self.list.iter()).find_map(|t| t.wait.as_ref().filter(|w| w.is_on(&key)));
        let owner = match waiter.map(|w| w.pi) {
            // a `FUTEX_WAIT` waiter is on this word: it is not being used as a PI futex
            Some(None) => return Step::Return(-EINVAL),
            Some(Some(pi)) => {
                let tid = word & FUTEX_TID_MASK;
                // the word must still name the owner, unless the robust walk has emptied it
                if tid != pi.owner && (tid != 0 || word & FUTEX_OWNER_DIED == 0) {
                    return Step::Return(-EINVAL);
                }
                pi.owner
            }
            None if word & FUTEX_TID_MASK == 0 => {
                return match mmu.write_u32(addr, word & FUTEX_OWNER_DIED | me) {
                    Ok(()) => Step::Return(0),
                    Err(_) => Step::Return(-EFAULT),
                };
            }
            None => {
                // from here the owner has to unlock through the kernel
                if mmu.write_u32(addr, word | FUTEX_WAITERS).is_err() {
                    return Step::Return(-EFAULT);
                }
                let owner = word & FUTEX_TID_MASK;
                if !self.list.iter().any(|t| t.tid == owner) {
                    let try_only = op == FUTEX_TRYLOCK_PI;
                    return Step::PiOwnerElsewhere { tid: owner, try_only };
                }
                owner
            }
        };
        if op == FUTEX_TRYLOCK_PI {
            return Step::Return(-EAGAIN);
        }
        // the owner may itself wait for a lock, and so on: a chain that leads back here is a deadlock
        let mut next = owner;
        for _ in 0..self.list.len() {
            if next == me {
                return Step::Return(-EDEADLK);
            }
            let held_up = (self.list.iter().find(|t| t.tid == next)).and_then(|t| t.wait.as_ref()?.pi);
            let Some(pi) = held_up else { break };
            next = pi.owner;
        }
        self.pi_waits += 1;
        self.list[self.current].wait = Some(Wait {
            addr,
            key,
            val: 0,
            bitset: u32::MAX,
            timed: timeout != 0 && locks_with_timeout,
            pi: Some(PiWait {
                owner,
                order: self.pi_waits,
            }),
        });
        // what a hand-over leaves; a timeout replaces it with -ETIMEDOUT
        cpu.regs.write_x(0, 0);
        self.switch_from_current(cpu)
    }

    fn unlock_pi(&mut self, addr: u64, private: bool, mmu: &mut Memory) -> i64 {
        let Ok(word) = mmu.read_u32(addr) else {
            return -EFAULT;
        };
        let me = self.current_tid();
        if word & FUTEX_TID_MASK != me {
            return -EPERM;
        }
        if !addr.is_multiple_of(4) {
            return -EINVAL;
        }
        let key = Key::of(addr, private, mmu);
        let waiter = (self.list.iter()).find_map(|t| t.wait.as_ref().filter(|w| w.is_on(&key)));
        match waiter.map(|w| w.pi) {
            Some(Some(pi)) if pi.owner == me => {}
            Some(_) => return -EINVAL,
            None => return if mmu.write_u32(addr, 0).is_ok() { 0 } else { -EFAULT },
        }
        let Some((next, tid)) = self.longest_pi_waiter(&key) else {
            return 0;
        };
        if mmu.write_u32(addr, FUTEX_WAITERS | tid).is_err() {
            return -EFAULT;
        }
        self.hand_over(&key, next);
        0
    }

    /// The index and tid of the PI waiter on `addr` that asked first.
    fn longest_pi_waiter(&self, key: &Key) -> Option<(usize, u32)> {
        (self.list.iter().enumerate())
            .filter_map(|(i, t)| {
                let w = t.wait.as_ref().filter(|w| w.is_on(key))?;
                Some((w.pi?.order, i, t.tid))
            })
            .min()
            .map(|(_, i, tid)| (i, tid))
    }

    /// The waiter at `index` now owns the PI futex at `addr`: its lock call returns, and the rest wait for it.
    fn hand_over(&mut self, key: &Key, index: usize) {
        self.list[index].wait = None;
        let owner = self.list[index].tid;
        for t in self.list.iter_mut() {
            if let Some(w) = t.wait.as_mut().filter(|w| w.is_on(key))
                && let Some(pi) = w.pi.as_mut()
            {
                pi.owner = owner;
            }
        }
    }

    /// Linux's `exit_pi_state_list`: every PI futex that the exiting thread `tid` owns and another thread waits
    /// for goes to the longest waiter, with `FUTEX_OWNER_DIED` in the word.
    fn release_pi_futexes(&mut self, tid: u32, mmu: &mut Memory) {
        loop {
            let owned = (self.list.iter())
                .find_map(|t| t.wait.as_ref().filter(|w| w.pi.is_some_and(|pi| pi.owner == tid)))
                .map(|w| (w.addr, w.key.clone()));
            let Some((addr, key)) = owned else {
                return;
            };
            let Some((next, heir)) = self.longest_pi_waiter(&key) else {
                return;
            };
            let word = heir | FUTEX_WAITERS | FUTEX_OWNER_DIED;
            if mmu.write_u32(addr, word).is_err()
                && let Some(regs) = self.list[next].regs.as_mut()
            {
                regs.write_x(0, (-EFAULT) as u64);
            }
            self.hand_over(&key, next);
        }
    }

    /// Wakes up to `count` threads of this process waiting on `key` whose bitset overlaps `bitset`, in creation
    /// order. PI waiters are left alone: only a hand-over ends their wait. `left` is the word at a `FUTEX_WAKE`; no other
    /// kind of wake counts against the woken thread.
    fn wake(&mut self, key: &Key, count: u32, bitset: u32, left: Option<u32>) -> u32 {
        let mut woken = 0;
        for t in self.list.iter_mut() {
            if woken == count {
                break;
            }
            if let Some(w) = t
                .wait
                .as_ref()
                .filter(|w| w.is_on(key) && w.bitset & bitset != 0 && w.pi.is_none())
            {
                t.woken_on = left.map(|left| Woken {
                    key: key.clone(),
                    slept_on: w.val,
                    left: Some((w.addr, left)),
                });
                t.wait = None;
                woken += 1;
            }
        }
        woken
    }

    fn exit_thread(&mut self, status: i32, cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        // before the joiner is woken, as on Linux: it finds the locks already marked or handed over
        self.release_robust_list(self.current, mmu);
        self.release_pi_futexes(self.current_tid(), mmu);
        let me = &self.list[self.current];
        if me.tid == self.pid {
            self.leader_status = Some(status);
        }
        // CLONE_CHILD_CLEARTID: zero the word and wake one waiter, as the kernel does on thread exit
        let ctid = me.clear_child_tid;
        if ctid != 0 && mmu.write_u32(ctid, 0).is_ok() {
            self.wake_key(&Key::of(ctid, false, mmu), 1, u32::MAX, None);
        }
        if self.list.len() == 1 {
            return Step::ProcessExit(self.leader_status.unwrap_or(status));
        }
        let me = self.list.remove(self.current);
        self.ended.push(me.tid);
        if self.current == self.list.len() {
            self.current = 0;
        }
        // the next thread in order now sits at `current`; resume it (or report that nothing can run)
        self.resume(self.current, cpu)
    }

    /// Saves the running thread and switches to the next runnable one after it.
    fn switch_from_current(&mut self, cpu: &mut Cpu) -> Step {
        self.list[self.current].woken_on = None;
        self.list[self.current].regs = Some(Box::new(cpu.regs.clone()));
        let start = (self.current + 1) % self.list.len();
        self.resume(start, cpu)
    }

    /// Runs the first runnable thread at or after `start` (wrapping). When every thread in this task waits,
    /// none runs here: the runner may switch to another task (a forked child can still run and wake a waiter,
    /// so timed waits must not expire yet), and only when no task can run does it expire them
    /// (`expire_timed_waits`); if none is timed the process is deadlocked.
    fn resume(&mut self, start: usize, cpu: &mut Cpu) -> Step {
        let n = self.list.len();
        let pick = if self.rng.is_some() {
            self.seeded_pick(start)
        } else {
            (0..n).map(|k| (start + k) % n).find(|&i| self.list[i].runnable())
        };
        let pick = match pick {
            Some(i) => i,
            None => {
                let waits: Vec<String> = self
                    .list
                    .iter()
                    .map(|t| match &t.wait {
                        Some(w) => format!("tid {} in futex on {:#x}", t.tid, w.addr),
                        None if t.waiting_child => format!("tid {} waiting for a child", t.tid),
                        None => match (t.waiting_signal, t.vfork_child) {
                            (Some(call), _) => format!("tid {} waiting {call}", t.tid),
                            (None, Some(child)) => format!("tid {} waiting for vfork child {}", t.tid, child),
                            (None, None) => format!("tid {} waiting to read, write, select, accept or connect", t.tid),
                        },
                    })
                    .collect();
                return Step::Deadlock(format!(
                    "deadlock: every guest thread is blocked and none can wake another ({})",
                    waits.join(", ")
                ));
            }
        };
        self.current = pick;
        if let Some(regs) = self.list[pick].regs.take() {
            cpu.regs = *regs;
            self.turn = 0;
        }
        // a thread switch clears the local exclusive monitor, so an interrupted LDXR/STXR pair retries
        cpu.exclusive = None;
        Step::Switched
    }

    /// The seeded choice: one splitmix64 step of the seed stream picks among the runnable threads,
    /// taken in round-robin order from `start` so the candidate order is the same on every replay.
    fn seeded_pick(&mut self, start: usize) -> Option<usize> {
        let state = self.rng?;
        let n = self.list.len();
        let candidates: Vec<usize> = (0..n)
            .map(|k| (start + k) % n)
            .filter(|&i| self.list[i].runnable())
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.rng = Some(state);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Some(candidates[(z % candidates.len() as u64) as usize])
    }
}

/// `get_robust_list`'s answer: the head's size to `len_ptr`, then the head to `head_ptr`, in Linux's order.
pub fn put_robust_list(head: u64, head_ptr: u64, len_ptr: u64, mmu: &mut Memory) -> i64 {
    if mmu.write_u64(len_ptr, ROBUST_LIST_HEAD_SIZE).is_err() || mmu.write_u64(head_ptr, head).is_err() {
        -EFAULT
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mmu::Permission;

    /// A task with `n` runnable threads (the main one plus `n - 1` clones), on a seeded schedule when
    /// `seed` is given.
    fn runnable_task(n: usize, seed: Option<u64>) -> (Threads, Cpu) {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        for _ in 1..n {
            assert!(matches!(
                threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
                Step::Return(t) if t > 0
            ));
        }
        if let Some(seed) = seed {
            threads.set_seed(seed);
        }
        (threads, cpu)
    }

    /// The tid that runs after each of `steps` preemptions, every thread staying runnable: the
    /// interleaving a seed produces, as a trace to compare.
    fn interleaving(seed: Option<u64>, steps: usize) -> Vec<u32> {
        let (mut threads, mut cpu) = runnable_task(3, seed);
        (0..steps)
            .map(|_| {
                threads.preempt(&mut cpu);
                threads.current_tid()
            })
            .collect()
    }

    /// No seed: the schedule is exactly the creation-order round-robin it has always been.
    #[test]
    fn no_seed_keeps_the_creation_order_round_robin() {
        assert_eq!(interleaving(None, 6), [2, 3, 1, 2, 3, 1]);
    }

    /// The same seed replays the same interleaving: two runs of the same task give the same trace.
    #[test]
    fn the_same_seed_replays_the_same_interleaving() {
        assert_eq!(interleaving(Some(7), 24), interleaving(Some(7), 24));
    }

    /// A different seed explores a different interleaving of the same runnable threads.
    #[test]
    fn different_seeds_explore_different_interleavings() {
        assert_ne!(interleaving(Some(1), 24), interleaving(Some(2), 24));
    }

    /// `clone` stops at `MAX_LIVE_THREADS` live threads (the main thread included) with `EAGAIN`.
    #[test]
    fn clone_is_eagain_at_the_live_thread_limit() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        for _ in 1..MAX_LIVE_THREADS {
            assert!(matches!(threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu), Step::Return(t) if t > 0));
        }
        assert!(matches!(threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu), Step::Return(v) if v == -EAGAIN));
        assert_eq!(threads.list.len(), MAX_LIVE_THREADS);
    }

    /// Creating threads without ever passing the live cap still exhausts the tid space.
    /// The next id must be `EAGAIN`, not a host overflow panic.
    #[test]
    fn clone_is_eagain_when_tids_are_exhausted() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        threads.next_tid = u32::MAX - 1;
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(t) if t == i64::from(u32::MAX - 1)
        ));
        assert_eq!(threads.next_tid, u32::MAX);
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(v) if v == -EAGAIN
        ));
        assert_eq!(threads.list.len(), 2);
    }

    /// `execve` leaves one thread, the leader identity, and never lets a tid be reused.
    #[test]
    fn exec_reset_leaves_one_thread_with_the_leader_identity() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(2)
        ));
        assert!(!threads.is_single());
        let next = threads.next_tid;
        threads.exec_reset();
        assert!(threads.is_single());
        assert_eq!(threads.current_tid(), 1);
        assert_eq!(threads.next_tid, next, "a tid once handed out is never reused");
    }

    /// `execve` by a thread that is not the leader: the caller survives with the leader's identity
    /// (tid == pid), the old leader and its tid are gone, and a leader exit status recorded earlier
    /// does not carry into the new image.
    #[test]
    fn exec_reset_from_a_non_leader_takes_the_leader_identity() {
        let mut threads = Threads::new(7);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(8)
        ));
        threads.leader_status = Some(3);
        threads.current = 1;
        threads.exec_reset();
        assert!(threads.is_single());
        assert_eq!(threads.current_tid(), 7, "the caller is the leader in the new image");
        assert!(!threads.is_live(8), "the caller's old tid is gone");
        assert_eq!(threads.leader_status, None, "the old leader's exit status is discarded");
        assert_eq!(threads.next_tid, 9, "a tid once handed out is never reused");
    }

    /// Threads blocked in a syscall when another thread execs are terminated with the rest of the
    /// table: a futex waiter, an I/O-blocked reader and a child waiter all go, and the survivor is
    /// the one runnable thread of the new image.
    #[test]
    fn exec_reset_terminates_threads_blocked_in_syscalls() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        for tid in [2, 3, 4] {
            assert!(matches!(
                threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
                Step::Return(v) if v == i64::from(tid)
            ));
        }
        // tid 2 in a futex wait, tid 3 blocked reading, tid 4 waiting for a child; tid 1 (current) execs
        threads.list[1].wait = Some(Wait {
            addr: 0x10_000,
            key: Key::Local {
                addr: 0x10_000,
                private: false,
            },
            val: 0,
            bitset: u32::MAX,
            timed: true,
            pi: None,
        });
        threads.list[1].clear_child_tid = 0x10_004;
        threads.list[2].io_blocked = true;
        threads.list[3].waiting_child = true;
        assert!(!threads.is_single());
        threads.exec_reset();
        assert!(threads.is_single());
        assert_eq!(threads.current_tid(), 1);
        for tid in [2, 3, 4] {
            assert!(!threads.is_live(tid), "tid {tid} is terminated by the exec");
        }
        assert!(threads.has_runnable(), "the surviving thread can run the new image");
        assert!(
            threads.list[0].wait.is_none() && !threads.list[0].io_blocked && !threads.list[0].waiting_child,
            "no blocked state carries into the new image"
        );
        assert_eq!(threads.next_tid, 5, "a tid once handed out is never reused");
    }

    /// A thread that exits while the main thread is blocked (here on a vfork child) reports `Deadlock`
    /// with the dead thread's registers still in the cpu; the runner's `save_running` on the way to
    /// another task must not overwrite the blocked thread's saved registers with them. The blocked
    /// thread would otherwise resume inside the dead thread's exit path and end the process.
    #[test]
    fn exiting_thread_does_not_clobber_a_blocked_threads_saved_registers() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(2)
        ));
        // the main thread blocked on vfork child 2, its registers saved at the clone svc
        let mut main_regs = Box::new(cpu.regs.clone());
        main_regs.pc = 0xa000;
        main_regs.sp = 0xb000;
        threads.list[0].regs = Some(main_regs);
        threads.list[0].vfork_child = Some(2);
        // the second thread is running and exits: its registers are the ones in the cpu now
        threads.current = 1;
        cpu.regs.pc = 0xc000;
        cpu.regs.sp = 0xd000;
        assert!(matches!(
            threads.syscall(SYS_EXIT, [0; 6], &mut cpu, &mut mmu),
            Step::Deadlock(_)
        ));
        threads.save_running(&cpu);
        let saved = threads.list[0]
            .regs
            .as_ref()
            .expect("main thread keeps saved registers");
        assert_eq!(saved.pc, 0xa000, "the blocked thread resumes where it blocked");
        assert_eq!(saved.sp, 0xb000);
    }

    /// A timed futex wait does not expire merely because every thread of this task waits: a forked
    /// child task may still run and wake the waiter. It expires only when `expire_timed_waits` is
    /// asked to, which the runner does when no task can run.
    #[test]
    fn timed_futex_waits_expire_only_when_asked() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        assert!(matches!(
            threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
            Step::Return(2)
        ));
        // the second thread blocks in a timed futex wait on the zero word at 0x10000
        threads.current = 1;
        let futex = [0x1_0000, 0, 0, 0x1_1000, 0, 0];
        assert!(matches!(
            threads.syscall(SYS_FUTEX, futex, &mut cpu, &mut mmu),
            Step::Switched
        ));
        assert!(threads.list[1].wait.is_some(), "the timed wait is pending");
        // the main thread blocks on a vfork child: every thread of the task waits, but the wait
        // must not expire yet (the child task could still run)
        threads.current = 0;
        assert!(matches!(threads.block_on_vfork(2, &mut cpu), Step::Deadlock(_)));
        assert!(
            threads.list[1].wait.is_some(),
            "expiry is the runner's call, not resume's"
        );
        // no task can run: now the timed wait expires with -ETIMEDOUT and its thread is current
        assert!(threads.expire_timed_waits());
        assert_eq!(threads.current, 1);
        assert!(threads.list[1].wait.is_none());
        let regs = threads.list[1]
            .regs
            .as_ref()
            .expect("the expired thread keeps its registers");
        assert_eq!(regs.read_x(0), (-ETIMEDOUT) as u64);
    }

    fn futex_op(op: u32, cmp: u32, oparg: i32, cmparg: i32) -> u64 {
        u64::from(
            ((op & 0xf) << 28) | ((cmp & 0xf) << 24) | (((oparg as u32) & 0xfff) << 12) | ((cmparg as u32) & 0xfff),
        )
    }

    fn wait_on(threads: &mut Threads, cpu: &mut Cpu, mmu: &mut Memory, tid_idx: usize, addr: u64) {
        threads.current = tid_idx;
        let args = [addr, FUTEX_WAIT, mmu.read_u32(addr).unwrap() as u64, 0, 0, 0];
        assert!(matches!(threads.syscall(SYS_FUTEX, args, cpu, mmu), Step::Switched));
        assert!(threads.list[tid_idx].wait.as_ref().is_some_and(|w| w.addr == addr));
    }

    /// The rounds, of `rounds`, whose wake hands the CPU to the woken thread. Each round the thread sleeps while the
    /// futex word holds `sleeps_on(round)`, and the waker wakes it with `woken_at` in the word. `found` is in the word
    /// when the waker's turn ends and the woken thread gets the CPU. The thread then sets the word to what it sleeps on
    /// next, makes a system call, runs `turn` instructions and sleeps again.
    fn hand_overs(sleeps_on: fn(u32) -> u32, woken_at: u32, found: u32, turn: usize, rounds: u32) -> Vec<u32> {
        let (mut threads, mut cpu) = runnable_task(2, None);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        mmu.write_u32(0x10_000, sleeps_on(0)).unwrap();
        wait_on(&mut threads, &mut cpu, &mut mmu, 1, 0x10_000);
        let mut handed = Vec::new();
        for round in 1..=rounds {
            mmu.write_u32(0x10_000, woken_at).unwrap();
            let wake = [0x10_000, FUTEX_WAKE, 1, 0, 0, 0];
            match threads.syscall(SYS_FUTEX, wake, &mut cpu, &mut mmu) {
                Step::Switched => {
                    assert_eq!(threads.current_tid(), 2, "round {round}");
                    let waker_x0 = threads.list[0].regs.as_ref().map(|regs| regs.read_x(0));
                    assert_eq!(waker_x0, Some(1), "round {round}");
                    handed.push(round);
                }
                Step::Return(1) => {
                    mmu.write_u32(0x10_000, found).unwrap();
                    threads.preempt(&mut cpu);
                }
                other => panic!("round {round}: {other:?}"),
            }
            threads.slice(u64::MAX, &mmu);
            mmu.write_u32(0x10_000, sleeps_on(round)).unwrap();
            threads.slice(u64::MAX, &mmu);
            threads.count_turn(turn);
            wait_on(&mut threads, &mut cpu, &mut mmu, 1, 0x10_000);
        }
        handed
    }

    /// A lock's waiter: woken when the word says the lock is free, it gets the CPU when the lock is taken again, and
    /// sleeps on "taken with a waiter".
    #[test]
    fn a_thread_woken_to_no_effect_is_handed_the_cpu() {
        assert_eq!(hand_overs(|_| 2, 0, 1, 10, 65), [SHUT_OUT_WAKES + 1]);
    }

    /// musl's `__lock`: an unlock leaves the number of waiters in the word, and a holder that takes it again puts back
    /// the value that the waiter slept on.
    #[test]
    fn a_lock_whose_release_leaves_a_nonzero_value_is_a_lock_all_the_same() {
        assert_eq!(
            hand_overs(|_| 0x8000_0002, 1, 0x8000_0002, 10, 65),
            [SHUT_OUT_WAKES + 1]
        );
    }

    /// The thread that is handed the CPU finds the lock free, so that wake does not count.
    #[test]
    fn a_hand_over_starts_the_count_afresh() {
        assert_eq!(hand_overs(|_| 2, 0, 1, 10, 200), [65, 130, 195]);
    }

    /// A worker that is woken for each job and sleeps again is not shut out of anything.
    #[test]
    fn a_thread_that_does_work_after_each_wake_keeps_its_turn_in_line() {
        assert_eq!(hand_overs(|_| 2, 0, 1, RETRY_TURN, 200), [0u32; 0]);
    }

    /// parking_lot's parker, then the barrier of a musl `pthread_cond_t`: the waker stores 0, and only the sleeper
    /// sets the word again.
    #[test]
    fn a_word_that_only_the_sleeper_sets_again_is_not_a_lock() {
        assert_eq!(hand_overs(|_| 1, 0, 0, 10, 200), [0u32; 0]);
        assert_eq!(hand_overs(|_| 2, 0, 0, 10, 200), [0u32; 0]);
    }

    /// `std::thread::park`: the waker leaves "notified" in the word, and it stays until the sleeper reads it.
    #[test]
    fn a_thread_parker_is_not_a_lock() {
        assert_eq!(hand_overs(|_| u32::MAX, 1, 1, 10, 200), [0u32; 0]);
    }

    /// A condition variable that counts its signals, signalled again before the waiter runs: each wait is on a value
    /// of its own.
    #[test]
    fn a_thread_that_sleeps_on_a_new_value_each_time_is_not_shut_out() {
        assert_eq!(hand_overs(|round| round, 0, 1, 10, 200), [0u32; 0]);
    }

    /// The first shut-out waiter is not the one that this wake can reach.
    #[test]
    fn the_cpu_goes_to_a_shut_out_waiter_that_the_wake_bitset_reaches() {
        let (mut threads, mut cpu) = runnable_task(3, None);
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        for (index, bitset) in [(1, 0b10), (2, 0b01)] {
            threads.current = index;
            let sleep = [0x10_000, FUTEX_WAIT_BITSET, 0, 0, 0, bitset];
            assert_eq!(threads.syscall(SYS_FUTEX, sleep, &mut cpu, &mut mmu), Step::Switched);
            threads.list[index].shut_out = SHUT_OUT_WAKES;
        }
        threads.current = 0;
        let wake = [0x10_000, FUTEX_WAKE_BITSET, 1, 0, 0, 0b01];
        assert_eq!(threads.syscall(SYS_FUTEX, wake, &mut cpu, &mut mmu), Step::Switched);
        assert_eq!(threads.current_tid(), 3);
        assert_eq!(threads.list[0].regs.as_ref().map(|regs| regs.read_x(0)), Some(1));
        assert_eq!(threads.list[2].shut_out, 0);
    }

    #[test]
    fn a_seeded_schedule_hands_nothing_over() {
        let (mut threads, mut cpu) = runnable_task(2, Some(1));
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        wait_on(&mut threads, &mut cpu, &mut mmu, 1, 0x10_000);
        threads.list[1].shut_out = SHUT_OUT_WAKES;
        let wake = [0x10_000, FUTEX_WAKE, 1, 0, 0, 0];
        assert_eq!(threads.syscall(SYS_FUTEX, wake, &mut cpu, &mut mmu), Step::Return(1));
    }

    /// The native engine counts no instructions, so nothing there says how soon a thread slept again.
    #[test]
    fn a_thread_whose_instructions_are_not_counted_is_not_handed_the_cpu() {
        assert_eq!(hand_overs(|_| 2, 0, 1, 0, 200), [0u32; 0]);
    }

    /// A woken thread that has since had a whole turn, or left the CPU with its process, did not sleep soon after the
    /// wake, however few instructions the turn that it is in has run.
    #[test]
    fn only_a_sleep_soon_after_the_wake_counts_against_a_thread() {
        type Between = fn(&mut Threads, &mut Cpu);
        let cases: [(&str, Between, u32); 3] = [
            ("nothing", |_, _| {}, 1),
            (
                "a whole turn with no other thread to run",
                |threads, cpu| {
                    threads.count_turn(QUANTUM);
                    threads.end_long_turn(cpu);
                },
                0,
            ),
            (
                "another process had the CPU",
                |threads, cpu| {
                    threads.save_running(cpu);
                    assert!(threads.enter_first_runnable(cpu));
                },
                0,
            ),
        ];
        for (what, between, counted) in cases {
            let (mut threads, mut cpu) = runnable_task(2, None);
            let mut mmu = Memory::new();
            mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
            mmu.write_u32(0x10_000, 2).unwrap();
            wait_on(&mut threads, &mut cpu, &mut mmu, 1, 0x10_000);
            mmu.write_u32(0x10_000, 0).unwrap();
            let wake = [0x10_000, FUTEX_WAKE, 1, 0, 0, 0];
            assert_eq!(threads.syscall(SYS_FUTEX, wake, &mut cpu, &mut mmu), Step::Return(1));
            // the waker takes the lock again and sleeps elsewhere, so the woken thread runs alone
            mmu.write_u32(0x10_000, 1).unwrap();
            wait_on(&mut threads, &mut cpu, &mut mmu, 0, 0x10_004);
            threads.slice(u64::MAX, &mmu);
            between(&mut threads, &mut cpu);
            threads.count_turn(10);
            mmu.write_u32(0x10_000, 2).unwrap();
            let sleep = [0x10_000, FUTEX_WAIT, 2, 0, 0, 0];
            let step = threads.syscall(SYS_FUTEX, sleep, &mut cpu, &mut mmu);
            assert!(matches!(step, Step::Deadlock(_)), "{what}: {step:?}");
            assert_eq!(threads.list[1].shut_out, counted, "{what}");
        }
    }

    #[test]
    fn futex_wake_op_applies_all_ops_shift_and_sign_extension() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        let (a1, a2) = (0x10_000u64, 0x10_004u64);
        let cases = [
            // (initial, op, cmp, oparg, cmparg, expected)
            (10u32, 0, 0, 42, 10, 42u32),           // SET
            (10, 1, 0, -3, 10, 7),                  // ADD with negative 12-bit oparg
            (0b1010, 2, 0, 0b0101, 0b1010, 0b1111), // OR
            (0b1111, 3, 0, 0b0110, 0b1111, 0b1001), // ANDN
            (0b1100, 4, 0, 0b1010, 0b1100, 0b0110), // XOR
            (0b0001, 2 | 8, 0, 5, 1, 0b10_0001),    // OR | FUTEX_OP_OPARG_SHIFT (1 << 5)
            (0, 0 | 8, 0, -1, 0, 1u32 << 31),       // SET | SHIFT with sign-extended -1 (& 31 == 31)
        ];
        for (init, op, cmp, oparg, cmparg, want) in cases {
            mmu.write_u32(a2, init).unwrap();
            let args = [a1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(op, cmp, oparg, cmparg)];
            assert_eq!(threads.syscall(SYS_FUTEX, args, &mut cpu, &mut mmu), Step::Return(0));
            assert_eq!(mmu.read_u32(a2).unwrap(), want, "op={op} init={init:#x} oparg={oparg}");
        }
        // FUTEX_PRIVATE_FLAG (128) is accepted identically
        mmu.write_u32(a2, 5).unwrap();
        let args = [a1, FUTEX_WAKE_OP | 128, 1, 1, a2, futex_op(1, 0, 4, 5)];
        assert_eq!(threads.syscall(SYS_FUTEX, args, &mut cpu, &mut mmu), Step::Return(0));
        assert_eq!(mmu.read_u32(a2).unwrap(), 9);
    }

    #[test]
    fn futex_wake_op_checks_signed_comparisons_and_wake_caps() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        let (a1, a2) = (0x10_000u64, 0x10_004u64);
        let clone = [THREAD_SHARE, 0, 0, 0, 0, 0];
        for expected_tid in 2..=5 {
            threads.current = 0;
            assert_eq!(
                threads.syscall(SYS_CLONE, clone, &mut cpu, &mut mmu),
                Step::Return(expected_tid)
            );
        }
        // Signed comparison truth table against oldval = -5 (0xffff_fffb) and cmparg = 0
        let cmps = [
            (0, 0, true),   // EQ: -5 == -5
            (0, 1, false),  // EQ: -5 != 0
            (1, 1, true),   // NE: -5 != 0
            (1, 0, false),  // NE: -5 == -5
            (2, 1, true),   // LT: -5 < 0 (signed)
            (2, 0, false),  // LT: -5 < -5
            (3, 0, true),   // LE: -5 <= -5
            (3, -1, false), // LE: -5 <= -6
            (4, -1, true),  // GT: -5 > -6
            (4, 1, false),  // GT: -5 > 0 (signed)
            (5, 0, true),   // GE: -5 >= -5
            (5, 1, false),  // GE: -5 >= 0 (signed)
        ];
        for (cmp, cmparg_sel, should_wake2) in cmps {
            let cmparg = match cmparg_sel {
                -1 => -6,
                0 => -5,
                _ => 0,
            };
            mmu.write_u32(a1, 0).unwrap();
            mmu.write_u32(a2, (-5i32) as u32).unwrap();
            wait_on(&mut threads, &mut cpu, &mut mmu, 1, a1);
            wait_on(&mut threads, &mut cpu, &mut mmu, 2, a2);
            threads.current = 0;
            let args = [a1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(0, cmp, 7, cmparg)];
            let want_ret = if should_wake2 { 2 } else { 1 };
            assert_eq!(
                threads.syscall(SYS_FUTEX, args, &mut cpu, &mut mmu),
                Step::Return(want_ret),
                "cmp={cmp} cmparg={cmparg}"
            );
            assert!(threads.list[1].wait.is_none());
            assert_eq!(threads.list[2].wait.is_none(), should_wake2);
            assert_eq!(mmu.read_u32(a2).unwrap(), 7);
            // Reset waiter 2 if still asleep
            threads.list[2].wait = None;
        }
        // Two waiters on a1 and two on a2; cap nr_wake=1, nr_wake2=1 => wakes 2 total
        mmu.write_u32(a1, 0).unwrap();
        mmu.write_u32(a2, 3).unwrap();
        wait_on(&mut threads, &mut cpu, &mut mmu, 1, a1);
        wait_on(&mut threads, &mut cpu, &mut mmu, 2, a1);
        wait_on(&mut threads, &mut cpu, &mut mmu, 3, a2);
        wait_on(&mut threads, &mut cpu, &mut mmu, 4, a2);
        threads.current = 0;
        // Negative counts clamp to 0 while still applying the op
        let neg_args = [
            a1,
            FUTEX_WAKE_OP,
            u32::MAX as u64,
            u32::MAX as u64,
            a2,
            futex_op(1, 0, 2, 3),
        ];
        assert_eq!(
            threads.syscall(SYS_FUTEX, neg_args, &mut cpu, &mut mmu),
            Step::Return(0)
        );
        assert_eq!(mmu.read_u32(a2).unwrap(), 5);
        assert!((1..=4).all(|i| threads.list[i].wait.is_some()));
        // Now wake 1 from a1 and 1 from a2
        let cap_args = [a1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(0, 0, 9, 5)];
        assert_eq!(
            threads.syscall(SYS_FUTEX, cap_args, &mut cpu, &mut mmu),
            Step::Return(2)
        );
        assert!(threads.list[1].wait.is_none());
        assert!(threads.list[2].wait.is_some());
        assert!(threads.list[3].wait.is_none());
        assert!(threads.list[4].wait.is_some());
    }

    #[test]
    fn futex_wake_op_matches_linux_error_order() {
        let mut threads = Threads::new(1);
        let mut cpu = Cpu::new();
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        mmu.map_range(0x11_000, 0x1000, Permission::READ_ONLY);
        let (a1, a2, ro) = (0x10_000u64, 0x10_004u64, 0x11_000u64);
        // Unaligned a1 or a2 => EINVAL even with bad op
        assert_eq!(
            threads.syscall(
                SYS_FUTEX,
                [a1 + 1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(0, 0, 1, 0)],
                &mut cpu,
                &mut mmu
            ),
            Step::Return(-EINVAL)
        );
        assert_eq!(
            threads.syscall(
                SYS_FUTEX,
                [a1, FUTEX_WAKE_OP, 1, 1, a2 + 1, futex_op(5, 0, 1, 0)],
                &mut cpu,
                &mut mmu
            ),
            Step::Return(-EINVAL)
        );
        // Unmapped a2 => EFAULT even with bad op (Linux 6.18.65 order)
        assert_eq!(
            threads.syscall(
                SYS_FUTEX,
                [a1, FUTEX_WAKE_OP, 1, 1, 0x20_000, futex_op(5, 0, 1, 0)],
                &mut cpu,
                &mut mmu
            ),
            Step::Return(-EFAULT)
        );
        // Read-only a2 => EFAULT
        assert_eq!(
            threads.syscall(
                SYS_FUTEX,
                [a1, FUTEX_WAKE_OP, 1, 1, ro, futex_op(0, 0, 1, 0)],
                &mut cpu,
                &mut mmu
            ),
            Step::Return(-EFAULT)
        );
        // Invalid op (5..=7) => ENOSYS without modifying a2
        mmu.write_u32(a2, 20).unwrap();
        for bad_op in 5..=7 {
            assert_eq!(
                threads.syscall(
                    SYS_FUTEX,
                    [a1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(bad_op, 0, 99, 20)],
                    &mut cpu,
                    &mut mmu
                ),
                Step::Return(-ENOSYS)
            );
            assert_eq!(mmu.read_u32(a2).unwrap(), 20);
        }
        // Invalid cmp (6..=15) => ENOSYS after writing newval (matches Linux 6.18.65)
        for bad_cmp in 6..=15 {
            mmu.write_u32(a2, 20).unwrap();
            assert_eq!(
                threads.syscall(
                    SYS_FUTEX,
                    [a1, FUTEX_WAKE_OP, 1, 1, a2, futex_op(0, bad_cmp, 99, 0)],
                    &mut cpu,
                    &mut mmu
                ),
                Step::Return(-ENOSYS)
            );
            assert_eq!(mmu.read_u32(a2).unwrap(), 99);
        }
    }
}
