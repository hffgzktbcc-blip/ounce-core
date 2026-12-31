//! Native driver (stage 3b of the `ounce-nce` port): runs a static Linux ELF on the host CPU and routes
//! every `svc` it makes through the same syscall layer `run-elf` uses on the interpreter.
//!
//! `run-elf --cpu=native` calls this (see `runner::run_native_elf`); it is the only caller.
//! The loop mirrors `runner::run_traced`: thread syscalls first (`Threads`), then `Process::dispatch`.
//!
//! Threads and signals, and the tests that pin them (the interpreter is the reference; they run on the
//! `Native execution (ubuntu-24.04-arm)` CI job, `mod on_host` below):
//! - Threads work: `clone(CLONE_THREAD)` green threads, preempted on the engine's 1 ms tick
//!   (`threads_match_the_interpreter`, the `threads.elf` fixture).
//! - `SIG_IGN` and a default action that terminates work: `tgkill(SIGABRT)` exits 134
//!   (`sigabrt_without_a_handler_exits_134_like_the_interpreter`, `an_ignored_signal_is_dropped_like_the_interpreter`).
//! - A raised signal (`tkill`/`tgkill`) reaches its guest handler while there is one thread, but a `BRK` does not
//!   raise `SIGTRAP` here (`raised_signals_reach_guest_handlers_natively_but_brk_does_not`).
//! - Synchronous `SIGILL`, `SIGBUS`, and guarded `SIGSEGV` faults reach registered guest handlers
//!   (`sigill_and_sigbus_handlers_match_the_interpreter`, `sigsegv_with_a_guest_handler_matches_the_interpreter`).
//!   `SIGSEGV` faults inside engine patch/context areas or the stack guard gap stay [`NativeError::Fault`].
//! - A dynamically linked program (`PT_INTERP`) is a [`NativeError::Load`]
//!   (`a_dynamically_linked_program_is_a_load_error`).

use super::elf;
use super::runner::{SvcAction, SvcStop, handle_svc};
use super::signals::SyncFault;
use super::syscalls::{EINVAL, ESRCH, Output, Owner, PIDFD_NONBLOCK, Process};
use super::threads::Threads;
use crate::cpu::Cpu;
use crate::cpu::nce::{NceEngine, NceExit};
use crate::mmu::Memory;
use std::time::{Duration, Instant};

/// Longest a guest may run without making a syscall before the run fails. It bounds a spin loop, since
/// the engine hands control back every millisecond but never ends a run itself.
const STALL_LIMIT: Duration = Duration::from_secs(5);

/// How a native run ended cleanly.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeRun {
    /// The guest's exit status, as `Stop::Exited` reports it on the other engines.
    pub exit_code: i32,
    pub syscalls: u64,
}

/// Why a native run stopped without the guest exiting.
#[derive(Debug, PartialEq, Eq)]
pub enum NativeError {
    /// The ELF could not be loaded or its window could not be reserved.
    Load(String),
    /// The stack or the engine could not be set up.
    Setup(String),
    /// The guest raised a host signal (11 = SIGSEGV, 7 or 10 = SIGBUS, 4 = SIGILL ...).
    Fault { pc: u64, signal: i32, addr: u64 },
    /// No syscall for [`STALL_LIMIT`]: most likely a guest spin loop.
    Stalled { pc: u64, after: Duration },
    /// The engine could not rewrite, map or enter guest code.
    Engine(String),
    /// `svc #id` with a non-zero immediate: not a Linux syscall.
    UnhandledSvc { pc: u64, id: u16 },
    /// A syscall the layer does not implement, with its diagnosis.
    Unimplemented { pc: u64, nr: u64, why: String },
    /// `rt_sigreturn` with an unreadable frame.
    BadSigreturn { pc: u64 },
    /// A sleep or deadlock limit of the syscall layer.
    Budget { pc: u64, why: String },
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(e) => write!(f, "cannot load ELF for native execution: {e}"),
            Self::Setup(e) => write!(f, "cannot set up native execution: {e}"),
            Self::Fault { pc, signal, addr } => {
                write!(f, "guest faulted with signal {signal} at pc={pc:#x}, address {addr:#x}")
            }
            Self::Stalled { pc, after } => write!(
                f,
                "guest made no syscall for {} ms (pc={pc:#x}); stopped it as a spin loop",
                after.as_millis()
            ),
            Self::Engine(e) => write!(f, "native engine error: {e}"),
            Self::UnhandledSvc { pc, id } => {
                write!(
                    f,
                    "SVC #{id:#x} at pc={pc:#x} is not a Linux syscall (Linux AArch64 uses SVC #0)"
                )
            }
            Self::Unimplemented { pc, why, .. } => write!(f, "{why} at pc={pc:#x}"),
            Self::BadSigreturn { pc } => write!(f, "invalid rt_sigreturn frame at pc={pc:#x}"),
            Self::Budget { why, .. } => f.write_str(why),
        }
    }
}

impl std::error::Error for NativeError {}

/// What the driver needs from an engine: run the current thread until it needs the host.
trait Engine {
    fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> NceExit;
    fn original_word(&self, _pc: u64) -> Option<u32> {
        None
    }
    fn is_engine_addr(&self, _va: u64) -> bool {
        false
    }
}

impl Engine for NceEngine {
    fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> NceExit {
        NceEngine::run(self, cpu, mmu, tick)
    }

    fn original_word(&self, pc: u64) -> Option<u32> {
        NceEngine::original_word(self, pc)
    }

    fn is_engine_addr(&self, va: u64) -> bool {
        NceEngine::is_engine_addr(self, va)
    }
}

/// [`run_native_strict`] with the default syscall handling.
#[cfg(test)]
pub fn run_native(
    bytes: &[u8],
    args: &[String],
    env: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
) -> Result<NativeRun, NativeError> {
    run_native_strict(bytes, args, env, stdin, out, false)
}

/// Loads `bytes` (a static ELF) into a native window, runs it on the host CPU and answers its syscalls.
/// Guest writes to fd 1 and 2 go to `out`. Linux AArch64 only; elsewhere the window cannot be reserved
/// and this returns [`NativeError::Load`]. Each call reserves fixed addresses, so two runs of programs
/// whose windows overlap must not be alive at once.
/// `strict_syscalls` is `--strict-syscalls`.
pub(super) fn run_native_strict(
    bytes: &[u8],
    args: &[String],
    env: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
    strict_syscalls: bool,
) -> Result<NativeRun, NativeError> {
    run_native_with(bytes, args, env, stdin, out, STALL_LIMIT, strict_syscalls)
}

