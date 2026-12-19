//! Guest threads for the Linux runner. One host thread runs every guest thread in turn: a thread runs until it
//! blocks in `futex` or on an empty pipe or socket, yields, exits, or uses up a fixed slice of instructions, then the next runnable thread in
//! creation order runs. The schedule depends only on retired instructions, so it is the same on every run (and
//! the engines agree on the output of any program without data races).
//!
//! A thread is its `CpuRegisters` (which include `TPIDR_EL0`); memory, files and signal handlers are the
//! process's. Futex waiters are matched on the address alone: private and shared futexes share one key space,
//! which is the same thing in a single process (Linux keeps them apart, so a program that waits with
//! `FUTEX_PRIVATE_FLAG` for the shared `CLONE_CHILD_CLEARTID` wake hangs there; here it is woken).

use super::syscalls::{PR_GET_CHILD_SUBREAPER, PR_SET_CHILD_SUBREAPER};
use crate::cpu::interpreter::Cpu;
use crate::cpu::registers::CpuRegisters;
use crate::mmu::memory::Memory;

pub const SYS_FUTEX: u64 = 98;
pub const SYS_EXIT: u64 = 93;
pub const SYS_SET_TID_ADDRESS: u64 = 96;
pub const SYS_SCHED_YIELD: u64 = 124;
pub const SYS_TKILL: u64 = 130;
pub const SYS_TGKILL: u64 = 131;
pub const SYS_GETTID: u64 = 178;
pub const SYS_CLONE: u64 = 220;
pub const SYS_PRCTL: u64 = 167;
const SYS_NANOSLEEP: u64 = 101;
const SYS_CLOCK_NANOSLEEP: u64 = 115;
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
const FUTEX_WAIT_BITSET: u64 = 9;
const FUTEX_WAKE_BITSET: u64 = 10;
/// `FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME`: neither changes anything here
const FUTEX_OP_FLAGS: u64 = 128 | 256;

const EAGAIN: i64 = 11;
/// Most guest threads alive at once (the main thread included); `clone` beyond it is `EAGAIN`.
pub const MAX_LIVE_THREADS: usize = 4096;
const EFAULT: i64 = 14;
const EINVAL: i64 = 22;
const ENOSYS: i64 = 38;
const ETIMEDOUT: i64 = 110;

/// Instructions a thread runs before the next runnable one gets the CPU.
pub const QUANTUM: usize = 20_000;

struct Wait {
    addr: u64,
    bitset: u32,
    timed: bool,
}

struct Thread {
    tid: u32,
    /// The thread's registers while it is not running (the running thread's live in `Cpu::regs`).
    regs: Option<Box<CpuRegisters>>,
    clear_child_tid: u64,
    wait: Option<Wait>,
    /// Blocked reading an empty pipe or socket; it retries once another syscall may have changed one.
    io_blocked: bool,
    /// The blocked call has a timeout, which expires once no thread can run.
    io_timed: bool,
    /// That happened: the retried call must stop waiting.
    io_expired: bool,
    /// Blocked in `wait4` for a child of its process: another task's exit wakes it.
    waiting_child: bool,
    /// Blocked in a `CLONE_VFORK` clone until this child execs or exits (Linux's `wait_for_vfork_done`).
    vfork_child: Option<u32>,
    /// `prctl(PR_SET_NAME)`: at most 15 bytes, NUL-padded as the kernel keeps `comm`
    name: [u8; 16],
}

impl Thread {
    fn runnable(&self) -> bool {
        self.wait.is_none() && !self.io_blocked && !self.waiting_child && self.vfork_child.is_none()
    }
}

