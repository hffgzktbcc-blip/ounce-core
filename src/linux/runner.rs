//! Run loop: ELF load, engine selection, SVC dispatch and failure diagnosis.

use super::elf::{self, ElfError};
use super::layout::Layout;
use super::signals::{
    CLD_CONTINUED, CLD_EXITED, CLD_KILLED, CLD_STOPPED, JobEvent, SIGCHLD, SyncFault, io_info, kill_info,
};
use super::syscalls::{
    E2BIG, EAGAIN, EFAULT, EINVAL, ENOENT, ENOEXEC, ESRCH, ExecSpec, F_SETOWN, F_SETOWN_EX, ForkSpec, LOCK_NB,
    MSG_DONTWAIT, Outcome, Output, Owner, PIDFD_NONBLOCK, Process, RWF_NOWAIT, SYS_CLOCK_NANOSLEEP, SYS_EPOLL_PWAIT,
    SYS_FCNTL, SYS_FLOCK, SYS_NANOSLEEP, SYS_PPOLL, SYS_PREADV2, SYS_PSELECT6, SYS_PWRITEV2, SYS_READ, SYS_READV,
    SYS_RT_SIGSUSPEND, SYS_RT_SIGTIMEDWAIT, SYS_SCHED_YIELD, SYS_WAIT4, SYS_WAITID, SYS_WRITE, SYS_WRITEV, WNOHANG,
};
use super::threads::{SYS_FUTEX, SYS_GET_ROBUST_LIST, Step, Threads, futex_timeout, put_robust_list};
use crate::cpu::code_spaces::CodeSpaces;
use crate::cpu::registers::{VL_BYTES_128, VL_BYTES_256};
use crate::cpu::tier2_jit::BlockExit;
use crate::cpu::{Cpu, CpuEngine, CpuError, CpuRegisters, CpuTier, StepResult};
use crate::gdb::{Debugger, Target};
use crate::mmu::{Memory, MmuHandle};
use crate::run_report::{self, RunReport};

/// Exit status when the guest hit a syscall the layer does not implement.
pub const EXIT_UNIMPLEMENTED_SYSCALL: i32 = 70;
/// Exit status when the guest hit an instruction or memory fault.
pub const EXIT_FAULT: i32 = 71;
/// Exit status when the ELF cannot be loaded or is unsupported.
pub const EXIT_LOAD_ERROR: i32 = 72;
/// Exit status when the instruction budget ran out.
pub const EXIT_BUDGET: i32 = 73;

/// The most guest memory all of a run's processes may hold together. Each process has its own caps (`mmap`,
/// `brk`, the image), but forked processes copy pages as they write them, so the run needs one of its own.
const MAX_GUEST_BYTES: u64 = 4 << 30;

#[cfg(test)]
thread_local! {
    /// Lets a test reach the limit without using 4 GiB.
    static TEST_MAX_GUEST_BYTES: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn max_guest_bytes() -> u64 {
    #[cfg(test)]
    if let Some(limit) = TEST_MAX_GUEST_BYTES.get() {
        return limit;
    }
    MAX_GUEST_BYTES
}

/// Default guest instruction budget, shared by `run-elf`, `diverge`, `cargo-test` and `ui`.
pub const DEFAULT_INSTRUCTION_BUDGET: u64 = 2_000_000_000;

/// The `PATH` of a guest run with `--root` and no environment passed in, which gets a `HOME` with it. Neither holds a
/// host value, so `--deterministic` builds the same stack for the same tree on every host.
const ROOT_PATH: &str = "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

#[derive(Debug, Clone)]
pub struct Options {
    pub tier: CpuTier,
    /// Entries before Tier-4 translates a block; `None` keeps the engine's own default.
    #[cfg_attr(not(feature = "native-jit"), allow(dead_code))]
    pub tier4_threshold: Option<u32>,
    pub max_instructions: u64,
    pub trace_syscalls: bool,
    pub deterministic: bool,
    /// `--root=DIR`: a host directory the guest sees read-only as its file system outside the scratch area
    pub root: Option<std::path::PathBuf>,
    /// `--inherit-env`: the guest's environment strings (`NAME=value`). When empty, a run with `root` gets a `PATH`
    /// and a `HOME`, and a run without one gets no variables
    pub envp: Vec<String>,
    /// `--host-cwd`: the guest's starting working directory (a guest path); `/` when `None`
    pub cwd: Option<String>,
    /// `--strict-syscalls`: stop on an unknown syscall number (status 70) instead of returning `-ENOSYS`
    pub strict_syscalls: bool,
    /// `--seed=N`: interleave the guest threads from this seed instead of creation order; the same
    /// seed replays the same schedule, and `None` keeps the schedule unchanged.
    pub seed: Option<u64>,
    /// `--gdb=PORT`: wait for a GDB remote debugger on `127.0.0.1:PORT` and run under it (interpreter only)
    pub gdb: Option<u16>,
    /// `--sve-vl=BITS`: the SVE vector length in bytes, 16 or 32. 32 runs on the interpreter only.
    pub vl_bytes: u16,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tier: CpuTier::Tier3,
            tier4_threshold: None,
            max_instructions: DEFAULT_INSTRUCTION_BUDGET,
            trace_syscalls: false,
            deterministic: false,
            root: None,
            envp: Vec::new(),
            cwd: None,
            strict_syscalls: false,
            seed: None,
            gdb: None,
            vl_bytes: VL_BYTES_128,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Exited(i32),
    /// Diagnosis line explaining why the program cannot continue, and the exit status to use.
    Failed {
        diagnosis: String,
        status: i32,
    },
}

/// Registers when the program stopped, for `--dump-regs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopRegs {
    pub pc: u64,
    /// Link register (`x30`) and stack pointer.
    pub lr: u64,
    pub sp: u64,
    pub x0: u64,
    /// Raw bits of D0 (the low 64 bits of V0).
    pub d0: u64,
    /// N, Z, C, V as bits 3..0.
    pub nzcv: u32,
}

impl StopRegs {
    fn capture(cpu: &Cpu, pc: u64) -> Self {
        Self {
            pc,
            lr: cpu.regs.read_x(30),
            sp: cpu.regs.sp,
            x0: cpu.regs.read_x(0),
            d0: cpu.regs.read_q(0) as u64,
            nzcv: cpu.regs.pstate.to_bits() >> 28,
        }
    }
}

/// Structured facts about how the program stopped: the `ounce.run.v1` fields and `--dump-regs`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StopDetail {
    /// `ounce.run.v1` `stop_kind` (docs/OUNCE_RUN_V1_SCHEMA.md).
    pub stop_kind: &'static str,
    pub pc: Option<u64>,
    pub opcode: Option<u32>,
    pub fault_addr: Option<u64>,
    /// Resolved ELF `.symtab` symbol for `pc` on fault stops (#475).
    pub fault_symbol: Option<String>,
    /// Bounded AArch64 `X29`/`LR` frame-pointer chain on fault stops (#475).
    pub backtrace: Option<String>,
    /// The Linux syscall number (`x8`) of an unimplemented syscall, or the immediate of a non-zero `SVC #imm`.
    pub svc_id: Option<u32>,
    /// `None` when the program never started.
    pub regs: Option<StopRegs>,
}

impl StopDetail {
    fn at(stop_kind: &'static str, cpu: &Cpu, pc: u64) -> Self {
        Self {
            stop_kind,
            pc: Some(pc),
            regs: Some(StopRegs::capture(cpu, pc)),
            ..Self::default()
        }
    }

    fn not_started() -> Self {
        Self {
            stop_kind: "loader_error",
            ..Self::default()
        }
    }
}

/// `Report::engine` for a run on the host CPU (`--cpu=native`).
const NATIVE_ENGINE: &str = "Native";

#[derive(Debug)]
pub struct Report {
    pub stop: Stop,
    pub instructions: u64,
    pub syscalls: u64,
    pub engine: &'static str,
    pub detail: StopDetail,
    /// Tier-4's instruction mix; `None` unless Tier-4 ran.
    pub insns_native: Option<u64>,
    pub insns_fallback: Option<u64>,
    /// Tier-4's per-reason fallback histogram; `Some` only when `OUNCE_TIER4_FALLBACK_HIST=1` is set.
    pub tier4_fallback_hist: Option<Vec<(&'static str, u64, u64)>>,
}

impl Report {
    pub fn exit_status(&self) -> i32 {
        match &self.stop {
            Stop::Exited(c) => *c & 0xff,
            Stop::Failed { status, .. } => *status,
        }
    }

    /// The `ounce.run.v1` report. `exit_code` says how the engine stopped (0 for any clean exit);
    /// `guest_exit_status` carries the program's own status, which is what a test harness reports through.
    pub fn to_run_report(&self, requested: CpuTier) -> RunReport {
        let tier = match self.engine {
            "Interpreter" => "interpreter",
            "Tier-3" => "tier3",
            "Tier-4" => "tier4",
            "Native" => "nce",
            _ => requested.report_label(),
        };
        RunReport {
            tier,
            silent_fallback: tier != requested.report_label(),
            stop_kind: self.detail.stop_kind,
            exit_code: run_report::exit_code_for(self.detail.stop_kind),
            pc: self.detail.pc,
            lr: self.detail.regs.map(|r| r.lr),
            sp: self.detail.regs.map(|r| r.sp),
            opcode: self.detail.opcode,
            fault_addr: self.detail.fault_addr,
            fault_symbol: self.detail.fault_symbol.clone(),
            backtrace: self.detail.backtrace.clone(),
            svc_id: self.detail.svc_id,
            insns_executed: self.instructions,
            // the native engine does not count instructions: `insns_executed` is 0 there, not a count
            insns_counted: tier != "nce",
            insns_native: self.insns_native,
            insns_fallback: self.insns_fallback,
            guest_exit_status: match self.stop {
                Stop::Exited(code) => Some(code & 0xff),
                Stop::Failed { .. } => None,
            },
            message: match &self.stop {
                Stop::Failed { diagnosis, .. } => Some(diagnosis.clone()),
                Stop::Exited(_) => None,
            },
        }
    }
}

/// `--dump-regs` text: one line, stable field order.
pub fn describe_regs(regs: Option<StopRegs>) -> String {
    match regs {
        Some(r) => format!(
            "registers at stop: pc={:#018x} x0={:#018x} d0={:#018x} ({}) nzcv={:04b}",
            r.pc,
            r.x0,
            r.d0,
            f64::from_bits(r.d0),
            r.nzcv
        ),
        None => "registers at stop: unavailable (the program did not start)".to_string(),
    }
}

fn fail(
    diagnosis: String,
    status: i32,
    detail: StopDetail,
    engine: &'static str,
    instructions: u64,
    syscalls: u64,
) -> Report {
    Report {
        stop: Stop::Failed { diagnosis, status },
        instructions,
        syscalls,
        engine,
        detail,
        insns_native: None,
        insns_fallback: None,
        tier4_fallback_hist: None,
    }
}

/// Outcome of handling one `svc` trap from either the emulated engines or the native driver.
pub(super) enum SvcAction {
    Continue,
    /// A fork-style `clone`: the runner creates the child task and gives the parent its pid.
    Forked(ForkSpec),
    /// `execve`/`execveat`: the runner replaces the current task's image.
    Exec(ExecSpec),
    /// `kill`/`rt_sigqueueinfo` aimed at another guest process: the runner resolves the pid
    /// against the task table and answers the caller from what it found.
    Kill {
        pid: u32,
        sig: u64,
        info: Option<[u8; 48]>,
    },
    /// A PI futex word names thread `tid`, which this process does not have: the runner looks for it.
    PiOwnerElsewhere {
        pc: u64,
        tid: u32,
        try_only: bool,
    },
    /// A futex wake with waiters possibly in other processes, after `woken` here: the runner wakes the rest and
    /// returns the total.
    WakeElsewhere {
        pc: u64,
        nr: u64,
        woken: i64,
    },
    /// `fcntl(F_SETOWN)` or `F_SETOWN_EX`: only the runner knows whether the owner exists.
    SetOwner {
        fd: u64,
        owner: Option<Owner>,
    },
    /// `get_robust_list` of a thread outside this process: the runner looks the thread up in the task table.
    RobustList {
        tid: u32,
        head_ptr: u64,
        len_ptr: u64,
    },
    /// `pidfd_open` for a target PID: the runner validates the PID exists and allocates a pidfd
    /// in the calling process's descriptor table.
    PidFdOpen {
        pid: u32,
        flags: u32,
    },
    /// Every thread of this task is blocked: another task may run instead.
    Blocked {
        pc: u64,
        why: String,
    },
    Stop(SvcStop),
}

/// Reason a guest `svc` trap ended the run.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SvcStop {
    Exited {
        code: i32,
        pc: u64,
    },
    /// The task died of the default action of signal `sig`: the run ends with the shell status
    /// `128 + sig`, and a forked child's parent reaps the signal's number as its wait status.
    Signalled {
        sig: u64,
        pc: u64,
    },
    UnhandledSvc {
        pc: u64,
        id: u16,
    },
    Unimplemented {
        pc: u64,
        nr: u64,
        why: String,
    },
    BadSigreturn {
        pc: u64,
    },
    Budget {
        pc: u64,
        why: String,
    },
    Panic {
        nr: u64,
        why: String,
    },
}

/// Handles one `svc` trap: non-zero immediate check, `rt_sigreturn`, thread `tkill`/`tgkill` remap,
/// `Threads::syscall`, and `Process::dispatch`.
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_svc(
    svc_id: u16,
    cpu: &mut Cpu,
    mmu: &mut Memory,
    proc: &mut Process,
    threads: &mut Threads,
    out: &mut dyn Output,
    syscalls: &mut u64,
    mut trace: Option<&mut dyn FnMut(&str)>,
) -> SvcAction {
    let pc = cpu.regs.pc.wrapping_sub(4);
    if svc_id != 0 {
        return SvcAction::Stop(SvcStop::UnhandledSvc { pc, id: svc_id });
    }
    // An exception return clears the local exclusive monitor, so a store-exclusive after a system call
    // fails and the guest retries. Measured on an Apple M3: the same LDXR/STXR pair succeeded
    // 10000/10000 without a syscall and 0/10000 with `getpid` in between.
    cpu.exclusive = None;
    let nr = cpu.regs.read_x(8);
    let mut args: [u64; 6] = std::array::from_fn(|i| cpu.regs.read_x(i as u8));
    *syscalls += 1;
    if nr == 139 {
        return match proc.signal_return(cpu, mmu) {
            // the restored mask may unblock a signal the handler raised
            Ok(()) => run_raised_handlers(pc, nr, cpu, mmu, proc),
            Err(_) => SvcAction::Stop(SvcStop::BadSigreturn { pc }),
        };
    }
    // `kill` (129) and `rt_sigqueueinfo` (138) accept a live thread id as naming the process;
    // `tkill` (130) and `tgkill` (131) keep the target tid so signals reach that thread's queue.
    if matches!(nr, 129 | 138) && threads.is_live(args[0]) {
        args[0] = u64::from(proc.pid);
    }
    let tid_before = threads.current_tid();
    // a futex wait with a timeout ends at a time on the guest's monotonic clock
    let timeout = match nr {
        SYS_FUTEX => futex_timeout(&args, mmu),
        _ => Ok(None),
    };
    let deadline = timeout.map(|timeout| {
        timeout.map(|(time, clock)| {
            let left = clock.map_or(time, |clock| time.saturating_sub(proc.clock_ns(clock)));
            proc.clock_ns(1).saturating_add(left)
        })
    });
    // a sleep that waits is the process's to finish, whatever its other threads can do by now
    let asleep = matches!(nr, SYS_NANOSLEEP | SYS_CLOCK_NANOSLEEP) && proc.is_asleep(tid_before);
    let step = match deadline {
        Err(errno) => Step::Return(errno),
        Ok(_) if asleep => Step::NotMine,
        Ok(_) => match guarded(|| threads.syscall(nr, args, cpu, mmu)) {
            Ok(s) => s,
            Err(why) => return SvcAction::Stop(SvcStop::Panic { nr, why }),
        },
    };
    if nr == SYS_FUTEX {
        threads.set_futex_deadline(tid_before, deadline.unwrap_or(None), proc.wait_began());
    }
    match step {
        Step::NotMine => {}
        step => {
            if let Some(log) = trace.as_deref_mut() {
                log(&format!("syscall {nr} {args:#x?} -> {step:?}"));
            }
            return match step {
                Step::PiOwnerElsewhere { tid, try_only } => SvcAction::PiOwnerElsewhere { pc, tid, try_only },
                Step::Return(woken) if threads.has_remote_wakes() => SvcAction::WakeElsewhere { pc, nr, woken },
                Step::Return(v) => {
                    if nr == 220 && v > 0 {
                        proc.register_thread(v as u32);
                    }
                    cpu.regs.write_x(0, v as u64);
                    run_raised_handlers(pc, nr, cpu, mmu, proc)
                }
                Step::ProcessExit(code) => SvcAction::Stop(SvcStop::Exited { code, pc }),
                // every thread of this task is blocked: another task may still run
                Step::Deadlock(why) => {
                    // after an exit that leaves only blocked threads, the dead one's mask and queue go too
                    if !threads.is_live(u64::from(tid_before)) {
                        proc.retire_thread(tid_before, threads.current_tid());
                    }
                    SvcAction::Blocked { pc, why }
                }
                Step::Switched => {
                    let next_tid = threads.current_tid();
                    if !threads.is_live(u64::from(tid_before)) {
                        proc.retire_thread(tid_before, next_tid);
                    } else {
                        proc.switch_thread(next_tid);
                    }
                    run_raised_handlers(cpu.regs.pc, nr, cpu, mmu, proc)
                }
                Step::NotMine => SvcAction::Continue,
            };
        }
    }
    proc.cur_sp = cpu.regs.sp;
    proc.wait_expired = threads.take_expired();
    proc.wait_left =
        (threads.io_deadline().filter(|_| proc.wait_expired)).map(|deadline| deadline.saturating_sub(proc.clock_ns(1)));
    proc.wait_for = None;
    // a read that would sleep the host for a timer first lets the threads that have something to do run
    let due = proc.timer_read_due(nr, &args, mmu);
    if threads.put_off_timer_read(due) {
        if let Some(log) = trace.as_deref_mut() {
            log(&format!("syscall {nr} {args:#x?} -> blocked"));
        }
        cpu.regs.pc = pc;
        *syscalls -= 1;
        threads.preempt(cpu);
        proc.switch_thread(threads.current_tid());
        return run_raised_handlers(cpu.regs.pc, nr, cpu, mmu, proc);
    }
    if nr == SYS_FCNTL && matches!(args[1], F_SETOWN | F_SETOWN_EX) && proc.is_fd_open(args[0]) {
        match proc.owner_asked(args[1], args[2], mmu) {
            Ok(owner) => return SvcAction::SetOwner { fd: args[0], owner },
            Err(errno) => {
                cpu.regs.write_x(0, errno as u64);
                return SvcAction::Continue;
            }
        }
    }
    if nr == SYS_GET_ROBUST_LIST {
        // `Threads` answered for this process's own threads: another process is in the task table
        return SvcAction::RobustList {
            tid: args[0] as u32,
            head_ptr: args[1],
            len_ptr: args[2],
        };
    }
    let mut outcome = match guarded(|| proc.dispatch(nr, args, mmu, out)) {
        Ok(o) => o,
        Err(why) => return SvcAction::Stop(SvcStop::Panic { nr, why }),
    };
    // `dispatch` answers EAGAIN for any empty or full pipe or socket; without O_NONBLOCK the thread waits instead
    // (202, 242 and 203 are `accept`, `accept4` and `connect`; 206 and 207 are `sendto` and `recvfrom`, which
    // MSG_DONTWAIT keeps from waiting; RWF_NOWAIT does the same for `preadv2` and `pwritev2`)
    let waits = matches!(nr, SYS_READ | SYS_READV | SYS_WRITE | SYS_WRITEV | 202 | 203 | 242)
        || (matches!(nr, 206 | 207) && args[3] & MSG_DONTWAIT == 0)
        || (matches!(nr, 211 | 212) && args[2] & MSG_DONTWAIT == 0)
        || (matches!(nr, SYS_PREADV2 | SYS_PWRITEV2) && args[5] as u32 & RWF_NOWAIT == 0);
    // a held `flock` also waits without LOCK_NB, whatever the descriptor's O_NONBLOCK says
    let locked = nr == SYS_FLOCK && args[1] as u32 & LOCK_NB == 0;
    let mut blocked = outcome == Outcome::Return(-EAGAIN) && (locked || (waits && proc.is_blocking_stream(args[0])));
    // a handled signal ends such a wait, or restarts the call
    if !blocked {
        proc.end_io_wait();
    } else if let Some(ends) = proc.wait_for_io() {
        (outcome, blocked) = (ends, false);
    }
    // data or a hang-up that reaches a stream socket a thread sleeps on reading is taken with no `SIGIO`
    let reads = matches!(nr, SYS_READ | SYS_READV | SYS_PREADV2 | 207 | 212);
    threads.set_reading(blocked && reads, || proc.signalled_stream_socket(args[0]));
    // `pselect6`, `ppoll`, `epoll_pwait` and `rt_sigsuspend` answer EAGAIN only to ask the thread to wait
    let selecting = matches!(nr, SYS_PSELECT6 | SYS_PPOLL | SYS_EPOLL_PWAIT | SYS_RT_SIGSUSPEND)
        && outcome == Outcome::Return(-EAGAIN);
    let waiting_child = outcome == Outcome::WaitForChild;
    let waiting_signal = outcome == Outcome::WaitForSignal;
    if let Some(log) = trace {
        if blocked || selecting || waiting_child || waiting_signal {
            log(&format!("syscall {nr} {args:#x?} -> blocked"));
        } else {
            log(&format!("syscall {nr} {args:#x?} -> {outcome:?}"));
        }
    }
    if blocked || selecting {
        // a write that put some bytes in: a reader of this process can take them
        if proc.wrote_part {
            threads.io_changed();
        }
        // x0 still holds the descriptor: back up onto the `svc` so the call runs again when the thread resumes
        cpu.regs.pc = pc;
        *syscalls -= 1;
        if let Some(wait) = proc.wait_for.take().filter(|_| selecting) {
            threads.bound_io_deadline(proc.clock_ns(1).saturating_add(wait), proc.wait_began());
        }
        return match threads.block_on_io(cpu, selecting && proc.wait_timed) {
            Step::Deadlock(why) => SvcAction::Blocked { pc, why },
            Step::Switched => {
                proc.switch_thread(threads.current_tid());
                run_raised_handlers(cpu.regs.pc, nr, cpu, mmu, proc)
            }
            _ => SvcAction::Continue,
        };
    }
    threads.clear_io_deadline();
    // the call may have written to or closed a pipe or socket: let blocked readers try again
    if !waiting_signal {
        threads.io_changed();
    }
    match outcome {
        Outcome::Return(v) => {
            cpu.regs.write_x(0, v as u64);
            run_raised_handlers(pc, nr, cpu, mmu, proc)
        }
        Outcome::Exit(code) => SvcAction::Stop(SvcStop::Exited { code, pc }),
        Outcome::Signalled(sig) => SvcAction::Stop(SvcStop::Signalled { sig, pc }),
        // no exited child or signal yet: back up onto the `svc`, so that the call runs again once there may be one
        Outcome::WaitForChild | Outcome::WaitForSignal => {
            cpu.regs.pc = pc;
            *syscalls -= 1;
            let step = if waiting_signal {
                threads.block_on_signal(cpu, proc.signal_wait_name())
            } else {
                threads.block_on_wait(cpu)
            };
            match step {
                Step::Deadlock(why) => SvcAction::Blocked { pc, why },
                Step::Switched => {
                    proc.switch_thread(threads.current_tid());
                    run_raised_handlers(cpu.regs.pc, nr, cpu, mmu, proc)
                }
                _ => SvcAction::Continue,
            }
        }
        // back up onto the `svc`, so that the handler's frame returns there and the call runs again
        Outcome::Restart => {
            cpu.regs.pc = pc;
            *syscalls -= 1;
            run_raised_handlers(pc, nr, cpu, mmu, proc)
        }
        Outcome::Fork(spec) => SvcAction::Forked(spec),
        // as on Linux, every other thread dies on exec and only the caller survives, as the leader;
        // `exec_task` drops the rest of the thread table once the new image has loaded
        Outcome::Exec(spec) => SvcAction::Exec(spec),
        // a signal aimed at another guest process: the runner resolves the pid against the tasks
        Outcome::Kill { pid, sig, info } => SvcAction::Kill { pid, sig, info },
        // pidfd_open: the runner validates the PID exists and allocates a pidfd in the caller's fd table
        Outcome::PidFdOpen { pid, flags } => SvcAction::PidFdOpen { pid, flags },
        Outcome::BudgetExhausted(why) => SvcAction::Stop(SvcStop::Budget { pc, why }),
        Outcome::Unimplemented(why) => SvcAction::Stop(SvcStop::Unimplemented { pc, nr, why }),
        Outcome::UnknownSyscall(why) if proc.strict_syscalls => SvcAction::Stop(SvcStop::Unimplemented { pc, nr, why }),
        Outcome::UnknownSyscall(_) => {
            cpu.regs.write_x(0, proc.refuse_unknown(nr, out) as u64);
            SvcAction::Continue
        }
    }
}