fn run_native_with(
    bytes: &[u8],
    args: &[String],
    env: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
    stall: Duration,
    strict_syscalls: bool,
) -> Result<NativeRun, NativeError> {
    let mut program = elf::load_native(bytes).map_err(|e| NativeError::Load(e.to_string()))?;
    let execfn = args.first().map_or("a.out", String::as_str);
    let (sp, auxv) = elf::build_stack_with_auxv(
        &mut program.memory,
        &program.layout,
        &program.image,
        args,
        env,
        execfn,
        elf::at_random_bytes(false),
    )
    .map_err(|e| NativeError::Setup(format!("cannot build process stack: {e}")))?;
    let mut engine = NceEngine::new(&mut program.memory, program.ctx_va, vec![]).map_err(NativeError::Setup)?;
    let mut cpu = Cpu::new();
    cpu.set_linux_counter(false);
    cpu.regs.pc = program.image.entry;
    cpu.regs.sp = sp;
    let mut proc = Process::with_layout(program.image.brk_start, program.layout);
    proc.set_auxv(auxv);
    proc.set_exe(execfn);
    proc.set_exe_image(bytes);
    proc.strict_syscalls = strict_syscalls;
    proc.set_stdin(stdin.to_vec());
    drive(&mut engine, &mut cpu, &mut program.memory, &mut proc, out, stall)
}

/// The run loop: enter the engine, answer what it hands back, until the guest exits or the run fails.
fn drive(
    engine: &mut impl Engine,
    cpu: &mut Cpu,
    mmu: &mut Memory,
    proc: &mut Process,
    out: &mut dyn Output,
    stall: Duration,
) -> Result<NativeRun, NativeError> {
    let started = Instant::now();
    // `set_linux_counter(false)` makes the counter 1 GHz: one tick is one nanosecond
    let tick = move || started.elapsed().as_nanos() as u64;
    drive_with_clock(engine, cpu, mmu, proc, out, stall, tick, move || started.elapsed())
}

#[allow(clippy::too_many_arguments)]
fn drive_with_clock(
    engine: &mut impl Engine,
    cpu: &mut Cpu,
    mmu: &mut Memory,
    proc: &mut Process,
    out: &mut dyn Output,
    stall: Duration,
    tick: impl Fn() -> u64,
    mut elapsed: impl FnMut() -> Duration,
) -> Result<NativeRun, NativeError> {
    let mut threads = Threads::new(proc.pid);
    let mut syscalls = 0u64;
    let mut last_svc = elapsed();
    loop {
        threads.wake_signal_waiters(|tid| proc.signal_wait_ready(tid));
        proc.switch_thread(threads.current_tid());
        if proc.has_deliverable_signal() {
            match proc.deliver_raised(cpu, mmu) {
                None => {}
                Some(super::syscalls::Outcome::Exit(code)) => {
                    return Ok(NativeRun {
                        exit_code: code,
                        syscalls,
                    });
                }
                Some(super::syscalls::Outcome::Signalled(sig)) => {
                    return Ok(NativeRun {
                        exit_code: 128 + sig as i32,
                        syscalls,
                    });
                }
                Some(super::syscalls::Outcome::Unimplemented(why)) => {
                    return Err(NativeError::Unimplemented {
                        pc: cpu.regs.pc,
                        nr: 0,
                        why,
                    });
                }
                Some(other) => {
                    return Err(NativeError::Engine(format!("unexpected signal outcome {other:?}")));
                }
            }
        }
        // natively the guest is the only process, so nothing could send it SIGCONT
        if proc.stopped {
            return Err(NativeError::Unimplemented {
                pc: cpu.regs.pc,
                nr: 0,
                why: "a stop signal stopped the only guest process, and nothing can continue it".into(),
            });
        }
        match engine.run(cpu, mmu, &tick) {
            NceExit::Svc(id) => {
                last_svc = elapsed();
                let action = handle_svc(id, cpu, mmu, proc, &mut threads, out, &mut syscalls, None);
                // natively the guest is the only process: no other one has waiters to wake
                threads.take_remote_wakes();
                match action {
                    SvcAction::Continue => {}
                    SvcAction::WakeElsewhere { woken, .. } => cpu.regs.write_x(0, woken as u64),
                    // A child process needs its own copy of the address space, which the native
                    // engine's host window cannot give (see `impl Clone for Memory`).
                    SvcAction::Forked(_) => {
                        return Err(NativeError::Unimplemented {
                            pc: cpu.regs.pc.wrapping_sub(4),
                            nr: 220, // clone
                            why: "fork under --cpu=native: the native address space cannot be copied".into(),
                        });
                    }
                    // exec would replace the address space, which natively is one fixed host window
                    SvcAction::Exec(_) => {
                        return Err(NativeError::Unimplemented {
                            pc: cpu.regs.pc.wrapping_sub(4),
                            nr: 221, // execve
                            why: "execve under --cpu=native: the native address space is one host window".into(),
                        });
                    }
                    // one task natively: timed waits expire, and only then is every thread blocked a deadlock
                    SvcAction::Blocked { pc, why } => {
                        threads.wake_signal_waiters(|tid| proc.signal_wait_ready(tid));
                        if threads.has_runnable()
                            || threads.expire_timed_waits()
                            || proc
                                .first_wait_that_time_ends()
                                .is_some_and(|(_, tid)| threads.expire_signal_wait(tid))
                        {
                            threads.enter_first_runnable(cpu);
                        } else {
                            return Err(NativeError::Budget { pc, why });
                        }
                    }
                    // natively the guest is the only process, so nobody else can be an owner
                    SvcAction::SetOwner { fd, owner } => {
                        let ret = match owner {
                            Some(Owner::Process(id)) if id != 0 && id != proc.pid => -ESRCH,
                            Some(Owner::Group(id)) if id != 0 && id != proc.pgid() => -ESRCH,
                            _ => proc.set_owner(fd, owner),
                        };
                        cpu.regs.write_x(0, ret as u64);
                    }
                    // a signal aimed at another process: natively the guest is the only process,
                    // so no task answers to the pid, as on a Linux with just this guest
                    SvcAction::Kill { .. } => {
                        cpu.regs.write_x(0, -ESRCH as u64);
                    }
                    // a PI futex owner or a get_robust_list pid that is no thread of this process: there is no other
                    SvcAction::PiOwnerElsewhere { .. } | SvcAction::RobustList { .. } => {
                        cpu.regs.write_x(0, -ESRCH as u64);
                    }
                    // pidfd_open: natively the guest is the only process, so only its own pid
                    // exists; a pidfd on it is valid but never signals while it runs
                    SvcAction::PidFdOpen { pid, flags } => {
                        let ret = if pid == 0 || pid > i32::MAX as u32 || flags & !PIDFD_NONBLOCK != 0 {
                            -EINVAL
                        } else if pid != proc.pid {
                            -ESRCH
                        } else {
                            match proc.alloc_pidfd(pid, flags) {
                                Ok(fd) => i64::from(fd),
                                Err(e) => e,
                            }
                        };
                        cpu.regs.write_x(0, ret as u64);
                    }
                    SvcAction::Stop(SvcStop::Exited { code, .. }) => {
                        return Ok(NativeRun {
                            exit_code: code,
                            syscalls,
                        });
                    }
                    SvcAction::Stop(SvcStop::Signalled { sig, .. }) => {
                        return Ok(NativeRun {
                            exit_code: 128 + sig as i32,
                            syscalls,
                        });
                    }
                    SvcAction::Stop(SvcStop::UnhandledSvc { pc, id }) => {
                        return Err(NativeError::UnhandledSvc { pc, id });
                    }
                    SvcAction::Stop(SvcStop::Unimplemented { pc, nr, why }) => {
                        return Err(NativeError::Unimplemented { pc, nr, why });
                    }
                    SvcAction::Stop(SvcStop::BadSigreturn { pc }) => {
                        return Err(NativeError::BadSigreturn { pc });
                    }
                    SvcAction::Stop(SvcStop::Budget { pc, why }) => {
                        return Err(NativeError::Budget { pc, why });
                    }
                    SvcAction::Stop(SvcStop::Panic { nr, why }) => {
                        return Err(NativeError::Engine(format!("internal error in syscall {nr}: {why}")));
                    }
                }
            }
            NceExit::Preempted => {
                if elapsed().saturating_sub(last_svc) >= stall {
                    return Err(NativeError::Stalled {
                        pc: cpu.regs.pc,
                        after: stall,
                    });
                }
                threads.preempt(cpu);
            }
            NceExit::Fault { pc, signal, addr } => {
                // Deliver synchronous SIGILL (4), SIGBUS (host 7 on Linux / 10 on macOS -> Linux guest 7),
                // and guarded SIGSEGV (11) to registered guest handlers.
                // Faults inside engine context/patch areas or the stack guard gap stay fatal host errors.
                const HOST_SIGBUS: i32 = if cfg!(target_os = "macos") { 10 } else { 7 };
                let delivered = match signal {
                    4 => Some(proc.deliver_classified_fault(4, 1, pc, pc, engine.original_word(pc), cpu, mmu)),
                    // A file page past EOF is decommitted, so the host faults there: BUS_ADRERR.
                    s if (s == 11 || s == HOST_SIGBUS) && mmu.is_bus_page(addr) => {
                        Some(proc.deliver_classified_fault(7, 2, addr, pc, engine.original_word(pc), cpu, mmu))
                    }
                    s if s == HOST_SIGBUS => {
                        Some(proc.deliver_classified_fault(7, 1, addr, pc, engine.original_word(pc), cpu, mmu))
                    }
                    11 if !engine.is_engine_addr(pc)
                        && !engine.is_engine_addr(addr)
                        && !(addr >= proc.layout.mmap_limit && addr < proc.layout.stack_bottom()) =>
                    {
                        let code = if proc.covered(addr, addr.saturating_add(1), mmu) {
                            2
                        } else {
                            1
                        };
                        Some(proc.deliver_classified_fault(11, code, addr, pc, engine.original_word(pc), cpu, mmu))
                    }
                    _ => None,
                };
                if matches!(delivered, Some(SyncFault::Delivered)) {
                    continue;
                }
                return Err(NativeError::Fault { pc, signal, addr });
            }
            NceExit::Error(e) => return Err(NativeError::Engine(e)),
        }
    }
}