/// What a thread syscall did.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Not a thread syscall: hand it to `Process::dispatch`.
    NotMine,
    /// Return this value to the calling thread, which keeps running.
    Return(i64),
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
                wait: None,
                io_blocked: false,
                io_timed: false,
                io_expired: false,
                waiting_child: false,
                vfork_child: None,
                name: [0; 16],
            }],
            current: 0,
            next_tid: pid + 1,
            leader_status: None,
            pid,
            rng: None,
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
                wait: None,
                io_blocked: false,
                io_timed: false,
                io_expired: false,
                waiting_child: false,
                vfork_child: None,
                name,
            }],
            current: 0,
            next_tid: pid + 1,
            leader_status: None,
            pid,
            rng: None,
        }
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
        if self.list[self.current].regs.is_none() {
            self.list[self.current].regs = Some(Box::new(cpu.regs.clone()));
        }
    }

    /// Expires every timed wait in this task, as `resume` once did inline: timed futex waits return
    /// `-ETIMEDOUT` and a timed I/O wait stops waiting (`io_expired`, so its retried call times out).
    /// The first expired thread becomes current. The runner calls this only when no guest task can run,
    /// so a timed wait no longer expires while a forked child task could still run and wake the waiter.
    pub fn expire_timed_waits(&mut self) -> bool {
        let mut expired = None;
        for (i, t) in self.list.iter_mut().enumerate() {
            if t.wait.as_ref().is_some_and(|w| w.timed) {
                t.wait = None;
                if let Some(r) = t.regs.as_mut() {
                    r.write_x(0, (-ETIMEDOUT) as u64);
                }
                expired.get_or_insert(i);
            } else if t.io_blocked && t.io_timed {
                t.io_blocked = false;
                t.io_expired = true;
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

    /// How many instructions the running thread may execute before the scheduler looks again.
    pub fn slice(&self, budget_left: u64) -> usize {
        let cap = if self.list.len() > 1 { QUANTUM } else { 200_000 };
        budget_left.min(cap as u64) as usize
    }

    pub fn current_tid(&self) -> u32 {
        self.list[self.current].tid
    }

    /// Whether only one guest thread exists.
    pub fn is_single(&self) -> bool {
        self.list.len() == 1
    }

    /// `execve` in this process: the calling thread takes over the leader's identity (`gettid` is the
    /// pid again, as Linux's `de_thread` makes it) and every other thread is gone, however it was
    /// blocked (futex, I/O, a child wait or a vfork wait): Linux kills them all, and here their table
    /// entries, saved registers and waits are dropped with them. Their `clear_child_tid` words are not
    /// zeroed first: on Linux that write lands in the old address space `exec` is discarding, so it is
    /// unobservable in the new image, and robust-futex lists are not walked for a killed thread either
    /// (they are not walked on thread exit either; see `set_robust_list`). The state exec clears (a
    /// `clear_child_tid` address, a futex or I/O wait, `comm`) starts over. Tids are never reused, so
    /// the next id handed out stays above every one given so far. The caller has already put the new
    /// image's entry in the registers.
    pub fn exec_reset(&mut self) {
        let old = self.list[self.current].tid;
        self.next_tid = self.next_tid.max(old.saturating_add(1));
        self.list = vec![Thread {
            tid: self.pid,
            regs: None,
            clear_child_tid: 0,
            wait: None,
            io_blocked: false,
            io_timed: false,
            io_expired: false,
            waiting_child: false,
            vfork_child: None,
            name: [0; 16],
        }];
        self.current = 0;
        self.leader_status = None;
    }

    /// Whether `tid` names a live thread of this process (for `tkill`/`tgkill`).
    pub fn is_live(&self, tid: u64) -> bool {
        self.list.iter().any(|t| u64::from(t.tid) == tid)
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
            SYS_SCHED_YIELD if self.list.len() > 1 => {
                cpu.regs.write_x(0, 0);
                self.switch_from_current(cpu)
            }
            // while another thread can run, a sleep lets it: the sleeper continues after a turn
            SYS_NANOSLEEP | SYS_CLOCK_NANOSLEEP if self.runnable_count() > 1 => {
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

    /// The running thread found no exited child in `wait4` while its children still run. The caller has
    /// already pointed `pc` back at the `svc`; a child's exit wakes the thread and the call retries.
    pub fn block_on_wait(&mut self, cpu: &mut Cpu) -> Step {
        self.list[self.current].waiting_child = true;
        self.switch_from_current(cpu)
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
            wait: None,
            io_blocked: false,
            io_timed: false,
            io_expired: false,
            waiting_child: false,
            vfork_child: None,
            name,
        });
        Step::Return(i64::from(tid))
    }

    /// `prctl(PR_SET_NAME / PR_GET_NAME)` on the calling thread's name; other options are not supported (EINVAL).
    fn prctl(&mut self, a: [u64; 6], mmu: &mut Memory) -> Step {
        let name = &mut self.list[self.current].name;
        match a[0] {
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
        match op {
            FUTEX_WAIT | FUTEX_WAIT_BITSET => {
                let bitset = if op == FUTEX_WAIT { u32::MAX } else { val3 as u32 };
                if bitset == 0 {
                    return Step::Return(-EINVAL);
                }
                match mmu.read_u32(addr) {
                    Err(_) => Step::Return(-EFAULT),
                    Ok(v) if v != val => Step::Return(-EAGAIN),
                    Ok(_) => {
                        self.list[self.current].wait = Some(Wait {
                            addr,
                            bitset,
                            timed: timeout != 0,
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
                Step::Return(self.wake(addr, val, bitset) as i64)
            }
            FUTEX_REQUEUE | FUTEX_CMP_REQUEUE => {
                if op == FUTEX_CMP_REQUEUE {
                    match mmu.read_u32(addr) {
                        Err(_) => return Step::Return(-EFAULT),
                        Ok(v) if v != val3 as u32 => return Step::Return(-EAGAIN),
                        Ok(_) => {}
                    }
                }
                // the timeout argument carries the requeue limit
                let woken = self.wake(addr, val, u32::MAX);
                let mut moved = 0u32;
                for t in self.list.iter_mut() {
                    if moved == timeout as u32 {
                        break;
                    }
                    if let Some(w) = t.wait.as_mut().filter(|w| w.addr == addr) {
                        w.addr = addr2;
                        moved += 1;
                    }
                }
                Step::Return(i64::from(woken + if op == FUTEX_CMP_REQUEUE { moved } else { 0 }))
            }
            _ => Step::Return(-ENOSYS),
        }
    }

    /// Wakes up to `count` threads waiting on `addr` whose bitset overlaps `bitset`, in creation order.
    fn wake(&mut self, addr: u64, count: u32, bitset: u32) -> u32 {
        let mut woken = 0;
        for t in self.list.iter_mut() {
            if woken == count {
                break;
            }
            if t.wait
                .as_ref()
                .is_some_and(|w| w.addr == addr && w.bitset & bitset != 0)
            {
                t.wait = None;
                woken += 1;
            }
        }
        woken
    }

    fn exit_thread(&mut self, status: i32, cpu: &mut Cpu, mmu: &mut Memory) -> Step {
        let me = &self.list[self.current];
        if me.tid == self.pid {
            self.leader_status = Some(status);
        }
        // CLONE_CHILD_CLEARTID: zero the word and wake one waiter, as the kernel does on thread exit
        let ctid = me.clear_child_tid;
        if ctid != 0 && mmu.write_u32(ctid, 0).is_ok() {
            self.wake(ctid, 1, u32::MAX);
        }
        if self.list.len() == 1 {
            return Step::ProcessExit(self.leader_status.unwrap_or(status));
        }
        self.list.remove(self.current);
        if self.current == self.list.len() {
            self.current = 0;
        }
        // the next thread in order now sits at `current`; resume it (or report that nothing can run)
        self.resume(self.current, cpu)
    }

    /// Saves the running thread and switches to the next runnable one after it.
    fn switch_from_current(&mut self, cpu: &mut Cpu) -> Step {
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
                        None => match t.vfork_child {
                            Some(child) => format!("tid {} waiting for vfork child {}", t.tid, child),
                            None => format!("tid {} waiting to read or select", t.tid),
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
            bitset: u32::MAX,
            timed: true,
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
}