/// After a syscall or thread switch, enters the guest handlers of any raised signal eligible for
/// the current thread.
fn run_raised_handlers(pc: u64, nr: u64, cpu: &mut Cpu, mmu: &mut Memory, proc: &mut Process) -> SvcAction {
    match proc.deliver_raised(cpu, mmu) {
        None => SvcAction::Continue,
        Some(Outcome::Exit(code)) => SvcAction::Stop(SvcStop::Exited { code, pc }),
        Some(Outcome::Signalled(sig)) => SvcAction::Stop(SvcStop::Signalled { sig, pc }),
        Some(Outcome::Unimplemented(why)) => SvcAction::Stop(SvcStop::Unimplemented { pc, nr, why }),
        Some(other) => SvcAction::Stop(SvcStop::Panic {
            nr,
            why: format!("unexpected signal outcome {other:?}"),
        }),
    }
}

fn detail_at(stop_kind: &'static str, pc: u64, cpu: Option<&Cpu>) -> StopDetail {
    match cpu {
        Some(c) => StopDetail::at(stop_kind, c, pc),
        None => StopDetail {
            stop_kind,
            pc: Some(pc),
            ..StopDetail::default()
        },
    }
}

/// Maps a failing `SvcStop` (every variant except `Exited` and `Panic`) to `(exit_status, StopDetail, diagnosis)`.
/// Shared by `run_traced` (`cpu = Some`) and `native_failure` (`cpu = None`) so `stop_kind`, `pc`, `svc_id`,
/// and exit codes never drift between engines.
fn svc_stop_failure(stop: &SvcStop, cpu: Option<&Cpu>) -> (i32, StopDetail, String) {
    match stop {
        SvcStop::UnhandledSvc { pc, id } => (
            EXIT_UNIMPLEMENTED_SYSCALL,
            StopDetail {
                svc_id: Some(u32::from(*id)),
                ..detail_at("unhandled_svc", *pc, cpu)
            },
            format!("SVC #{id:#x} at pc={pc:#x} is not a Linux syscall (Linux AArch64 uses SVC #0)"),
        ),
        SvcStop::Unimplemented { pc, nr, why } => (
            EXIT_UNIMPLEMENTED_SYSCALL,
            StopDetail {
                svc_id: u32::try_from(*nr).ok(),
                ..detail_at("unhandled_svc", *pc, cpu)
            },
            format!("{why} at pc={pc:#x}"),
        ),
        SvcStop::BadSigreturn { pc } => (
            EXIT_FAULT,
            detail_at("cpu_error", *pc, cpu),
            format!("invalid rt_sigreturn frame at pc={pc:#x}"),
        ),
        SvcStop::Budget { pc, why } => (EXIT_BUDGET, detail_at("budget_exhausted", *pc, cpu), why.clone()),
        SvcStop::Exited { .. } | SvcStop::Signalled { .. } | SvcStop::Panic { .. } => {
            unreachable!("svc_stop_failure only maps failing non-panic SvcStop variants")
        }
    }
}

fn svc_stop_report(
    stop: SvcStop,
    cpu: Option<&Cpu>,
    mmu: Option<&Memory>,
    engine: &'static str,
    instructions: u64,
    syscalls: u64,
) -> Report {
    match stop {
        SvcStop::Exited { code, pc } => Report {
            stop: Stop::Exited(code),
            instructions,
            syscalls,
            engine,
            detail: detail_at("clean_exit", pc, cpu),
            insns_native: None,
            insns_fallback: None,
            tier4_fallback_hist: None,
        },
        // a signal death reports like any other end of the run: the shell status `128 + sig`
        SvcStop::Signalled { sig, pc } => Report {
            stop: Stop::Exited(128 + sig as i32),
            instructions,
            syscalls,
            engine,
            detail: detail_at("clean_exit", pc, cpu),
            insns_native: None,
            insns_fallback: None,
            tier4_fallback_hist: None,
        },
        SvcStop::Panic { nr, why } => {
            let why = format!("{why} in syscall {nr}");
            match (cpu, mmu) {
                (Some(c), Some(m)) => internal_error(&why, "syscall", c, m, engine, instructions, syscalls),
                _ => fail(
                    format!("internal error in syscall {nr}: {why}"),
                    EXIT_FAULT,
                    StopDetail {
                        stop_kind: "cpu_error",
                        ..StopDetail::default()
                    },
                    engine,
                    instructions,
                    syscalls,
                ),
            }
        }
        other => {
            let (status, detail, diagnosis) = svc_stop_failure(&other, cpu);
            fail(diagnosis, status, detail, engine, instructions, syscalls)
        }
    }
}

/// Runs `f`, turning a host panic into `Err(panic message)`. The default panic hook still prints its own line
/// (with the source location) to stderr, which is the crash report; this keeps the run's result structured.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|payload| panic_message(&*payload))
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

/// A host panic while running the guest: a failed run (`cpu_error`, status 71) naming the pc and the instruction
/// word there, never a pass and never a silent retry. The engine's state is not trusted after a panic.
fn internal_error(
    why: &str,
    place: &str,
    cpu: &Cpu,
    mmu: &Memory,
    engine: &'static str,
    instructions: u64,
    syscalls: u64,
) -> Report {
    let pc = cpu.regs.pc;
    let opcode = mmu.peek_u32(pc);
    let word = opcode.map_or_else(|| "unreadable".to_string(), |w| format!("{w:#010x}"));
    let diagnosis = format!(
        "internal error: ounce-core panicked in the {place} at pc={pc:#x} (instruction word {word}) after {instructions} instructions: {why}. This is an ounce-core bug, not a guest failure; please report it"
    );
    let detail = StopDetail {
        opcode,
        ..StopDetail::at("cpu_error", cpu, pc)
    };
    fail(diagnosis, EXIT_FAULT, detail, engine, instructions, syscalls)
}

pub fn run(
    elf_bytes: &[u8],
    argv: &[String],
    opts: &Options,
    out: &mut dyn Output,
    log: &mut dyn FnMut(&str),
) -> Report {
    run_with_stdin(elf_bytes, argv, opts, &[], out, log)
}

pub fn run_with_stdin(
    elf_bytes: &[u8],
    argv: &[String],
    opts: &Options,
    stdin: &[u8],
    out: &mut dyn Output,
    log: &mut dyn FnMut(&str),
) -> Report {
    // `OUNCE_TRACE_SUMMARY=<path>`: record the first steps as an `ounce.trace.v1` document, written on every stop.
    let mut recorder = crate::trace_summary::Recorder::from_env();
    // Last line of defence: a host panic anywhere in a run becomes a failed run with a diagnosis, not a dead process,
    // so the caller still gets a report (and `--report-json`). Panics inside the engine or a syscall are caught
    // closer to the guest below, with its pc and instruction word.
    let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_traced(elf_bytes, argv, opts, stdin, out, log, recorder.as_mut())
    }))
    .unwrap_or_else(|payload| {
        let diagnosis = format!("internal error: ounce-core panicked ({})", panic_message(&*payload));
        let detail = StopDetail {
            stop_kind: "cpu_error",
            ..StopDetail::default()
        };
        // the requested engine's name, so `diverge` counts this as that engine's failure, not as a missing engine
        let engine = match opts.tier {
            CpuTier::Interpreter => "Interpreter",
            CpuTier::Tier3 => "Tier-3",
            CpuTier::Tier4 => "Tier-4",
            CpuTier::Native => "none",
        };
        fail(diagnosis, EXIT_FAULT, detail, engine, 0, 0)
    });
    if let Some(r) = recorder.as_mut() {
        r.finish();
    }
    report
}

/// `--cpu=native`: runs a static ELF on the host CPU (`ounce-nce`). Fails, never falls back, when the build or
/// the host cannot do that, or when an option needs something the native engine does not provide.
fn run_native_elf(elf_bytes: &[u8], argv: &[String], opts: &Options, stdin: &[u8], out: &mut dyn Output) -> Report {
    let not_started = |why: String| fail(why, EXIT_LOAD_ERROR, StopDetail::not_started(), "none", 0, 0);
    for (flag, given) in [
        ("--root", opts.root.is_some()),
        ("--inherit-env", !opts.envp.is_empty()),
        ("--host-cwd", opts.cwd.is_some()),
        ("--deterministic", opts.deterministic),
        ("--trace-syscalls", opts.trace_syscalls),
    ] {
        if given {
            return not_started(format!("--cpu=native does not support {flag}"));
        }
    }
    native_run(elf_bytes, argv, stdin, out, opts.strict_syscalls, not_started)
}

#[cfg(not(feature = "nce"))]
fn native_run(
    _: &[u8],
    _: &[String],
    _: &[u8],
    _: &mut dyn Output,
    _: bool,
    not_started: impl Fn(String) -> Report,
) -> Report {
    not_started("--cpu=native needs a build with --features nce".into())
}

#[cfg(feature = "nce")]
fn native_run(
    elf_bytes: &[u8],
    argv: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
    strict_syscalls: bool,
    not_started: impl Fn(String) -> Report,
) -> Report {
    if !cfg!(all(
        target_arch = "aarch64",
        any(target_os = "linux", target_os = "macos")
    )) {
        return not_started(format!(
            "--cpu=native runs only on AArch64 Linux and macOS hosts (this host: {}-{})",
            std::env::consts::ARCH,
            std::env::consts::OS
        ));
    }
    match super::native::run_native_strict(elf_bytes, argv, &[], stdin, out, strict_syscalls) {
        Ok(run) => Report {
            stop: Stop::Exited(run.exit_code),
            instructions: 0,
            syscalls: run.syscalls,
            engine: NATIVE_ENGINE,
            detail: StopDetail {
                stop_kind: "clean_exit",
                ..StopDetail::default()
            },
            insns_native: None,
            insns_fallback: None,
            tier4_fallback_hist: None,
        },
        Err(e) => {
            let (status, detail) = native_failure(&e);
            fail(e.to_string(), status, detail, NATIVE_ENGINE, 0, 0)
        }
    }
}

/// The exit status and `ounce.run.v1` facts for a native run that stopped without the guest exiting. The engine
/// holds the guest's registers, so `regs` stays `None`.
#[cfg(feature = "nce")]
fn native_failure(e: &super::native::NativeError) -> (i32, StopDetail) {
    use super::native::NativeError as E;
    match e {
        E::UnhandledSvc { pc, id } => {
            let (status, detail, _) = svc_stop_failure(&SvcStop::UnhandledSvc { pc: *pc, id: *id }, None);
            (status, detail)
        }
        E::Unimplemented { pc, nr, why } => {
            let (status, detail, _) = svc_stop_failure(
                &SvcStop::Unimplemented {
                    pc: *pc,
                    nr: *nr,
                    why: why.clone(),
                },
                None,
            );
            (status, detail)
        }
        E::BadSigreturn { pc } => {
            let (status, detail, _) = svc_stop_failure(&SvcStop::BadSigreturn { pc: *pc }, None);
            (status, detail)
        }
        E::Budget { pc, why } => {
            let (status, detail, _) = svc_stop_failure(
                &SvcStop::Budget {
                    pc: *pc,
                    why: why.clone(),
                },
                None,
            );
            (status, detail)
        }
        E::Load(_) | E::Setup(_) => (EXIT_LOAD_ERROR, StopDetail::not_started()),
        // SIGILL is an instruction the host CPU rejected; every other signal is a memory or alignment fault
        E::Fault { pc, signal: 4, addr } => (
            EXIT_FAULT,
            StopDetail {
                stop_kind: "unimplemented_insn",
                pc: Some(*pc),
                fault_addr: Some(*addr),
                ..StopDetail::default()
            },
        ),
        E::Fault { pc, addr, .. } => (
            EXIT_FAULT,
            StopDetail {
                stop_kind: "memory_fault",
                pc: Some(*pc),
                fault_addr: Some(*addr),
                ..StopDetail::default()
            },
        ),
        E::Stalled { pc, .. } => (
            EXIT_BUDGET,
            StopDetail {
                stop_kind: "budget_exhausted",
                pc: Some(*pc),
                ..StopDetail::default()
            },
        ),
        E::Engine(_) => (
            EXIT_FAULT,
            StopDetail {
                stop_kind: "cpu_error",
                ..StopDetail::default()
            },
        ),
    }
}

/// One guest task: its address space, its process state (files, signals, cwd) and its threads.
struct Task {
    mmu: MmuHandle,
    proc: Process,
    threads: Threads,
    /// The thread of its parent that made it, whose end `PR_SET_PDEATHSIG` answers to
    born_of: u32,
}

impl Task {
    /// Whether the scheduler may give it the CPU: a stopped process runs nothing.
    fn can_run(&self) -> bool {
        !self.proc.stopped && self.threads.has_runnable()
    }

    /// What the kernel does with robust futexes when a process exits, is killed or execs: every thread's list is
    /// walked. The writes also go to the file behind a shared mapping, which no later system call would do.
    fn release_robust_lists(&mut self) {
        let mmu = &mut self.mmu.borrow_mut();
        // an error here (the file changed size) is one the last system call has already reported
        let _ = self.proc.sync_shared(mmu);
        self.threads.release_robust_lists(mmu);
        let _ = self.proc.sync_shared(mmu);
    }
}

/// Maximum live guest processes (including the main process) allowed at once. A fork past this
/// cap fails with `EAGAIN`, matching Linux `RLIMIT_NPROC` and keeping a fork bomb from exhausting
/// host memory (in the spirit of `MAX_LIVE_THREADS`).
pub(super) const MAX_LIVE_TASKS: usize = 1024;

/// Instructions a process with shared memory runs before another runnable one gets the CPU. Without shared memory a
/// process keeps it until it blocks, exits or polls.
const PROCESS_QUANTUM: u64 = 1_000_000;

/// The guest's tasks (one per process) and which one the CPU is running. The first task is the main
/// process: when it exits the run ends. A forked child is a second task with a copy of the address
/// space, or with the parent's under `CLONE_VM` (a `vfork`).
struct TaskTable {
    tasks: Vec<Task>,
    current: usize,
    /// Pids handed to forked children, from 2 up (the main process is 1); never reused in this slice.
    next_pid: u32,
    /// The seeded scheduler every task's threads start from; `None` keeps creation order.
    seed: Option<u64>,
    /// The process whose stores to `MAP_SHARED` pages have not been handed on yet (see [`TaskTable::share_with`]).
    holder: u32,
    /// Parent-death signals not sent yet: the child, the signal and the process that ended.
    orphaned: Vec<(u32, u32, u32)>,
}

impl TaskTable {
    fn new(task: Task) -> Self {
        Self {
            holder: task.proc.pid,
            tasks: vec![task],
            current: 0,
            next_pid: 2,
            seed: None,
            orphaned: Vec::new(),
        }
    }

    /// Gives the process at `index` its `MAP_SHARED` pages as the process before it left them. Only one guest
    /// process runs at a time, so this is all that sharing needs: the one that stops publishes what it stored and
    /// the one that starts takes that over, with the writable file mappings merged with their files on the way.
    fn share_with(&mut self, index: usize) -> Result<(), String> {
        let pid = self.tasks[index].proc.pid;
        if self.holder == pid {
            return Ok(());
        }
        if let Some(old) = self.task_index(self.holder) {
            let Task { mmu, proc, .. } = &mut self.tasks[old];
            let mmu = &mut mmu.borrow_mut();
            proc.sync_shared(mmu)?;
            mmu.publish_shared();
        }
        self.holder = pid;
        let Task { mmu, proc, .. } = &mut self.tasks[index];
        let mmu = &mut mmu.borrow_mut();
        mmu.refresh_shared();
        proc.sync_shared(mmu)
    }

    /// Carries out in the other processes the shared futex wakes that the threads of the one at `from` asked for.
    /// Returns how many waiters they woke.
    fn wake_elsewhere(&mut self, from: usize) -> Result<u32, String> {
        let mut total = 0;
        for wake in self.tasks[from].threads.take_remote_wakes() {
            let mut woken = 0;
            for (i, task) in self.tasks.iter_mut().enumerate() {
                if i != from {
                    woken += task.threads.wake_remote(&wake, woken)?;
                }
            }
            total += woken;
        }
        Ok(total)
    }