/// Serialises every test that reserves a native window: the windows sit at the images' own fixed
/// addresses, which overlap between fixtures, so two such tests must never run at the same time.
#[cfg(test)]
pub(crate) fn native_window_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::layout::{Layout, NATIVE_MMAP_ROOM};
    use crate::linux::syscalls::Outcome;
    use crate::mmu::Permission;

    #[derive(Default)]
    struct Capture {
        out: Vec<u8>,
        err: Vec<u8>,
    }
    impl Output for Capture {
        fn write(&mut self, fd: u64, data: &[u8]) {
            if fd == 2 { &mut self.err } else { &mut self.out }.extend_from_slice(data);
        }
    }

    /// An engine that runs a closure instead of guest code, so the driver's routing is testable anywhere.
    struct Fake<F: FnMut(&mut Cpu, &mut Memory) -> NceExit>(F);
    impl<F: FnMut(&mut Cpu, &mut Memory) -> NceExit> Engine for Fake<F> {
        fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, _tick: &dyn Fn() -> u64) -> NceExit {
            (self.0)(cpu, mmu)
        }
    }

    /// Sets up registers for one `svc #0` and returns the exit the engine would report.
    fn svc(cpu: &mut Cpu, nr: u64, args: &[u64]) -> NceExit {
        cpu.regs.write_x(8, nr);
        for (i, a) in args.iter().enumerate() {
            cpu.regs.write_x(i as u8, *a);
        }
        cpu.regs.pc = 0x1004;
        NceExit::Svc(0)
    }

    fn run_fake(engine: &mut impl Engine, out: &mut Capture, stall: Duration) -> Result<NativeRun, NativeError> {
        let mut mmu = Memory::new();
        mmu.map_range(0x8000, 0x1000, Permission::READ_WRITE);
        mmu.write_bytes(0x8000, b"hi").unwrap();
        let mut proc = Process::new(0x20_0000);
        drive(engine, &mut Cpu::new(), &mut mmu, &mut proc, out, stall)
    }

    fn run_fake_with_clock(
        engine: &mut impl Engine,
        out: &mut Capture,
        stall: Duration,
        elapsed: impl FnMut() -> Duration,
    ) -> Result<NativeRun, NativeError> {
        let mut mmu = Memory::new();
        mmu.map_range(0x8000, 0x1000, Permission::READ_WRITE);
        mmu.write_bytes(0x8000, b"hi").unwrap();
        let mut proc = Process::new(0x20_0000);
        drive_with_clock(engine, &mut Cpu::new(), &mut mmu, &mut proc, out, stall, || 0, elapsed)
    }

    #[test]
    fn an_unknown_syscall_returns_enosys_to_the_native_guest_by_default() {
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| {
            step += 1;
            match step {
                1 => svc(cpu, 9999, &[]),
                _ => {
                    assert_eq!(cpu.regs.read_x(0) as i64, -38, "x0 holds -ENOSYS");
                    svc(cpu, 94, &[3])
                }
            }
        });
        let r = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap();
        assert_eq!(r.exit_code, 3);
    }

    #[test]
    fn a_write_then_exit_group_reaches_the_syscall_layer() {
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| {
            step += 1;
            match step {
                1 => svc(cpu, 64, &[1, 0x8000, 2]),
                2 => {
                    assert_eq!(cpu.regs.read_x(0), 2, "write returned the byte count in x0");
                    svc(cpu, 94, &[3])
                }
                _ => unreachable!(),
            }
        });
        let mut out = Capture::default();
        let r = run_fake(&mut engine, &mut out, STALL_LIMIT).unwrap();
        assert_eq!(
            r,
            NativeRun {
                exit_code: 3,
                syscalls: 2
            }
        );
        assert_eq!(out.out, b"hi");
        assert!(out.err.is_empty());
    }

    #[test]
    fn a_fault_is_an_error_that_names_signal_pc_and_address() {
        let mut engine = Fake(|_: &mut Cpu, _: &mut Memory| NceExit::Fault {
            pc: 0x400080,
            signal: 11,
            addr: 0,
        });
        let e = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap_err();
        assert_eq!(
            e,
            NativeError::Fault {
                pc: 0x400080,
                signal: 11,
                addr: 0
            }
        );
        assert!(e.to_string().contains("signal 11"), "{e}");
    }

    #[test]
    fn sigill_with_a_guest_handler_delivers_frame_and_returns_via_sigreturn() {
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, mmu: &mut Memory| {
            step += 1;
            match step {
                1 => {
                    // Register a SIGILL (4) handler at 0x2000 with SA_SIGINFO (4) via rt_sigaction (134).
                    mmu.map_range(0x1_0000, 0x8000, Permission::READ_WRITE);
                    cpu.regs.sp = 0x1_8000;
                    mmu.write_u64(0x8000, 0x2000).unwrap();
                    mmu.write_u64(0x8008, 4).unwrap();
                    mmu.write_u64(0x8010, 0).unwrap();
                    mmu.write_u64(0x8018, 0).unwrap();
                    svc(cpu, 134, &[4, 0x8000, 0, 8])
                }
                2 => {
                    cpu.regs.x[5] = 0xcafe_babe;
                    NceExit::Fault {
                        pc: 0x1004,
                        signal: 4,
                        addr: 0x1004,
                    }
                }
                3 => {
                    assert_eq!(cpu.regs.pc, 0x2000, "jumped to SIGILL handler");
                    assert_eq!(cpu.regs.read_x(0), 4, "x0 = SIGILL");
                    // Advance faulting PC past UDF before rt_sigreturn.
                    let frame = cpu.regs.sp;
                    mmu.write_u64(frame + 128 + 176 + 264, 0x1008).unwrap();
                    svc(cpu, 139, &[])
                }
                4 => {
                    assert_eq!(cpu.regs.pc, 0x1008, "resumed at updated PC");
                    assert_eq!(cpu.regs.read_x(5), 0xcafe_babe, "x5 preserved across sigreturn");
                    svc(cpu, 94, &[0])
                }
                _ => unreachable!(),
            }
        });
        let r = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap();
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.syscalls, 3);
    }

    #[test]
    fn sigsegv_with_a_guest_handler_delivers_frame_and_returns_via_sigreturn() {
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, mmu: &mut Memory| {
            step += 1;
            match step {
                1 => {
                    mmu.map_range(0x1_0000, 0x8000, Permission::READ_WRITE);
                    cpu.regs.sp = 0x1_8000;
                    mmu.write_u64(0x8000, 0x3000).unwrap();
                    mmu.write_u64(0x8008, 4).unwrap(); // SA_SIGINFO
                    mmu.write_u64(0x8010, 0).unwrap();
                    mmu.write_u64(0x8018, 0).unwrap();
                    svc(cpu, 134, &[11, 0x8000, 0, 8])
                }
                2 => {
                    cpu.regs.x[6] = 0xfeed_face;
                    NceExit::Fault {
                        pc: 0x1004,
                        signal: 11,
                        addr: 0,
                    }
                }
                3 => {
                    assert_eq!(cpu.regs.pc, 0x3000, "jumped to SIGSEGV handler");
                    assert_eq!(cpu.regs.read_x(0), 11, "x0 = SIGSEGV");
                    let frame = cpu.regs.sp;
                    assert_eq!(mmu.read_u32(frame + 8).unwrap(), 1, "SEGV_MAPERR");
                    assert_eq!(mmu.read_u64(frame + 16).unwrap(), 0, "si_addr");
                    mmu.write_u64(frame + 128 + 176 + 264, 0x1008).unwrap();
                    svc(cpu, 139, &[])
                }
                4 => {
                    assert_eq!(cpu.regs.pc, 0x1008, "resumed after fault");
                    assert_eq!(cpu.regs.read_x(6), 0xfeed_face, "x6 preserved");
                    svc(cpu, 94, &[0])
                }
                _ => unreachable!(),
            }
        });
        let r = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap();
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.syscalls, 3);
    }

    #[test]
    fn sigsegv_in_guard_gap_or_engine_area_stays_a_fault_error() {
        struct GuardedFake<F: FnMut(&mut Cpu, &mut Memory) -> NceExit>(F, u64);
        impl<F: FnMut(&mut Cpu, &mut Memory) -> NceExit> Engine for GuardedFake<F> {
            fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, _tick: &dyn Fn() -> u64) -> NceExit {
                (self.0)(cpu, mmu)
            }
            fn is_engine_addr(&self, va: u64) -> bool {
                va == self.1
            }
        }

        // Guard gap fault: addr in mmap_limit..stack_bottom stays NativeError::Fault even with handler.
        let layout = Layout::emulated();
        let guard_addr = layout.mmap_limit;
        let mut step = 0;
        let mut engine = GuardedFake(
            |cpu: &mut Cpu, mmu: &mut Memory| {
                step += 1;
                match step {
                    1 => {
                        mmu.map_range(0x1_0000, 0x8000, Permission::READ_WRITE);
                        cpu.regs.sp = 0x1_8000;
                        mmu.write_u64(0x8000, 0x3000).unwrap();
                        mmu.write_u64(0x8008, 4).unwrap();
                        svc(cpu, 134, &[11, 0x8000, 0, 8])
                    }
                    _ => NceExit::Fault {
                        pc: 0x1004,
                        signal: 11,
                        addr: guard_addr,
                    },
                }
            },
            0x9000,
        );
        let mut mmu = Memory::new();
        mmu.map_range(0x8000, 0x1000, Permission::READ_WRITE);
        let mut proc = Process::new(0x20_0000);
        let err = drive(
            &mut engine,
            &mut Cpu::new(),
            &mut mmu,
            &mut proc,
            &mut Capture::default(),
            STALL_LIMIT,
        )
        .unwrap_err();
        assert_eq!(
            err,
            NativeError::Fault {
                pc: 0x1004,
                signal: 11,
                addr: guard_addr,
            }
        );

        // Engine area fault: pc at engine address stays NativeError::Fault.
        let mut step = 0;
        let mut engine = GuardedFake(
            |cpu: &mut Cpu, mmu: &mut Memory| {
                step += 1;
                match step {
                    1 => {
                        mmu.map_range(0x1_0000, 0x8000, Permission::READ_WRITE);
                        cpu.regs.sp = 0x1_8000;
                        mmu.write_u64(0x8000, 0x3000).unwrap();
                        mmu.write_u64(0x8008, 4).unwrap();
                        svc(cpu, 134, &[11, 0x8000, 0, 8])
                    }
                    _ => NceExit::Fault {
                        pc: 0x9000,
                        signal: 11,
                        addr: 0,
                    },
                }
            },
            0x9000,
        );
        let mut mmu = Memory::new();
        mmu.map_range(0x8000, 0x1000, Permission::READ_WRITE);
        let mut proc = Process::new(0x20_0000);
        let err = drive(
            &mut engine,
            &mut Cpu::new(),
            &mut mmu,
            &mut proc,
            &mut Capture::default(),
            STALL_LIMIT,
        )
        .unwrap_err();
        assert_eq!(
            err,
            NativeError::Fault {
                pc: 0x9000,
                signal: 11,
                addr: 0,
            }
        );
    }

    #[test]
    fn a_guest_that_never_makes_a_syscall_stops_at_the_bound() {
        let clock = std::cell::Cell::new(Duration::ZERO);
        let mut preempts = 0u64;
        let mut engine = Fake(|_: &mut Cpu, _: &mut Memory| {
            preempts += 1;
            clock.set(clock.get() + Duration::from_millis(100));
            NceExit::Preempted
        });
        let e = run_fake_with_clock(&mut engine, &mut Capture::default(), Duration::from_millis(300), || {
            clock.get()
        })
        .unwrap_err();
        assert!(matches!(e, NativeError::Stalled { .. }), "{e:?}");
        assert_eq!(clock.get(), Duration::from_millis(300), "gave up only at the bound");
        assert_eq!(preempts, 3, "re-entered after a preemption before giving up");
    }

    #[test]
    fn a_syscall_restarts_the_stall_clock() {
        let clock = std::cell::Cell::new(Duration::ZERO);
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| {
            step += 1;
            match step {
                1..=2 => {
                    clock.set(clock.get() + Duration::from_millis(100));
                    NceExit::Preempted
                }
                // 200 ms in: inside the 300 ms bound
                3 => svc(cpu, 172, &[]),
                // another 200 ms: past 300 ms counted from the start, inside it counted from the svc
                4..=5 => {
                    clock.set(clock.get() + Duration::from_millis(100));
                    NceExit::Preempted
                }
                _ => svc(cpu, 94, &[0]),
            }
        });
        let r = run_fake_with_clock(&mut engine, &mut Capture::default(), Duration::from_millis(300), || {
            clock.get()
        })
        .unwrap();
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.syscalls, 2);
        assert_eq!(clock.get(), Duration::from_millis(400));
    }

    #[test]
    fn engine_errors_and_odd_svcs_and_missing_syscalls_are_errors() {
        let mut engine = Fake(|_: &mut Cpu, _: &mut Memory| NceExit::Error("boom".into()));
        let e = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap_err();
        assert_eq!(e, NativeError::Engine("boom".into()));

        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| {
            cpu.regs.pc = 0x1004;
            NceExit::Svc(5)
        });
        let e = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap_err();
        assert_eq!(e, NativeError::UnhandledSvc { pc: 0x1000, id: 5 });

        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| svc(cpu, 9999, &[]));
        let mut proc = Process::new(0x20_0000);
        proc.strict_syscalls = true;
        let e = drive(
            &mut engine,
            &mut Cpu::new(),
            &mut Memory::new(),
            &mut proc,
            &mut Capture::default(),
            STALL_LIMIT,
        )
        .unwrap_err();
        assert!(
            matches!(
                e,
                NativeError::Unimplemented {
                    pc: 0x1000,
                    nr: 9999,
                    ..
                }
            ),
            "{e:?}"
        );
    }

    /// The stack goes inside the native window, below `stack_top`, 16-byte aligned, with argv readable.
    #[test]
    fn the_stack_is_built_inside_the_native_window() {
        let hello = include_bytes!("../../tests/linux-elf/bin/hello.elf");
        let mut mmu = Memory::new();
        let image = elf::load(hello, &mut mmu, &Layout::emulated()).unwrap();
        let (layout, window) = Layout::native(0x20_0000, 0x21_1000, NATIVE_MMAP_ROOM).unwrap();
        let args = ["prog".to_string(), "x".to_string()];
        let (sp, _) = elf::build_stack_with_auxv(
            &mut mmu,
            &layout,
            &image,
            &args,
            &["K=V".to_string()],
            "prog",
            [0x5a; 16],
        )
        .unwrap();
        assert!(sp >= layout.stack_bottom() && sp < layout.stack_top, "{sp:#x}");
        assert!(layout.stack_bottom() >= window.lo && layout.stack_top == window.hi);
        assert_eq!(sp % 16, 0);
        assert_eq!(mmu.read_u64(sp).unwrap(), 2, "argc");
        let argv0 = mmu.read_u64(sp + 8).unwrap();
        let mut b = [0u8; 5];
        mmu.read_bytes(argv0, &mut b).unwrap();
        assert_eq!(&b, b"prog\0");
        assert!(argv0 >= layout.stack_bottom() && argv0 < layout.stack_top);
    }

    /// `with_layout` moves the `mmap` area; `Process::new` keeps the emulated one.
    #[test]
    fn process_mmap_follows_its_layout() {
        const SYS_MMAP: u64 = 222;
        let args = [0, 0x1000, 3, 0x22, u64::MAX, 0];
        let (native, _) = Layout::native(0x20_0000, 0x21_1000, NATIVE_MMAP_ROOM).unwrap();
        let mut mmu = Memory::new();
        let mut out = Capture::default();
        let mut p = Process::with_layout(0x21_1000, native);
        let Outcome::Return(a) = p.dispatch(SYS_MMAP, args, &mut mmu, &mut out) else {
            panic!("mmap did not return");
        };
        let a = a as u64;
        assert!(a >= native.mmap_base && a + 0x1000 <= native.mmap_limit, "{a:#x}");

        let emulated = Layout::emulated();
        let mut p = Process::new(0x21_1000);
        let Outcome::Return(a) = p.dispatch(SYS_MMAP, args, &mut mmu, &mut out) else {
            panic!("mmap did not return");
        };
        let a = a as u64;
        assert!(a >= emulated.mmap_base && a + 0x1000 <= emulated.mmap_limit, "{a:#x}");
    }

    /// A runtime may reserve address space it never touches, to use as guard pages: wasm3 asks for 8 GiB and
    /// more with `PROT_NONE` for each module. The other engines have room, so the native window needs it too.
    #[test]
    fn a_native_window_has_room_for_guard_reservations() {
        const SYS_MMAP: u64 = 222;
        const MAP_PRIVATE_ANONYMOUS_NORESERVE: u64 = 0x4022;
        let args = [0, 0x2_0000_2000, 0, MAP_PRIVATE_ANONYMOUS_NORESERVE, u64::MAX, 0];
        let (native, _) = Layout::native(0x20_0000, 0x21_1000, NATIVE_MMAP_ROOM).unwrap();
        let mut mmu = Memory::new();
        let mut out = Capture::default();
        let mut p = Process::with_layout(0x21_1000, native);
        for reservation in 0..2 {
            let Outcome::Return(a) = p.dispatch(SYS_MMAP, args, &mut mmu, &mut out) else {
                panic!("mmap did not return");
            };
            assert!(a >= 0, "reservation {reservation}: errno {}", -a);
            let a = a as u64;
            assert!(a >= native.mmap_base && a + args[1] <= native.mmap_limit, "{a:#x}");
        }
    }

    /// A program with a `PT_INTERP` is refused while loading, before any window is reserved, on every host.
    #[test]
    fn a_dynamically_linked_program_is_a_load_error() {
        let dynmain = include_bytes!("../../tests/linux-elf/bin/dynmain.elf");
        let e = run_native(dynmain, &["dynmain".into()], &[], &[], &mut Capture::default()).unwrap_err();
        let NativeError::Load(why) = &e else {
            panic!("expected Load, got {e:?}");
        };
        assert!(
            why.contains("dynamically linked") && why.contains("PT_INTERP /lib/fake-ld.so"),
            "{why}"
        );
    }

    #[cfg(not(all(target_arch = "aarch64", target_os = "linux")))]
    #[test]
    fn off_linux_aarch64_the_window_cannot_be_reserved() {
        let _guard = native_window_lock();
        let hello = include_bytes!("../../tests/linux-elf/bin/hello.elf");
        let e = run_native(hello, &["hello".into()], &[], &[], &mut Capture::default()).unwrap_err();
        assert!(matches!(e, NativeError::Load(_)), "{e:?}");
    }

    /// Everything below executes guest code on the host CPU, so only a Linux AArch64 host can run it
    /// (the `Native execution (ubuntu-24.04-arm)` CI job).
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    mod on_host {
        use super::*;
        use crate::linux::runner::{Options, Stop, run};

        const HELLO: &[u8] = include_bytes!("../../tests/linux-elf/bin/hello.elf");
        const EXITCODE: &[u8] = include_bytes!("../../tests/linux-elf/bin/exitcode.elf");

        const THREADS: &[u8] = include_bytes!("../../tests/linux-elf/bin/threads.elf");
        const FAULT_SIGNALS: &[u8] = include_bytes!("../../tests/linux-elf/bin/fault_signals.elf");
        const RAISED_SIGNALS: &[u8] = include_bytes!("../../tests/linux-elf/bin/raised_signals.elf");

        // The two programs below were assembled with `llvm-mc -triple=aarch64`.
        /// `tgkill(1, 1, SIGABRT)`, then `exit_group(2)` if it returns.
        #[rustfmt::skip]
        const SIGABRT_CODE: [u32; 8] = [
            0xd280_1068, 0xd280_0020, 0xd280_0021, 0xd280_00c2, 0xd400_0001, 0xd280_0bc8, 0xd280_0040, 0xd400_0001,
        ];
        /// `rt_sigaction(SIGUSR1, {SIG_IGN})`, `tgkill(1, 1, SIGUSR1)`, `exit_group(5)`.
        #[rustfmt::skip]
        const SIG_IGN_CODE: [u32; 18] = [
            0xd100_83ff, 0xd280_0022, 0xa900_7fe2, 0xa901_7fff, 0xd280_0140, 0x9100_03e1, 0xd280_0002, 0xd280_0103,
            0xd280_10c8, 0xd400_0001, 0xd280_1068, 0xd280_0020, 0xd280_0021, 0xd280_0142, 0xd400_0001, 0xd280_0bc8,
            0xd280_00a0, 0xd400_0001,
        ];

        /// Entry point of [`tiny_elf`]: the first instruction of its code.
        const TINY_ENTRY: u64 = 0x40_0078;

        /// A static ET_EXEC with one R+X `PT_LOAD` at 0x400000 whose entry (0x400078) is `code`.
        fn tiny_elf(code: &[u32]) -> Vec<u8> {
            let text: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
            let total = (0x78 + text.len()) as u64;
            let mut b = Vec::new();
            b.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
            b.extend_from_slice(&[0u8; 8]);
            b.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
            b.extend_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
            b.extend_from_slice(&1u32.to_le_bytes());
            b.extend_from_slice(&0x40_0078u64.to_le_bytes()); // entry
            b.extend_from_slice(&64u64.to_le_bytes()); // phoff
            b.extend_from_slice(&0u64.to_le_bytes()); // shoff
            b.extend_from_slice(&0u32.to_le_bytes()); // flags
            for v in [64u16, 56, 1, 0, 0, 0] {
                b.extend_from_slice(&v.to_le_bytes()); // ehsize, phentsize, phnum, shentsize, shnum, shstrndx
            }
            b.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
            b.extend_from_slice(&5u32.to_le_bytes()); // R+X
            for v in [0u64, 0x40_0000, 0x40_0000, total, total, 0x1000] {
                b.extend_from_slice(&v.to_le_bytes()); // offset, vaddr, paddr, filesz, memsz, align
            }
            assert_eq!(b.len(), 0x78);
            b.extend_from_slice(&text);
            b
        }

        /// The interpreter's stdout and exit code for the same file: the reference for the native run.
        fn interpreted(elf: &[u8], name: &str) -> (Vec<u8>, i32) {
            let mut cap = Capture::default();
            let r = run(elf, &[name.to_string()], &Options::default(), &mut cap, &mut |_| {});
            let Stop::Exited(code) = r.stop else {
                panic!("interpreter did not exit: {r:?}");
            };
            (cap.out, code)
        }

        fn native(elf: &[u8], name: &str) -> (Vec<u8>, NativeRun) {
            let mut cap = Capture::default();
            let r = run_native(elf, &[name.to_string()], &[], &[], &mut cap).unwrap();
            (cap.out, r)
        }

        #[test]
        fn hello_matches_the_interpreter() {
            let _guard = native_window_lock();
            let (want_out, want_code) = interpreted(HELLO, "hello");
            let (out, r) = native(HELLO, "hello");
            assert_eq!(out, want_out);
            assert_eq!(out, b"hello from aarch64 linux\n");
            assert_eq!(r.exit_code, want_code);
            assert!(r.syscalls >= 2, "write and exit went through the syscall layer");
        }

        #[test]
        fn exitcode_matches_the_interpreter() {
            let _guard = native_window_lock();
            let (want_out, want_code) = interpreted(EXITCODE, "exitcode");
            let (out, r) = native(EXITCODE, "exitcode");
            assert_eq!(out, want_out);
            assert_eq!(r.exit_code, want_code);
            assert_eq!(r.exit_code, 42);
        }

        #[test]
        fn a_null_dereference_is_a_sigsegv_error_and_the_test_process_survives() {
            let _guard = native_window_lock();
            // mov x0, #0 ; ldr x1, [x0]
            let elf = tiny_elf(&[0xD280_0000, 0xF940_0001]);
            let e = run_native(&elf, &["null".into()], &[], &[], &mut Capture::default()).unwrap_err();
            assert_eq!(
                e,
                NativeError::Fault {
                    pc: TINY_ENTRY + 4, // the ldr is the second instruction
                    signal: 11,
                    addr: 0
                },
                "{e}"
            );
        }

        /// `tests/linux-elf/src/threads.c`: two raw-`clone` threads, futex hand-off, 200,000 racing LDXR/STXR
        /// increments and a join. The interpreter's run of the same file is the reference.
        #[test]
        fn threads_match_the_interpreter() {
            let _guard = native_window_lock();
            let (want_out, want_code) = interpreted(THREADS, "threads");
            let (out, r) = native(THREADS, "threads");
            assert_eq!(out, want_out);
            assert_eq!(r.exit_code, want_code);
            assert_eq!(r.exit_code, 0);
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("counter=200000\n"), "{text}");
            assert!(text.contains("joined\n") && text.contains("tls ok\n"), "{text}");
        }

        /// `tgkill(1, 1, SIGABRT)` with no handler: the default action ends the process with 128 + 6.
        #[test]
        fn sigabrt_without_a_handler_exits_134_like_the_interpreter() {
            let _guard = native_window_lock();
            let elf = tiny_elf(&SIGABRT_CODE);
            let (_, want_code) = interpreted(&elf, "abort");
            let (_, r) = native(&elf, "abort");
            assert_eq!(want_code, 134);
            assert_eq!(r.exit_code, 134);
        }

        /// `rt_sigaction(SIGUSR1, SIG_IGN)` then `tgkill(.., SIGUSR1)`: the signal is dropped and the guest goes on.
        #[test]
        fn an_ignored_signal_is_dropped_like_the_interpreter() {
            let _guard = native_window_lock();
            let elf = tiny_elf(&SIG_IGN_CODE);
            let (_, want_code) = interpreted(&elf, "ign");
            let (_, r) = native(&elf, "ign");
            assert_eq!(want_code, 5);
            assert_eq!(r.exit_code, 5);
        }

        /// `tests/linux-elf/src/raised_signals.c` exits with its own status at the first failed `tkill`/`tgkill`
        /// check. Natively every one passes, and the run then stops at its first `BRK`: no `SIGTRAP` delivery here.
        #[test]
        fn raised_signals_reach_guest_handlers_natively_but_brk_does_not() {
            let _guard = native_window_lock();
            let e = run_native(RAISED_SIGNALS, &["raised".into()], &[], &[], &mut Capture::default()).unwrap_err();
            assert!(matches!(e, NativeError::Fault { signal: 5, .. }), "{e:?}");
        }

        /// `tests/linux-elf/src/fault_signals.c` installs SIGILL and SIGBUS handlers and then executes UDF and
        /// a misaligned LDXR. Natively both reach the guest handlers and match the interpreter.
        #[test]
        fn sigill_and_sigbus_handlers_match_the_interpreter() {
            let _guard = native_window_lock();
            let (want_out, want_code) = interpreted(FAULT_SIGNALS, "fault_signals");
            assert_eq!(want_code, 0);
            assert_eq!(want_out, b"SIGILL and SIGBUS delivery, siginfo and CLREX: ok\n");
            let (got_out, r) = native(FAULT_SIGNALS, "fault_signals");
            assert_eq!(r.exit_code, want_code);
            assert_eq!(got_out, want_out);
        }

        /// Registers a `SIGSEGV` handler (`SA_SIGINFO`), faults on `ldr x0, [xzr]`, skips the instruction
        /// in the handler and sets saved `x0 = 42`, then exits with `x0`.
        #[test]
        fn sigsegv_with_a_guest_handler_matches_the_interpreter() {
            let _guard = native_window_lock();
            #[rustfmt::skip]
            const CODE: [u32; 22] = [
                0xd100_83ff, // sub sp, sp, #32
                0x1000_01e2, // adr x2, handler ([16])
                0xd280_0083, // mov x3, #4 (SA_SIGINFO)
                0xa900_0fe2, // stp x2, x3, [sp, #0]
                0xa901_7fff, // stp xzr, xzr, [sp, #16]
                0xd280_0160, // mov x0, #11 (SIGSEGV)
                0x9100_03e1, // mov x1, sp
                0xd280_0002, // mov x2, #0
                0xd280_0103, // mov x3, #8
                0xd280_10c8, // mov x8, #134 (rt_sigaction)
                0xd400_0001, // svc #0
                0xd280_0000, // mov x0, #0
                0xf940_0000, // ldr x0, [x0] (SIGSEGV at addr 0)
                0xd280_0bc8, // mov x8, #94 (exit_group)
                0xd400_0001, // svc #0
                0x1400_0000, // b .
                // handler ([16]):
                0xd280_0549, // mov x9, #42
                0xf900_5c49, // str x9, [x2, #184] (ucontext->uc_mcontext.regs[0] = 42)
                0xf940_dc49, // ldr x9, [x2, #440] (ucontext->uc_mcontext.pc)
                0x9100_1129, // add x9, x9, #4
                0xf900_dc49, // str x9, [x2, #440]
                0xd65f_03c0, // ret
            ];
            let elf = tiny_elf(&CODE);
            let (_, want_code) = interpreted(&elf, "sigsegv");
            let (_, r) = native(&elf, "sigsegv");
            assert_eq!(want_code, 42);
            assert_eq!(r.exit_code, 42);
        }

        #[test]
        fn a_spin_loop_returns_the_bounded_entry_error() {
            let _guard = native_window_lock();
            let elf = tiny_elf(&[0x1400_0000]); // b .
            let t = Instant::now();
            let e = run_native_with(
                &elf,
                &["spin".into()],
                &[],
                &[],
                &mut Capture::default(),
                Duration::from_millis(300),
                false,
            )
            .unwrap_err();
            assert!(matches!(e, NativeError::Stalled { pc: TINY_ENTRY, .. }), "{e:?}");
            assert!(t.elapsed() >= Duration::from_millis(300), "gave up only at the bound");
        }
    }

    /// Static-PIE native tests that run on both AArch64 Linux and AArch64 macOS.
    #[cfg(all(target_arch = "aarch64", any(target_os = "linux", target_os = "macos")))]
    mod on_host_pie {
        use super::*;
        use crate::linux::runner::{Options, Stop, run};

        fn tiny_pie_elf(code: &[u32]) -> Vec<u8> {
            let text: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
            let total = (0x78 + text.len()) as u64;
            let mut b = Vec::new();
            b.extend_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1, 1, 0]);
            b.extend_from_slice(&[0u8; 8]);
            b.extend_from_slice(&3u16.to_le_bytes()); // ET_DYN (static-PIE)
            b.extend_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
            b.extend_from_slice(&1u32.to_le_bytes());
            b.extend_from_slice(&0x78u64.to_le_bytes()); // entry
            b.extend_from_slice(&64u64.to_le_bytes()); // phoff
            b.extend_from_slice(&0u64.to_le_bytes()); // shoff
            b.extend_from_slice(&0u32.to_le_bytes()); // flags
            for v in [64u16, 56, 1, 0, 0, 0] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            b.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
            b.extend_from_slice(&5u32.to_le_bytes()); // R+X
            for v in [0u64, 0, 0, total, total, 0x1000] {
                b.extend_from_slice(&v.to_le_bytes());
            }
            assert_eq!(b.len(), 0x78);
            b.extend_from_slice(&text);
            b
        }

        fn interpreted(elf: &[u8], name: &str) -> (Vec<u8>, i32) {
            let mut cap = Capture::default();
            let r = run(elf, &[name.to_string()], &Options::default(), &mut cap, &mut |_| {});
            let Stop::Exited(code) = r.stop else {
                panic!("interpreter did not exit: {r:?}");
            };
            (cap.out, code)
        }

        #[test]
        fn pie_sigabrt_and_sigign_match_interpreter() {
            let _guard = native_window_lock();
            #[rustfmt::skip]
            const SIGABRT_CODE: [u32; 8] = [
                0xd280_1068, 0xd280_0020, 0xd280_0021, 0xd280_00c2, 0xd400_0001, 0xd280_0bc8, 0xd280_0040, 0xd400_0001,
            ];
            let abort_elf = tiny_pie_elf(&SIGABRT_CODE);
            let (_, want) = interpreted(&abort_elf, "abort");
            let r = run_native(&abort_elf, &["abort".into()], &[], &[], &mut Capture::default()).unwrap();
            assert_eq!(want, 134);
            assert_eq!(r.exit_code, 134);

            #[rustfmt::skip]
            const SIG_IGN_CODE: [u32; 18] = [
                0xd100_83ff, 0xd280_0022, 0xa900_7fe2, 0xa901_7fff, 0xd280_0140, 0x9100_03e1, 0xd280_0002, 0xd280_0103,
                0xd280_10c8, 0xd400_0001, 0xd280_1068, 0xd280_0020, 0xd280_0021, 0xd280_0142, 0xd400_0001, 0xd280_0bc8,
                0xd280_00a0, 0xd400_0001,
            ];
            let ign_elf = tiny_pie_elf(&SIG_IGN_CODE);
            let (_, want_ign) = interpreted(&ign_elf, "ign");
            let r_ign = run_native(&ign_elf, &["ign".into()], &[], &[], &mut Capture::default()).unwrap();
            assert_eq!(want_ign, 5);
            assert_eq!(r_ign.exit_code, 5);
        }

        /// The `tgkill` enters the handler, which exits 7; a dropped signal would reach `exit_group(3)` instead.
        #[test]
        fn pie_raised_signal_reaches_the_guest_handler() {
            let _guard = native_window_lock();
            #[rustfmt::skip]
            const HANDLER_CODE: [u32; 21] = [
                0xd100_83ff, 0x1000_0222, 0xa900_7fe2, 0xa901_7fff, 0xd280_0140, 0x9100_03e1, 0xd280_0002, 0xd280_0103,
                0xd280_10c8, 0xd400_0001, 0xd280_1068, 0xd280_0020, 0xd280_0021, 0xd280_0142, 0xd400_0001, 0xd280_0bc8,
                0xd280_0060, 0xd400_0001,
                // handler: exit_group(7)
                0xd280_0bc8, 0xd280_00e0, 0xd400_0001,
            ];
            let elf = tiny_pie_elf(&HANDLER_CODE);
            let (_, want) = interpreted(&elf, "handler");
            let r = run_native(&elf, &["handler".into()], &[], &[], &mut Capture::default()).unwrap();
            assert_eq!(want, 7);
            assert_eq!(r.exit_code, 7);
        }

        #[test]
        fn pie_sigill_handler_matches_interpreter() {
            let _guard = native_window_lock();
            #[rustfmt::skip]
            const SIGILL_CODE: [u32; 21] = [
                0xd100_83ff, // sub sp, sp, #32
                0x1000_01c2, // adr x2, handler ([15])
                0xd280_0083, // mov x3, #4 (SA_SIGINFO)
                0xa900_0fe2, // stp x2, x3, [sp, #0]
                0xa901_7fff, // stp xzr, xzr, [sp, #16]
                0xd280_0080, // mov x0, #4 (SIGILL)
                0x9100_03e1, // mov x1, sp
                0xd280_0002, // mov x2, #0
                0xd280_0103, // mov x3, #8
                0xd280_10c8, // mov x8, #134 (rt_sigaction)
                0xd400_0001, // svc #0
                0x0000_0000, // udf #0 (SIGILL)
                0xd280_0bc8, // mov x8, #94 (exit_group)
                0xd400_0001, // svc #0
                0x1400_0000, // b .
                // handler ([15]):
                0xd280_0549, // mov x9, #42
                0xf900_5c49, // str x9, [x2, #184] (regs[0] = 42)
                0xf940_dc49, // ldr x9, [x2, #440] (pc)
                0x9100_1129, // add x9, x9, #4
                0xf900_dc49, // str x9, [x2, #440]
                0xd65f_03c0, // ret
            ];
            let elf = tiny_pie_elf(&SIGILL_CODE);
            let (_, want) = interpreted(&elf, "sigill");
            let r = run_native(&elf, &["sigill".into()], &[], &[], &mut Capture::default()).unwrap();
            assert_eq!(want, 42);
            assert_eq!(r.exit_code, 42);
        }

        #[test]
        fn pie_mte_dc_sigill_handler_matches_interpreter() {
            // The same program as above, but the faulting word is DC CGVADP, one of the ten
            // EL0 DC operations that need FEAT_MTE: the decoder makes it undefined, and native
            // execution must raise SIGILL at that pc too instead of letting the host CPU run it.
            let _guard = native_window_lock();
            #[rustfmt::skip]
            const MTE_DC_CODE: [u32; 21] = [
                0xd100_83ff, // sub sp, sp, #32
                0x1000_01c2, // adr x2, handler ([15])
                0xd280_0083, // mov x3, #4 (SA_SIGINFO)
                0xa900_0fe2, // stp x2, x3, [sp, #0]
                0xa901_7fff, // stp xzr, xzr, [sp, #16]
                0xd280_0080, // mov x0, #4 (SIGILL)
                0x9100_03e1, // mov x1, sp
                0xd280_0002, // mov x2, #0
                0xd280_0103, // mov x3, #8
                0xd280_10c8, // mov x8, #134 (rt_sigaction)
                0xd400_0001, // svc #0
                0xd50b_7d60, // dc cgvadp, x0 (FEAT_MTE: SIGILL)
                0xd280_0bc8, // mov x8, #94 (exit_group)
                0xd400_0001, // svc #0
                0x1400_0000, // b .
                // handler ([15]):
                0xd280_0549, // mov x9, #42
                0xf900_5c49, // str x9, [x2, #184] (regs[0] = 42)
                0xf940_dc49, // ldr x9, [x2, #440] (pc)
                0x9100_1129, // add x9, x9, #4
                0xf900_dc49, // str x9, [x2, #440]
                0xd65f_03c0, // ret
            ];
            let elf = tiny_pie_elf(&MTE_DC_CODE);
            let (_, want) = interpreted(&elf, "mte-dc");
            let r = run_native(&elf, &["mte-dc".into()], &[], &[], &mut Capture::default()).unwrap();
            assert_eq!(want, 42);
            assert_eq!(r.exit_code, 42);
        }
    }
}
