//! Native driver (stage 3b of the `ounce-nce` port): runs a static Linux ELF on the host CPU and routes
//! every `svc` it makes through the same syscall layer `run-elf` uses on the interpreter.
//!
//! `run-elf --cpu=native` calls this (see `runner::run_native_elf`); it is the only caller.
//! The loop mirrors `runner::run_traced`: thread syscalls first (`Threads`), then `Process::dispatch`.
//! Guest signals are not delivered here: a fault ends the run with [`NativeError::Fault`].

use super::elf;
use super::syscalls::{Outcome, Output, Process};
use super::threads::{SYS_TGKILL, SYS_TKILL, Step, Threads};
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
    Unimplemented { pc: u64, why: String },
    /// `rt_sigreturn` with an unreadable frame.
    BadSigreturn { pc: u64 },
    /// A sleep or deadlock limit of the syscall layer.
    Budget(String),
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
            Self::Unimplemented { pc, why } => write!(f, "{why} at pc={pc:#x}"),
            Self::BadSigreturn { pc } => write!(f, "invalid rt_sigreturn frame at pc={pc:#x}"),
            Self::Budget(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for NativeError {}

/// What the driver needs from an engine: run the current thread until it needs the host.
trait Engine {
    fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> NceExit;
}

impl Engine for NceEngine {
    fn run(&mut self, cpu: &mut Cpu, mmu: &mut Memory, tick: &dyn Fn() -> u64) -> NceExit {
        NceEngine::run(self, cpu, mmu, tick)
    }
}

/// Loads `bytes` (a static ELF) into a native window, runs it on the host CPU and answers its syscalls.
/// Guest writes to fd 1 and 2 go to `out`. Linux AArch64 only; elsewhere the window cannot be reserved
/// and this returns [`NativeError::Load`]. Each call reserves fixed addresses, so two runs of programs
/// whose windows overlap must not be alive at once.
pub fn run_native(
    bytes: &[u8],
    args: &[String],
    env: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
) -> Result<NativeRun, NativeError> {
    run_native_with(bytes, args, env, stdin, out, STALL_LIMIT)
}

fn run_native_with(
    bytes: &[u8],
    args: &[String],
    env: &[String],
    stdin: &[u8],
    out: &mut dyn Output,
    stall: Duration,
) -> Result<NativeRun, NativeError> {
    let mut program = elf::load_native(bytes).map_err(|e| NativeError::Load(e.to_string()))?;
    let execfn = args.first().map_or("a.out", String::as_str);
    let (sp, auxv) =
        elf::build_stack_with_auxv(&mut program.memory, &program.layout, &program.image, args, env, execfn)
            .map_err(|e| NativeError::Setup(format!("cannot build process stack: {e}")))?;
    let mut engine = NceEngine::new(&mut program.memory, program.ctx_va, vec![]).map_err(NativeError::Setup)?;
    let mut cpu = Cpu::new();
    cpu.set_linux_counter(false);
    cpu.regs.pc = program.image.entry;
    cpu.regs.sp = sp;
    let mut proc = Process::with_layout(program.image.brk_start, program.layout);
    proc.set_auxv(auxv);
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
    let mut threads = Threads::new();
    let mut syscalls = 0u64;
    let mut last_svc = Instant::now();
    loop {
        match engine.run(cpu, mmu, &tick) {
            NceExit::Svc(id) => {
                last_svc = Instant::now();
                let pc = cpu.regs.pc.wrapping_sub(4);
                if id != 0 {
                    return Err(NativeError::UnhandledSvc { pc, id });
                }
                let nr = cpu.regs.read_x(8);
                let mut args: [u64; 6] = std::array::from_fn(|i| cpu.regs.read_x(i as u8));
                syscalls += 1;
                if nr == 139 {
                    proc.signal_return(cpu, mmu)
                        .map_err(|_| NativeError::BadSigreturn { pc })?;
                    continue;
                }
                // signals are the process's: a tkill/tgkill aimed at any live thread goes to the process
                if nr == SYS_TKILL && threads.is_live(args[0]) {
                    args[0] = super::syscalls::PID;
                } else if nr == SYS_TGKILL && threads.is_live(args[1]) {
                    args[1] = super::syscalls::PID;
                }
                match threads.syscall(nr, args, cpu, mmu) {
                    Step::NotMine => {}
                    Step::Return(v) => {
                        cpu.regs.write_x(0, v as u64);
                        continue;
                    }
                    Step::Switched => continue,
                    Step::ProcessExit(exit_code) => return Ok(NativeRun { exit_code, syscalls }),
                    Step::Deadlock(why) => return Err(NativeError::Budget(why)),
                }
                match proc.dispatch(nr, args, mmu, out) {
                    Outcome::Return(v) => cpu.regs.write_x(0, v as u64),
                    Outcome::Exit(exit_code) => return Ok(NativeRun { exit_code, syscalls }),
                    Outcome::BudgetExhausted(why) => return Err(NativeError::Budget(why)),
                    Outcome::Unimplemented(why) => return Err(NativeError::Unimplemented { pc, why }),
                }
            }
            NceExit::Preempted => {
                if last_svc.elapsed() >= stall {
                    return Err(NativeError::Stalled {
                        pc: cpu.regs.pc,
                        after: stall,
                    });
                }
                threads.preempt(cpu);
            }
            NceExit::Fault { pc, signal, addr } => return Err(NativeError::Fault { pc, signal, addr }),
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
    use crate::linux::layout::Layout;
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
    fn a_guest_that_never_makes_a_syscall_stops_at_the_bound() {
        let mut preempts = 0u64;
        let mut engine = Fake(|_: &mut Cpu, _: &mut Memory| {
            preempts += 1;
            std::thread::sleep(Duration::from_millis(1));
            NceExit::Preempted
        });
        let t = Instant::now();
        let e = run_fake(&mut engine, &mut Capture::default(), Duration::from_millis(300)).unwrap_err();
        assert!(matches!(e, NativeError::Stalled { .. }), "{e:?}");
        assert!(t.elapsed() >= Duration::from_millis(300), "gave up only at the bound");
        assert!(preempts > 1, "re-entered after a preemption before giving up");
    }

    #[test]
    fn a_syscall_restarts_the_stall_clock() {
        let mut step = 0;
        let mut engine = Fake(|cpu: &mut Cpu, _: &mut Memory| {
            step += 1;
            match step {
                1..=2 => {
                    std::thread::sleep(Duration::from_millis(100));
                    NceExit::Preempted
                }
                // 200 ms in: inside the 300 ms bound
                3 => svc(cpu, 172, &[]),
                // another 200 ms: past 300 ms counted from the start, inside it counted from the svc
                4..=5 => {
                    std::thread::sleep(Duration::from_millis(100));
                    NceExit::Preempted
                }
                _ => svc(cpu, 94, &[0]),
            }
        });
        let r = run_fake(&mut engine, &mut Capture::default(), Duration::from_millis(300)).unwrap();
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.syscalls, 2);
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
        let e = run_fake(&mut engine, &mut Capture::default(), STALL_LIMIT).unwrap_err();
        assert!(matches!(e, NativeError::Unimplemented { pc: 0x1000, .. }), "{e:?}");
    }

    /// The stack goes inside the native window, below `stack_top`, 16-byte aligned, with argv readable.
    #[test]
    fn the_stack_is_built_inside_the_native_window() {
        let hello = include_bytes!("../../tests/linux-elf/bin/hello.elf");
        let mut mmu = Memory::new();
        let image = elf::load(hello, &mut mmu, &Layout::emulated()).unwrap();
        let (layout, window) = Layout::native(0x20_0000, 0x21_1000).unwrap();
        let args = ["prog".to_string(), "x".to_string()];
        let (sp, _) =
            elf::build_stack_with_auxv(&mut mmu, &layout, &image, &args, &["K=V".to_string()], "prog").unwrap();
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
        let (native, _) = Layout::native(0x20_0000, 0x21_1000).unwrap();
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
            )
            .unwrap_err();
            assert!(matches!(e, NativeError::Stalled { pc: TINY_ENTRY, .. }), "{e:?}");
            assert!(t.elapsed() >= Duration::from_millis(300), "gave up only at the bound");
        }
    }
}