    /// Makes runnable the threads whose blocked `rt_sigtimedwait` or signalfd read now has something to return, or
    /// whose blocked `pselect6` or `epoll_pwait` a signal ends: a signal was sent, a thread that would have taken
    /// one exited, or the timeout passed.
    fn wake_signal_waiters(&mut self, retired: Option<u64>) {
        for Task { proc, threads, .. } in &mut self.tasks {
            if proc.has_signal_waiters() {
                // a `--deterministic` timeout counts instructions, whichever task retires them
                if let Some(retired) = retired {
                    proc.set_retired_instructions(retired);
                }
                threads.wake_signal_waiters(|tid| proc.signal_wait_ready(tid));
            }
        }
    }

    /// Ends the timed waits whose time has come in every process, though threads can still run.
    fn expire_due_waits(&mut self, retired: u64) {
        for Task { proc, threads, .. } in &mut self.tasks {
            if proc.stopped || threads.next_deadline().is_none() {
                continue;
            }
            proc.set_retired_instructions(retired);
            if let Some(end) = threads.expire_due_waits(|began| proc.wait_clock_ns(began)) {
                proc.virtual_time_reaches(end);
            }
        }
    }

    /// Whether a task other than the running one has a thread that could run now.
    fn other_task_runnable(&self) -> bool {
        self.tasks
            .iter()
            .enumerate()
            .any(|(i, t)| i != self.current && t.can_run())
    }

    /// Interleaves every task's threads from `seed` (the tasks created later included).
    fn with_seed(mut self, seed: Option<u64>) -> Self {
        self.seed = seed;
        if let Some(seed) = seed {
            for task in &mut self.tasks {
                task.threads.set_seed(seed);
            }
        }
        self
    }

    /// The task the CPU runs.
    fn current(&mut self) -> &mut Task {
        &mut self.tasks[self.current]
    }

    /// A new process id, or `EAGAIN` once the u32 space is spent.
    fn allocate_pid(&mut self) -> Result<u32, i64> {
        let pid = self.next_pid;
        self.next_pid = pid.checked_add(1).ok_or(-EAGAIN)?;
        Ok(pid)
    }

    /// `clone` without `CLONE_THREAD`: copies the current task into a new one and leaves the parent
    /// running with the child's pid in `x0`. `CLONE_VM` (a `vfork`) shares the parent's address
    /// space instead of copying it, as Linux shares the `mm`; every other flag gets a copy-on-write
    /// copy. Returns the child's pid, or the errno the parent gets.
    fn fork_current(&mut self, cpu: &mut Cpu, spec: ForkSpec) -> Result<u32, i64> {
        if self.tasks.len() >= MAX_LIVE_TASKS {
            return Err(-EAGAIN);
        }
        let pid = self.allocate_pid()?;
        let parent = &mut self.tasks[self.current];
        // as on Linux, a bad tid pointer fails the clone (the pid stays spent)
        if let Some(ptid) = spec.parent_settid()
            && parent.mmu.borrow_mut().write_u32(ptid, pid).is_err()
        {
            return Err(-EFAULT);
        }
        // a copy starts from what the parent has stored in shared memory
        parent.mmu.borrow_mut().publish_shared();
        let child_mmu = if spec.shares_mm() {
            parent.mmu.clone_vm()
        } else {
            parent.mmu.cow_copy()
        };
        if let Some(ctid) = spec.child_settid()
            && child_mmu.borrow_mut().write_u32(ctid, pid).is_err()
        {
            return Err(-EFAULT);
        }
        // the child's id may have gone into shared memory, and the parent runs on
        child_mmu.borrow_mut().publish_shared();
        parent.mmu.borrow_mut().refresh_shared();
        parent.proc.add_child(pid, spec.exit_signal());
        let born_of = parent.threads.current_tid();
        let child_proc = parent.proc.forked(pid);
        let mut threads = Threads::forked(
            pid,
            cpu,
            parent.threads.current_name(),
            spec.stack,
            spec.tls(),
            spec.child_cleartid(),
        );
        if let Some(seed) = self.seed {
            threads.set_seed(seed);
        }
        self.tasks.push(Task {
            mmu: child_mmu,
            proc: child_proc,
            threads,
            born_of,
        });
        cpu.regs.write_x(0, u64::from(pid));
        Ok(pid)
    }

    /// Leaves the current task and enters the next runnable one, round-robin. A blocked task stays
    /// blocked. False when no task can run.
    fn switch_to_runnable(&mut self, cpu: &mut Cpu) -> bool {
        self.tasks[self.current].threads.save_running(cpu);
        let start = (self.current + 1) % self.tasks.len();
        self.enter_runnable_from(start, cpu)
    }

    /// Enters the first runnable task at or after `current` (used after the running task was removed).
    fn enter_runnable(&mut self, cpu: &mut Cpu) -> bool {
        self.enter_runnable_from(self.current, cpu)
    }

    /// Under `--deterministic` each process has its own virtual clock: `wait` also passes for those but `i`.
    fn pass_time_beside(&mut self, i: usize, wait: u128) {
        for (other, task) in self.tasks.iter_mut().enumerate() {
            if other != i {
                task.proc.pass_virtual_time(wait);
            }
        }
    }

    /// No task can run: end the wait that time ends soonest, the first from `current` (wrapping) on a tie, and enter
    /// the thread that was in it. A timed futex, select or epoll wait ends before an `rt_sigtimedwait` or an alarm
    /// that is due no sooner. False when no wait ends by time.
    fn expire_and_enter(&mut self, cpu: &mut Cpu) -> bool {
        let n = self.tasks.len();
        let timed = (0..n)
            .map(|k| (self.current + k) % n)
            .filter(|&i| !self.tasks[i].proc.stopped)
            .filter_map(|i| {
                let (deadline, futex) = self.tasks[i].threads.next_deadline()?;
                Some((deadline.saturating_sub(self.tasks[i].proc.clock_ns(1)), futex, i))
            })
            .min_by_key(|&(left, ..)| left);
        let soonest = (0..n)
            .map(|k| (self.current + k) % n)
            .filter(|&i| !self.tasks[i].proc.stopped)
            .filter_map(|i| Some((self.tasks[i].proc.first_wait_that_time_ends()?, i)))
            .min_by_key(|&((wait, _), _)| wait);
        if let Some((left, futex, i)) = timed
            && soonest.is_none_or(|((wait, _), _)| left <= wait)
        {
            if !self.tasks[i].threads.expire_timed_waits() {
                return false;
            }
            // a select or epoll wait lets its own time pass in its retried call. A futex wait that would take the
            // run past its real sleep limit ends at once: `wait_on_clock` then does not sleep
            if futex {
                let _ = self.tasks[i].proc.wait_on_clock(left, "waited on a futex for");
            }
            self.pass_time_beside(i, left);
            self.current = i;
            self.tasks[i].threads.enter_first_runnable(cpu);
            return true;
        }
        let Some(((wait, tid), i)) = soonest else {
            return false;
        };
        if !self.tasks[i].threads.expire_signal_wait(tid) {
            return false;
        }
        self.pass_time_beside(i, wait);
        self.current = i;
        self.tasks[i].threads.enter_first_runnable(cpu);
        true
    }

    fn enter_runnable_from(&mut self, start: usize, cpu: &mut Cpu) -> bool {
        self.wake_signal_waiters(None);
        let n = self.tasks.len();
        for k in 0..n {
            let i = (start + k) % n;
            if self.tasks[i].can_run() {
                self.current = i;
                self.tasks[i].threads.enter_first_runnable(cpu);
                return true;
            }
        }
        false
    }

    /// Tells each parent of a process that stopped or was continued since the last look, as Linux's
    /// `do_notify_parent_cldstop` does: its waits can report the change, and it gets `SIGCHLD` unless it ignores
    /// that signal or set `SA_NOCLDSTOP`. The main process has no parent to tell.
    fn report_job_events(&mut self) {
        for i in 0..self.tasks.len() {
            let Some(event) = self.tasks[i].proc.job_event.take() else {
                continue;
            };
            let (pid, ppid) = (self.tasks[i].proc.pid, self.tasks[i].proc.ppid);
            let Some(parent) = self.tasks.iter_mut().find(|t| t.proc.pid == ppid) else {
                continue;
            };
            parent.proc.record_child_job(pid, event);
            if parent.proc.wants_child_stop_signal() {
                let (code, status) = match event {
                    JobEvent::Stopped(sig) => (CLD_STOPPED, sig as i32),
                    JobEvent::Continued => (CLD_CONTINUED, 18),
                };
                parent.proc.queue_child_exit_signal(SIGCHLD, pid, status, code);
                // it may make a signalfd readable for a `select` or `epoll` wait
                if parent.proc.has_signalfds() {
                    parent.threads.io_changed();
                }
            }
            parent.threads.wake_child_waiters();
        }
    }

    /// What a deadlock report adds when some process is stopped.
    fn stopped_note(&self) -> &'static str {
        if self.tasks.iter().any(|t| t.proc.stopped) {
            "; a stopped process gets no SIGCONT from anything left in the run"
        } else {
            ""
        }
    }

    /// Records the current task's exit in its parent and removes it: a normal exit's raw Linux
    /// wait status is `code << 8`.
    fn exit_current(&mut self, status: i32) -> u32 {
        let pid = self.remove_task(self.current, ExitKind::Normal(status));
        self.signal_orphans(None);
        pid
    }

    /// The current task died of signal `sig`: the raw Linux wait status is the signal's number, so
    /// the parent's `wait4` reports it as `WIFSIGNALED`/`WTERMSIG`, as on Linux.
    fn exit_signalled(&mut self, sig: u64) -> u32 {
        let pid = self.remove_task(self.current, ExitKind::Signal(sig));
        self.signal_orphans(None);
        pid
    }

    /// The threads `gone` of process `pid` ended and it goes on: each child one of them made is told, if it asked,
    /// and belongs to thread `heir` from now on.
    fn orphan(&mut self, pid: u32, gone: impl Fn(u32) -> bool, heir: u32) {
        for child in self.tasks.iter_mut().filter(|t| t.proc.ppid == pid && gone(t.born_of)) {
            child.born_of = heir;
            let asked = child.threads.pdeath_signals();
            self.orphaned.extend(asked.map(|sig| (child.proc.pid, sig, pid)));
        }
    }

    /// What the running process's last system call ended of its own threads.
    fn orphan_ended_threads(&mut self) {
        let task = &mut self.tasks[self.current];
        let ended = task.threads.take_ended();
        if ended.is_empty() {
            return;
        }
        let (pid, heir) = (task.proc.pid, task.threads.first_tid());
        self.orphan(pid, |tid| ended.contains(&tid), heir);
        self.signal_orphans(Some(pid));
    }

    /// `execve` by thread `me` of process `pid` ended its other threads, and it is the leader now.
    fn orphan_by_exec(&mut self, pid: u32, me: u32) {
        self.orphan(pid, |tid| tid != me, pid);
        for child in self.tasks.iter_mut().filter(|t| t.proc.ppid == pid) {
            child.born_of = pid;
        }
        self.signal_orphans(Some(pid));
    }

    /// Sends the parent-death signals that are due. The process whose system call is being answered (`caller`)
    /// takes its own when that is done; any other that neither handles nor blocks it ends now.
    fn signal_orphans(&mut self, caller: Option<u32>) {
        if self.orphaned.is_empty() {
            return;
        }
        while let Some((child, sig, parent)) = self.orphaned.pop() {
            let Some(index) = self.task_index(child) else {
                continue;
            };
            let proc = &mut self.tasks[index].proc;
            // over the real-time queue's limit it is still pending once, without what it said
            if proc.queue_foreign_signal(u64::from(sig), Some(kill_info(sig as i32, parent))) != 0 {
                let _ = proc.queue_foreign_signal(u64::from(sig), None);
            }
            if caller != Some(child)
                && let Some(Outcome::Signalled(sig)) = proc.deliver_pending()
            {
                self.remove_task(index, ExitKind::Signal(sig));
            }
        }
        // a blocked call has to try again, to find the signal
        self.wake_io_waiters();
    }

    /// `F_SETOWN`: the owner has to be a process, or for a group a process or group, that is there.
    fn set_owner(&mut self, fd: u64, owner: Option<Owner>) -> i64 {
        let there = |pid: u32| self.task_index(pid).is_some() || self.tasks.iter().any(|t| t.proc.is_zombie_child(pid));
        let found = match owner {
            None | Some(Owner::Process(0) | Owner::Group(0)) => true,
            Some(Owner::Process(pid)) => there(pid),
            Some(Owner::Group(group)) => there(group) || self.tasks.iter().any(|t| t.proc.pgid() == group),
        };
        if !found {
            return -ESRCH;
        }
        self.tasks[self.current].proc.set_owner(fd, owner)
    }

    /// Queues the `SIGIO` due to the owners of sockets and pipes. The process that has the CPU takes its own before
    /// its next instruction; another with no handler for it ends here. Returns the run's exit status if that was the
    /// main process.
    fn send_io_signals(&mut self) -> Option<i32> {
        const SIGIO: u64 = 29;
        if !self.tasks[0].proc.io_signals_pending() {
            return None;
        }
        for (owner, arrived) in self.tasks[0].proc.take_io_signals() {
            // a reader asleep on the socket takes the data, with no signal
            if arrived.is_some_and(|ino| self.tasks.iter().any(|t| t.threads.sleeps_reading(ino))) {
                continue;
            }
            let pids: Vec<u32> = self
                .tasks
                .iter()
                .filter(|t| match owner {
                    Owner::Process(pid) => t.proc.pid == pid,
                    Owner::Group(group) => t.proc.pgid() == group,
                })
                .map(|t| t.proc.pid)
                .collect();
            for pid in pids {
                let Some(index) = self.task_index(pid) else { continue };
                let proc = &mut self.tasks[index].proc;
                let _ = proc.queue_foreign_signal(SIGIO, Some(io_info()));
                if index != self.current
                    && let Some(Outcome::Signalled(sig)) = proc.deliver_pending()
                {
                    if index == 0 {
                        return Some(128 + sig as i32);
                    }
                    self.remove_task(index, ExitKind::Signal(sig));
                    self.signal_orphans(Some(self.tasks[self.current].proc.pid));
                }
            }
        }
        // a blocked call has to try again, to find the signal
        self.wake_io_waiters();
        None
    }

    /// The pid that adopts the orphans of a process whose parent is `parent`: the nearest live
    /// ancestor (the parent first) that set `PR_SET_CHILD_SUBREAPER`, else init (pid 1).
    fn find_reaper(&self, parent: u32) -> u32 {
        let mut cur = parent;
        // at most one step per task: a parent chain cannot be longer than the table
        for _ in 0..=self.tasks.len() {
            let Some(task) = self.tasks.iter().find(|t| t.proc.pid == cur) else {
                break;
            };
            if cur == 1 || task.proc.child_subreaper {
                return cur;
            }
            cur = task.proc.ppid;
        }
        1
    }

    /// Records the exit of the task at `index` in its parent — the raw Linux wait status — wakes
    /// the parent's `wait4` and `CLONE_VFORK` waiters, and removes the task from the table. The
    /// status stays in the parent's child list (a zombie without the address space), so a
    /// fork/wait loop does not keep every dead child's memory. A `CLONE_VFORK` parent sleeping on
    /// this child wakes too, exec or not, as on Linux. Returns the exiting task's pid.
    fn remove_task(&mut self, index: usize, kind: ExitKind) -> u32 {
        // The walk reads and writes the exiting process's memory. A file that changed size under a mapping is
        // reported when the process that mapped it next runs, or was when this one last did.
        let _ = self.share_with(index);
        self.tasks[index].release_robust_lists();
        self.tasks[index].mmu.borrow_mut().publish_shared();
        // the walk wakes one waiter a lock, which cannot fail
        let _ = self.wake_elsewhere(index);
        self.tasks[index].proc.close_all_fds();
        self.tasks[index].proc.shm_detach_all();
        let task = &self.tasks[index];
        let (pid, ppid) = (task.proc.pid, task.proc.ppid);
        // Open pidfds stay ready for good once their target exits (POLLIN, plus POLLHUP when a
        // later reap marks it), so record the exit before the task leaves the table.
        task.proc.note_pid_exit(pid, false);
        // what each child asked to be sent when the thread that made it ends
        for child in self.tasks.iter().filter(|t| t.proc.ppid == pid) {
            let asked = child.threads.pdeath_signals();
            self.orphaned.extend(asked.map(|sig| (child.proc.pid, sig, pid)));
        }
        // The main process is init (pid 1): when another process exits, its children are
        // reparented to the nearest ancestor that is a child subreaper
        // (`prctl(PR_SET_CHILD_SUBREAPER)`), else to init, as Linux's `find_new_reaper` does, so
        // they keep a live parent to report to and `getppid` answers its pid.
        if index != 0 {
            let reaper_pid = self.find_reaper(ppid);
            let reaper = self
                .tasks
                .iter()
                .position(|t| t.proc.pid == reaper_pid)
                .filter(|&r| r != index)
                .unwrap_or(0);
            let (dead, reaper_task) = if reaper < index {
                let (before, after) = self.tasks.split_at_mut(index);
                (&mut after[0], &mut before[reaper])
            } else {
                let (before, after) = self.tasks.split_at_mut(reaper);
                (&mut before[index], &mut after[0])
            };
            if dead.proc.reparent_children_to(&mut reaper_task.proc) {
                reaper_task.threads.wake_child_waiters();
            }
            // a thread that lives, which its first one may not be
            let (reaper_pid, heir) = (reaper_task.proc.pid, reaper_task.threads.first_tid());
            for task in &mut self.tasks {
                if task.proc.ppid == pid {
                    task.proc.ppid = reaper_pid;
                    task.born_of = heir;
                }
            }
        }
        if let Some(parent) = self.tasks.iter_mut().find(|t| t.proc.pid == ppid) {
            // the raw wait status, and the `si_code`/`si_status` the parent's exit signal carries
            let (raw_status, si_code, si_status) = match kind {
                ExitKind::Normal(code) => ((code & 0xff) << 8, CLD_EXITED, code & 0xff),
                ExitKind::Signal(sig) => (sig as i32, CLD_KILLED, sig as i32),
            };
            let exit_signal = parent.proc.child_exit_signal(pid).unwrap_or(SIGCHLD);
            // `SIGCHLD` ignored or `SA_NOCLDWAIT`: the kernel reaps the child itself, so no zombie
            // stays for `wait4` (which then says `ECHILD` once no child runs); `SIG_IGN` sends no signal
            let (autoreap, send_signal) = parent.proc.child_autoreap(exit_signal);
            if autoreap {
                parent.proc.discard_child(pid);
            } else {
                parent.proc.record_child_exit(pid, raw_status);
            }
            // as on Linux, the parent is told: queue its clone exit signal (`SIGCHLD` for a
            // fork). It is delivered at the parent's next syscall boundary, after a retried
            // `wait4` returns. Only the main process has no parent task (it is init).
            if send_signal {
                parent
                    .proc
                    .queue_child_exit_signal(exit_signal, pid, si_status, si_code);
            }
            parent.threads.wake_child_waiters();
            parent.threads.wake_vfork_waiters(pid);
        }
        self.tasks.remove(index);
        // the running task may sit after the removed one (a `kill`): it moves down with the table
        if self.current > index {
            self.current -= 1;
        } else if self.current >= self.tasks.len() {
            self.current = 0;
        }
        // the exiting task's descriptors just closed, which may have brought a pipe or socket in
        // another task to EOF (or its last reader away): let every blocked reader retry
        self.wake_io_waiters();
        pid
    }

    /// `get_robust_list` of a thread outside the caller's process (so never 0): the head it registered, 0 for a
    /// zombie, and `ESRCH` for no such thread. A process id names that process before a later thread elsewhere.
    fn robust_list_of(&self, tid: u32) -> Result<u64, i64> {
        self.task_index(tid)
            .and_then(|i| self.tasks[i].threads.robust_list_of(tid))
            .or_else(|| self.tasks.iter().find_map(|t| t.threads.robust_list_of(tid)))
            .or_else(|| self.tasks.iter().any(|t| t.proc.is_zombie_child(tid)).then_some(0))
            .ok_or(-ESRCH)
    }

    /// The index of the live task with this pid, if any.
    fn task_index(&self, pid: u32) -> Option<usize> {
        self.tasks.iter().position(|t| t.proc.pid == pid)
    }

    /// Resolves a `kill`/`rt_sigqueueinfo` aimed at another guest process: queues the signal on
    /// the target task and acts on it as Linux does at the target's next syscall boundary, except
    /// a default-terminate action (and `SIGKILL`, which no handler can take), which ends the
    /// target now. The syscall layer cannot see other tasks, so this is where the pid resolves:
    /// no live task and no zombie child of any task is `ESRCH`; a zombie's pid still exists, so
    /// `kill` says 0 and the signal is dropped, as on Linux.
    fn resolve_kill(&mut self, pid: u32, sig: u64, info: Option<[u8; 48]>) -> KillResolution {
        let Some(index) = self.task_index(pid) else {
            let zombie = self.tasks.iter().any(|t| t.proc.is_zombie_child(pid));
            return KillResolution::Returned(if zombie { 0 } else { -ESRCH });
        };
        if sig == 0 {
            // an existence check only
            return KillResolution::Returned(0);
        }
        if !(1..=64).contains(&sig) {
            return KillResolution::Returned(-EINVAL);
        }
        let target = &mut self.tasks[index];
        let errno = target.proc.queue_foreign_signal(sig, info);
        if errno != 0 {
            // a full real-time queue refuses `sigqueue`
            return KillResolution::Returned(errno);
        }
        match target.proc.deliver_pending() {
            // a handler is installed, the signal is blocked, or it is ignored by default: it stays
            // pending for the target's next syscall boundary
            None => KillResolution::Returned(0),
            Some(Outcome::Signalled(sig)) => {
                if index == 0 {
                    // the main process died of the signal: the run ends with the shell's status
                    KillResolution::MainDied(128 + sig as i32)
                } else {
                    // a child died of the signal: its parent reaps the signalled wait status
                    self.remove_task(index, ExitKind::Signal(sig));
                    let caller = self.tasks[self.current].proc.pid;
                    self.signal_orphans(Some(caller));
                    KillResolution::Returned(0)
                }
            }
            Some(other) => KillResolution::Panic(format!("unexpected signal outcome {other:?}")),
        }
    }

    /// `pidfd_open`: validate the pid and flags as Linux does, then allocate a pidfd in the
    /// calling process's descriptor table. Only `PIDFD_NONBLOCK` is a known flag and `pid` must be
    /// positive; the target must exist, as a live task or a zombie in any process's child list.
    fn resolve_pidfd_open(&mut self, pid: u32, flags: u32) -> Result<u32, i64> {
        if flags & !PIDFD_NONBLOCK != 0 || pid == 0 || pid > i32::MAX as u32 {
            return Err(-EINVAL);
        }
        let exists = self.task_index(pid).is_some() || self.tasks.iter().any(|t| t.proc.is_zombie_child(pid));
        if !exists {
            return Err(-ESRCH);
        }
        self.tasks[self.current].proc.alloc_pidfd(pid, flags)
    }

    /// Every task's io-blocked threads may run again and retry their call. A blocked call that still
    /// finds nothing re-blocks without waking anyone, so this cannot spin on its own.
    fn wake_io_waiters(&mut self) {
        for task in &mut self.tasks {
            task.threads.io_changed();
        }
    }

    /// The current task cloned with `CLONE_VFORK`: its calling thread sleeps until `child` execs or exits.
    fn block_on_vfork(&mut self, child: u32, cpu: &mut Cpu) -> Step {
        self.tasks[self.current].threads.block_on_vfork(child, cpu)
    }

    /// The current task exec'd: a parent sleeping in `CLONE_VFORK` on it may run again.
    fn wake_vfork_parent(&mut self) {
        let (pid, ppid) = (self.tasks[self.current].proc.pid, self.tasks[self.current].proc.ppid);
        if let Some(parent) = self.tasks.iter_mut().find(|t| t.proc.pid == ppid) {
            parent.threads.wake_vfork_waiters(pid);
        }
    }
}

/// How a task's exit is recorded for its parent: the raw Linux wait status (`code << 8` for a
/// normal exit, the signal's number for a signal death) and the parent's clone exit signal with
/// `CLD_EXITED` or `CLD_KILLED`.
enum ExitKind {
    /// The task exited normally with this code.
    Normal(i32),
    /// The task died of the default action of this signal.
    Signal(u64),
}

/// What the runner does after [`TaskTable::resolve_kill`] resolved a cross-task signal.
#[derive(Debug, PartialEq, Eq)]
enum KillResolution {
    /// The signal is pending (or the call was an existence check): the caller's `x0` gets this
    /// value and the run continues.
    Returned(i64),
    /// The target was the main process and died of the signal: the run ends with this shell
    /// status (`128 + signal`).
    MainDied(i32),
    /// An outcome the signal layer should never produce.
    Panic(String),
}

/// A program image loaded into a fresh address space with its initial stack, ready to run.
struct LoadedProgram {
    mmu: Memory,
    image: elf::Image,
    /// The first pc: the interpreter's entry when there is one, else the program's.
    start: u64,
    sp: u64,
    auxv: Vec<u8>,
}

/// Why a program image could not be loaded. The text is the `run-elf` start-up diagnosis.
enum LoadError {
    Elf(ElfError),
    InterpNeedsRoot(String),
    InterpRead {
        path: String,
        root: std::path::PathBuf,
        err: std::io::Error,
    },
    InterpLoad {
        path: String,
        err: ElfError,
    },
    Stack(ElfError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Elf(e) => write!(f, "cannot load ELF: {e}"),
            LoadError::InterpNeedsRoot(path) => write!(
                f,
                "dynamically linked: its program interpreter {path} must come from --root=DIR, a folder that contains {path}"
            ),
            LoadError::InterpRead { path, root, err } => write!(
                f,
                "cannot read the program interpreter {path} under --root={}: {err}",
                root.display()
            ),
            LoadError::InterpLoad { path, err } => write!(f, "cannot load the program interpreter {path}: {err}"),
            LoadError::Stack(e) => write!(f, "cannot build process stack: {e}"),
        }
    }
}

/// The errno an `execve` returns for a load failure, leaving the old image running.
fn exec_errno(e: &LoadError) -> i64 {
    match e {
        LoadError::Elf(_) | LoadError::InterpLoad { .. } => -ENOEXEC,
        LoadError::InterpNeedsRoot(_) | LoadError::InterpRead { .. } => -ENOENT,
        LoadError::Stack(_) => -E2BIG,
    }
}

/// Loads `elf_bytes` into a fresh address space and builds its initial stack: the start shared by a
/// run and by `execve`. A `PT_INTERP` program starts at its interpreter's entry, which must come
/// from `root`.
fn load_program(
    elf_bytes: &[u8],
    argv: &[String],
    envp: &[String],
    execfn: &str,
    root: Option<&std::path::Path>,
    deterministic: bool,
) -> Result<LoadedProgram, LoadError> {
    let layout = Layout::emulated();
    let mut mmu = Memory::new();
    let mut image = elf::load(elf_bytes, &mut mmu, &layout).map_err(LoadError::Elf)?;
    let mut start = image.entry;
    // PT_INTERP: the program interpreter (ld.so) comes from --root, runs first at its own base and starts the program
    if let Some(path) = image.interp.clone() {
        let Some(root) = root else {
            return Err(LoadError::InterpNeedsRoot(path));
        };
        let bytes = super::syscalls::read_under_root(root, &path).map_err(|err| LoadError::InterpRead {
            path: path.clone(),
            root: root.to_path_buf(),
            err,
        })?;
        let ld = elf::load_at(&bytes, &mut mmu, layout.interp_base, &layout).map_err(|err| LoadError::InterpLoad {
            path: path.clone(),
            err,
        })?;
        image.at_base = ld.base;
        start = ld.entry;
    }
    let at_random = elf::at_random_bytes(deterministic);
    let (sp, auxv) = elf::build_stack_with_auxv(&mut mmu, &layout, &image, argv, envp, execfn, at_random)
        .map_err(LoadError::Stack)?;
    if elf::executable_stack(elf_bytes) {
        let stack = layout.stack_size as usize;
        mmu.protect_range(layout.stack_bottom(), stack, crate::mmu::Permission::READ_WRITE_EXECUTE);
    }
    Ok(LoadedProgram {
        mmu,
        image,
        start,
        sp,
        auxv,
    })
}

/// `execve` in the current task: a freshly loaded image replaces its address space and the registers
/// go to the new entry. The process (pid, ppid, cwd, `--root`, files without `O_CLOEXEC`, signal mask)
/// stays; [`Process::exec_reset`] closes the rest. Only a successful load reaches the resets, so a
/// failed exec leaves every thread of the old image running, as on Linux. An error is the errno the
/// old image gets back.
fn exec_task(
    task: &mut Task,
    cpu: &mut Cpu,
    spec: ExecSpec,
    opts: &Options,
    image: &mut elf::Image,
) -> Result<(), i64> {
    let root = task.proc.host_root().map(std::path::Path::to_path_buf);
    let loaded = load_program(
        &spec.image,
        &spec.argv,
        &spec.envp,
        &spec.path,
        root.as_deref(),
        opts.deterministic,
    )
    .map_err(|e| exec_errno(&e))?;
    let brk_start = loaded.image.brk_start;
    // the old image ends here: a `CLONE_VM` parent sees what its robust locks are left as
    task.release_robust_lists();
    task.mmu.borrow_mut().publish_shared();
    task.mmu = MmuHandle::new(loaded.mmu);
    task.proc.exec_reset(brk_start, &spec.path, &spec.image, loaded.auxv);
    task.threads.exec_reset();
    // the vector length is the process's, and a new image keeps it
    let vl = cpu.regs.vl_bytes() as u16;
    cpu.regs = CpuRegisters::new();
    cpu.regs.set_vl_bytes(vl);
    cpu.regs.pc = loaded.start;
    cpu.regs.sp = loaded.sp;
    cpu.exclusive = None;
    *image = loaded.image;
    Ok(())
}

fn run_traced(
    elf_bytes: &[u8],
    argv: &[String],
    opts: &Options,
    stdin: &[u8],
    out: &mut dyn Output,
    log: &mut dyn FnMut(&str),
    mut recorder: Option<&mut crate::trace_summary::Recorder>,
) -> Report {
    // a native request never runs on another engine: it takes this path or fails
    if opts.tier == CpuTier::Native {
        return run_native_elf(elf_bytes, argv, opts, stdin, out);
    }
    let layout = Layout::emulated();
    let execfn = argv.first().map(String::as_str).unwrap_or("a.out");
    // Guest pages this thread already holds are not this run's.
    let memory_before = crate::mmu::memory::guest_bytes();
    // with `--root` and no environment, the guest gets a search path, a home and (see `add_guest_user`) a passwd and
    // a group entry where the tree has none
    let bare_root = opts.root.as_deref().filter(|_| opts.envp.is_empty());
    let envp: std::borrow::Cow<[String]> = match bare_root {
        Some(root) => vec![ROOT_PATH.into(), format!("HOME={}", super::syscalls::guest_home(root))].into(),
        None => (&opts.envp).into(),
    };
    let loaded = match load_program(elf_bytes, argv, &envp, execfn, opts.root.as_deref(), opts.deterministic) {
        Ok(loaded) => loaded,
        Err(e) => return fail(e.to_string(), EXIT_LOAD_ERROR, StopDetail::not_started(), "none", 0, 0),
    };
    let LoadedProgram {
        mut mmu,
        mut image,
        start,
        sp,
        auxv: auxv_bytes,
    } = loaded;
    let mut engine = CpuEngine::new(opts.tier);
    #[cfg(feature = "native-jit")]
    if let (CpuEngine::Tier4(tier4), Some(threshold)) = (&mut engine, opts.tier4_threshold) {
        tier4.set_threshold(threshold);
    }
    let engine_name = engine.name();
    let mut cpu = Cpu::new();
    cpu.regs.set_vl_bytes(opts.vl_bytes);
    cpu.set_linux_counter(opts.deterministic);
    cpu.regs.pc = start;
    cpu.regs.sp = sp;
    let mut proc = if opts.deterministic {
        Process::new_deterministic(image.brk_start)
    } else {
        Process::new(image.brk_start)
    };
    proc.strict_syscalls = opts.strict_syscalls;
    proc.set_auxv(auxv_bytes);
    proc.set_exe(execfn);
    proc.set_exe_image(elf_bytes);
    proc.set_stdin(stdin.to_vec());
    if let Some(dir) = &opts.root
        && let Err(e) = proc.set_host_root(dir)
    {
        let why = format!("--root={}: {e}", dir.display());
        return fail(why, EXIT_LOAD_ERROR, StopDetail::not_started(), "none", 0, 0);
    }
    if bare_root.is_some() {
        proc.add_guest_user();
    }
    if let Some(cwd) = &opts.cwd
        && let Err(why) = enter_cwd(&mut proc, &mut mmu, layout.stack_bottom(), cwd)
    {
        return fail(why, EXIT_LOAD_ERROR, StopDetail::not_started(), "none", 0, 0);
    }
    let (mut insns, mut syscalls) = (0u64, 0u64);
    let pid = proc.pid;
    let mut tasks = TaskTable::new(Task {
        mmu: MmuHandle::new(mmu),
        proc,
        threads: super::threads::Threads::new(pid),
        born_of: 0,
    })
    .with_seed(opts.seed);
    // While a trace records, the engine runs one instruction at a time; the thread quantum still counts whole slices.
    let mut quantum_used = 0usize;
    // Compiled code belongs to an address space: a fork's copy and an exec's new image have their own.
    let mut code = CodeSpaces::new(&tasks.current().mmu);
    // The process that has the CPU. By pid, not by place in the table: removing an exited task moves the others
    // into its place.
    let mut running = pid;
    // the instruction count when that process was given the CPU
    let mut since = 0u64;
    let mut debugger = match opts.gdb.map(Debugger::accept).transpose() {
        Ok(debugger) => debugger,
        Err(e) => {
            let why = format!("--gdb: {e}");
            return fail(why, EXIT_LOAD_ERROR, StopDetail::not_started(), "none", 0, 0);
        }
    };
    // Every stop breaks out with its report, so the engine counters are read in one place.
    let mut report = loop {
        tasks.report_job_events();
        // what the last call did to a socket or pipe may owe its owner a `SIGIO`
        if let Some(code) = tasks.send_io_signals() {
            let stop = SvcStop::Exited { code, pc: cpu.regs.pc };
            break svc_stop_report(stop, Some(&cpu), None, engine_name, insns, syscalls);
        }
        // a stopped process runs nothing until another one sends it SIGCONT
        if tasks.current().proc.stopped {
            if tasks.switch_to_runnable(&mut cpu) || tasks.expire_and_enter(&mut cpu) {
                continue;
            }
            break fail(
                format!("deadlock: no process can run{}", tasks.stopped_note()),
                EXIT_BUDGET,
                StopDetail::at("budget_exhausted", &cpu, cpu.regs.pc),
                engine_name,
                insns,
                syscalls,
            );
        }
        // As on Linux, a process that only computes does not keep the CPU from another that can run.
        if insns - since >= PROCESS_QUANTUM && tasks.current().proc.pid == running {
            since = insns;
            if tasks.other_task_runnable() {
                tasks.switch_to_runnable(&mut cpu);
            }
        }
        if let Err(why) = tasks.share_with(tasks.current) {
            let stop = SvcStop::Unimplemented {
                pc: cpu.regs.pc,
                nr: cpu.regs.read_x(8),
                why,
            };
            break svc_stop_report(stop, Some(&cpu), None, engine_name, insns, syscalls);
        }
        // the main process's exit ends the run; a forked child's does not
        let is_main = tasks.current == 0;
        let task = tasks.current();
        if task.proc.pid != running {
            running = task.proc.pid;
            since = insns;
        }
        // The engines find decoded and compiled code by pc alone, and two address spaces can hold different code at
        // one pc. Never let one's cached code run in another.
        code.enter(&task.mmu, &mut cpu, &mut engine);
        if insns >= opts.max_instructions {
            break fail(
                format!(
                    "instruction budget of {} exhausted at pc={:#x} (raise with --max-insns=N)",
                    opts.max_instructions, cpu.regs.pc
                ),
                EXIT_BUDGET,
                StopDetail::at("budget_exhausted", &cpu, cpu.regs.pc),
                engine_name,
                insns,
                syscalls,
            );
        }
        // Checked between slices, so a run can pass the limit by what one slice or system call adds.
        if crate::mmu::memory::guest_bytes().saturating_sub(memory_before) > max_guest_bytes() {
            break fail(
                format!(
                    "guest memory limit of {} MiB, shared by all its processes, exceeded at pc={:#x}",
                    max_guest_bytes() >> 20,
                    cpu.regs.pc
                ),
                EXIT_BUDGET,
                StopDetail::at("budget_exhausted", &cpu, cpu.regs.pc),
                engine_name,
                insns,
                syscalls,
            );
        }
        if opts.deterministic {
            cpu.counter_ticks = cpu.counter_ticks.max(insns);
        }
        task.threads.end_long_turn(&mut cpu);
        // an `alarm`/`setitimer` expiry is noticed between slices, system call or not
        task.proc.switch_thread(task.threads.current_tid());
        task.proc.set_retired_instructions(insns);
        // what the last slice or system call did may let a blocked `rt_sigtimedwait` return
        tasks.wake_signal_waiters(Some(insns));
        tasks.expire_due_waits(insns);
        let task = tasks.current();
        let expired = if task.proc.itimer_due() {
            Some(task.proc.fire_itimer())
        } else {
            task.proc.fire_cpu_timer()
        };
        let pending_action = if let Some(outcome) = expired {
            // as on Linux, an interrupted exclusive sequence has to start again
            cpu.exclusive = None;
            Some(match outcome {
                Outcome::Return(0) => {
                    // a `select` or `epoll` wait on a signalfd may now find the signal
                    if task.proc.has_signalfds() {
                        task.threads.io_changed();
                    }
                    run_raised_handlers(cpu.regs.pc, 103, &mut cpu, &mut task.mmu.borrow_mut(), &mut task.proc)
                }
                Outcome::Exit(code) => SvcAction::Stop(SvcStop::Exited { code, pc: cpu.regs.pc }),
                Outcome::Signalled(sig) => SvcAction::Stop(SvcStop::Signalled { sig, pc: cpu.regs.pc }),
                other => SvcAction::Stop(SvcStop::Panic {
                    nr: 103,
                    why: format!("unexpected signal outcome {other:?}"),
                }),
            })
        } else if task.proc.has_deliverable_signal() {
            cpu.exclusive = None;
            Some(run_raised_handlers(
                cpu.regs.pc,
                0,
                &mut cpu,
                &mut task.mmu.borrow_mut(),
                &mut task.proc,
            ))
        } else {
            None
        };
        if let Some(SvcAction::Stop(stop)) = pending_action {
            match stop {
                SvcStop::Signalled { sig, pc } if !is_main => {
                    let pid = tasks.exit_signalled(sig);
                    if tasks.enter_runnable(&mut cpu) || tasks.expire_and_enter(&mut cpu) {
                        continue;
                    }
                    break fail(
                        format!("deadlock: child process {pid} was killed by signal {sig} and no other task can run"),
                        EXIT_BUDGET,
                        StopDetail::at("budget_exhausted", &cpu, pc),
                        engine_name,
                        insns,
                        syscalls,
                    );
                }
                stop => {
                    break svc_stop_report(
                        stop,
                        Some(&cpu),
                        Some(&*task.mmu.borrow()),
                        engine_name,
                        insns,
                        syscalls,
                    );
                }
            }
        }
        // delivering a signal may have stopped the process
        if task.proc.stopped {
            continue;
        }
        let slice = task.threads.slice(opts.max_instructions - insns, &task.mmu.borrow());
        let slice = match recorder.as_ref().and_then(|r| r.skip_remaining()) {
            Some(rem) => slice.min(rem.min(usize::MAX as u64) as usize),
            None => slice,
        };
        let tracing = recorder.as_ref().is_some_and(|r| r.recording());
        if let Some(debugger) = debugger.as_mut() {
            let mut machine = Machine {
                cpu: &mut cpu,
                mmu: &mut task.mmu.borrow_mut(),
            };
            if !debugger.before_instruction(&mut machine) {
                let stop = SvcStop::Signalled {
                    sig: 9,
                    pc: cpu.regs.pc,
                };
                break svc_stop_report(stop, Some(&cpu), None, engine_name, insns, syscalls);
            }
        }
        // A `RET` must not end a thread's turn while there is another thread to switch to.
        let run = if task.threads.has_others() {
            CpuEngine::run_turn
        } else {
            CpuEngine::run_slice
        };
        // Tracing and debugging both run one instruction at a time.
        let (n, exit) = if tracing || debugger.is_some() {
            let mut rec = recorder.as_deref_mut().filter(|_| tracing);
            let pending = rec.as_mut().map(|rec| rec.pre(&cpu, &task.mmu.borrow()));
            let (n, exit) = match guarded(|| run(&mut engine, &mut cpu, &mut task.mmu.borrow_mut(), 1)) {
                Ok(r) => r,
                Err(why) => {
                    break internal_error(&why, "engine", &cpu, &task.mmu.borrow(), engine_name, insns, syscalls);
                }
            };
            if let Some((rec, pending)) = rec.zip(pending) {
                match n {
                    1 => rec.post(&cpu, pending),
                    0 => {}
                    _ => {
                        rec.abandon();
                        rec.count_unrecorded(n as u64);
                    }
                }
            }
            quantum_used += n;
            if matches!(exit, BlockExit::BudgetExceeded) && quantum_used < slice {
                insns += n as u64;
                task.proc.ran(n);
                continue;
            }
            (n, exit)
        } else {
            let (n, exit) = match guarded(|| run(&mut engine, &mut cpu, &mut task.mmu.borrow_mut(), slice)) {
                Ok(r) => r,
                Err(why) => {
                    break internal_error(&why, "engine", &cpu, &task.mmu.borrow(), engine_name, insns, syscalls);
                }
            };
            if let Some(rec) = recorder.as_deref_mut() {
                rec.count_unrecorded(n as u64);
            }
            (n, exit)
        };
        quantum_used = 0;
        insns += n as u64;
        task.threads.count_turn(n);
        task.proc.ran(n);
        match exit {
            BlockExit::Svc { svc_id } => {
                task.proc.set_retired_instructions(insns);
                // the call's number and options, read before the result overwrites `x0`
                let nr = cpu.regs.read_x(8);
                let args = [
                    cpu.regs.read_x(0),
                    cpu.regs.read_x(1),
                    cpu.regs.read_x(2),
                    cpu.regs.read_x(3),
                ];
                let tid_before = task.threads.current_tid();
                let trace: Option<&mut dyn FnMut(&str)> = if opts.trace_syscalls { Some(log) } else { None };
                let next_pid = tasks.next_pid;
                let beside = tasks.tasks.len() > 1 || tasks.current().threads.has_others();
                let task = tasks.current();
                task.proc.beside = beside;
                task.threads.raise_next_tid(next_pid);
                // Bound first, not matched on directly: the address-space borrow must end before an
                // arm forks, execs or exits (a CLONE_VM child borrows the same address space).
                let action = handle_svc(
                    svc_id,
                    &mut cpu,
                    &mut task.mmu.borrow_mut(),
                    &mut task.proc,
                    &mut task.threads,
                    out,
                    &mut syscalls,
                    trace,
                );
                let next_tid = task.threads.next_tid();
                tasks.next_pid = tasks.next_pid.max(next_tid);
                tasks.orphan_ended_threads();
                // a futex wake, or a thread that exits, may have waiters in other processes
                let action = match (action, tasks.wake_elsewhere(tasks.current)) {
                    (SvcAction::WakeElsewhere { woken, .. }, Ok(more)) => {
                        if opts.trace_syscalls && more > 0 {
                            log(&format!("futex: {more} more woken in other processes"));
                        }
                        cpu.regs.write_x(0, woken as u64 + u64::from(more));
                        SvcAction::Continue
                    }
                    (SvcAction::WakeElsewhere { pc, nr, .. }, Err(why)) => {
                        SvcAction::Stop(SvcStop::Unimplemented { pc, nr, why })
                    }
                    // the other wakes are of one waiter a lock, which cannot fail
                    (action, _) => action,
                };
                let task = tasks.current();
                match action {
                    SvcAction::Continue => {
                        // a guest that polls for another process (`wait4` with `WNOHANG`, `sched_yield`,
                        // a sleep, a `poll` that found nothing) lets it run: tasks otherwise switch only when one blocks or exits, so
                        // a poll loop would spin until the budget ran out with the child never running
                        let ret = cpu.regs.read_x(0);
                        // a non-blocking signalfd read that found nothing is a poll, as a zero-timeout
                        // `rt_sigtimedwait` is
                        let empty_signalfd = matches!(nr, SYS_READ | SYS_READV | SYS_PREADV2)
                            && ret == (-EAGAIN) as u64
                            && task.proc.is_signalfd(args[0]);
                        let polled = empty_signalfd
                            || is_poll_for_other_task(nr, args, ret)
                                && (nr != SYS_WAITID || ret != 0 || waitid_found_nothing(&task.mmu.borrow(), args[2]));
                        // (a thread switch inside the call has already been the yield)
                        let switched = task.threads.current_tid() != tid_before;
                        let waited = task.threads.is_io_blocked(tid_before);
                        let wrote_part = std::mem::take(&mut task.proc.wrote_part);
                        // a sleep that waited has had its turn: handing over again could give the CPU to a
                        // process that only computes and so never gives it back
                        let slept = std::mem::take(&mut task.proc.slept);
                        if polled && !switched && !slept {
                            // every system call starts a new slice, so a zero-timeout wait loop is never
                            // preempted: a sibling thread that may send the signal gets a turn here
                            if empty_signalfd
                                || matches!(nr, SYS_RT_SIGTIMEDWAIT | SYS_PPOLL | SYS_PSELECT6 | SYS_EPOLL_PWAIT)
                            {
                                task.threads.preempt(&mut cpu);
                            }
                            if tasks.other_task_runnable() {
                                tasks.switch_to_runnable(&mut cpu);
                            }
                        }
                        // the call may have written to or closed a pipe or socket that a blocked
                        // reader in another task waits on (its own task's waiters already woke inside). A call
                        // that only began to wait did neither: waking for it has waiting threads take turns for
                        // ever, and their timeouts never run out. A write that put some bytes in before waiting did write
                        if wrote_part || !(switched && waited) {
                            tasks.wake_io_waiters();
                        }
                        continue;
                    }
                    SvcAction::Forked(spec) => {
                        // a failed fork returns its errno to the parent, which keeps running
                        match tasks.fork_current(&mut cpu, spec) {
                            Err(e) => cpu.regs.write_x(0, e as u64),
                            // CLONE_VFORK (vfork, posix_spawn): the parent sleeps until the child execs or exits
                            Ok(pid) if spec.is_vfork() => {
                                let step = tasks.block_on_vfork(pid, &mut cpu);
                                if matches!(step, Step::Deadlock(_))
                                    && !tasks.switch_to_runnable(&mut cpu)
                                    && !tasks.expire_and_enter(&mut cpu)
                                {
                                    // the new child is runnable, so this cannot happen; never spin silently
                                    break fail(
                                        "deadlock: the vfork parent is blocked and no task can run".into(),
                                        EXIT_BUDGET,
                                        StopDetail::at("budget_exhausted", &cpu, cpu.regs.pc),
                                        engine_name,
                                        insns,
                                        syscalls,
                                    );
                                }
                            }
                            Ok(_) => {}
                        }
                        continue;
                    }
                    SvcAction::Exec(spec) => {
                        // a failed exec returns its errno and the old image keeps running, as on Linux
                        let (pid, me) = (task.proc.pid, task.threads.current_tid());
                        match exec_task(task, &mut cpu, spec, opts, &mut image) {
                            Ok(()) => {
                                tasks.orphan_by_exec(pid, me);
                                // the robust lists' wakes reach other processes
                                let _ = tasks.wake_elsewhere(tasks.current);
                                // a vfork child that execs releases its sleeping parent, as on Linux
                                tasks.wake_vfork_parent();
                                // the exec closed the task's cloexec descriptors, which may have
                                // brought a pipe or socket in another task to EOF
                                tasks.wake_io_waiters();
                                continue;
                            }
                            Err(errno) => {
                                cpu.regs.write_x(0, errno as u64);
                                continue;
                            }
                        }
                    }
                    SvcAction::Blocked { pc, why } => {
                        // a call that stopped the process too: the top of the loop takes it from here
                        if tasks.current().proc.stopped {
                            continue;
                        }
                        if std::mem::take(&mut tasks.current().proc.wrote_part) {
                            tasks.wake_io_waiters();
                        }
                        if tasks.switch_to_runnable(&mut cpu) {
                            continue;
                        }
                        // no task can run: timed waits expire before the run is called deadlocked
                        if tasks.expire_and_enter(&mut cpu) {
                            continue;
                        }
                        // nothing else can run: same deadlock stop as before fork existed
                        let why = format!("{why}{}", tasks.stopped_note());
                        break svc_stop_report(
                            SvcStop::Budget { pc, why },
                            Some(&cpu),
                            None,
                            engine_name,
                            insns,
                            syscalls,
                        );
                    }
                    SvcAction::Kill { pid, sig, info } => {
                        // a signal aimed at another guest process: the runner resolves the pid
                        // against the task table (the syscall layer only sees its own task), as it
                        // does for fork and exec. `cpu.regs.pc` still points past the `svc`.
                        let svc_pc = cpu.regs.pc.wrapping_sub(4);
                        match tasks.resolve_kill(pid, sig, info) {
                            KillResolution::Returned(v) => {
                                cpu.regs.write_x(0, v as u64);
                                // the signal may have made another task's signalfd readable for a
                                // `select` or `epoll` wait
                                if tasks.current().proc.has_signalfds() {
                                    tasks.wake_io_waiters();
                                }
                                // `kill(pid, 0)` finding the process is a liveness poll: let it run
                                if sig == 0 && v == 0 && tasks.other_task_runnable() {
                                    tasks.switch_to_runnable(&mut cpu);
                                }
                                continue;
                            }
                            KillResolution::MainDied(status) => {
                                // the main process died of the signal: the run ends with the
                                // shell's status, as a fatal signal of the guest itself does
                                break svc_stop_report(
                                    SvcStop::Exited {
                                        code: status,
                                        pc: svc_pc,
                                    },
                                    Some(&cpu),
                                    None,
                                    engine_name,
                                    insns,
                                    syscalls,
                                );
                            }
                            KillResolution::Panic(why) => {
                                break svc_stop_report(
                                    SvcStop::Panic {
                                        nr: u64::from(pid),
                                        why,
                                    },
                                    Some(&cpu),
                                    None,
                                    engine_name,
                                    insns,
                                    syscalls,
                                );
                            }
                        }
                    }
                    SvcAction::WakeElsewhere { .. } => unreachable!("turned into a result above"),
                    SvcAction::PiOwnerElsewhere { pc, tid, try_only } => {
                        let alive = tasks.tasks.iter().any(|t| t.threads.is_live(u64::from(tid)));
                        if alive && !try_only {
                            let why = "a PI futex held by a thread of another guest process".into();
                            let stop = SvcStop::Unimplemented { pc, nr: SYS_FUTEX, why };
                            break svc_stop_report(stop, Some(&cpu), None, engine_name, insns, syscalls);
                        }
                        cpu.regs.write_x(0, -(if alive { EAGAIN } else { ESRCH }) as u64);
                        continue;
                    }
                    SvcAction::SetOwner { fd, owner } => {
                        let ret = tasks.set_owner(fd, owner);
                        cpu.regs.write_x(0, ret as u64);
                        continue;
                    }
                    SvcAction::RobustList { tid, head_ptr, len_ptr } => {
                        let ret = match tasks.robust_list_of(tid) {
                            Ok(head) => put_robust_list(head, head_ptr, len_ptr, &mut tasks.current().mmu.borrow_mut()),
                            Err(e) => e,
                        };
                        cpu.regs.write_x(0, ret as u64);
                        continue;
                    }
                    SvcAction::PidFdOpen { pid, flags } => {
                        // pidfd_open: validate the PID exists in the task table and allocate a pidfd
                        match tasks.resolve_pidfd_open(pid, flags) {
                            Ok(fd) => cpu.regs.write_x(0, fd as u64),
                            Err(e) => cpu.regs.write_x(0, e as u64),
                        }
                        continue;
                    }
                    SvcAction::Stop(SvcStop::Exited { code, pc }) if !is_main => {
                        let pid = tasks.exit_current(code);
                        if tasks.enter_runnable(&mut cpu) || tasks.expire_and_enter(&mut cpu) {
                            continue;
                        }
                        break fail(
                            format!(
                                "deadlock: child process {pid} exited with status {code} and no other task can run"
                            ),
                            EXIT_BUDGET,
                            StopDetail::at("budget_exhausted", &cpu, pc),
                            engine_name,
                            insns,
                            syscalls,
                        );
                    }
                    SvcAction::Stop(SvcStop::Signalled { sig, pc }) if !is_main => {
                        // a child that died of a signal: its parent reaps the signalled wait
                        // status, and another task may run
                        let pid = tasks.exit_signalled(sig);
                        if tasks.enter_runnable(&mut cpu) || tasks.expire_and_enter(&mut cpu) {
                            continue;
                        }
                        break fail(
                            format!(
                                "deadlock: child process {pid} was killed by signal {sig} and no other task can run"
                            ),
                            EXIT_BUDGET,
                            StopDetail::at("budget_exhausted", &cpu, pc),
                            engine_name,
                            insns,
                            syscalls,
                        );
                    }
                    SvcAction::Stop(stop) => {
                        break svc_stop_report(
                            stop,
                            Some(&cpu),
                            Some(&*task.mmu.borrow()),
                            engine_name,
                            insns,
                            syscalls,
                        );
                    }
                }
            }
            BlockExit::Fault { pc } => {
                let delivery = task.proc.deliver_fault(&mut cpu, &mut task.mmu.borrow_mut(), pc);
                if matches!(delivery, SyncFault::Delivered) {
                    continue;
                }
                let (diagnosis, detail) = diagnose_fault(&mut cpu, &mut task.mmu.borrow_mut(), pc, &image.symbols);
                if let Some(debugger) = debugger.as_mut() {
                    let signal = match delivery {
                        SyncFault::Fatal(sig) => sig as u8,
                        _ if detail.stop_kind == "unimplemented_insn" => 4,
                        _ => 11,
                    };
                    let mut machine = Machine {
                        cpu: &mut cpu,
                        mmu: &mut task.mmu.borrow_mut(),
                    };
                    debugger.fault(&mut machine, signal);
                }
                if let SyncFault::Fatal(sig) = delivery {
                    // Default action of a forced SIGILL/SIGBUS: the process dies of the signal, which a shell
                    // reports as 128 + signal. The diagnosis still names the instruction or register.
                    let name = if sig == 4 {
                        "SIGILL (illegal instruction)"
                    } else {
                        "SIGBUS (bus error)"
                    };
                    break fail(
                        format!("guest terminated by {name}: {diagnosis}"),
                        128 + sig,
                        detail,
                        engine_name,
                        insns,
                        syscalls,
                    );
                }
                break fail(diagnosis, EXIT_FAULT, detail, engine_name, insns, syscalls);
            }
            // the slice ran out: the next runnable thread gets the CPU
            _ => task.threads.preempt(&mut cpu),
        }
    };
    if let Some((native, fallback)) = engine.tier4_counters() {
        report.insns_native = Some(native);
        report.insns_fallback = Some(fallback);
    }
    report.tier4_fallback_hist = engine.tier4_fallback_histogram();
    if let Some(debugger) = debugger.as_mut() {
        debugger.finished(report.exit_status() as u8);
    }
    report
}

/// The guest as the debugger sees it: the thread that runs next.
struct Machine<'a> {
    cpu: &'a mut Cpu,
    mmu: &'a mut Memory,
}

impl Target for Machine<'_> {
    fn pc(&self) -> u64 {
        self.cpu.regs.pc
    }

    fn read_register(&self, number: usize) -> Option<Vec<u8>> {
        let regs = &self.cpu.regs;
        Some(match number {
            0..=30 => regs.x[number].to_le_bytes().to_vec(),
            31 => regs.sp.to_le_bytes().to_vec(),
            32 => regs.pc.to_le_bytes().to_vec(),
            33 => regs.pstate.to_bits().to_le_bytes().to_vec(),
            34..=65 => regs.v[number - 34].to_le_bytes().to_vec(),
            66 => regs.fpsr.to_le_bytes().to_vec(),
            67 => regs.fpcr.to_le_bytes().to_vec(),
            _ => return None,
        })
    }

    fn write_register(&mut self, number: usize, value: &[u8]) -> bool {
        let regs = &mut self.cpu.regs;
        let long = || value.try_into().ok().map(u64::from_le_bytes);
        let word = || value.try_into().ok().map(u32::from_le_bytes);
        let done = match number {
            0..=30 => long().map(|v| regs.x[number] = v),
            31 => long().map(|v| regs.sp = v),
            32 => long().map(|v| regs.pc = v),
            33 => word().map(|v| {
                regs.pstate.n = v & (1 << 31) != 0;
                regs.pstate.z = v & (1 << 30) != 0;
                regs.pstate.c = v & (1 << 29) != 0;
                regs.pstate.v = v & (1 << 28) != 0;
            }),
            34..=65 => value
                .try_into()
                .ok()
                .map(|v| regs.v[number - 34] = u128::from_le_bytes(v)),
            66 => word().map(|v| regs.fpsr = v & crate::cpu::registers::FPSR_MASK),
            67 => word().map(|v| regs.fpcr = v),
            _ => None,
        };
        done.is_some()
    }

    fn read_memory(&self, address: u64, len: usize) -> Option<Vec<u8>> {
        let mut data = vec![0; len];
        self.mmu.read_bytes(address, &mut data).ok().map(|()| data)
    }

    fn write_memory(&mut self, address: u64, data: &[u8]) -> bool {
        self.mmu.write_bytes(address, data).is_ok()
    }
}

/// Whether a finished system call is a poll the guest may repeat while it waits for another process: a
/// `wait4` or `waitid` with `WNOHANG` that found nothing to reap (`wait4` returned 0; `waitid` also returns
/// 0 on a reap, so the caller checks its `siginfo` with [`waitid_found_nothing`]), `sched_yield`, an
/// `rt_sigtimedwait` that returned `EAGAIN` (a zero-timeout poll, or a wait that timed out), a
/// `ppoll`, `pselect6` or `epoll_pwait` that found nothing without waiting for it, or a
/// sleep that completed. (A `kill(pid, 0)` liveness probe of another process yields where the runner
/// resolves the pid.) Linux gives the CPU
/// to a runnable process on each of these. `args` is `x0..x3` as the call was made; `result` is `x0` after.
fn is_poll_for_other_task(nr: u64, args: [u64; 4], result: u64) -> bool {
    match nr {
        SYS_WAIT4 => args[2] & u64::from(WNOHANG) != 0 && result == 0,
        SYS_WAITID => {
            (args[3] & u64::from(WNOHANG) != 0 && result == 0) || (args[0] as u32 == 3 && result == (-EAGAIN) as u64)
        }
        SYS_SCHED_YIELD | SYS_NANOSLEEP | SYS_CLOCK_NANOSLEEP => result == 0,
        SYS_RT_SIGTIMEDWAIT => result == (-EAGAIN) as u64,
        SYS_PPOLL | SYS_PSELECT6 | SYS_EPOLL_PWAIT => result == 0,
        _ => false,
    }
}

/// Whether a `waitid(WNOHANG)` that returned 0 reaped nothing: Linux zeroes `si_pid` (offset 16 of the
/// `siginfo`) when no child was ready. An unreadable or null `infop` counts as nothing found.
fn waitid_found_nothing(mmu: &Memory, infop: u64) -> bool {
    infop == 0 || mmu.peek_u32(infop + 16).is_none_or(|pid| pid == 0)
}

/// Re-steps the faulting instruction on the interpreter to learn why it failed. Registers are captured
/// first; the program is being stopped anyway, so the state the re-step disturbs does not matter.
fn diagnose_fault(cpu: &mut Cpu, mmu: &mut Memory, pc: u64, symbols: &elf::SymbolTable) -> (String, StopDetail) {
    let mut detail = StopDetail::at("cpu_error", cpu, pc);
    let lr = cpu.regs.read_x(30);
    let fp = cpu.regs.read_x(29);
    detail.fault_symbol = symbols.resolve(pc);
    detail.backtrace = run_report::format_backtrace(pc, lr, fp, mmu, |addr| symbols.resolve(addr));
    let word = mmu.peek_u32(pc);
    let word_text = match word {
        Some(w) => format!("instruction word {w:#010x}"),
        None => "unreadable instruction word".to_string(),
    };
    cpu.regs.pc = pc;
    let reason = match cpu.step(mmu) {
        Err(e) => {
            match &e {
                CpuError::UnimplementedInstruction { raw, .. } => {
                    detail.stop_kind = "unimplemented_insn";
                    detail.opcode = Some(*raw);
                }
                CpuError::Memory(m) => {
                    detail.stop_kind = "memory_fault";
                    detail.fault_addr = Some(m.addr());
                }
                CpuError::Breakpoint { .. }
                | CpuError::Undefined { .. }
                | CpuError::BranchTarget { .. }
                | CpuError::IllegalSystemRegister { .. } => {}
            }
            e.to_string()
        }
        Ok(StepResult::Halt(m)) => {
            detail.stop_kind = "cpu_halted";
            format!("CPU halted: {m}")
        }
        Ok(_) => "engine faulted but the interpreter executes it (engine disagreement; try --cpu=tier3)".to_string(),
    };
    let loc = match &detail.fault_symbol {
        Some(sym) => format!("pc={pc:#x} ({sym})"),
        None => format!("pc={pc:#x}"),
    };
    (format!("fault at {loc}, {word_text}: {reason}"), detail)
}

/// Writes guest fd 1 and 2 to the host's stdout and stderr. While `--report-json=-` owns stdout, guest fd 1 goes
/// to stderr too, so stdout is only the JSON report.
pub struct HostOutput;

impl Output for HostOutput {
    fn write(&mut self, fd: u64, data: &[u8]) {
        use std::io::Write;
        if fd == 2 || crate::run_report::is_stdout_report() {
            let _ = std::io::stderr().write_all(data);
        } else {
            let mut so = std::io::stdout();
            let _ = so.write_all(data);
            let _ = so.flush();
        }
    }
}

/// `--host-cwd`: moves the new process to guest directory `cwd` with its own `chdir` system call, so the same rules
/// apply as for the program. The path is passed in the unused bottom of the stack at `scratch`, zeroed afterwards.
fn enter_cwd(proc: &mut Process, mmu: &mut Memory, scratch: u64, cwd: &str) -> Result<(), String> {
    const SYS_CHDIR: u64 = 49;
    let mut path = cwd.as_bytes().to_vec();
    path.push(0);
    let refused = |e: &dyn std::fmt::Display| format!("--host-cwd: the guest cannot enter {cwd}: {e}");
    mmu.write_bytes(scratch, &path).map_err(|e| refused(&e))?;
    let outcome = proc.dispatch(SYS_CHDIR, [scratch, 0, 0, 0, 0, 0], mmu, &mut HostOutput);
    mmu.write_bytes(scratch, &vec![0; path.len()])
        .map_err(|e| refused(&e))?;
    match outcome {
        Outcome::Return(0) => Ok(()),
        _ => Err(refused(
            &"it is not a directory the guest can see (/tmp and /var/tmp are the guest's private scratch area)",
        )),
    }
}

/// `--inherit-env`: the host environment (`vars`) as `NAME=value` strings (names or values that are not UTF-8 are
/// skipped), with `TMPDIR` forced to `/tmp`, the one writable directory the guest has.
pub(super) fn inherited_env(vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>) -> Vec<String> {
    let mut env: Vec<String> = vars
        .filter_map(|(k, v)| Some(format!("{}={}", k.to_str()?, v.to_str()?)))
        .filter(|kv| !kv.starts_with("TMPDIR="))
        .collect();
    env.push("TMPDIR=/tmp".to_string());
    env
}

/// `--host-cwd`: the guest path of the canonical host working directory. The guest sees `--root` as `/`, so the
/// path is the host path made relative to the canonical root (the host path itself for `--root=/`). Errors when
/// there is no `--root` or the working directory is not inside it.
fn host_cwd_in_root(root: Option<&std::path::Path>) -> Result<String, String> {
    let root = root.ok_or("needs --root=DIR, the folder that contains the working directory")?;
    let root = root
        .canonicalize()
        .map_err(|e| format!("--root={}: {e}", root.display()))?;
    let cwd = std::env::current_dir()
        .and_then(|d| d.canonicalize())
        .map_err(|e| format!("cannot read the working directory: {e}"))?;
    let rel = cwd.strip_prefix(&root).map_err(|_| {
        format!(
            "the working directory {} is not inside --root={}",
            cwd.display(),
            root.display()
        )
    })?;
    let rel = rel.to_str().ok_or("the working directory path is not UTF-8")?;
    Ok(format!("/{}", rel.replace(std::path::MAIN_SEPARATOR, "/")))
}

/// The program's `argv[0]`: `path` as given, or, when `--root` holds the program, the name the guest knows it by, so
/// that it can start itself again. A symlink keeps its own name. `--root=/` shows the guest host paths as they are.
fn program_name(path: &str, root: Option<&std::path::Path>) -> String {
    let inside = || {
        let root = root?.canonicalize().ok().filter(|r| r.parent().is_some())?;
        let path = std::path::Path::new(path);
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
        let full = dir
            .unwrap_or(std::path::Path::new("."))
            .canonicalize()
            .ok()?
            .join(path.file_name()?);
        let rel = full.strip_prefix(&root).ok()?.to_str()?;
        Some(format!("/{}", rel.replace(std::path::MAIN_SEPARATOR, "/")))
    };
    inside().unwrap_or_else(|| path.to_string())
}

const RUN_ELF_USAGE: &str = "usage: ounce-core run-elf <aarch64-linux-ELF> [--cpu=interpreter|tier3|tier4|native] [--max-insns=N] [--trace-syscalls] [--deterministic] [--seed=N] [--dump-regs] [--report-json=<path>] [--stdin[=<path>]] [--root=<dir>] [--inherit-env] [--host-cwd] [--strict-syscalls] [--gdb=PORT] [--sve-vl=128|256] [-- args...]";

/// `--stdin` holds the whole input in memory, so it has a limit.
const MAX_STDIN_BYTES: u64 = 64 << 20;

/// All of `source`, or an error. A guest given only the first part of its input would report success on it.
fn read_stdin(source: impl std::io::Read) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    source
        .take(MAX_STDIN_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_STDIN_BYTES {
        return Err(format!("the input is over the {} MiB limit", MAX_STDIN_BYTES >> 20));
    }
    Ok(bytes)
}

/// A line of the report on stderr. A reader that has gone away (`2>&1 | head`) must not turn the
/// guest's exit status into a panic, so a failed write is dropped.
macro_rules! report_line {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

/// Where `run-elf` translates a Tier-4 block. Translating costs more than it saves on a block that runs a few hundred
/// times, and a cold block runs on Tier-3 meanwhile.
const TIER4_RUN_THRESHOLD: u32 = 1024;

/// `OUNCE_TIER4_THRESHOLD`, for checks that need short guests to reach the compiler, else `TIER4_RUN_THRESHOLD`.
fn tier4_run_threshold() -> u32 {
    let Ok(value) = std::env::var("OUNCE_TIER4_THRESHOLD") else {
        return TIER4_RUN_THRESHOLD;
    };
    value.parse().unwrap_or_else(|_| {
        report_line!("[run-elf] OUNCE_TIER4_THRESHOLD={value:?} is not a number; using {TIER4_RUN_THRESHOLD}");
        TIER4_RUN_THRESHOLD
    })
}

/// For a child `run-elf` that compares engines (`diverge`, `lab`): translate where the engine does by default, so that a
/// short program still runs compiled code under Tier-4, unless the caller chose a count.
pub(crate) fn compare_compiled_code(command: &mut std::process::Command) {
    if std::env::var_os("OUNCE_TIER4_THRESHOLD").is_none() {
        command.env("OUNCE_TIER4_THRESHOLD", "64");
    }
}

/// CLI entry: `args` are everything after `run-elf`. Returns the process exit status.
pub fn cli(args: &[String]) -> i32 {
    let mut opts = Options {
        tier: CpuTier::from_env(),
        tier4_threshold: Some(tier4_run_threshold()),
        ..Options::default()
    };
    let mut dump_regs = false;
    let mut inherit_env = false;
    let mut host_cwd = false;
    let mut max_insns_given = false;
    let mut stdin_bytes = Vec::new();
    let mut path: Option<&String> = None;
    let mut guest: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            if path.is_none() {
                if i + 1 < args.len() {
                    path = Some(&args[i + 1]);
                    guest.extend(args[i + 2..].iter().cloned());
                }
                break;
            } else {
                guest.extend(args[i + 1..].iter().cloned());
                break;
            }
        } else if let Some(v) = a.strip_prefix("--max-insns=") {
            match v.replace('_', "").parse() {
                Ok(n) => {
                    opts.max_instructions = n;
                    max_insns_given = true;
                }
                Err(_) => {
                    eprintln!("run-elf: bad --max-insns value '{v}'");
                    return 2;
                }
            }
        } else if a == "--help" || a == "-h" {
            println!("{RUN_ELF_USAGE}");
            return 0;
        } else if let Some(dir) = a.strip_prefix("--root=") {
            opts.root = Some(std::path::PathBuf::from(dir));
        } else if a == "--inherit-env" {
            inherit_env = true;
        } else if a == "--host-cwd" {
            host_cwd = true;
        } else if a == "--strict-syscalls" {
            opts.strict_syscalls = true;
        } else if let Some(v) = a.strip_prefix("--seed=") {
            match v.parse() {
                Ok(n) => opts.seed = Some(n),
                Err(_) => {
                    eprintln!("run-elf: bad --seed value '{v}' (a decimal u64)");
                    return 2;
                }
            }
        } else if let Some(v) = a.strip_prefix("--gdb=") {
            match v.parse() {
                Ok(port) => opts.gdb = Some(port),
                Err(_) => {
                    eprintln!("run-elf: bad --gdb value '{v}' (a TCP port, 0 for any free one)");
                    return 2;
                }
            }
        } else if let Some(v) = a.strip_prefix("--sve-vl=") {
            opts.vl_bytes = match v {
                "128" => VL_BYTES_128,
                "256" => VL_BYTES_256,
                _ => {
                    eprintln!("run-elf: bad --sve-vl value '{v}' (128 or 256)");
                    return 2;
                }
            };
        } else if a == "--deterministic" {
            opts.deterministic = true;
        } else if a == "--trace-syscalls" {
            opts.trace_syscalls = true;
        } else if a == "--dump-regs" {
            dump_regs = true;
        } else if a == "--stdin" || a == "--stdin=-" {
            stdin_bytes = match read_stdin(std::io::stdin().lock()) {
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("run-elf: failed to read stdin: {e}");
                    return 2;
                }
            };
        } else if let Some(p) = a.strip_prefix("--stdin=") {
            let f = match std::fs::File::open(p) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("run-elf: failed to open stdin file '{p}': {e}");
                    return 2;
                }
            };
            stdin_bytes = match read_stdin(f) {
                Ok(bytes) => bytes,
                Err(e) => {
                    eprintln!("run-elf: failed to read stdin file '{p}': {e}");
                    return 2;
                }
            };
        } else if a.starts_with("--") && path.is_none() {
            eprintln!("run-elf: unknown option '{a}'");
            return 2;
        } else if path.is_none() {
            path = Some(a);
        } else {
            eprintln!("run-elf: unexpected argument '{a}' (guest arguments go after `--`)");
            return 2;
        }
        i += 1;
    }
    let Some(path) = path else {
        eprintln!("{RUN_ELF_USAGE}");
        return 2;
    };
    if opts.gdb.is_some() {
        if let Some(tier) = CpuTier::explicit().filter(|t| *t != CpuTier::Interpreter) {
            eprintln!("run-elf: --gdb runs on the interpreter; drop --cpu={tier:?} / OUNCE_CPU or use interpreter");
            return 2;
        }
        opts.tier = CpuTier::Interpreter;
    }
    // the compiled engines and native execution only know the 128-bit vector
    if opts.vl_bytes != VL_BYTES_128 {
        if let Some(tier) = CpuTier::explicit().filter(|t| *t != CpuTier::Interpreter) {
            eprintln!(
                "run-elf: --sve-vl=256 runs on the interpreter; drop --cpu={tier:?} / OUNCE_CPU or use interpreter"
            );
            return 2;
        }
        opts.tier = CpuTier::Interpreter;
    }
    if opts.tier == CpuTier::Native {
        // the native engine counts no instructions and has no deterministic clock, root or tracing
        let trace_summary = std::env::var("OUNCE_TRACE_SUMMARY").is_ok_and(|v| !v.is_empty());
        for (flag, given) in [
            ("--root", opts.root.is_some()),
            ("--inherit-env", inherit_env),
            ("--host-cwd", host_cwd),
            ("--deterministic", opts.deterministic),
            ("--seed", opts.seed.is_some()),
            ("--max-insns", max_insns_given),
            ("--trace-syscalls", opts.trace_syscalls),
            ("--dump-regs", dump_regs),
            ("OUNCE_TRACE_SUMMARY", trace_summary),
        ] {
            if given {
                eprintln!("run-elf: --cpu=native does not support {flag}");
                return 2;
            }
        }
    }
    if inherit_env {
        opts.envp = inherited_env(std::env::vars_os());
    }
    if host_cwd {
        match host_cwd_in_root(opts.root.as_deref()) {
            Ok(cwd) => opts.cwd = Some(cwd),
            Err(e) => {
                eprintln!("run-elf: --host-cwd: {e}");
                return 2;
            }
        }
    }
    let report = match std::fs::read(path) {
        Ok(bytes) => {
            let mut argv = vec![program_name(path, opts.root.as_deref())];
            argv.extend(guest);
            run_with_stdin(&bytes, &argv, &opts, &stdin_bytes, &mut HostOutput, &mut |l| {
                report_line!("[run-elf] {l}")
            })
        }
        Err(e) => fail(
            format!("cannot read {path}: {e}"),
            EXIT_LOAD_ERROR,
            StopDetail::not_started(),
            "none",
            0,
            0,
        ),
    };
    let instructions = if report.engine == NATIVE_ENGINE {
        "n/a".to_string()
    } else {
        report.instructions.to_string()
    };
    report_line!(
        "[run-elf] engine={} instructions={instructions} syscalls={}",
        report.engine,
        report.syscalls
    );
    if let Some(hist) = &report.tier4_fallback_hist {
        let native = report.insns_native.unwrap_or(0);
        let fallback = report.insns_fallback.unwrap_or(0);
        report_line!("[run-elf] tier4-fallback-histogram (native={native} fallback={fallback}):");
        for &(name, events, insns) in hist {
            let pct = if fallback > 0 {
                (insns as f64) * 100.0 / (fallback as f64)
            } else {
                0.0
            };
            report_line!("  {name}: events={events} insns={insns} ({pct:.2}%)");
        }
    }
    if let Stop::Failed { diagnosis, .. } = &report.stop {
        report_line!("run-elf: DIAGNOSIS: {diagnosis}");
    }
    if dump_regs {
        report_line!("[run-elf] {}", describe_regs(report.detail.regs));
    }
    run_report::write_if_configured(&report.to_run_report(opts.tier));
    report.exit_status()
}

#[cfg(all(test, feature = "nce"))]
mod native_tests {
    use super::super::native::NativeError as E;
    use super::*;
    use std::time::Duration;

    #[test]
    fn native_errors_map_to_the_stop_kinds_and_statuses_of_the_other_engines() {
        let cases = [
            (E::Load("x".into()), 72, "loader_error", None, None, None),
            (E::Setup("x".into()), 72, "loader_error", None, None, None),
            (
                E::Fault {
                    pc: 8,
                    signal: 11,
                    addr: 16,
                },
                71,
                "memory_fault",
                Some(8),
                Some(16),
                None,
            ),
            (
                E::Fault {
                    pc: 8,
                    signal: 7,
                    addr: 16,
                },
                71,
                "memory_fault",
                Some(8),
                Some(16),
                None,
            ),
            (
                E::Fault {
                    pc: 8,
                    signal: 4,
                    addr: 8,
                },
                71,
                "unimplemented_insn",
                Some(8),
                Some(8),
                None,
            ),
            (
                E::Stalled {
                    pc: 8,
                    after: Duration::from_secs(5),
                },
                73,
                "budget_exhausted",
                Some(8),
                None,
                None,
            ),
            (
                E::Budget { pc: 8, why: "x".into() },
                73,
                "budget_exhausted",
                Some(8),
                None,
                None,
            ),
            (
                E::UnhandledSvc { pc: 8, id: 5 },
                70,
                "unhandled_svc",
                Some(8),
                None,
                Some(5),
            ),
            (
                E::Unimplemented {
                    pc: 8,
                    nr: 9999,
                    why: "x".into(),
                },
                70,
                "unhandled_svc",
                Some(8),
                None,
                Some(9999),
            ),
            (E::BadSigreturn { pc: 8 }, 71, "cpu_error", Some(8), None, None),
            (E::Engine("x".into()), 71, "cpu_error", None, None, None),
        ];
        for (e, status, kind, pc, fault_addr, svc_id) in cases {
            let (got, d) = native_failure(&e);
            assert_eq!(
                (got, d.stop_kind, d.pc, d.fault_addr, d.svc_id),
                (status, kind, pc, fault_addr, svc_id),
                "{e:?}"
            );
            assert!(d.regs.is_none(), "{e:?}: the registers live in the engine");
        }
    }
}

#[cfg(test)]
mod svc_stop_tests {
    use super::*;

    #[test]
    fn svc_stop_report_matches_with_and_without_cpu_state() {
        let cpu = Cpu::new();
        let mmu = Memory::new();
        let stops = [
            SvcStop::UnhandledSvc { pc: 0x1000, id: 5 },
            SvcStop::Unimplemented {
                pc: 0x1004,
                nr: 9999,
                why: "missing".into(),
            },
            SvcStop::BadSigreturn { pc: 0x1008 },
            SvcStop::Budget {
                pc: 0x100c,
                why: "deadlock".into(),
            },
        ];
        for stop in stops {
            let (s_with, d_with, diag_with) = svc_stop_failure(&stop, Some(&cpu));
            let (s_none, d_none, diag_none) = svc_stop_failure(&stop, None);
            assert_eq!(
                (s_with, d_with.stop_kind, d_with.pc, d_with.svc_id, &diag_with),
                (s_none, d_none.stop_kind, d_none.pc, d_none.svc_id, &diag_none),
                "{stop:?}"
            );
            assert!(d_with.regs.is_some());
            assert!(d_none.regs.is_none());
            let r = svc_stop_report(stop, Some(&cpu), Some(&mmu), "Interpreter", 10, 2);
            assert_eq!(r.exit_status(), s_with);
            assert_eq!(r.detail, d_with);
        }
    }
}

#[cfg(test)]
mod fork_tests {
    use super::super::syscalls::{ECHILD, SYS_WAIT4};
    use super::*;
    use crate::mmu::Permission;

    struct Sink;
    impl Output for Sink {
        fn write(&mut self, _fd: u64, _data: &[u8]) {}
    }

    /// A run whose processes hold more than the limit stops with status 73 and says why.
    #[test]
    fn a_run_over_the_shared_memory_limit_stops_with_the_budget_status() {
        const FORKPIPE: &[u8] = include_bytes!("../../tests/linux-elf/bin/forkpipe.elf");
        TEST_MAX_GUEST_BYTES.set(Some(64 << 10));
        let report = run(
            FORKPIPE,
            &["forkpipe".to_string()],
            &Options::default(),
            &mut Sink,
            &mut |_| {},
        );
        TEST_MAX_GUEST_BYTES.set(None);
        let Stop::Failed { status, diagnosis } = &report.stop else {
            panic!("expected a failed run: {report:?}");
        };
        assert_eq!(*status, EXIT_BUDGET, "{report:?}");
        assert!(diagnosis.starts_with("guest memory limit of 0 MiB"), "{report:?}");
    }

    /// `clone` without `CLONE_THREAD` makes a second task: the parent gets the pid in `x0`, the child
    /// gets 0, and the child's address space is its own copy.
    #[test]
    fn fork_copies_the_task_and_the_parent_reaps_it_with_wait4() {
        use super::super::syscalls::SYS_WAIT4;

        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        mmu.write_u64(0x10_000, 0x1234).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        assert_eq!(tasks.tasks.len(), 2);
        assert_eq!(cpu.regs.read_x(0), 2, "the parent gets the child's pid");
        assert_eq!((tasks.tasks[1].proc.pid, tasks.tasks[1].proc.ppid), (2, 1));

        // entering the child: its x0 is 0, with the parent's registers at the call
        assert!(tasks.switch_to_runnable(&mut cpu));
        assert_eq!(tasks.current, 1);
        assert_eq!(cpu.regs.read_x(0), 0);
        assert_eq!(cpu.regs.pc, 0x4000);
        tasks.tasks[1].mmu.borrow_mut().write_u64(0x10_000, 0xffff).unwrap();
        assert_eq!(tasks.tasks[1].mmu.borrow().read_u64(0x10_000).unwrap(), 0xffff);
        assert_eq!(
            tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(),
            0x1234,
            "a child store must not reach the parent"
        );

        // the parent waits; the child's exit wakes it and wait4 reaps the status
        let mut sink = Sink;
        let parent = &mut tasks.tasks[0];
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::WaitForChild
        );
        assert_eq!(tasks.exit_current(42), 2);
        assert_eq!(tasks.tasks.len(), 1, "an exited child leaves no task behind");
        assert!(tasks.enter_runnable(&mut cpu));
        assert_eq!(tasks.current, 0);
        let parent = &mut tasks.tasks[0];
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(2)
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 42 << 8);
    }

    /// A forked child shares page bytes with its parent (copy-on-write), and a write in either is
    /// private: the child's store is not seen by the parent, and a parent store after the fork is
    /// not seen by the child. Page metadata (here permissions) is per process too.
    #[test]
    fn fork_shares_pages_and_isolates_writes_in_both_directions() {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        mmu.write_u64(0x10_000, 0xaaaa).unwrap();
        mmu.write_u64(0x11_000, 0xbbbb).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        let page = 0x10;
        assert!(
            tasks.tasks[0]
                .mmu
                .borrow()
                .get_page(page)
                .unwrap()
                .shares_data_with(tasks.tasks[1].mmu.borrow().get_page(page).unwrap()),
            "the fork shares page bytes instead of copying them"
        );

        // A child store is private.
        tasks.tasks[1].mmu.borrow_mut().write_u64(0x10_000, 0x1111).unwrap();
        assert_eq!(
            tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(),
            0xaaaa,
            "a child store must not reach the parent"
        );
        // A parent store after the fork is private too.
        tasks.tasks[0].mmu.borrow_mut().write_u64(0x11_000, 0x2222).unwrap();
        assert_eq!(
            tasks.tasks[1].mmu.borrow().read_u64(0x11_000).unwrap(),
            0xbbbb,
            "a parent store after the fork must not reach the child"
        );

        // A permission change in the child stays in the child.
        tasks.tasks[1]
            .mmu
            .borrow_mut()
            .protect_range(0x10_000, 0x1000, Permission::READ_ONLY);
        assert_eq!(
            tasks.tasks[0].mmu.borrow().get_page(page).unwrap().perm,
            Permission::READ_WRITE
        );
        assert_eq!(
            tasks.tasks[1].mmu.borrow().get_page(page).unwrap().perm,
            Permission::READ_ONLY
        );
    }

    /// `CLONE_VM` (what `vfork` passes) keeps one address space: a store or a mapping change in
    /// either process is seen by the other, unlike `fork`'s copy-on-write copy.
    #[test]
    fn clone_vm_shares_the_address_space_in_both_directions() {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        mmu.write_u64(0x10_000, 0xaaaa).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        // vfork: CLONE_VM | CLONE_VFORK | SIGCHLD
        let spec = ForkSpec {
            flags: 0x4111,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        assert!(
            tasks.tasks[0].mmu.shares_with(&tasks.tasks[1].mmu),
            "CLONE_VM keeps one address space"
        );

        // A child store is seen by the parent...
        tasks.tasks[1].mmu.borrow_mut().write_u64(0x10_000, 0x1111).unwrap();
        assert_eq!(
            tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(),
            0x1111,
            "a CLONE_VM child's store is visible in the parent"
        );
        // ...and a parent store by the child.
        tasks.tasks[0].mmu.borrow_mut().write_u64(0x11_000, 0x2222).unwrap();
        assert_eq!(
            tasks.tasks[1].mmu.borrow().read_u64(0x11_000).unwrap(),
            0x2222,
            "a parent store after CLONE_VM is visible in the child"
        );
        // The mapping itself is shared: a page the child maps is mapped in the parent.
        tasks.tasks[1]
            .mmu
            .borrow_mut()
            .map_range(0x20_000, 0x1000, Permission::READ_WRITE);
        assert!(tasks.tasks[0].mmu.borrow().get_page(0x20).is_some());
    }

    /// A `CLONE_VM` child that execs gets a fresh address space of its own: the parent's memory,
    /// including what the child wrote before the exec, is untouched by the new image.
    #[test]
    fn clone_vm_child_exec_detaches_from_the_shared_address_space() {
        const EXITCODE: &[u8] = include_bytes!("../../tests/linux-elf/bin/exitcode.elf");

        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        mmu.write_u64(0x10_000, 0xaaaa).unwrap();
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x4111,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        // the child writes through the shared address space before it execs
        tasks.tasks[1].mmu.borrow_mut().write_u64(0x10_000, 0xbbbb).unwrap();

        let mut image = elf::load(EXITCODE, &mut Memory::new(), &Layout::emulated()).unwrap();
        let exec = ExecSpec {
            path: "/exitcode".to_string(),
            argv: vec!["exitcode".to_string()],
            envp: Vec::new(),
            image: EXITCODE.to_vec(),
        };
        exec_task(&mut tasks.tasks[1], &mut cpu, exec, &Options::default(), &mut image).expect("the child execs");

        assert!(
            !tasks.tasks[1].mmu.shares_with(&tasks.tasks[0].mmu),
            "exec gives the child its own address space"
        );
        assert_eq!(
            tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(),
            0xbbbb,
            "the parent keeps the shared address space with the child's last store"
        );
        assert!(
            tasks.tasks[1].mmu.borrow().read_u64(0x10_000).is_err(),
            "the exec'd image does not map the old address"
        );
    }

    /// A `CLONE_VM` child's exit drops only its handle: the parent's address space, with the
    /// child's stores in it, stays alive and writable.
    #[test]
    fn clone_vm_child_exit_leaves_the_parent_memory_alive() {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x4111,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        assert!(tasks.switch_to_runnable(&mut cpu), "the child runs");
        assert_eq!(tasks.current, 1);
        tasks.tasks[1].mmu.borrow_mut().write_u64(0x10_000, 0x7777).unwrap();
        assert_eq!(tasks.exit_current(0), 2);
        assert_eq!(tasks.tasks.len(), 1, "the exited child leaves no task behind");
        assert!(tasks.enter_runnable(&mut cpu));
        assert_eq!(
            tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(),
            0x7777,
            "the shared page outlives the child"
        );
        tasks.tasks[0].mmu.borrow_mut().write_u64(0x10_000, 0x8888).unwrap();
        assert_eq!(tasks.tasks[0].mmu.borrow().read_u64(0x10_000).unwrap(), 0x8888);
    }

    /// A child's exit queues the clone exit signal on the parent; with the default
    /// disposition it is dropped at the next boundary and `wait4` still reaps the child.
    #[test]
    fn child_exit_queues_sigchld_and_the_default_drops_it_but_wait4_reaps() {
        use super::super::syscalls::SYS_WAIT4;
        let (mut tasks, mut cpu) = fork_table(0x11);
        assert_eq!(tasks.exit_current(42), 2);
        assert!(tasks.enter_runnable(&mut cpu));
        let parent = &mut tasks.tasks[0];
        assert_eq!(
            parent.proc.pending_set(),
            1 << 16,
            "SIGCHLD is queued on the parent at child exit"
        );
        let mut sink = Sink;
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(2)
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 42 << 8);
        // the raised-handler boundary drops the default-ignore SIGCHLD
        assert_eq!(parent.proc.deliver_pending(), None);
        assert_eq!(parent.proc.pending_set(), 0);
    }

    /// A forked child inherits no pending signals, so a `SIGCHLD` queued on the
    /// parent is not delivered again in the child.
    #[test]
    fn forked_child_does_not_inherit_a_pending_sigchld() {
        let mut proc = Process::new(0x10_000);
        proc.queue_child_exit_signal(SIGCHLD, 9, 3, CLD_EXITED);
        assert_eq!(proc.pending_set(), 1 << 16);
        let child = proc.forked(2);
        assert_eq!(child.pending_set(), 0);
        assert_eq!(proc.pending_set(), 1 << 16, "the parent keeps its pending signal");
    }

    fn fork_table(flags: u64) -> (TaskTable, Cpu) {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags,
            stack: 0,
            ptid: 0,
            tls: 0,
            // mapped, for the CLONE_CHILD_SETTID|CLONE_CHILD_CLEARTID glibc fork flags
            ctid: 0x10_800,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        assert!(tasks.switch_to_runnable(&mut cpu), "the child runs");
        (tasks, cpu)
    }

    /// The clone low byte chooses the queued signal: glibc fork's `SIGCHLD`, another
    /// signal, or nothing for a 0 byte.
    #[test]
    fn clone_exit_signal_byte_is_honoured_on_child_exit() {
        for (flags, pending) in [(0x120_0011u64, 1u64 << 16), (10, 1 << 9), (0, 0)] {
            let (mut tasks, _cpu) = fork_table(flags);
            assert_eq!(tasks.exit_current(42), 2, "flags {flags:#x}");
            assert_eq!(
                tasks.tasks[0].proc.pending_set(),
                pending,
                "flags {flags:#x} queue the low byte"
            );
        }
    }

    /// Live guest processes stop at `MAX_LIVE_TASKS` (the main process included) with `EAGAIN`,
    /// without spending a pid or recording a child, and exiting a child frees its slot.
    #[test]
    fn fork_stops_at_max_live_tasks_with_eagain() {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x1000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        for expected_pid in 2..=u32::try_from(MAX_LIVE_TASKS).unwrap() {
            assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(expected_pid));
        }
        assert_eq!(tasks.tasks.len(), MAX_LIVE_TASKS);
        let next_pid = tasks.next_pid;
        assert_eq!(
            tasks.fork_current(&mut cpu, plain_fork_spec()),
            Err(-EAGAIN),
            "fork beyond MAX_LIVE_TASKS must return EAGAIN"
        );
        assert_eq!(tasks.tasks.len(), MAX_LIVE_TASKS);
        assert_eq!(tasks.next_pid, next_pid, "a capped fork must not spend a pid");
        assert_eq!(tasks.tasks[0].proc.child_exit_signal(next_pid), None);

        assert_eq!(tasks.remove_task(1, ExitKind::Normal(0)), 2);
        assert_eq!(tasks.tasks.len(), MAX_LIVE_TASKS - 1);
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(next_pid));
        assert_eq!(tasks.tasks.len(), MAX_LIVE_TASKS);
    }

    /// The last process of the table kills an earlier one (`busybox timeout`'s watcher does): it stays the running
    /// process. It used to become the first one, whose memory the killer's registers then ran on.
    #[test]
    fn killing_an_earlier_process_leaves_the_killer_running() {
        let mut cpu = Cpu::new();
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(Memory::new()),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        for expected_pid in [2, 3] {
            assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(expected_pid));
        }
        tasks.current = 2;
        assert!(matches!(tasks.resolve_kill(2, 9, None), KillResolution::Returned(0)));
        assert_eq!(tasks.current().proc.pid, 3);
    }

    fn plain_fork_spec() -> ForkSpec {
        ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        }
    }

    /// A child's children are reparented to the main process (init, pid 1) when it exits, as
    /// Linux reparents orphans to init: the grandchild's `getppid` reports 1 and its exit is
    /// recorded on and reaped by init.
    #[test]
    fn living_grandchild_is_reparented_to_init_on_parent_exit() {
        use super::super::syscalls::{SYS_GETPPID, SYS_WAIT4};
        let (mut tasks, mut cpu) = fork_table(0x11);
        // the child (current, pid 2) forks a grandchild (pid 3)
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(3));
        assert_eq!((tasks.tasks[2].proc.pid, tasks.tasks[2].proc.ppid), (3, 2));
        // the child exits: the living grandchild moves to init
        assert_eq!(tasks.exit_current(7), 2);
        assert_eq!(tasks.tasks.len(), 2);
        let index = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(tasks.tasks[index].proc.ppid, 1, "reparented to init");
        let mut sink = Sink;
        let grandchild = &mut tasks.tasks[index];
        assert_eq!(
            grandchild
                .proc
                .dispatch(SYS_GETPPID, [0; 6], &mut grandchild.mmu.borrow_mut(), &mut sink),
            Outcome::Return(1),
            "getppid in the reparented grandchild"
        );
        // the grandchild exits: init records the status and reaps both children
        assert_eq!(tasks.exit_current(42), 3);
        let parent = &mut tasks.tasks[0];
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(2)
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 7 << 8);
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(3)
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 42 << 8);
    }

    /// Runs `prctl(option, arg)` in the task at `index`.
    fn prctl_in(tasks: &mut TaskTable, index: usize, option: u64, arg: u64) -> Outcome {
        let task = &mut tasks.tasks[index];
        task.proc.dispatch(
            super::super::threads::SYS_PRCTL,
            [option, arg, 0, 0, 0, 0],
            &mut task.mmu.borrow_mut(),
            &mut Sink,
        )
    }

    /// Builds init (1) -> subreaper candidate (2) -> middle (3) -> leaf (4); returns the table
    /// with task 3 current. Task 2 is a subreaper when `subreaper` is set.
    fn subreaper_chain(subreaper: bool) -> (TaskTable, Cpu) {
        let (mut tasks, mut cpu) = fork_table(0x11);
        if subreaper {
            assert_eq!(prctl_in(&mut tasks, 1, 36, 1), Outcome::Return(0));
        }
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(3));
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(4));
        (tasks, cpu)
    }

    fn ppid_of(tasks: &TaskTable, pid: u32) -> u32 {
        tasks.tasks.iter().find(|t| t.proc.pid == pid).unwrap().proc.ppid
    }

    /// `prctl(PR_SET_CHILD_SUBREAPER)`: when the middle process dies its living child goes to the
    /// subreaper ancestor, not to init; `getppid` and the later `wait4` follow.
    #[test]
    fn orphan_is_adopted_by_the_nearest_subreaper_ancestor() {
        use super::super::syscalls::SYS_WAIT4;
        let (mut tasks, _cpu) = subreaper_chain(true);
        assert_eq!(tasks.exit_current(5), 3);
        assert_eq!(ppid_of(&tasks, 4), 2, "adopted by the subreaper, not init");
        // the leaf exits: the subreaper reaps both its own child (3) and the adopted one (4)
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 4).unwrap();
        assert_eq!(tasks.exit_current(9), 4);
        let sub = tasks.tasks.iter().position(|t| t.proc.pid == 2).unwrap();
        let mut reaped = Vec::new();
        for _ in 0..2 {
            let task = &mut tasks.tasks[sub];
            let Outcome::Return(pid) = task.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut task.mmu.borrow_mut(),
                &mut Sink,
            ) else {
                panic!("wait4 did not return");
            };
            reaped.push((pid, task.mmu.borrow().read_u32(0x10_000).unwrap()));
        }
        assert_eq!(reaped, vec![(3, 5 << 8), (4, 9 << 8)]);
    }

    /// Without `PR_SET_CHILD_SUBREAPER` the same exit still reparents to init (pid 1).
    #[test]
    fn orphan_goes_to_init_without_a_subreaper() {
        let (mut tasks, _cpu) = subreaper_chain(false);
        assert_eq!(tasks.exit_current(5), 3);
        assert_eq!(ppid_of(&tasks, 4), 1);
    }

    /// A subreaper that exited already is skipped: the next one up (or init) adopts. The flag is
    /// not inherited by a forked child, and clearing it with `0` turns the adoption off.
    #[test]
    fn subreaper_flag_is_per_process_get_set_and_cleared() {
        let (mut tasks, mut cpu) = subreaper_chain(true);
        // PR_GET_CHILD_SUBREAPER writes 1 for task 2, 0 for its forked child 3
        assert_eq!(prctl_in(&mut tasks, 1, 37, 0x10_040), Outcome::Return(0));
        assert_eq!(tasks.tasks[1].mmu.borrow().read_u32(0x10_040).unwrap(), 1);
        let child = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(prctl_in(&mut tasks, child, 37, 0x10_040), Outcome::Return(0));
        // (the forked child has its own copy-on-write memory: read it from the child)
        assert_eq!(tasks.tasks[child].mmu.borrow().read_u32(0x10_040).unwrap(), 0);
        // an unmapped result address is EFAULT
        assert_eq!(prctl_in(&mut tasks, 1, 37, 0xdead_0000), Outcome::Return(-14));
        // clearing the flag sends the orphan to init
        assert_eq!(prctl_in(&mut tasks, 1, 36, 0), Outcome::Return(0));
        tasks.current = child;
        assert_eq!(tasks.exit_current(1), 3);
        assert_eq!(ppid_of(&tasks, 4), 1);
        let _ = &mut cpu;
    }

    /// An exited grandchild that nobody reaped moves to the subreaper too, with `SIGCHLD` queued
    /// there, so its status is not lost when the middle process dies.
    #[test]
    fn unreaped_grandchild_zombie_moves_to_the_subreaper() {
        use super::super::syscalls::SYS_WAIT4;
        let (mut tasks, _cpu) = subreaper_chain(true);
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 4).unwrap();
        assert_eq!(tasks.exit_current(7), 4);
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(tasks.exit_current(0), 3);
        let sub = tasks.tasks.iter().position(|t| t.proc.pid == 2).unwrap();
        let task = &mut tasks.tasks[sub];
        // WNOHANG-free wait for pid 4 specifically
        assert_eq!(
            task.proc.dispatch(
                SYS_WAIT4,
                [4, 0x10_000, 0, 0, 0, 0],
                &mut task.mmu.borrow_mut(),
                &mut Sink
            ),
            Outcome::Return(4)
        );
        assert_eq!(task.mmu.borrow().read_u32(0x10_000).unwrap(), 7 << 8);
    }

    /// Linux `reparent_leader` resets `exit_signal` to `SIGCHLD` ("We don't want people slaying
    /// init"): a grandchild cloned with another exit signal must not send that signal to init.
    #[test]
    fn reparented_child_reports_to_init_with_sigchld_not_its_clone_signal() {
        for exit_signal in [10u64, 0] {
            let (mut tasks, mut cpu) = fork_table(0x11);
            let spec = ForkSpec {
                flags: exit_signal,
                ..plain_fork_spec()
            };
            assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(3));
            assert_eq!(tasks.exit_current(7), 2);
            // init takes the middle process's own SIGCHLD (dropped by default)
            assert_eq!(tasks.tasks[0].proc.deliver_pending(), None);
            assert_eq!(tasks.tasks[0].proc.pending_set(), 0);
            tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
            assert_eq!(tasks.exit_current(42), 3);
            let init = &mut tasks.tasks[0].proc;
            let pending = init.pending_set();
            let outcome = init.deliver_pending();
            assert_eq!(
                (pending, outcome),
                (1 << 16, None),
                "clone signal {exit_signal}: init gets SIGCHLD and lives"
            );
        }
    }

    /// Linux `reparent_leader` calls `do_notify_parent` for an adopted zombie: init gets a
    /// `SIGCHLD` for it. The middle process has exit signal 0, so it queues nothing itself.
    #[test]
    fn adopted_zombie_queues_sigchld_on_init() {
        let (mut tasks, mut cpu) = fork_table(0);
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(3));
        assert!(tasks.switch_to_runnable(&mut cpu));
        assert_eq!(tasks.exit_current(55), 3);
        assert_eq!(tasks.tasks[0].proc.pending_set(), 0);
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(8)), 2);
        assert_eq!(
            tasks.tasks[0].proc.pending_set(),
            1 << 16,
            "SIGCHLD for the adopted zombie"
        );
    }

    /// `wait4(-1, ...)` from the parent, returning the raw outcome for the autoreap tests.
    fn wait_any(tasks: &mut TaskTable, options: u64) -> Outcome {
        wait_in(tasks, 0, -1, options)
    }

    /// `wait4(pid, ...)` from the task at `index`, returning the raw outcome.
    fn wait_in(tasks: &mut TaskTable, index: usize, pid: i64, options: u64) -> Outcome {
        let parent = &mut tasks.tasks[index];
        let mut sink = Sink;
        parent.proc.dispatch(
            SYS_WAIT4,
            [pid as u64, 0x10_000, options, 0, 0, 0],
            &mut parent.mmu.borrow_mut(),
            &mut sink,
        )
    }

    fn set_sigchld_action(tasks: &mut TaskTable, handler: u64, flags: u64) {
        set_sigchld_action_at(tasks, 0, handler, flags);
    }

    fn set_sigchld_action_at(tasks: &mut TaskTable, index: usize, handler: u64, flags: u64) {
        let entry = &mut tasks.tasks[index].proc.sigactions[17];
        entry[0..8].copy_from_slice(&handler.to_le_bytes());
        entry[8..16].copy_from_slice(&flags.to_le_bytes());
    }

    /// Linux `do_notify_parent`: with `SIGCHLD` set to `SIG_IGN` the child is reaped by the kernel,
    /// so nothing stays for `wait4` (`ECHILD`) and no signal is queued.
    #[test]
    fn sigchld_ignored_autoreaps_the_exited_child_and_sends_no_signal() {
        let (mut tasks, _cpu) = fork_table(0x11);
        set_sigchld_action(&mut tasks, 1, 0);
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(42)), 2);
        assert_eq!(wait_any(&mut tasks, 0), Outcome::Return(-ECHILD));
        assert_eq!(tasks.tasks[0].proc.pending_set(), 0, "SIG_IGN sends no signal");
        assert_eq!(
            tasks.resolve_kill(2, 0, None),
            KillResolution::Returned(-ESRCH),
            "no zombie pid lingers"
        );
    }

    /// `SA_NOCLDWAIT` auto-reaps the same way, but with a handler installed the signal is still sent.
    #[test]
    fn sa_nocldwait_autoreaps_but_still_queues_sigchld() {
        let (mut tasks, _cpu) = fork_table(0x11);
        set_sigchld_action(&mut tasks, 0x5000, 2);
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(42)), 2);
        assert_eq!(wait_any(&mut tasks, 0), Outcome::Return(-ECHILD));
        assert_eq!(tasks.tasks[0].proc.pending_set(), 1 << 16, "SIGCHLD is still pending");
    }

    /// While a child still runs, `wait4` blocks even under auto-reap; once it exits the retry says
    /// `ECHILD`, as Linux blocks "until all children terminate".
    #[test]
    fn autoreap_wait4_blocks_while_a_child_runs_then_says_echild() {
        let (mut tasks, _cpu) = fork_table(0x11);
        set_sigchld_action(&mut tasks, 1, 0);
        assert_eq!(wait_any(&mut tasks, 0), Outcome::WaitForChild);
        assert_eq!(
            wait_any(&mut tasks, 1),
            Outcome::Return(0),
            "WNOHANG: a child still runs"
        );
        assert_eq!(tasks.remove_task(1, ExitKind::Signal(9)), 2);
        assert_eq!(wait_any(&mut tasks, 0), Outcome::Return(-ECHILD));
    }

    /// The default disposition and a handler without `SA_NOCLDWAIT` keep the zombie (regression).
    #[test]
    fn default_and_handler_sigchld_keep_the_zombie_for_wait4() {
        for (handler, flags) in [(0u64, 0u64), (0x5000, 0)] {
            let (mut tasks, _cpu) = fork_table(0x11);
            set_sigchld_action(&mut tasks, handler, flags);
            assert_eq!(tasks.remove_task(1, ExitKind::Normal(42)), 2);
            assert_eq!(wait_any(&mut tasks, 0), Outcome::Return(2), "handler {handler:#x}");
            assert_eq!(tasks.tasks[0].mmu.borrow().read_u32(0x10_000).unwrap(), 42 << 8);
        }
    }

    /// Only `SIGCHLD` auto-reaps: a clone child with another exit signal stays a zombie even with
    /// `SIGCHLD` ignored.
    #[test]
    fn sigchld_ignore_does_not_reap_a_child_with_another_exit_signal() {
        let (mut tasks, _cpu) = fork_table(10);
        set_sigchld_action(&mut tasks, 1, 0);
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(7)), 2);
        assert_eq!(
            wait_any(&mut tasks, 0x8000_0000),
            Outcome::Return(2),
            "__WCLONE still finds the zombie"
        );
    }

    /// Init ignoring `SIGCHLD` reaps an adopted zombie at once (Linux `reparent_leader` notifies init).
    #[test]
    fn adopted_zombie_is_autoreaped_when_init_ignores_sigchld() {
        let (mut tasks, mut cpu) = fork_table(0x11);
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(3));
        assert!(tasks.switch_to_runnable(&mut cpu));
        assert_eq!(tasks.exit_current(55), 3);
        set_sigchld_action(&mut tasks, 1, 0);
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(8)), 2);
        assert_eq!(
            wait_any(&mut tasks, 0),
            Outcome::Return(-ECHILD),
            "the zombie was reaped"
        );
    }

    /// The new parent's disposition decides: a subreaper that ignores `SIGCHLD` reaps an adopted
    /// zombie at once, just as init does (Linux `reparent_leader` calls `do_notify_parent`).
    #[test]
    fn adopted_zombie_is_autoreaped_when_the_subreaper_ignores_sigchld() {
        let (mut tasks, _cpu) = subreaper_chain(true);
        // the leaf (4) exits first: a zombie in the middle process's (3) child list
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 4).unwrap();
        assert_eq!(tasks.exit_current(7), 4);
        let sub = tasks.tasks.iter().position(|t| t.proc.pid == 2).unwrap();
        set_sigchld_action_at(&mut tasks, sub, 1, 0);
        // the middle process exits: its zombie moves to the subreaper, which reaps it
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(tasks.exit_current(0), 3);
        assert!(
            !tasks.tasks[sub].proc.is_zombie_child(3) && !tasks.tasks[sub].proc.is_zombie_child(4),
            "the subreaper's SIG_IGN reaped its child and the adopted zombie"
        );
        assert_eq!(tasks.tasks[sub].proc.pending_set(), 0, "SIG_IGN sends no signal");
        assert_eq!(
            tasks.resolve_kill(4, 0, None),
            KillResolution::Returned(-ESRCH),
            "no zombie pid lingers"
        );
    }

    /// Init ignoring `SIGCHLD` does not reap a zombie adopted by a subreaper that keeps the
    /// default disposition: the new parent's disposition decides, not init's.
    #[test]
    fn adopted_zombie_stays_with_the_subreaper_when_init_ignores_sigchld() {
        let (mut tasks, _cpu) = subreaper_chain(true);
        set_sigchld_action(&mut tasks, 1, 0); // init ignores SIGCHLD
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 4).unwrap();
        assert_eq!(tasks.exit_current(7), 4);
        tasks.current = tasks.tasks.iter().position(|t| t.proc.pid == 3).unwrap();
        assert_eq!(tasks.exit_current(0), 3);
        let sub = tasks.tasks.iter().position(|t| t.proc.pid == 2).unwrap();
        assert_eq!(wait_in(&mut tasks, sub, 4, 0), Outcome::Return(4));
        assert_eq!(tasks.tasks[sub].mmu.borrow().read_u32(0x10_000).unwrap(), 7 << 8);
    }

    /// An already-exited grandchild (a zombie in its parent's child list) moves to init when the
    /// parent exits, so its status is not lost: init reaps both.
    #[test]
    fn zombie_grandchild_is_reparented_to_init_on_parent_exit() {
        use super::super::syscalls::SYS_WAIT4;
        let (mut tasks, mut cpu) = fork_table(0x11);
        assert_eq!(tasks.fork_current(&mut cpu, plain_fork_spec()), Ok(3));
        // the grandchild runs and exits first: a zombie recorded in the child's list
        assert!(tasks.switch_to_runnable(&mut cpu));
        assert_eq!(tasks.current, 2);
        assert_eq!(tasks.exit_current(55), 3);
        // the child exits too, and init inherits the zombie
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(8)), 2);
        assert_eq!(tasks.tasks.len(), 1);
        let parent = &mut tasks.tasks[0];
        let mut sink = Sink;
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(2)
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 8 << 8);
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [-1i64 as u64, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(3),
            "the adopted zombie is still reapable"
        );
        assert_eq!(parent.mmu.borrow().read_u32(0x10_000).unwrap(), 55 << 8);
    }
}

#[cfg(test)]
mod kill_tests {
    use super::super::syscalls::{EINVAL, ESRCH, SYS_WAIT4};
    use super::*;
    use crate::mmu::Permission;

    struct Sink;
    impl Output for Sink {
        fn write(&mut self, _fd: u64, _data: &[u8]) {}
    }

    /// A parent task (pid 1) and one forked child (pid 2), the CPU in the parent.
    fn parent_and_child() -> (TaskTable, Cpu) {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        (tasks, cpu)
    }

    /// The parent reaps one child's raw wait status through `wait4`.
    fn reap(tasks: &mut TaskTable, pid: u64) -> u32 {
        let parent = &mut tasks.tasks[0];
        let mut sink = Sink;
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [pid, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(pid as i64)
        );
        parent.mmu.borrow().read_u32(0x10_000).unwrap()
    }

    /// A signal with the default disposition ends the target now: the task is gone and the parent
    /// reaps Linux's signalled wait status — the signal's number, `WIFSIGNALED`/`WTERMSIG` 15 —
    /// not an exit code.
    #[test]
    fn kill_signal_ends_the_target_and_the_parent_reaps_the_signalled_status() {
        let (mut tasks, _cpu) = parent_and_child();
        assert_eq!(tasks.resolve_kill(2, 15, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 1, "the killed child leaves no task behind");
        assert_eq!(tasks.current, 0, "the caller keeps running");
        assert_eq!(reap(&mut tasks, 2), 15);
    }

    /// A child killed by a signal also tells its parent: the clone exit signal (`SIGCHLD` for a
    /// fork) is queued on the parent with `CLD_KILLED` and the signal as its status (the frame is
    /// `signals.rs`'s; here the queueing is what matters).
    #[test]
    fn kill_of_a_child_queues_sigchld_on_the_parent() {
        let (mut tasks, _cpu) = parent_and_child();
        assert_eq!(tasks.resolve_kill(2, 15, None), KillResolution::Returned(0));
        assert_eq!(
            tasks.tasks[0].proc.pending_set(),
            1 << 16,
            "SIGCHLD is queued on the parent"
        );
    }

    /// `ESRCH` only for a pid that neither lives nor lingers as a zombie; `sig 0` is an existence
    /// check; an invalid signal number is checked after the pid, as the kernel's errno order shows.
    #[test]
    fn kill_resolution_answers_esrch_and_existence_checks() {
        let (mut tasks, _cpu) = parent_and_child();
        assert_eq!(tasks.resolve_kill(9999, 0, None), KillResolution::Returned(-ESRCH));
        assert_eq!(tasks.resolve_kill(9999, 15, None), KillResolution::Returned(-ESRCH));
        assert_eq!(tasks.resolve_kill(2, 0, None), KillResolution::Returned(0));
        assert_eq!(tasks.resolve_kill(1, 0, None), KillResolution::Returned(0));
        assert_eq!(tasks.resolve_kill(2, 65, None), KillResolution::Returned(-EINVAL));
        assert_eq!(tasks.tasks.len(), 2, "no task was disturbed");
    }

    /// A handler signal stays pending on the target for its next syscall boundary; `SIGKILL`, which
    /// no handler can take, ends the target anyway.
    #[test]
    fn kill_sigkill_beats_a_handler_and_sigusr1_stays_pending() {
        let (mut tasks, _cpu) = parent_and_child();
        // the child installed a SIGUSR1 handler (any address above 1)
        tasks.tasks[1].proc.sigactions[10][0..8].copy_from_slice(&0x5000u64.to_le_bytes());
        assert_eq!(tasks.resolve_kill(2, 10, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 2, "a handler signal does not end the target");
        assert_eq!(tasks.tasks[1].proc.pending_set(), 1 << 9, "SIGUSR1 is pending");
        assert_eq!(tasks.resolve_kill(2, 9, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 1, "SIGKILL ended it");
        assert_eq!(reap(&mut tasks, 2), 9);
    }

    /// A zombie child's pid still exists: `kill` says 0 and drops the signal, until the parent
    /// reaps it, after which the pid is `ESRCH` again.
    #[test]
    fn kill_of_a_zombie_child_says_zero_until_it_is_reaped() {
        let (mut tasks, _cpu) = parent_and_child();
        // the child exited normally but is not reaped: a zombie in the parent's child list
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(42)), 2);
        assert_eq!(tasks.resolve_kill(2, 0, None), KillResolution::Returned(0));
        assert_eq!(
            tasks.resolve_kill(2, 15, None),
            KillResolution::Returned(0),
            "a signal to a zombie is dropped"
        );
        assert_eq!(reap(&mut tasks, 2), 42 << 8);
        assert_eq!(tasks.resolve_kill(2, 0, None), KillResolution::Returned(-ESRCH));
    }

    /// A child that kills the main process ends the run with the shell status `128 + signal`.
    #[test]
    fn kill_of_the_main_process_ends_the_run_with_the_shell_status() {
        let (mut tasks, mut cpu) = parent_and_child();
        assert!(tasks.switch_to_runnable(&mut cpu), "the child runs");
        assert_eq!(tasks.current, 1);
        assert_eq!(tasks.resolve_kill(1, 15, None), KillResolution::MainDied(128 + 15));
    }

    /// A stop signal aimed at another process stops it: the scheduler passes it over until `SIGCONT`, and its parent
    /// can wait for both changes.
    #[test]
    fn a_stopped_process_is_passed_over_until_it_is_continued() {
        let (mut tasks, mut cpu) = parent_and_child();
        assert_eq!(tasks.resolve_kill(2, 19, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 2, "a stopped process stays");
        tasks.report_job_events();
        assert!(!tasks.other_task_runnable(), "the child does not run");
        assert!(tasks.switch_to_runnable(&mut cpu));
        assert_eq!(tasks.current, 0, "the parent is the only one to enter");

        assert_eq!(tasks.resolve_kill(2, 18, None), KillResolution::Returned(0));
        assert!(tasks.other_task_runnable(), "SIGCONT lets the child run again");

        assert_eq!(tasks.resolve_kill(2, 19, None), KillResolution::Returned(0));
        assert_eq!(tasks.resolve_kill(2, 15, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 2, "SIGTERM stays pending while the child is stopped");
        assert_eq!(tasks.resolve_kill(2, 18, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 1, "once continued, the child takes its SIGTERM");
        assert_eq!(reap(&mut tasks, 2), 15);
    }

    /// `SIGKILL` needs no `SIGCONT`.
    #[test]
    fn sigkill_ends_a_stopped_process() {
        let (mut tasks, _cpu) = parent_and_child();
        assert_eq!(tasks.resolve_kill(2, 19, None), KillResolution::Returned(0));
        tasks.report_job_events();
        assert_eq!(tasks.resolve_kill(2, 9, None), KillResolution::Returned(0));
        assert_eq!(tasks.tasks.len(), 1);
        assert_eq!(reap(&mut tasks, 2), 9);
    }

    /// `rt_sigqueueinfo` at another process carries the guest's `siginfo` to the target.
    #[test]
    fn kill_sigqueueinfo_carries_the_guest_siginfo_to_the_target() {
        let (mut tasks, _cpu) = parent_and_child();
        tasks.tasks[1].proc.sigactions[10][0..8].copy_from_slice(&0x5000u64.to_le_bytes());
        let mut info = [0u8; 48];
        info[0..4].copy_from_slice(&10i32.to_le_bytes());
        info[8..12].copy_from_slice(&(-1i32).to_le_bytes()); // SI_QUEUE
        info[16..20].copy_from_slice(&1u32.to_le_bytes()); // si_pid: the caller
        assert_eq!(tasks.resolve_kill(2, 10, Some(info)), KillResolution::Returned(0));
        assert_eq!(tasks.tasks[1].proc.pending_set(), 1 << 9);
    }
}

#[cfg(test)]
mod pidfd_tests {
    use super::super::syscalls::{EINVAL, ESRCH, SYS_FCNTL, SYS_PPOLL, SYS_WAIT4};
    use super::*;
    use crate::mmu::Permission;

    struct Sink;
    impl Output for Sink {
        fn write(&mut self, _fd: u64, _data: &[u8]) {}
    }

    /// A parent task (pid 1) and one forked child (pid 2), the CPU in the parent.
    fn parent_and_child() -> TaskTable {
        let mut mmu = Memory::new();
        mmu.map_range(0x10_000, 0x2000, Permission::READ_WRITE);
        let mut cpu = Cpu::new();
        cpu.regs.pc = 0x4000;
        let mut tasks = TaskTable::new(Task {
            mmu: MmuHandle::new(mmu),
            proc: Process::new(0x10_000),
            threads: Threads::new(1),
            born_of: 0,
        });
        let spec = ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(2));
        tasks
    }

    /// `fcntl(fd, cmd)` as the parent sees it.
    fn fcntl(tasks: &mut TaskTable, fd: u32, cmd: u64) -> i64 {
        let parent = &mut tasks.tasks[0];
        let mut sink = Sink;
        match parent.proc.dispatch(
            SYS_FCNTL,
            [fd.into(), cmd, 0, 0, 0, 0],
            &mut parent.mmu.borrow_mut(),
            &mut sink,
        ) {
            Outcome::Return(v) => v,
            other => panic!("fcntl({fd}, {cmd}): {other:?}"),
        }
    }

    /// The parent reaps one child's raw wait status through `wait4`.
    fn reap(tasks: &mut TaskTable, pid: u64) -> u32 {
        let parent = &mut tasks.tasks[0];
        let mut sink = Sink;
        assert_eq!(
            parent.proc.dispatch(
                SYS_WAIT4,
                [pid, 0x10_000, 0, 0, 0, 0],
                &mut parent.mmu.borrow_mut(),
                &mut sink
            ),
            Outcome::Return(pid as i64)
        );
        parent.mmu.borrow().read_u32(0x10_000).unwrap()
    }

    /// The `revents` `ppoll` reports for one descriptor, asking for `POLLIN` with a zero timeout.
    fn poll_revents(tasks: &mut TaskTable, fd: u32) -> i16 {
        let parent = &mut tasks.tasks[0];
        let mut mmu = parent.mmu.borrow_mut();
        mmu.write_bytes(0x11_000, &(fd as i32).to_le_bytes()).unwrap();
        mmu.write_bytes(0x11_004, &1i16.to_le_bytes()).unwrap(); // POLLIN
        let mut sink = Sink;
        assert_eq!(
            parent
                .proc
                .dispatch(SYS_PPOLL, [0x11_000, 1, 0, 0, 0, 0], &mut mmu, &mut sink),
            Outcome::Return(1),
            "the pidfd is ready"
        );
        let mut rev = [0u8; 2];
        mmu.read_bytes(0x11_006, &mut rev).unwrap();
        i16::from_le_bytes(rev)
    }

    const F_GETFD: u64 = 1;
    const F_GETFL: u64 = 3;

    /// The resolver: only `PIDFD_NONBLOCK` is a known flag, `pid` must be positive, a missing pid is
    /// `ESRCH`, and a zombie still has a pid. The fd is `O_RDWR`, non-blocking on request, and
    /// close-on-exec, as Linux opens it.
    #[test]
    fn pidfd_open_resolves_pids_and_flags_like_linux() {
        let mut tasks = parent_and_child();
        assert_eq!(tasks.resolve_pidfd_open(0, 0), Err(-EINVAL));
        assert_eq!(tasks.resolve_pidfd_open(u32::MAX, 0), Err(-EINVAL), "-1 as a pid_t");
        assert_eq!(tasks.resolve_pidfd_open(2, 0xdead_beef), Err(-EINVAL), "unknown flags");
        assert_eq!(tasks.resolve_pidfd_open(9999, 0), Err(-ESRCH));
        assert_eq!(tasks.resolve_pidfd_open(1, 0).map(|_| ()), Ok(()), "the caller itself");
        let fd = tasks.resolve_pidfd_open(2, 0).unwrap();
        let fd_nb = tasks.resolve_pidfd_open(2, PIDFD_NONBLOCK).unwrap();
        assert_eq!(fcntl(&mut tasks, fd, F_GETFD), 1, "FD_CLOEXEC");
        assert_eq!(fcntl(&mut tasks, fd, F_GETFL), 0x2, "O_RDWR");
        assert_eq!(fcntl(&mut tasks, fd_nb, F_GETFL), 0x802, "O_RDWR | O_NONBLOCK");
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(0)), 2);
        assert!(tasks.resolve_pidfd_open(2, 0).is_ok(), "a zombie still has a pid");
    }

    /// Readiness follows the target through the real task table: not ready while it runs, ready
    /// while its zombie lingers, and still ready after `wait4` reaps it.
    #[test]
    fn pidfd_stays_ready_after_the_child_is_reaped() {
        let mut tasks = parent_and_child();
        let fd = tasks.resolve_pidfd_open(2, 0).unwrap();
        assert!(!tasks.tasks[0].proc.is_fd_readable(fd.into()));
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(0)), 2);
        assert!(tasks.tasks[0].proc.is_fd_readable(fd.into()), "a zombie is readable");
        assert_eq!(reap(&mut tasks, 2), 0);
        assert!(
            tasks.tasks[0].proc.is_fd_readable(fd.into()),
            "a reaped target stays readable"
        );
    }

    /// A `SIGCHLD`-ignoring parent auto-reaps the child (#1524); the pidfd is ready all the same.
    #[test]
    fn pidfd_is_ready_after_an_auto_reap() {
        let mut tasks = parent_and_child();
        let fd = tasks.resolve_pidfd_open(2, 0).unwrap();
        tasks.tasks[0].proc.sigactions[17][0..8].copy_from_slice(&1u64.to_le_bytes()); // SIGCHLD -> SIG_IGN
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(0)), 2);
        assert!(
            tasks.tasks[0].proc.is_fd_readable(fd.into()),
            "an auto-reaped target is readable"
        );
    }

    /// The poll bits after a real `wait4`, not a synthetic mark: a zombie says `POLLIN`, and a
    /// reaped child keeps `POLLIN` and adds `POLLHUP`, as Linux's pidfd does.
    #[test]
    fn pidfd_reports_hangup_after_a_real_wait4() {
        let mut tasks = parent_and_child();
        let fd = tasks.resolve_pidfd_open(2, 0).unwrap();
        assert_eq!(tasks.remove_task(1, ExitKind::Normal(0)), 2);
        assert_eq!(poll_revents(&mut tasks, fd), 0x0001, "a zombie is POLLIN");
        assert_eq!(reap(&mut tasks, 2), 0);
        assert_eq!(poll_revents(&mut tasks, fd), 0x0011, "a reaped child is POLLIN|POLLHUP");
    }

    /// The zombie lookup is the whole run's, not just the caller's children: a grandchild that
    /// exited under the caller's child still has a pid to open a pidfd on.
    #[test]
    fn pidfd_opens_a_zombie_that_is_not_the_callers_child() {
        let mut tasks = parent_and_child();
        let mut cpu = Cpu::new();
        // the child forks a grandchild, which exits and stays its zombie
        tasks.current = 1;
        let spec = ForkSpec {
            flags: 0x11,
            stack: 0,
            ptid: 0,
            tls: 0,
            ctid: 0,
        };
        assert_eq!(tasks.fork_current(&mut cpu, spec), Ok(3));
        assert_eq!(tasks.remove_task(2, ExitKind::Normal(0)), 3);
        tasks.current = 0;
        let fd = tasks.resolve_pidfd_open(3, 0).unwrap();
        assert_eq!(poll_revents(&mut tasks, fd), 0x0001, "the foreign zombie is POLLIN");
    }
}
