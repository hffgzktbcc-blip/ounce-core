use super::runner::{Options, Report, Stop, describe_regs, run};
use super::syscalls::Output;
use super::{elf, layout::Layout};
use crate::cpu::CpuTier;
use crate::mmu::memory::{Memory, Permission};

const HELLO: &[u8] = include_bytes!("../../tests/linux-elf/bin/hello.elf");
const EXITCODE: &[u8] = include_bytes!("../../tests/linux-elf/bin/exitcode.elf");
const ARGS: &[u8] = include_bytes!("../../tests/linux-elf/bin/args.elf");
const PIE: &[u8] = include_bytes!("../../tests/linux-elf/bin/pie.elf");
const FAKELD: &[u8] = include_bytes!("../../tests/linux-elf/bin/fakeld.elf");
const DYNMAIN: &[u8] = include_bytes!("../../tests/linux-elf/bin/dynmain.elf");
const READFILE: &[u8] = include_bytes!("../../tests/linux-elf/bin/readfile.elf");
const THREADS: &[u8] = include_bytes!("../../tests/linux-elf/bin/threads.elf");
const MTEXEC: &[u8] = include_bytes!("../../tests/linux-elf/bin/mtexec.elf");
const MAPFILE: &[u8] = include_bytes!("../../tests/linux-elf/bin/mapfile.elf");
const MEMORY: &[u8] = include_bytes!("../../tests/linux-elf/bin/memory.elf");
const BADSYS: &[u8] = include_bytes!("../../tests/linux-elf/bin/badsyscall.elf");
const ENVCWD: &[u8] = include_bytes!("../../tests/linux-elf/bin/envcwd.elf");
const BASIC_MATH: &[u8] = include_bytes!("../../tests/linux-elf/bin/basic_math.elf");
const FORKPIPE: &[u8] = include_bytes!("../../tests/linux-elf/bin/forkpipe.elf");
const PIPELINE: &[u8] = include_bytes!("../../tests/linux-elf/bin/pipeline.elf");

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

fn go(elf: &[u8], args: &[&str], tier: CpuTier) -> (Report, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut cap = Capture::default();
    let opts = Options {
        tier,
        ..Options::default()
    };
    let r = run(elf, &argv, &opts, &mut cap, &mut |_| {});
    (r, String::from_utf8_lossy(&cap.out).into_owned())
}

/// `go` with `--strict-syscalls`: an unknown syscall number stops the run.
fn go_strict(elf: &[u8], args: &[&str], tier: CpuTier) -> (Report, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut cap = Capture::default();
    let opts = Options {
        tier,
        strict_syscalls: true,
        ..Options::default()
    };
    let r = run(elf, &argv, &opts, &mut cap, &mut |_| {});
    (r, String::from_utf8_lossy(&cap.out).into_owned())
}

/// Guest stdout is LF; `include_str!` of a `*.expected` fixture can be CRLF on a Windows checkout.
fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n")
}

const TIERS: [CpuTier; 3] = [CpuTier::Interpreter, CpuTier::Tier3, CpuTier::Tier4];

#[test]
fn hello_world() {
    for t in TIERS {
        let (r, out) = go(HELLO, &["hello"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{r:?}");
        assert_eq!(out, "hello from aarch64 linux\n");
    }
}

#[test]
fn exit_code_propagates() {
    for t in TIERS {
        let (r, _) = go(EXITCODE, &["exitcode"], t);
        assert_eq!(r.stop, Stop::Exited(42));
        assert_eq!(r.exit_status(), 42);
    }
}

#[test]
fn basic_math_execution() {
    for t in TIERS {
        let (r, out) = go(BASIC_MATH, &["basic_math"], t);
        assert_eq!(r.stop, Stop::Exited(42), "{r:?}");
        assert_eq!(out, "calculating 15 + 27 = 42\n");
    }
}

#[test]
fn argv_and_auxv_reach_the_program() {
    for t in TIERS {
        let (r, out) = go(ARGS, &["args", "one", "two words"], t);
        assert_eq!(r.stop, Stop::Exited(3), "{r:?}");
        assert_eq!(out, "argc=3\nargv: args\nargv: one\nargv: two words\npagesz=4096\n");
    }
}

#[test]
fn brk_mmap_munmap_writev() {
    // heap bytes (i*7)&0xff over 12288 bytes; mmap bytes (i^0x55)&0xff over 65536 bytes.
    let heap: u64 = (0..3 * 4096u64).map(|i| (i * 7) & 0xff).sum();
    let map: u64 = (0..65536u64).map(|i| (i ^ 0x55) & 0xff).sum();
    for t in TIERS {
        let (r, out) = go(MEMORY, &["memory"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{r:?}");
        assert_eq!(out, format!("heap_sum={heap}\nmmap_sum={map}\nheap_sum=\n"));
    }
}

#[test]
fn unknown_syscall_returns_enosys_and_the_guest_carries_on() {
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            ..Options::default()
        };
        let r = run(BADSYS, &["badsyscall".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(r.detail.stop_kind, "clean_exit");
        assert_eq!(String::from_utf8_lossy(&cap.out), "before\nafter\n");
        assert_eq!(
            String::from_utf8_lossy(&cap.err),
            "[run-elf] unimplemented Linux syscall 280 (bpf): returning -ENOSYS\n"
        );
    }
}

/// The guest reads `-ENOSYS` in `x0`; the note is printed once per syscall number, so a loop cannot flood stderr.
#[test]
fn unknown_syscall_puts_enosys_in_x0_and_notes_each_number_once() {
    let elf = tiny_elf(&[
        0xD280_2308, // mov x8, #280
        0xD400_0001, // svc #0
        0xD400_0001, // svc #0 (x8 still 280)
        0xCB00_03E0, // neg x0, x0
        0xD280_0BA8, // mov x8, #93
        0xD400_0001, // svc #0
    ]);
    let mut cap = Capture::default();
    let r = run(
        &elf,
        &["enosys".to_string()],
        &Options::default(),
        &mut cap,
        &mut |_| {},
    );
    assert_eq!(r.stop, Stop::Exited(38), "{r:?}");
    assert_eq!(
        String::from_utf8_lossy(&cap.err),
        "[run-elf] unimplemented Linux syscall 280 (bpf): returning -ENOSYS\n"
    );
}

#[test]
fn unknown_syscall_is_diagnosed_by_number() {
    for t in TIERS {
        let (r, out) = go_strict(BADSYS, &["badsyscall"], t);
        assert_eq!(out, "before\n");
        let Stop::Failed { diagnosis, status } = r.stop else {
            panic!("expected failure: {r:?}")
        };
        assert_eq!(status, 70);
        assert!(diagnosis.contains("syscall 280 (bpf)"), "{diagnosis}");
        assert!(diagnosis.contains("pc=0x"), "{diagnosis}");
    }
}

/// Naming a syscall does not implement it. The diagnosis for a call the runner still rejects includes the
/// Linux name; a number with no entry stays a bare number.
#[test]
fn syscall_name_is_included_in_the_unimplemented_diagnosis() {
    use super::syscalls::{Outcome, Process, syscall_name};
    use crate::mmu::Memory;

    assert_eq!(syscall_name(114), Some("clock_getres"));
    assert_eq!(syscall_name(59), Some("pipe2"));
    assert_eq!(syscall_name(165), Some("getrusage"));
    assert_eq!(syscall_name(179), Some("sysinfo"));
    assert_eq!(syscall_name(233), Some("madvise"));
    assert_eq!(syscall_name(280), Some("bpf"));
    assert_eq!(syscall_name(293), Some("rseq"));
    assert_eq!(syscall_name(0), None);

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    assert_eq!(syscall_name(179), Some("sysinfo"));
    for (nr, name) in [(167u64, "prctl"), (280, "bpf")] {
        let Outcome::UnknownSyscall(msg) = proc.dispatch(nr, [1, 2, 3, 4, 5, 6], &mut mem, &mut out) else {
            panic!("{name} must stay unimplemented");
        };
        let expect = format!("unimplemented Linux syscall {nr} ({name}); args x0..x5 = 0x1, 0x2, 0x3, 0x4, 0x5, 0x6");
        assert_eq!(msg, expect);
    }
    let Outcome::UnknownSyscall(msg) = proc.dispatch(0, [0; 6], &mut mem, &mut out) else {
        panic!("syscall 0 must stay unimplemented");
    };
    assert_eq!(
        msg,
        "unimplemented Linux syscall 0; args x0..x5 = 0x0, 0x0, 0x0, 0x0, 0x0, 0x0"
    );
}

/// `ZERO {ZA}` (FEAT_SME) is a valid encoding that ounce-core does not decode yet: an emulator gap,
/// so it keeps stopping with the unimplemented-instruction diagnosis (not SIGILL).
const SME_ZERO: u32 = 0xC008_00FF;

#[test]
fn unimplemented_instruction_is_diagnosed_by_word() {
    let elf = tiny_elf(&[SME_ZERO]);
    for tier in TIERS {
        let (r, _) = go(&elf, &["sme_zero"], tier);
        let Stop::Failed { diagnosis, status } = r.stop else {
            panic!("expected failure: {r:?}")
        };
        assert_eq!(status, 71, "{tier:?}");
        assert!(diagnosis.contains("instruction word 0xc00800ff"), "{diagnosis}");
        assert!(diagnosis.contains("Unimplemented instruction"), "{diagnosis}");
    }
}

#[test]
fn flagm_instructions_execute_across_all_tiers() {
    // Exercise RMIF, SETF8, SETF16, and CFINV in one guest program and return NZCV>>28 via exit().
    // x0 = 0x0000_00F0 -> rmif x0, #4, #15 sets NZCV=0xF;
    // x1 = 0x0000_0100 -> setf8 w1 sets N=0, Z=1, V=1, preserves C=1 (NZCV=0x7);
    // x2 = 0x0000_8000 -> setf16 w2 sets N=1, Z=0, V=1, preserves C=1 (NZCV=0xB);
    // cfinv toggles C=1->0 (NZCV=0x9); mrs x0, nzcv; lsr x0, x0, #28; exit(x0) -> status 9.
    let code = [
        0xD280_1E00, // mov x0, #0xf0
        0xBA02_040F, // rmif x0, #4, #15
        0xD280_2001, // mov x1, #0x100
        0x3A00_082D, // setf8 w1
        0xD290_0002, // mov x2, #0x8000
        0x3A00_484D, // setf16 w2
        0xD500_401F, // cfinv
        0xD53B_4200, // mrs x0, nzcv
        0xD35C_FC00, // lsr x0, x0, #28
        0xD280_0BA8, // mov x8, #93 (SYS_exit)
        0xD400_0001, // svc #0
    ];
    let elf = tiny_elf(&code);
    for tier in TIERS {
        let (r, _) = go(&elf, &["flagm"], tier);
        assert_eq!(r.stop, Stop::Exited(9), "flagm on {tier:?}: {r:?}");
    }
}

/// With no handler, UDF and the rest of the reserved class kill the guest with SIGILL (status 128 + 4), as on
/// Linux, and the diagnosis still names the word.
#[test]
fn undefined_encodings_without_a_handler_end_in_sigill_on_every_tier() {
    for word in [0x0000_0000u32, 0x0000_ffff, 0x0001_0000, 0x01ff_ffff] {
        let elf = tiny_elf(&[word]);
        for tier in TIERS {
            let (r, _) = go(&elf, &["udf"], tier);
            let Stop::Failed { diagnosis, status } = r.stop else {
                panic!("expected failure: {r:?}")
            };
            assert_eq!(status, 132, "{word:#x} on {tier:?}");
            assert!(diagnosis.contains("SIGILL"), "{diagnosis}");
            assert!(
                diagnosis.contains(&format!("instruction word {word:#010x}")),
                "{diagnosis}"
            );
        }
    }
}

/// Ignoring SIGILL does not help a forced signal: the kernel resets the action to default and kills the process.
#[test]
fn ignored_sigill_is_still_fatal() {
    let elf = tiny_elf(&[
        0xd280_0029,
        0xa9be_7fe9,
        0xa901_7fff,
        0xd280_0080,
        0x9100_03e1,
        0xd280_0002,
        0xd280_0103,
        0xd280_10c8,
        0xd400_0001, // rt_sigaction(SIGILL, {SIG_IGN}, NULL, 8)
        0x0000_0000, // udf #0
    ]);
    for tier in TIERS {
        let (r, _) = go(&elf, &["ign"], tier);
        assert!(matches!(r.stop, Stop::Failed { status: 132, .. }), "{tier:?}: {r:?}");
    }
}

/// `fault_signals.c`: a guest handler receives SIGILL (UDF, reserved word, EL1 MSR, unexposed MRS) with
/// `ILL_ILLOPC` and `si_addr` = pc, and SIGBUS (misaligned LDXR/LDAXR/LDXRH/STXR/LDXP/LDAXP/STXP) with `BUS_ADRALN`
/// and `si_addr` = the address; the handler skips the instruction and the guest continues. CLREX clears the monitor.
#[test]
fn guest_handlers_receive_sigill_and_sigbus_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/fault_signals.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["fault_signals"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "SIGILL and SIGBUS delivery, siginfo and CLREX: ok\n", "{tier:?}");
    }
}

/// `raised_signals.c`: `tgkill`/`tkill` and `BRK` reach a guest handler. The fixture checks `siginfo`, the saved
/// registers, blocked-then-unblocked order and a self-raise; it also passes on Linux AArch64 hardware (Apple M3).
#[test]
fn raised_signals_and_brk_reach_guest_handlers_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/raised_signals.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["raised_signals"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "raised signals and SIGTRAP delivery: ok\n", "{tier:?}");
    }
}

/// `sigchld.c`: a forked child exiting raises `SIGCHLD` in the parent with the child's pid and
/// exit code (`CLD_EXITED`); blocked it stays pending until unblocked; the default disposition drops
/// it and `wait4` still reaps; `SIG_IGN` and `SA_NOCLDWAIT` auto-reap the child (`wait4` says
/// `ECHILD`, as Linux's `do_notify_parent`), `SIG_IGN` sending no signal and `SA_NOCLDWAIT` with a
/// handler still sending it.
#[test]
fn sigchld_is_raised_on_child_exit_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/sigchld.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["sigchld"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            out,
            "handler pid=2 status=42 code=1\n\
             blocked then unblocked: pid=3 status=7\n\
             default SIGCHLD dropped, wait4 reaped; ignored SIGCHLD auto-reaped, wait4 ECHILD\n\
             SA_NOCLDWAIT: ECHILD and handler ran\n\
             sigchld: ok\n",
            "{tier:?}"
        );
    }
}

/// `killother.c`: `kill(2)` at another guest process: a forked child signalled by its parent, reaped
/// with Linux's signalled wait status (`WIFSIGNALED`/`WTERMSIG`), plus `kill(pid, 0)` existence
/// checks, `ESRCH` for a missing pid, `SIGKILL` beating a handler, a handler signal delivered at the
/// child's next syscall boundary, and a blocked signal delivered when unblocked. It also runs
/// unchanged on Linux AArch64 hardware, the reference for the wait-status encoding.
#[test]
fn kill_of_another_guest_process_reports_linux_wait_status_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/killother.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["killother"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            out, "signalled 15\nsigkill 9\nhandler ok\nblocked then delivered 15\nkillother: ok\n",
            "{tier:?}"
        );
    }
}

/// `pollchild.c`: a parent that polls for its forked child lets the child run. It loops on
/// `wait4(WNOHANG)`, on `sched_yield` over a non-blocking pipe, and on a short sleep between
/// `wait4(WNOHANG)` polls, on `waitid(WNOHANG)`, and on `kill(pid, 0)` probes over a non-blocking pipe,
/// each bounded at 100,000 polls. Before the scheduler yielded on a poll the
/// child never got a turn and the parent spun to the end of its bound (or the instruction budget). It
/// also runs unchanged on Linux AArch64 hardware.
#[test]
fn a_parent_polling_for_its_child_lets_the_child_run_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/pollchild.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["pollchild"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            out, "wnohang ok\nyield ok\nsleep ok\nwaitid ok\nkill0 ok\npollchild: ok\n",
            "{tier:?}"
        );
    }
}

/// `orphan.c`: a process exiting reparents its children to the main process (init, pid 1), as
/// Linux reparents orphans to init: a living grandchild sees `getppid() == 1`, an already-exited
/// grandchild (a zombie) moves to init and is reaped with its status, the exit signal a grandchild
/// was cloned with becomes `SIGCHLD`, and init is sent one for the adopted zombie.
#[test]
fn orphans_are_reparented_to_the_main_process_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/orphan.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["orphan"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            out,
            "living grandchild reparented: 10752\nadopted zombie reaped: 2048 14080\n\
             non-SIGCHLD grandchild: pending 65536\nadopted zombie queued SIGCHLD: pending 65536 status 14080\n\
             orphan: ok\n",
            "{tier:?}"
        );
    }
}

#[test]
fn rt_sigpending_reports_blocked_raised_signals_and_validates_args() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, PID, Process, SYS_RT_SIGACTION, SYS_RT_SIGPROCMASK};
    use crate::mmu::{Memory, Permission};
    const SYS_TGKILL: u64 = 131;
    const SYS_RT_SIGPENDING: u64 = 136;
    const SIGUSR2: u64 = 12;

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    mem.map_range(0x10000, 4096, Permission::READ_WRITE);

    let set_ptr = 0x10000u64;
    let pend_ptr = 0x10100u64;
    let action_ptr = 0x10200u64;

    // Block SIGUSR2 and raise it while blocked.
    mem.write_u64(set_ptr, 1 << (SIGUSR2 - 1)).unwrap();
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [0, set_ptr, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_TGKILL, [PID, PID, SIGUSR2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // rt_sigpending must report SIGUSR2 pending.
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [pend_ptr, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(pend_ptr).unwrap(), 1 << (SIGUSR2 - 1));

    // Error handling and partial sigsetsize matching Linux do_sigpending.
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [pend_ptr, 16, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [0, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [0x9000_0000, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    mem.write_u32(pend_ptr + 0x20, 0).unwrap();
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [pend_ptr + 0x20, 4, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(pend_ptr + 0x20).unwrap(), 1 << (SIGUSR2 - 1));

    // Ignore and unblock SIGUSR2; pending set becomes empty.
    mem.write_u64(action_ptr, 1).unwrap(); // SIG_IGN
    assert_eq!(
        proc.dispatch(SYS_RT_SIGACTION, [SIGUSR2, action_ptr, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [1, set_ptr, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [pend_ptr, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(pend_ptr).unwrap(), 0);
}

/// `mmap_eof_sigbus.c`: a page of a file mapping wholly past the end of the file raises `SIGBUS` (`BUS_ADRERR`),
/// the rest of the last file page reads as zero, and the unhandled fault ends the process with status 135. The
/// expected text is the fixture's output on Linux AArch64 hardware (Apple M3).
#[test]
fn a_file_page_past_eof_raises_sigbus_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/mmap_eof_sigbus.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["mmap_eof_sigbus"], tier);
        assert_eq!(
            out,
            "head: sig=0 code=0 off=0 val=65\n\
             tail: sig=0 code=0 off=0 val=0\n\
             past: sig=7 code=2 off=4096 val=-1\n\
             far: sig=7 code=2 off=8200 val=-1\n\
             private: sig=7 code=2 off=4100 val=-1\n\
             offset: sig=7 code=2 off=1 val=-1\n\
             store-rw: sig=7 code=2 off=4096\n\
             store-ro: sig=11 code=2 off=4096\n\
             none: sig=11 code=2 off=4096 val=-1\n\
             unprotected: sig=7 code=2 off=4096 val=-1\n\
             reprotect: sig=7 code=2 off=4096 val=-1\n\
             write=-1\n\
             unmapped: sig=11 code=1 off=4096 val=-1\n",
            "{tier:?}: {r:?}"
        );
        assert!(matches!(r.stop, Stop::Failed { status: 135, .. }), "{tier:?}: {r:?}");
    }
}

/// `mmap_shared_write.c`: stores to a writable `MAP_SHARED` file mapping reach the file and file writes reach the
/// mapping. The expected text is the fixture's output on Linux AArch64 (arm64 Docker on an Apple M3).
#[test]
fn a_shared_writable_file_mapping_is_coherent_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/mmap_shared_write.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["mmap_shared_write"], tier);
        assert_eq!(
            out,
            "store->pread=abcd\n\
             pwrite->load=wxyz\n\
             msync=0 async=0 unaligned=22 flags=22 empty=0\n\
             tail: len=8292 load=T\n\
             kernel-store->pread=PIPE\n\
             store->write(pipe)=abQd\n\
             none->read=none\n\
             munmap->pread=M\n\
             rest->pread=S\n\
             after=SU\n\
             mprotect->pread=late\n\
             msync-anon=0 msync-hole=12\n\
             unlinked msync=0 load=z\n",
            "{tier:?}: {r:?}"
        );
        assert!(matches!(r.stop, Stop::Exited(0)), "{tier:?}: {r:?}");
    }
}

/// What a copy of the file cannot keep coherent stops the run instead of going on with wrong bytes.
#[test]
fn a_shared_writable_file_mapping_stops_where_it_cannot_stay_coherent() {
    let elf = include_bytes!("../../tests/linux-elf/bin/mmap_shared_write.elf");
    for (mode, why) in [
        ("grow", "changed size"),
        ("shrink", "changed size"),
        ("twice", "second mapping"),
        ("mremap", "mremap"),
        ("protect", "second mapping"),
    ] {
        for tier in TIERS {
            let (r, out) = go(elf, &["mmap_shared_write", mode], tier);
            assert_eq!(out, "", "{mode} {tier:?}: {r:?}");
            let report = format!("{r:?}");
            assert!(
                report.contains("MAP_SHARED") && report.contains(why),
                "{mode} {tier:?}: {report}"
            );
        }
    }
}

/// With no `SIGTRAP` handler a `BRK` stays the status 71 stop it has always been (Linux itself reports 133).
#[test]
fn brk_without_a_handler_stays_a_breakpoint_stop_on_every_tier() {
    let elf = tiny_elf(&[0xd420_0000]); // brk #0
    for tier in TIERS {
        let (r, _) = go(&elf, &["brk"], tier);
        let Stop::Failed { diagnosis, status } = r.stop else {
            panic!("expected failure: {r:?}")
        };
        assert_eq!(status, 71, "{tier:?}");
        assert!(diagnosis.contains("BRK #0x0 breakpoint hit"), "{diagnosis}");
    }
}

/// With per-thread signal masks and queues, a raised signal with a handler and two threads
/// delivers to the targeted thread instead of stopping as unimplemented.
#[test]
fn a_raised_signal_with_a_handler_and_two_threads_delivers_to_the_target_thread() {
    use super::runner::{SvcAction, handle_svc};
    use super::syscalls::{PID, Process};
    use super::threads::Threads;
    use crate::cpu::Cpu;
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mmu = Memory::new();
    mmu.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut cpu = Cpu::new();
    cpu.regs.sp = 0x5000;
    let mut threads = Threads::new(PID as u32);
    let mut out = Capture::default();
    let mut syscalls = 0;
    let mut call = |nr: u64, args: [u64; 6], cpu: &mut Cpu, mmu: &mut Memory, threads: &mut Threads| {
        cpu.regs.write_x(8, nr);
        for (i, a) in args.iter().enumerate() {
            cpu.regs.write_x(i as u8, *a);
        }
        handle_svc(0, cpu, mmu, &mut proc, threads, &mut out, &mut syscalls, None)
    };
    mmu.write_u64(0x1000, 0x40_8000).unwrap(); // sa_handler
    let installed = call(134, [10, 0x1000, 0, 8, 0, 0], &mut cpu, &mut mmu, &mut threads);
    assert!(matches!(installed, SvcAction::Continue));
    // clone with pthread_create's flags
    let cloned = call(
        220,
        [0x3d0f00, 0x3000, 0x2000, 0x2100, 0x2200, 0],
        &mut cpu,
        &mut mmu,
        &mut threads,
    );
    assert!(matches!(cloned, SvcAction::Continue));
    let other_tid = cpu.regs.read_x(0);
    let tid = u64::from(threads.current_tid());
    // Signal aimed at the other thread stays queued until that thread runs.
    let to_other = call(131, [PID, other_tid, 10, 0, 0, 0], &mut cpu, &mut mmu, &mut threads);
    assert!(matches!(to_other, SvcAction::Continue));
    assert_ne!(
        cpu.regs.pc, 0x40_8000,
        "other thread's signal must not hit current thread"
    );
    // Signal aimed at the current thread delivers directly to its handler.
    let raised = call(131, [PID, tid, 10, 0, 0, 0], &mut cpu, &mut mmu, &mut threads);
    assert!(matches!(raised, SvcAction::Continue));
    assert_eq!(cpu.regs.pc, 0x40_8000);
    assert_eq!(cpu.regs.x[0], 10);
}

/// `mt_signals.elf`: per-thread signal masks (inherited on clone), per-thread `sigaltstack`
/// (starts `SS_DISABLE` on new threads), `tgkill` delivery with `SI_TKILL` onto the target's own
/// alternate stack, and process-directed `kill` delivered to the only unblocked thread with
/// `SI_USER`. Expected output recorded from `qemu-aarch64` 8.2.2 on `x86_64` Linux (exit 0).
#[test]
fn multi_thread_signals_per_thread_masks_altstack_and_tgkill_match_linux() {
    const MT_SIGNALS: &[u8] = include_bytes!("../../tests/linux-elf/bin/mt_signals.elf");
    const WANT: &str = "\
inherited_mask=ok\n\
initial_altstack=disabled\n\
tgkill_t1=ok\n\
tgkill_t2=ok\n\
kill_unblocked_t1=ok\n\
wrong_delivery=0\n";
    for tier in TIERS {
        let (r, out) = go(MT_SIGNALS, &["mt_signals"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?} default: {r:?}\n{out}");
        assert_eq!(out, WANT, "{tier:?} default");
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            seed: Some(42),
            ..Options::default()
        };
        let r_seeded = run(MT_SIGNALS, &["mt_signals".to_string()], &opts, &mut cap, &mut |_| {});
        let out_seeded = String::from_utf8_lossy(&cap.out).into_owned();
        assert_eq!(
            r_seeded.stop,
            Stop::Exited(0),
            "{tier:?} seed=42: {r_seeded:?}\n{out_seeded}"
        );
        assert_eq!(out_seeded, WANT, "{tier:?} seed=42");
    }
}

const SIGWAIT: &[u8] = include_bytes!("../../tests/linux-elf/bin/sigwait.elf");

/// `sigwait.c` (#1091 M4): `rt_sigtimedwait`'s errno order, what it takes first from the two queues, the
/// `siginfo`, timeouts, waits ended by another thread, a timer and another process, and EINTR.
/// `sigwait.expected` is what this same ELF printed under `qemu-aarch64` 8.2.2 on `x86_64` Linux 6.18.
#[test]
fn sigwait_matches_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/sigwait.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                ..Options::default()
            };
            let r = run(SIGWAIT, &["sigwait".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// A wait that nothing can end (`qemu-aarch64` hangs on all three) stops the run as other deadlocks do. A
/// periodic `SIGALRM` that every thread blocks ends no wait, so it must not keep the run going either.
#[test]
fn a_sigwait_that_nothing_can_end_is_a_deadlock_on_every_tier() {
    for (mode, waiters) in [("forever", 1), ("forever-threads", 2), ("forever-alarm", 1)] {
        for tier in TIERS {
            let (r, out) = go(SIGWAIT, &["sigwait", mode], tier);
            assert_eq!(out, "", "{mode} {tier:?}: {r:?}");
            let Stop::Failed { status, diagnosis } = &r.stop else {
                panic!("{mode} {tier:?}: {r:?}")
            };
            assert_eq!(*status, 73, "{mode} {tier:?}: {diagnosis}");
            assert!(diagnosis.starts_with("deadlock: "), "{mode} {tier:?}: {diagnosis}");
            assert_eq!(
                diagnosis.matches("waiting in sigtimedwait").count(),
                waiters,
                "{mode} {tier:?}: {diagnosis}"
            );
        }
    }
}

/// The leader exits while the only other thread is in a timed `sigtimedwait`: the wait still ends, and the
/// dead leader's empty mask no longer counts when a process signal is sent. Output as `qemu-aarch64` 8.2.2.
#[test]
fn a_sigwait_outlives_the_thread_group_leader_on_every_tier() {
    for tier in TIERS {
        let (r, out) = go(SIGWAIT, &["sigwait", "leader-exits"], tier);
        assert_eq!(
            out, "wait_across_leader_exit=-11\nthen_process_signal=10\n",
            "{tier:?}: {r:?}"
        );
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}");
    }
}

/// Two processes' `sigtimedwait` timeouts come in the order of their lengths, and a child polling with a short one
/// does not hold up its parent's longer wait. Output as `qemu-aarch64` 8.2.2.
#[test]
fn sigtimedwait_timeouts_of_two_processes_come_in_order_on_every_tier() {
    let want = "parent_short=-11\nchild_long_status=0\nparent_long=-11\nchild_poller_status=0\n";
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let args = ["sigwait".to_string(), "across-processes".to_string()];
            let r = run(SIGWAIT, &args, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// A loop of zero-timeout `sigtimedwait` calls lets the sender run, whether that is a sibling thread, another process
/// or both at once. Output as `qemu-aarch64` 8.2.2.
#[test]
fn a_zero_timeout_sigtimedwait_poll_lets_the_sender_run_on_every_tier() {
    let want = "thread_poll=10\nchild_poll_sigchld=17\nchild_poll_status=1792\npoll_for_child=10\nsibling_poll=12\n";
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let args = ["sigwait".to_string(), "polls".to_string()];
            let r = run(SIGWAIT, &args, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(
                out, want,
                "{tier:?} deterministic={deterministic} seed={seed:?}: {:?}",
                r.stop
            );
        }
    }
}

/// A process blocked in `sigtimedwait` gets its `SIGALRM`, waited for, handled or default, while another process
/// stays active. Output as `qemu-aarch64` 8.2.2. Not `--deterministic`: there another process's sleeps do not move
/// the waiting process's clock (LIMITS.md).
#[test]
fn a_waiting_process_gets_its_alarm_while_another_stays_active_on_every_tier() {
    let want = "waited_alarm=14\nhandled_alarm_status=1280\ndefault_alarm_status=14\n";
    for tier in TIERS {
        for seed in [None, Some(42)] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                seed,
                // each turn of the busy process really sleeps 10 ms, so a missed alarm must run out quickly
                max_instructions: 30_000,
                ..Options::default()
            };
            let args = ["sigwait".to_string(), "busy-alarm".to_string()];
            let r = run(SIGWAIT, &args, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} seed={seed:?}: {:?}", r.stop);
        }
    }
}

const SIGNALFD: &[u8] = include_bytes!("../../tests/linux-elf/bin/signalfd.elf");

/// `signalfd.c` (#1091 M4): `signalfd4`'s errno order, the records a read takes from the two queues, readiness,
/// which thread's signals a reader sees, blocking reads ended by another thread, a timer and another process, EINTR
/// and `SA_RESTART`. `signalfd.expected` is what this same ELF printed under `qemu-aarch64` 8.2.2 on `x86_64` Linux
/// 6.18.
#[test]
fn signalfd_matches_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/signalfd.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                ..Options::default()
            };
            let r = run(SIGNALFD, &["signalfd".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// A signalfd read that nothing can end (`qemu-aarch64` hangs on both) stops the run as other deadlocks do. A
/// periodic `SIGALRM` that every thread blocks and the mask leaves out ends no read.
#[test]
fn a_signalfd_read_that_nothing_can_end_is_a_deadlock_on_every_tier() {
    for (mode, readers) in [("forever", 2), ("alarm", 1)] {
        for tier in TIERS {
            let (r, out) = go(SIGNALFD, &["signalfd", mode], tier);
            assert_eq!(out, "", "{mode} {tier:?}: {r:?}");
            let Stop::Failed { status, diagnosis } = &r.stop else {
                panic!("{mode} {tier:?}: {r:?}")
            };
            assert_eq!(*status, 73, "{mode} {tier:?}: {diagnosis}");
            assert!(diagnosis.starts_with("deadlock: "), "{mode} {tier:?}: {diagnosis}");
            assert_eq!(
                diagnosis.matches("waiting to read a signalfd").count(),
                readers,
                "{mode} {tier:?}: {diagnosis}"
            );
        }
    }
}

/// What run-elf does not model of a signalfd stops the run, with no made-up result: a `ppoll` that would have to
/// wait, an epoll readiness that Linux's ready list may answer differently, and a mask changed under another
/// process's read. `signalfd.elf` says what Linux does in each mode.
#[test]
fn what_run_elf_does_not_model_of_a_signalfd_stops_the_run_on_every_tier() {
    for (mode, why) in [
        ("ppoll", "ppoll that would wait for a signalfd"),
        ("timeout", "ppoll that would wait for a signalfd"),
        ("nested", "ppoll that would wait for a signalfd"),
        ("rdnorm", "ppoll that would wait for a signalfd"),
        ("epoll", "epoll of a signalfd that another process added to it"),
        (
            "directed",
            "epoll of a signalfd readable only by a signal sent to a thread",
        ),
        (
            "later",
            "epoll of a signalfd readable only by a signal sent to a thread",
        ),
        ("child", "epoll of a signalfd that another process has asked about"),
        (
            "update",
            "signalfd4 changing the mask under another process's blocked read",
        ),
    ] {
        for tier in TIERS {
            let (r, out) = go(SIGNALFD, &["signalfd", mode], tier);
            assert_eq!(out, "", "{mode} {tier:?}: {r:?}");
            let Stop::Failed { status, diagnosis } = &r.stop else {
                panic!("{mode} {tier:?}: {r:?}")
            };
            assert_eq!(*status, 70, "{mode} {tier:?}: {diagnosis}");
            assert!(diagnosis.contains(why), "{mode} {tier:?}: {diagnosis}");
        }
    }
}

const PIPEFULL: &[u8] = include_bytes!("../../tests/linux-elf/bin/pipefull.elf");

/// `pipefull.c`: a write to a full pipe, socket pair or eventfd waits for the reader unless the descriptor is
/// non-blocking, and a write of up to 4096 bytes to a pipe goes in whole or not at all. `pipefull.expected` is what this
/// same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_write_with_no_room_waits_for_the_reader_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pipefull.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["pipefull".to_string()];
            let r = run(PIPEFULL, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const DEVZERO: &[u8] = include_bytes!("../../tests/linux-elf/bin/devzero.elf");

/// `devzero.c`: `/dev/zero` reads as zeros, discards writes, answers 0 to a seek and is character device 1:5.
/// `devzero.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn dev_zero_reads_as_zeros_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/devzero.expected"));
    for tier in TIERS {
        let (r, out) = go(DEVZERO, &["devzero"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const SOCKNAME: &[u8] = include_bytes!("../../tests/linux-elf/bin/sockname.elf");

/// `sockname.c`: getsockname and getpeername on a socketpair, and what they refuse.
/// `sockname.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn getsockname_and_getpeername_answer_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/sockname.expected"));
    for tier in TIERS {
        let (r, out) = go(SOCKNAME, &["sockname"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const PAUSEWAIT: &[u8] = include_bytes!("../../tests/linux-elf/bin/pausewait.elf");

/// `pausewait.c`: `pause()` waits until a handled signal from another process, a child's exit or a thread.
/// `pausewait.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn pause_waits_for_a_signal_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pausewait.expected"));
    for tier in TIERS {
        let (r, out) = go(PAUSEWAIT, &["pausewait"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const FIONBIO: &[u8] = include_bytes!("../../tests/linux-elf/bin/fionbio.elf");

/// `fionbio.c`: `ioctl(FIONBIO)` sets and clears `O_NONBLOCK` on the open file description, and `FIOCLEX` and
/// `FIONCLEX` the descriptor's own flag. `fionbio.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn ioctl_sets_the_descriptor_flags_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/fionbio.expected"));
    for tier in TIERS {
        let (r, out) = go(FIONBIO, &["fionbio"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const ACCESSX: &[u8] = include_bytes!("../../tests/linux-elf/bin/accessx.elf");

/// `accessx.c`: `access(X_OK)` on a scratch file needs its execute bit. `accessx.expected` is what this same ELF
/// prints under `qemu-aarch64` 8.2.2.
#[test]
fn access_x_ok_needs_the_execute_bit_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/accessx.expected"));
    for tier in TIERS {
        let (r, out) = go(ACCESSX, &["accessx"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

/// The same for files under `--root`, where `X_OK` used to refuse every file, so a script's `[ -x tool ]` was false.
#[cfg(unix)]
#[test]
fn access_x_ok_under_root_follows_the_execute_bit_on_every_tier() {
    use std::os::unix::fs::PermissionsExt;
    let args: Vec<String> = ["accessx", "/tool", "/data", "/dir", "/link"]
        .map(String::from)
        .to_vec();
    for tier in TIERS {
        let dir = std::env::temp_dir().join(format!("ounce_accessx_{}_{tier:?}", std::process::id()));
        std::fs::create_dir_all(dir.join("dir")).unwrap();
        for (name, mode) in [("tool", 0o755), ("data", 0o644)] {
            std::fs::write(dir.join(name), b"x").unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        std::os::unix::fs::symlink("tool", dir.join("link")).unwrap();
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(ACCESSX, &args, &opts, &mut cap, &mut |_| {});
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "/tool=0\n/data=-13\n/dir=0\n/link=0\n",
            "{tier:?}: {r:?}"
        );
    }
}

const FILETIMES: &[u8] = include_bytes!("../../tests/linux-elf/bin/filetimes.elf");

/// `filetimes.c`: a file under `--root` keeps its host date, a new scratch file is dated now, and writes, touches and
/// directory changes move the date. `filetimes.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
/// Under `--deterministic` every file still reads the virtual clock, whatever the host says.
#[test]
fn file_dates_are_real_outside_deterministic_mode_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/filetimes.expected"));
    let args: Vec<String> = ["filetimes", "/old"].map(String::from).to_vec();
    for tier in TIERS {
        let dir = std::env::temp_dir().join(format!("ounce_filetimes_{}_{tier:?}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old"), b"x").unwrap();
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let old = std::fs::File::options().write(true).open(dir.join("old")).unwrap();
        old.set_modified(long_ago).unwrap();
        drop(old);
        let run_in = |deterministic| {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(dir.clone()),
                deterministic,
                ..Options::default()
            };
            let r = run(FILETIMES, &args, &opts, &mut cap, &mut |_| {});
            (r, String::from_utf8_lossy(&cap.out).into_owned())
        };
        let (real, out) = run_in(false);
        let (virtual_time, fixed) = run_in(true);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(out, want, "{tier:?}: {real:?}");
        assert!(
            fixed.starts_with("root_mtime=1700000000\nstatx_agrees=1\n"),
            "{tier:?}: {fixed} {virtual_time:?}"
        );
    }
}

const BIGMAP: &[u8] = include_bytes!("../../tests/linux-elf/bin/bigmap.elf");

/// `bigmap.c`: one `mmap` of 768 MiB that is only partly written, as `samtools sort` makes. `bigmap.expected` is what
/// this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_large_mapping_partly_written_works_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/bigmap.expected"));
    for tier in TIERS {
        let (r, out) = go(BIGMAP, &["bigmap"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const DEEPSTACK: &[u8] = include_bytes!("../../tests/linux-elf/bin/deepstack.elf");

/// `deepstack.c`: about 6 MiB of stack, as deep recursion uses, and the stack limit a program reads.
/// `deepstack.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_program_has_the_stack_linux_gives_it_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/deepstack.expected"));
    for tier in TIERS {
        let (r, out) = go(DEEPSTACK, &["deepstack"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const BLOCKEDIO: &[u8] = include_bytes!("../../tests/linux-elf/bin/blockedio.elf");

/// `blockedio.c`: signals that arrive while a plain `read` or `write` waits on a pipe, from an alarm and from another
/// process. `blockedio.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_signal_ends_or_restarts_a_waiting_read_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/blockedio.expected"));
    for tier in TIERS {
        let (r, out) = go(BLOCKEDIO, &["blockedio"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const FORKRANDOM: &[u8] = include_bytes!("../../tests/linux-elf/bin/forkrandom.elf");

/// `forkrandom.c`: a parent and two children each draw from `getrandom` and `/dev/urandom`, and none of the draws
/// repeats another, with and without `--deterministic`. `forkrandom.expected` is the `qemu-aarch64` 8.2.2 output.
#[test]
fn forked_processes_do_not_repeat_each_others_random_bytes_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/forkrandom.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                ..Options::default()
            };
            let r = run(FORKRANDOM, &["forkrandom".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

/// `pwritev2` with `RWF_NOWAIT` on a blocking pipe takes what fits and answers: it must not leave the call half done,
/// to be waited for.
#[test]
fn a_no_wait_write_larger_than_the_pipe_takes_what_fits_and_no_more() {
    use super::syscalls::{EAGAIN, Outcome, Process, RWF_NOWAIT};
    use crate::mmu::{Memory, Permission};
    const PIPE2: u64 = 59;
    const PWRITEV2: u64 = 287;
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x40000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut p = Process::new(0x10_0000);
    assert_eq!(
        p.dispatch(PIPE2, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let writer = u64::from(mem.read_u32(0x1004).unwrap());
    mem.write_u64(0x1100, 0x2000).unwrap();
    mem.write_u64(0x1108, 200_000).unwrap();
    let args = [writer, 0x1100, 1, u64::MAX, u64::MAX, u64::from(RWF_NOWAIT)];
    assert_eq!(p.dispatch(PWRITEV2, args, &mut mem, &mut out), Outcome::Return(65536));
    assert_eq!(p.dispatch(PWRITEV2, args, &mut mem, &mut out), Outcome::Return(-EAGAIN));
}

const PIPEBIG: &[u8] = include_bytes!("../../tests/linux-elf/bin/pipebig.elf");

/// `pipebig.c`: one blocking `write` or `writev` of more than a pipe or stream socket holds waits until all of it is
/// in, and returns short only when a signal or the last reader closing ends it. `pipebig.expected` is what this same
/// ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_blocking_write_larger_than_the_pipe_writes_all_of_it_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pipebig.expected"));
    for tier in TIERS {
        let (r, out) = go(PIPEBIG, &["pipebig"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

const SLEEPSIDE: &[u8] = include_bytes!("../../tests/linux-elf/bin/sleepside.elf");

/// `sleepside.c`: the sleeps of different processes run side by side, the shorter one ends first, an alarm cuts a wait
/// for a sleeping child, a signal wakes a sleeper and a finished sleep gets the CPU from a process that only computes,
/// which gets it back. A sleep also lasts its time when the other process ends during it, when two threads sleep, and
/// when it is absolute. `sleepside.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn processes_sleep_side_by_side_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/sleepside.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                ..Options::default()
            };
            let r = run(SLEEPSIDE, &["sleepside".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const POLLTIMEOUT: &[u8] = include_bytes!("../../tests/linux-elf/bin/polltimeout.elf");

/// `polltimeout.c`: `ppoll` with a timeout on pipes, sockets and no descriptor, ended by another process, a thread or
/// an alarm. `polltimeout.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_poll_waits_on_sockets_and_for_its_timeout_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/polltimeout.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                ..Options::default()
            };
            let r = run(POLLTIMEOUT, &["polltimeout".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const TIMEDWAITS: &[u8] = include_bytes!("../../tests/linux-elf/bin/timedwaits.elf");

/// `timedwaits.c`: a futex, `ppoll`, `pselect6` or `epoll_pwait` wait with a time limit ends on time though another
/// thread of the process only computes. `timedwaits.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_timed_wait_ends_while_another_thread_computes_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/timedwaits.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            // a wait that never ends uses up the budget and fails the test instead of hanging it
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 500_000_000,
                ..Options::default()
            };
            let r = run(TIMEDWAITS, &["timedwaits".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const THREADSLEEP: &[u8] = include_bytes!("../../tests/linux-elf/bin/threadsleep.elf");

/// `threadsleep.c`: while a thread sleeps the others of its process run, a time limit of theirs runs out, and sleeps
/// of several threads run side by side. `threadsleep.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_sleeping_thread_lets_the_others_run_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/threadsleep.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 1_000_000_000,
                ..Options::default()
            };
            let r = run(THREADSLEEP, &["threadsleep".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const CPUITIMER: &[u8] = include_bytes!("../../tests/linux-elf/bin/cpuitimer.elf");

/// `cpuitimer.c`: `ITIMER_VIRTUAL` and `ITIMER_PROF` count their own process's CPU time. `cpuitimer.expected` is what
/// this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn cpu_time_timers_signal_the_process_that_computes_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/cpuitimer.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            // a timer that never fires leaves the loops to end by themselves, well inside the budget
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 3_000_000_000,
                ..Options::default()
            };
            let r = run(CPUITIMER, &["cpuitimer".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const BUSYCHILD: &[u8] = include_bytes!("../../tests/linux-elf/bin/busychild.elf");

/// `busychild.c`: a child that only computes gives its parent the CPU back after a `wait4` with `WNOHANG`, a
/// `sched_yield`, a `kill(pid, 0)` and a pipe write that wakes the parent. `busychild.expected` is what this same ELF
/// prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_computing_process_does_not_keep_the_cpu_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/busychild.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            // a parent that never runs again uses up the budget and fails the test instead of hanging it
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 200_000_000,
                ..Options::default()
            };
            let r = run(BUSYCHILD, &["busychild".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const CNTVCT: &[u8] = include_bytes!("../../tests/linux-elf/bin/cntvct.elf");

/// `cntvct.c`: under `--deterministic` the virtual counter counts retired instructions, so every engine reads the
/// same value. Tier-3 used to count an instruction twice when its block handed it to the interpreter.
#[test]
fn the_deterministic_counter_counts_each_instruction_once_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/cntvct.expected"));
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            deterministic: true,
            ..Options::default()
        };
        let r = run(CNTVCT, &["cntvct".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(String::from_utf8_lossy(&cap.out), want, "{tier:?}: {r:?}");
    }
}

const DEVFD: &[u8] = include_bytes!("../../tests/linux-elf/bin/devfd.elf");

/// `devfd.c`: `/dev/fd/N`, `/proc/self/fd/N`, `/dev/stdout` and `/dev/stderr` open what the descriptor refers to.
/// `devfd.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn dev_fd_opens_what_the_descriptor_refers_to_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/devfd.expected"));
    for tier in TIERS {
        let (r, out) = go(DEVFD, &["devfd"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

/// Sets `SIGPIPE` to `SIG_IGN`, as a program must on Linux to see `EPIPE` from a write with no reader.
fn ignore_sigpipe(proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory) {
    const ACT: u64 = 0x7000_0000;
    mem.map_range(ACT, 0x1000, crate::mmu::Permission::READ_WRITE);
    mem.write_u64(ACT, 1).unwrap();
    let ignored = proc.dispatch(
        super::syscalls::SYS_RT_SIGACTION,
        [13, ACT, 0, 8, 0, 0],
        mem,
        &mut Capture::default(),
    );
    assert_eq!(ignored, super::syscalls::Outcome::Return(0));
}

const SIGPIPE_FIXTURE: &[u8] = include_bytes!("../../tests/linux-elf/bin/sigpipe.elf");

/// `sigpipe.c`: a write with no reader raises `SIGPIPE` in the writing thread, unless `MSG_NOSIGNAL` says not to, and is
/// `EPIPE` if the process lives to see it. `sigpipe.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_write_with_no_reader_raises_sigpipe_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/sigpipe.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["sigpipe".to_string()];
            let r = run(SIGPIPE_FIXTURE, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const WAITERS: &[u8] = include_bytes!("../../tests/linux-elf/bin/waiters.elf");

/// `waiters.c` (#1632): two threads that both wait, on a pipe, an epoll instance, a timer or a timeout, each finish
/// their own wait. They used to wake each other for ever, so no timeout ran out. `waiters.expected` is what this same
/// ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn two_waiting_threads_each_finish_their_own_wait_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/waiters.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["waiters".to_string()];
            let r = run(WAITERS, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const TIMEORDER: &[u8] = include_bytes!("../../tests/linux-elf/bin/timeorder.elf");

/// `timeorder.c`: timed waits run out in the order of their deadlines, not of their threads, and the time they ask for
/// passes. `timeorder.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn timed_waits_run_out_in_the_order_of_their_deadlines_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/timeorder.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["timeorder".to_string()];
            let r = run(TIMEORDER, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const TIMERREAD: &[u8] = include_bytes!("../../tests/linux-elf/bin/timerread.elf");

/// `timerread.c`: a thread waiting in `read` on a timerfd holds up only itself. `timerread.expected` is what this same
/// ELF prints under `qemu-aarch64` 8.2.2. Real time only: under `--deterministic` the read moves the clock at once.
#[test]
fn a_thread_reading_a_timerfd_does_not_hold_up_the_others_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/timerread.expected"));
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            max_instructions: 2_000_000_000,
            ..Options::default()
        };
        let argv = ["timerread".to_string()];
        let r = run(TIMERREAD, &argv, &opts, &mut cap, &mut |_| {});
        let out = String::from_utf8_lossy(&cap.out);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}");
    }
}

const POLLYIELD: &[u8] = include_bytes!("../../tests/linux-elf/bin/pollyield.elf");

/// `pollyield.c`: a loop that polls without waiting lets the child process or thread it waits for run.
/// `pollyield.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_poll_that_finds_nothing_lets_the_one_it_waits_for_run_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pollyield.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["pollyield".to_string()];
            let r = run(POLLYIELD, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const POLLWAIT: &[u8] = include_bytes!("../../tests/linux-elf/bin/pollwait.elf");

/// `pollwait.c`: a `ppoll` with no timeout waits for a pipe to fill or drain, a hang-up, a timer, an epoll instance, an
/// eventfd, a signal or another thread. `pollwait.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_ppoll_with_no_timeout_waits_for_what_it_asks_about_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pollwait.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let argv = ["pollwait".to_string()];
            let r = run(POLLWAIT, &argv, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const POLLSIG: &[u8] = include_bytes!("../../tests/linux-elf/bin/pollsig.elf");

/// `pollsig.c` (#1091): a `ppoll` of signalfds alone with no timeout waits for a signal from a thread or a child, or a
/// handled one, under the call's mask, also beside a thread blocked in `read`. The mode "timed" is the part that needs
/// no wait: a timed poll that runs out before a sleeping process or thread beside it is done, as busybox's
/// `read -t 1` beside `sleep 2`. `pollsig.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_ppoll_of_signalfds_alone_waits_and_a_timed_poll_answers_as_before_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pollsig.expected"));
    let timed = "poll_times_out_beside_a_sleeping_process=0\npoll_times_out_beside_a_timed_select=0\n";
    for tier in TIERS {
        for deterministic in [false, true] {
            for (args, want) in [(&["pollsig"][..], want.as_str()), (&["pollsig", "timed"], timed)] {
                let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
                let mut cap = Capture::default();
                let opts = Options {
                    tier,
                    deterministic,
                    max_instructions: 100_000_000,
                    ..Options::default()
                };
                let r = run(POLLSIG, &argv, &opts, &mut cap, &mut |_| {});
                let out = String::from_utf8_lossy(&cap.out);
                assert_eq!(out, want, "{args:?} {tier:?} deterministic={deterministic}: {r:?}");
                assert_eq!(
                    r.stop,
                    Stop::Exited(0),
                    "{args:?} {tier:?} deterministic={deterministic}"
                );
            }
        }
    }
}

const SIGSUSPEND: &[u8] = include_bytes!("../../tests/linux-elf/bin/sigsuspend.elf");

/// `sigsuspend.c` (#1091): `rt_sigsuspend` waits under the call's mask for a handled signal from a thread, a child, a
/// child's exit or an interval timer, returns `EINTR` and gives the thread's own mask back; an ignored signal does not
/// end it. `sigsuspend.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn rt_sigsuspend_waits_for_a_handled_signal_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/sigsuspend.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(SIGSUSPEND, &["sigsuspend".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const ROBUST: &[u8] = include_bytes!("../../tests/linux-elf/bin/robust.elf");

/// `robust.c` (#1091): the locks a thread lists with `set_robust_list` are marked `FUTEX_OWNER_DIED` and a waiter is
/// woken when the thread exits, or when its process exits, is killed or execs; `get_robust_list` answers for any
/// thread. `qemu-aarch64` answers `set_robust_list` with `ENOSYS`, so `robust.expected` is what the same calls print
/// on real Linux (x86_64 6.18), and CI runs this ELF on real AArch64 Linux.
#[test]
fn robust_futex_lists_are_walked_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/robust.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(ROBUST, &["robust".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const PIFUTEX: &[u8] = include_bytes!("../../tests/linux-elf/bin/pifutex.elf");

/// `pifutex.c` (#1091): the PI futex operations, their error codes, the hand-over to the longest waiter, and what an
/// owner that exits leaves behind. `pifutex.expected` is what this same ELF printed under `qemu-aarch64` 8.2.2 on
/// `x86_64` Linux 6.18, and CI runs it on real `AArch64` Linux.
#[test]
fn pi_futexes_behave_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/pifutex.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(PIFUTEX, &["pifutex".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// A PI futex word that names a thread of another guest process: `TRYLOCK_PI` answers `EAGAIN` as on Linux, and a
/// lock, with no futex wake across processes, stops the run with that reason instead of waiting for ever.
#[test]
fn a_pi_futex_owned_by_another_process_stops_the_run_on_every_tier() {
    let mut g = GuestAsm::new();
    let lock = g.scratch(4);
    let status = g.scratch(4);
    let lock_pi = |g: &mut GuestAsm, op: u16| {
        g.addr(0, lock);
        g.movz(1, op);
        g.zero(2);
        g.zero(3);
        g.syscall(98); // futex
    };
    lock_pi(&mut g, 6); // FUTEX_LOCK_PI
    // fork: clone(SIGCHLD), so the child's copy of the word names the parent
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    wait4_and_exit_status(&mut g, status);
    let child = g.code.len();
    g.patch_branch(to_child, child);
    lock_pi(&mut g, 8); // FUTEX_TRYLOCK_PI
    g.word(0x9100_2C00); // add x0, x0, #11 (EAGAIN)
    g.expect_zero(0, 5);
    lock_pi(&mut g, 6);
    g.movz(0, 0);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["piowner"], tier);
        let Stop::Failed { diagnosis, .. } = &r.stop else {
            panic!("{tier:?}: {r:?}");
        };
        assert!(
            diagnosis.contains("a PI futex held by a thread of another guest process"),
            "{tier:?}: {diagnosis}"
        );
        assert!(out.is_empty(), "{tier:?}");
    }
}

const COARSE: &[u8] = include_bytes!("../../tests/linux-elf/bin/coarse.elf");

/// `coarse.c`: `CLOCK_REALTIME_COARSE` and `CLOCK_MONOTONIC_COARSE` can be read and have a tick's resolution, and
/// cannot be slept on or made a timer. `coarse.expected` is what the same calls print on real `x86_64` Linux 6.18
/// (`qemu-aarch64` differs: it reads a sleep's request before the kernel refuses the clock), and CI runs this ELF on
/// real `AArch64` Linux.
#[test]
fn the_coarse_clocks_answer_as_on_linux_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/coarse.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(COARSE, &["coarse".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

const FUTEXKEYS: &[u8] = include_bytes!("../../tests/linux-elf/bin/futexkeys.elf");

/// `lockfair.c`: the holder takes the lock again straight after waking the waiter, and holds it for longer than a
/// turn. Without a hand-over the waiter never gets in; with several CPUs it usually does.
#[test]
fn a_thread_that_keeps_retaking_a_lock_does_not_shut_the_waiter_out() {
    let elf: &[u8] = include_bytes!("../../tests/linux-elf/bin/lockfair.elf");
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            deterministic: true,
            ..Options::default()
        };
        let r = run(elf, &["lockfair".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            include_str!("../../tests/linux-elf/lockfair.expected")
        );
    }
}

/// Threads take turns at the same instructions on every engine. Tier-3 and Tier-4 used to end a turn at a `RET`.
/// The guest clock is the deterministic one: on the host clock, a host stall longer than a sleep lets it finish
/// without waiting, which is one instruction fewer on any engine.
#[test]
fn threads_switch_at_the_same_instructions_on_every_engine() {
    let litmus: &[u8] = include_bytes!("../../tests/linux-elf/bin/litmus.elf");
    for (name, elf) in [("futexkeys", FUTEXKEYS), ("litmus", litmus)] {
        let [interpreter, others @ ..] = TIERS.map(|tier| {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic: true,
                ..Options::default()
            };
            let r = run(elf, &[name.to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out).into_owned();
            assert_eq!(r.stop, Stop::Exited(0), "{name} {tier:?}: {r:?}");
            (r.instructions, r.syscalls, out)
        });
        for other in others {
            assert_eq!(other, interpreter, "{name}");
        }
    }
}

/// `futexkeys.c` (#1091): private and shared futexes on one word are woken and requeued apart, the exit and
/// robust-list wakes are shared ones, and bad addresses fail as Linux builds a key. `futexkeys.expected` is what the
/// same calls print on real `x86_64` Linux 6.18 (`qemu-aarch64` differs only in the robust list, which it lacks),
/// and CI runs this ELF on real `AArch64` Linux.
#[test]
fn private_and_shared_futexes_are_apart_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/futexkeys.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(FUTEXKEYS, &["futexkeys".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

const SHMFORK: &[u8] = include_bytes!("../../tests/linux-elf/bin/shmfork.elf");

/// `shmfork.c`: after a fork, stores to `MAP_SHARED` memory are seen by the other processes (anonymous and file
/// pages), shared futexes on it wake their waiters, a process that waits on memory alone does not keep the CPU, and
/// private memory stays apart. `shmfork.expected` is what the same calls print on real `x86_64` Linux 6.18
/// (`qemu-aarch64` differs only where it lacks the robust list and does not see another process rewrite code), and CI
/// runs this ELF on real `AArch64` Linux.
#[test]
fn shared_memory_stays_shared_across_fork_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/shmfork.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 200_000_000,
                ..Options::default()
            };
            let r = run(SHMFORK, &["shmfork".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

const STOPCONT: &[u8] = include_bytes!("../../tests/linux-elf/bin/stopcont.elf");

/// `stopcont.c` (#1091): `SIGSTOP`, `SIGTSTP`, `SIGTTIN` and `SIGTTOU` stop a process, `SIGCONT` resumes it, and
/// `wait4`, `waitid` and `SIGCHLD` report both. `stopcont.expected` is what the same calls print on real Linux
/// (x86_64 6.18; `qemu-aarch64` 8.2.2 ignores `SA_NOCLDSTOP`), and CI runs this ELF on real AArch64 Linux.
#[test]
fn processes_stop_and_continue_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/stopcont.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (true, None), (false, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(STOPCONT, &["stopcont".into()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// Nothing in the run can send `SIGCONT` to a first process that stopped itself, or continue the child a plain wait
/// is for: the run stops as other deadlocks do, where a shell would leave the job stopped.
#[test]
fn a_stop_that_nothing_can_end_is_a_deadlock_on_every_tier() {
    let mut alone = GuestAsm::new();
    alone.syscall(172); // getpid
    alone.movz(1, 19);
    alone.syscall(129); // kill(pid, SIGSTOP)
    alone.movz(0, 0);
    alone.syscall(93); // exit

    let mut waiting = GuestAsm::new();
    waiting.movz(0, 17);
    for reg in 1..=4 {
        waiting.zero(reg);
    }
    waiting.syscall(220); // clone(SIGCHLD)
    let child = waiting.branch_if_zero(0);
    waiting.zero(0); // any child
    for reg in 1..=3 {
        waiting.zero(reg);
    }
    waiting.syscall(260); // wait4, without WUNTRACED
    waiting.movz(0, 1);
    waiting.syscall(93);
    let here = waiting.code.len();
    waiting.patch_branch(child, here);
    waiting.syscall(172);
    waiting.movz(1, 19);
    waiting.syscall(129);
    waiting.movz(0, 0);
    waiting.syscall(93);

    for (name, elf) in [("alone", alone.elf()), ("waiting", waiting.elf())] {
        for tier in TIERS {
            let (r, _) = go(&elf, &[name], tier);
            let Stop::Failed { status, diagnosis } = &r.stop else {
                panic!("{name} {tier:?}: {r:?}")
            };
            assert_eq!(*status, 73, "{name} {tier:?}: {diagnosis}");
            assert!(diagnosis.starts_with("deadlock: "), "{name} {tier:?}: {diagnosis}");
            assert!(diagnosis.contains("SIGCONT"), "{name} {tier:?}: {diagnosis}");
        }
    }
}

const WAITINTR: &[u8] = include_bytes!("../../tests/linux-elf/bin/waitintr.elf");

/// `waitintr.c` (#1091): a handled signal ends a blocked `pselect6` or `epoll_pwait` with `EINTR`, whether a timer,
/// a thread or a child process sends it, under the call's signal mask. `waitintr.expected` is what this same ELF
/// printed under `qemu-aarch64` 8.2.2 on `x86_64` Linux 6.18.
#[test]
fn a_handled_signal_ends_select_and_epoll_waits_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/waitintr.expected"));
    for tier in TIERS {
        for (deterministic, seed) in [(false, None), (false, Some(42)), (true, None), (true, Some(7))] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                seed,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let r = run(WAITINTR, &["waitintr".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic} seed={seed:?}: {r:?}");
            assert_eq!(
                r.stop,
                Stop::Exited(0),
                "{tier:?} deterministic={deterministic} seed={seed:?}"
            );
        }
    }
}

/// Where `qemu-aarch64` 8.2.2 differs: an interrupted `pselect6` writes back the time left, and a signal that the
/// call's mask blocked runs its handler once the call returns. The same calls print this on the host kernel
/// (`x86_64` Linux 6.18).
#[test]
fn a_wait_with_a_signal_mask_leaves_what_linux_leaves_on_every_tier() {
    let want = "select interrupted=-4\nselect time_left_written=1\n\
                select alarm_blocked_by_the_call=0\nselect handler_runs_after=1\n\
                epoll alarm_blocked_by_the_call=0\nepoll handler_runs_after=1\n\
                select ready_after_a_blocked_signal=1\nselect handler_runs=1\nselect mask_after=0\n\
                epoll ready_after_a_blocked_signal=1\nepoll handler_runs=1\nepoll mask_after=0\n";
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                max_instructions: 100_000_000,
                ..Options::default()
            };
            let args = ["waitintr".to_string(), "linux".to_string()];
            let r = run(WAITINTR, &args, &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}");
        }
    }
}

/// A periodic `SIGALRM` that is ignored, or that the call's mask blocks, ends no wait: the run stops as a deadlock,
/// where Linux waits on.
#[test]
fn a_wait_that_no_signal_can_end_is_a_deadlock_on_every_tier() {
    for mode in ["select-ignored", "epoll-blocked"] {
        for tier in TIERS {
            let (r, out) = go(WAITINTR, &["waitintr", mode], tier);
            assert_eq!(out, "", "{mode} {tier:?}: {r:?}");
            let Stop::Failed { status, diagnosis } = &r.stop else {
                panic!("{mode} {tier:?}: {r:?}")
            };
            assert_eq!(*status, 73, "{mode} {tier:?}: {diagnosis}");
            assert!(diagnosis.starts_with("deadlock: "), "{mode} {tier:?}: {diagnosis}");
        }
    }
}

/// A process with a pipe and a `SIGUSR1` handler, for the unit tests of an interrupted `pselect6` or `epoll_pwait`.
struct WaitProc {
    p: SignalFdProc,
    read: i64,
    write: i64,
}

impl WaitProc {
    const SET: u64 = SignalFdProc::BUF + 0x100;
    const TIMEOUT: u64 = SignalFdProc::BUF + 0x120;
    const SIG: u64 = SignalFdProc::BUF + 0x140;
    const HANDLER: u64 = 0x40_8000;
    const STACK: u64 = 0x10_0000;
    const USR1: u64 = 1 << 9;

    fn new(handler: u64) -> Self {
        let mut p = SignalFdProc::new();
        p.mem.map_range(Self::STACK, 0x8000, Permission::READ_WRITE);
        for (i, word) in [handler, 0, 0, 0].into_iter().enumerate() {
            p.mem.write_u64(SignalFdProc::BUF + i as u64 * 8, word).unwrap();
        }
        assert_eq!(p.call(134, [10, SignalFdProc::BUF, 0, 8, 0, 0]), 0); // rt_sigaction
        assert_eq!(p.call(59, [SignalFdProc::BUF, 0, 0, 0, 0, 0]), 0); // pipe2
        let fds = p.mem.read_u64(SignalFdProc::BUF).unwrap();
        Self {
            p,
            read: i64::from(fds as u32),
            write: (fds >> 32) as i64,
        }
    }

    /// `pselect6` of the pipe's read end, with a 5 s timeout and `mask`.
    fn select(&mut self, mask: u64) -> super::syscalls::Outcome {
        for (at, word) in [
            (Self::SET, 1 << self.read),
            (Self::TIMEOUT, 5),
            (Self::TIMEOUT + 8, 0),
            (Self::SIG, Self::SIG + 16),
            (Self::SIG + 8, 8),
            (Self::SIG + 16, mask),
        ] {
            self.p.mem.write_u64(at, word).unwrap();
        }
        let nfds = self.read as u64 + 1;
        self.p.outcome(72, [nfds, Self::SET, 0, 0, Self::TIMEOUT, Self::SIG])
    }

    /// Delivers what is raised, and the `uc_sigmask` of the frame if a handler was entered.
    fn deliver(&mut self) -> Option<u64> {
        let mut cpu = crate::cpu::Cpu::new();
        cpu.regs.sp = Self::STACK + 0x8000;
        assert_eq!(self.p.proc.deliver_raised(&mut cpu, &mut self.p.mem), None);
        (cpu.regs.pc == Self::HANDLER).then(|| self.p.mem.read_u64(cpu.regs.sp + 128 + 40).unwrap())
    }
}

/// The call's mask is put in force when it first has to wait, stays while it runs again, and goes with its answer.
#[test]
fn a_waiting_select_holds_its_mask_until_it_answers() {
    use super::syscalls::{EAGAIN, Outcome};
    let mut w = WaitProc::new(WaitProc::HANDLER);
    w.p.proc.signal_mask = 1 << 11;
    for _ in 0..2 {
        assert_eq!(w.select(1 << 27), Outcome::Return(-EAGAIN));
        assert_eq!(w.p.proc.signal_mask, 1 << 27);
    }
    assert_eq!(w.p.call(64, [w.write as u64, SignalFdProc::BUF, 1, 0, 0, 0]), 1);
    assert_eq!(w.select(1 << 27), Outcome::Return(1));
    assert_eq!(w.p.proc.signal_mask, 1 << 11);
    assert!(!w.p.proc.has_signal_waiters());
}

/// A pending signal that the call's mask unblocks ends it: the set stays, the time left is written, and the handler's
/// frame saves the thread's own mask.
#[test]
fn a_select_that_a_signal_ends_saves_the_threads_mask_in_the_frame() {
    use super::syscalls::{EINTR, Outcome};
    let mut w = WaitProc::new(WaitProc::HANDLER);
    w.p.proc.signal_mask = WaitProc::USR1;
    w.p.raise(10, false);
    assert_eq!(w.select(0), Outcome::Return(-EINTR));
    assert_eq!(w.p.mem.read_u64(WaitProc::SET).unwrap(), 1 << w.read);
    assert_eq!(w.p.mem.read_u64(WaitProc::TIMEOUT).unwrap(), 5);
    assert_eq!(w.deliver(), Some(WaitProc::USR1));
    assert_eq!(w.p.proc.signal_mask, WaitProc::USR1, "the handler's own signal");
    assert_eq!(w.p.proc.restore_mask, None);
    assert!(!w.p.proc.has_signal_waiters());
}

/// A pending signal that is ignored ends an `epoll_pwait` with `EINTR` and leaves a `select` waiting, as on Linux;
/// neither runs a handler, and it is gone.
#[test]
fn an_ignored_pending_signal_ends_epoll_and_not_select() {
    use super::syscalls::{EAGAIN, EINTR, Outcome};
    for epoll in [false, true] {
        let mut w = WaitProc::new(1); // SIG_IGN
        w.p.proc.signal_mask = WaitProc::USR1;
        w.p.raise(10, false);
        if epoll {
            let ep = w.p.epoll_on(w.read);
            w.p.mem.write_u64(WaitProc::SIG, 0).unwrap();
            let wait = [ep as u64, WaitProc::SET, 1, u64::MAX, WaitProc::SIG, 8];
            assert_eq!(w.p.outcome(22, wait), Outcome::Return(-EINTR));
            assert_eq!(w.deliver(), None);
            assert_eq!(w.p.proc.signal_mask, WaitProc::USR1);
        } else {
            assert_eq!(w.select(0), Outcome::Return(-EAGAIN));
        }
        assert_eq!(w.p.proc.pending_set(), 0);
    }
}

/// A signal for the process goes to the leader while it waits, so no other thread takes it. One that the leader is
/// due to take but is not waiting for runs on the waiting thread, whose call then runs again.
#[test]
fn a_process_signal_ends_only_the_wait_of_the_thread_it_is_for() {
    use super::syscalls::{EAGAIN, EINTR, Outcome};
    let mut w = WaitProc::new(WaitProc::HANDLER);
    w.p.proc.register_thread(2);
    assert_eq!(w.select(0), Outcome::Return(-EAGAIN));
    w.p.proc.switch_thread(2);
    w.p.raise(10, false);
    assert!(!w.p.proc.has_deliverable_signal());
    assert_eq!(w.deliver(), None);
    assert!(w.p.proc.signal_wait_ready(1));
    w.p.proc.switch_thread(1);
    assert_eq!(w.select(0), Outcome::Return(-EINTR));
    assert_eq!(w.deliver(), Some(0));

    let mut w = WaitProc::new(WaitProc::HANDLER);
    w.p.proc.register_thread(2);
    w.p.proc.switch_thread(2);
    assert_eq!(w.select(0), Outcome::Return(-EAGAIN));
    w.p.proc.switch_thread(1);
    w.p.raise(10, false);
    // the leader has not run its handler yet
    w.p.proc.switch_thread(2);
    assert!(!w.p.proc.signal_wait_ready(2));
    assert_eq!(w.select(0), Outcome::Restart);
    assert_eq!(w.deliver(), Some(0));
}

/// One process with a page for the arguments and results of the `signalfd4` unit tests.
struct SignalFdProc {
    proc: super::syscalls::Process,
    mem: Memory,
    out: Capture,
}

impl SignalFdProc {
    const MASK: u64 = 0x1_0000;
    const IOV: u64 = 0x1_0100;
    const SIGINFO: u64 = 0x1_0200;
    const BUF: u64 = 0x1_0400;
    /// The first address past the mapping.
    const END: u64 = 0x1_1000;

    fn new() -> Self {
        let mut mem = Memory::new();
        mem.map_range(Self::MASK, 0x1000, Permission::READ_WRITE);
        Self {
            proc: super::syscalls::Process::new(0x20_0000),
            mem,
            out: Capture::default(),
        }
    }

    fn call(&mut self, nr: u64, a: [u64; 6]) -> i64 {
        match self.proc.dispatch(nr, a, &mut self.mem, &mut self.out) {
            super::syscalls::Outcome::Return(value) => value,
            other => panic!("syscall {nr} {a:x?}: {other:?}"),
        }
    }

    fn signalfd4(&mut self, fd: i64, mask: u64, flags: u64) -> i64 {
        self.mem.write_u64(Self::MASK, mask).unwrap();
        self.call(74, [fd as u64, Self::MASK, 8, flags, 0, 0])
    }

    fn block_all(&mut self) {
        self.mem.write_u64(Self::MASK, u64::MAX).unwrap();
        assert_eq!(self.call(135, [2, Self::MASK, 0, 8, 0, 0]), 0); // rt_sigprocmask(SIG_SETMASK)
    }

    /// `kill` of the process itself, or `tgkill` of its only thread.
    fn raise(&mut self, sig: u64, to_thread: bool) {
        let pid = super::syscalls::PID;
        if to_thread {
            assert_eq!(self.call(131, [pid, pid, sig, 0, 0, 0]), 0);
        } else {
            assert_eq!(self.call(129, [pid, sig, 0, 0, 0, 0]), 0);
        }
    }

    fn pending(&mut self) -> u64 {
        assert_eq!(self.call(136, [Self::BUF, 8, 0, 0, 0, 0]), 0);
        self.mem.read_u64(Self::BUF).unwrap()
    }

    /// The outcome of a call that need not return.
    fn outcome(&mut self, nr: u64, a: [u64; 6]) -> super::syscalls::Outcome {
        self.proc.dispatch(nr, a, &mut self.mem, &mut self.out)
    }

    /// `readv` of the buffers, as (address, length).
    fn readv(&mut self, fd: i64, bufs: &[(u64, u64)]) -> i64 {
        for (i, &(base, len)) in (0u64..).zip(bufs) {
            self.mem.write_u64(Self::IOV + i * 16, base).unwrap();
            self.mem.write_u64(Self::IOV + i * 16 + 8, len).unwrap();
        }
        self.call(65, [fd as u64, Self::IOV, bufs.len() as u64, 0, 0, 0])
    }

    /// A new epoll instance that watches `fd` for `EPOLLIN`.
    fn epoll_on(&mut self, fd: i64) -> i64 {
        let ep = self.call(20, [0; 6]); // epoll_create1
        self.mem.write_u64(Self::IOV, 1).unwrap(); // events
        self.mem.write_u64(Self::IOV + 8, 0).unwrap(); // data
        assert_eq!(self.call(21, [ep as u64, 1, fd as u64, Self::IOV, 0, 0]), 0);
        ep
    }

    /// `ppoll` of one descriptor, with no timeout or one of `timeout` (seconds, nanoseconds).
    fn ppoll(&mut self, fd: i64, events: u16, timeout: Option<(u64, u64)>) -> super::syscalls::Outcome {
        self.mem
            .write_u64(Self::IOV, u64::from(fd as u32) | u64::from(events) << 32)
            .unwrap();
        let tmo = timeout.map_or(0, |(sec, nsec)| {
            self.mem.write_u64(Self::IOV + 16, sec).unwrap();
            self.mem.write_u64(Self::IOV + 24, nsec).unwrap();
            Self::IOV + 16
        });
        self.outcome(73, [Self::IOV, 1, tmo, 0, 8, 0])
    }

    /// `preadv2` of one buffer of `len` bytes.
    fn preadv2(&mut self, fd: i64, len: u64, offset: u64, flags: u64) -> i64 {
        self.mem.write_u64(Self::IOV, Self::BUF).unwrap();
        self.mem.write_u64(Self::IOV + 8, len).unwrap();
        self.call(286, [fd as u64, Self::IOV, 1, offset, 0, flags])
    }
}

/// `signalfd4`'s checks in the kernel's order: the mask's size, the mask, the flags, then the descriptor. The host
/// kernel (`x86_64` Linux 6.18) answers so; `qemu-aarch64` 8.2.2 ignores the size and checks the flags first.
#[test]
fn signalfd4_checks_its_arguments_in_the_kernel_order() {
    use super::syscalls::{EBADF, EFAULT, EINVAL};
    let mut p = SignalFdProc::new();
    let (mask, bad) = (SignalFdProc::MASK, 1);
    p.mem.write_u64(mask, 1 << 9).unwrap();
    for size in [0, 4, 16] {
        assert_eq!(p.call(74, [u64::MAX, bad, size, 1, 0, 0]), -EINVAL, "size {size}");
    }
    assert_eq!(p.call(74, [u64::MAX, bad, 8, 1, 0, 0]), -EFAULT);
    assert_eq!(p.call(74, [999, mask, 8, 1, 0, 0]), -EINVAL);
    assert_eq!(p.call(74, [999, mask, 8, 0x10_0000, 0, 0]), -EINVAL);
    assert_eq!(p.call(74, [999, mask, 8, 0, 0, 0]), -EBADF);
    assert_eq!(p.call(74, [-2i64 as u64, mask, 8, 0, 0, 0]), -EBADF);
    assert_eq!(p.call(74, [1, mask, 8, 0, 0, 0]), -EINVAL, "stdout is no signalfd");
    p.mem.write_bytes(SignalFdProc::BUF, b"/dev/null\0").unwrap();
    let path_only = p.call(56, [-100i64 as u64, SignalFdProc::BUF, 0o10_000_000, 0, 0, 0]); // openat O_PATH
    assert_eq!(p.call(74, [path_only as u64, mask, 8, 0, 0, 0]), -EBADF);
    // the descriptor is a C `int`, so this is -1
    let fd = p.call(74, [0x1_ffff_ffff, mask, 8, 0, 0, 0]);
    assert!(fd > 2, "{fd}");
    assert_eq!(p.call(74, [fd as u64, mask, 8, 0, 0, 0]), fd);
}

/// What `read`, `readv`, `preadv2` and `pwritev2` refuse, as the host kernel does (`qemu-aarch64` 8.2.2 has no
/// `preadv2`), and a read into a bad buffer, whose signal is gone, as in Linux.
#[test]
fn signalfd_reads_check_their_buffers() {
    use super::syscalls::{EAGAIN, EFAULT, EINVAL, EOPNOTSUPP, ESPIPE};
    let mut p = SignalFdProc::new();
    p.block_all();
    let usr = 1 << 9 | 1 << 11; // SIGUSR1, SIGUSR2
    let fd = p.signalfd4(-1, usr, 0);
    let at_cursor = u64::MAX;
    assert_eq!(p.preadv2(fd, 128, at_cursor, 8), -EAGAIN, "RWF_NOWAIT does not wait");
    assert_eq!(p.preadv2(fd, 128, at_cursor, 0x1000), -EOPNOTSUPP);
    assert_eq!(p.preadv2(fd, 128, at_cursor, 0x10 | 0x20), -EINVAL); // RWF_APPEND with RWF_NOAPPEND
    assert_eq!(
        p.preadv2(fd, 0, at_cursor, 0x1000),
        0,
        "no flags are checked with no room"
    );
    assert_eq!(p.preadv2(fd, 128, 0, 0), -ESPIPE);
    assert_eq!(p.preadv2(fd, 128, u64::MAX - 1, 0), -EINVAL);
    assert_eq!(
        p.preadv2(fd, u64::MAX, at_cursor, 0),
        -EINVAL,
        "a length past SSIZE_MAX"
    );
    assert_eq!(p.call(65, [fd as u64, SignalFdProc::IOV, 1025, 0, 0, 0]), -EINVAL);
    assert_eq!(p.call(65, [fd as u64, 1, 1, 0, 0, 0]), -EFAULT);
    assert_eq!(p.call(287, [fd as u64, SignalFdProc::IOV, 1, at_cursor, 0, 0]), -EINVAL); // pwritev2
    assert_eq!(p.call(287, [fd as u64, SignalFdProc::IOV, 1, 0, 0, 0]), -ESPIPE);

    p.raise(10, false);
    assert_eq!(p.call(63, [fd as u64, 1, 128, 0, 0, 0]), -EFAULT);
    assert_eq!(
        p.pending(),
        0,
        "the signal is gone with the record that could not be written"
    );

    // room for two records, of which only the first is mapped
    p.raise(10, false);
    p.raise(12, true);
    assert_eq!(p.call(63, [fd as u64, SignalFdProc::END - 128, 256, 0, 0, 0]), 128);
    assert_eq!(p.mem.read_u64(SignalFdProc::END - 128).unwrap() as u32, 12);
    assert_eq!(p.pending(), 0);
}

/// The buffer's address is checked first, as the host kernel does (`x86_64` Linux 6.18): a buffer outside user space is
/// `EFAULT` whatever its length, with nothing taken and no wait. `qemu-aarch64` 8.2.2 differs for several `iovec`s.
#[test]
fn a_signalfd_read_checks_the_buffer_address_before_anything_else() {
    use super::syscalls::{EFAULT, EINVAL, ESPIPE};
    const USER_END: u64 = 1 << 48;
    let mut p = SignalFdProc::new();
    p.block_all();
    let fd = p.signalfd4(-1, 1 << 9, 0); // blocking, and nothing is pending at first
    let (buf, bad, huge) = (SignalFdProc::BUF, -4096i64 as u64, 1u64 << 62);
    for pending in [false, true] {
        if pending {
            p.raise(10, false);
        }
        for (addr, len) in [(bad, 128), (bad, 127), (bad, 0), (USER_END - 64, 128), (buf, huge)] {
            assert_eq!(
                p.call(63, [fd as u64, addr, len, 0, 0, 0]),
                -EFAULT,
                "{addr:#x} {len:#x}"
            );
        }
        assert_eq!(p.readv(fd, &[(bad, 128)]), -EFAULT);
        assert_eq!(p.readv(fd, &[(buf, 128), (buf, huge)]), -EFAULT);
        assert_eq!(p.readv(fd, &[(buf, 128), (bad, 0)]), -EFAULT, "an unused buffer too");
        assert_eq!(
            p.readv(fd, &[(bad, 128), (buf, u64::MAX)]),
            -EINVAL,
            "a negative length first"
        );
        p.mem.write_u64(SignalFdProc::IOV, bad).unwrap();
        p.mem.write_u64(SignalFdProc::IOV + 8, 128).unwrap();
        let iov = SignalFdProc::IOV;
        assert_eq!(p.call(286, [fd as u64, iov, 1, u64::MAX, 0, 0x1000]), -EFAULT); // preadv2, unknown flag
        assert_eq!(p.call(286, [fd as u64, iov, 1, 0, 0, 0]), -ESPIPE, "the offset first");
    }
    assert_eq!(p.pending(), 1 << 9, "a refused read takes no signal");
    assert_eq!(
        p.readv(fd, &[(buf, huge)]),
        128,
        "one buffer is cut before its address is checked"
    );
    assert_eq!(p.pending(), 0);
}

/// Where Linux would wait for a signalfd, `ppoll` stops the run: with a timeout other than zero, with an interval timer
/// armed, beside another kind of descriptor and through an epoll instance that watches it. With none of those it asks
/// the runner to make the thread wait. A `ppoll` of a pipe, a socket or only negative descriptors waits too, with no
/// timeout or one other than zero, beside an interval timer or not; of standard input, an epoll instance or a timer it
/// answers at once.
#[test]
fn a_ppoll_waits_only_for_what_can_end_the_wait() {
    use super::syscalls::{EAGAIN, Outcome};
    let stop = Outcome::Unimplemented("ppoll that would wait for a signalfd".into());
    let wait = Outcome::Return(-EAGAIN);
    let mut p = SignalFdProc::new();
    p.block_all();
    let fd = p.signalfd4(-1, 1 << 9, 0);
    let ep = p.epoll_on(fd);
    for of in [fd, ep] {
        assert_eq!(p.ppoll(of, 1, Some((0, 0))), Outcome::Return(0));
        for timeout in [Some((0, 1)), Some((2, 0))] {
            assert_eq!(p.ppoll(of, 1, timeout), stop, "{of} {timeout:?}");
        }
    }
    assert_eq!(p.ppoll(ep, 1, None), stop, "through an epoll instance");
    assert_eq!(p.call(59, [SignalFdProc::BUF, 0, 0, 0, 0, 0]), 0); // pipe2
    let pipe = i64::from(p.mem.read_u64(SignalFdProc::BUF).unwrap() as u32);
    assert_eq!(p.ppoll(pipe, 1, Some((0, 0))), Outcome::Return(0), "a zero timeout");
    assert_eq!(p.ppoll(pipe, 1, Some((2, 0))), wait, "with a timeout it waits");
    assert_eq!(p.ppoll(pipe, 1, None), wait, "with no timeout it waits");
    assert_eq!(p.call(199, [1, 1, 0, SignalFdProc::BUF, 0, 0]), 0); // socketpair
    let socket = i64::from(p.mem.read_u64(SignalFdProc::BUF).unwrap() as u32);
    assert_eq!(p.ppoll(socket, 1, None), wait, "a socket");
    // these depend on the clock or on what is not modelled, so they answer at once
    assert_eq!(p.ppoll(0, 4, None), Outcome::Return(0), "standard input, for writing");
    let of_pipe = p.epoll_on(pipe);
    assert_eq!(p.ppoll(of_pipe, 1, None), Outcome::Return(0), "an epoll instance");
    let timer = p.call(85, [1, 0, 0, 0, 0, 0]); // timerfd_create
    assert_eq!(p.ppoll(timer, 1, None), Outcome::Return(0), "a timer");
    p.mem
        .write_u64(SignalFdProc::IOV + 8, u64::from(pipe as u32) | 1 << 32)
        .unwrap();
    p.mem
        .write_u64(SignalFdProc::IOV, u64::from(fd as u32) | 1 << 32)
        .unwrap();
    let both = p.outcome(73, [SignalFdProc::IOV, 2, 0, 0, 8, 0]);
    assert_eq!(both, stop, "a pipe beside it");
    for (word, value) in [(0, 0), (8, 0), (16, 10), (24, 0)] {
        p.mem.write_u64(SignalFdProc::BUF + word, value).unwrap();
    }
    assert_eq!(p.call(103, [0, SignalFdProc::BUF, 0, 0, 0, 0]), 0); // setitimer: ten seconds from now
    assert_eq!(p.ppoll(fd, 1, None), stop, "an interval timer");
    assert_eq!(p.ppoll(pipe, 1, None), wait, "a pipe beside an interval timer");
    p.mem.write_u64(SignalFdProc::BUF + 16, 0).unwrap();
    assert_eq!(p.call(103, [0, SignalFdProc::BUF, 0, 0, 0, 0]), 0);
    assert_eq!(p.ppoll(-1, 1, None), wait, "a negative descriptor is skipped");
    for events in [1, 0, 0x40] {
        assert_eq!(p.ppoll(fd, events, None), wait, "events {events:#x}"); // POLLIN, none, POLLRDNORM
    }
    p.raise(10, false);
    assert_eq!(p.ppoll(fd, 1, None), Outcome::Return(1));
    assert_eq!(p.ppoll(ep, 1, Some((2, 0))), Outcome::Return(1));
}

/// Linux fills an epoll instance's ready list as signals arrive and prunes it as threads look, where this layer asks
/// what the calling thread can read. Once a process has had a second thread, a signalfd readable only by a signal sent
/// to a thread stops the run, in `epoll_pwait`, `ppoll` and `pselect6` of the instance.
#[test]
fn an_epoll_of_a_signalfd_stops_where_the_ready_list_could_answer_otherwise() {
    use super::syscalls::Outcome;
    let stop = Outcome::Unimplemented("epoll of a signalfd readable only by a signal sent to a thread".into());
    let mut p = SignalFdProc::new();
    p.block_all();
    let fd = p.signalfd4(-1, 1 << 9, 0);
    let ep = p.epoll_on(fd);
    let wait = [ep as u64, SignalFdProc::BUF, 1, 0, 0, 0]; // epoll_pwait, timeout 0
    let select = |p: &mut SignalFdProc| {
        p.mem.write_u64(SignalFdProc::IOV, 1 << ep).unwrap(); // the read set
        p.mem.write_u64(SignalFdProc::IOV + 16, 0).unwrap();
        p.mem.write_u64(SignalFdProc::IOV + 24, 0).unwrap();
        let tmo = SignalFdProc::IOV + 16;
        p.outcome(72, [ep as u64 + 1, SignalFdProc::IOV, 0, 0, tmo, 0])
    };
    p.raise(10, true);
    assert_eq!(p.call(22, wait), 1, "with one thread it is as readable as any");
    assert_eq!(select(&mut p), Outcome::Return(1));

    p.proc.register_thread(2);
    assert_eq!(p.outcome(22, wait), stop);
    assert_eq!(p.ppoll(ep, 1, Some((0, 0))), stop);
    assert_eq!(select(&mut p), stop);
    assert_eq!(
        p.ppoll(1, 4, None),
        Outcome::Return(1),
        "a call that does not ask the instance"
    );
    // poll of the signalfd itself asks about the calling thread on Linux too
    assert_eq!(p.ppoll(fd, 1, None), Outcome::Return(1));
    p.raise(10, false);
    assert_eq!(
        p.call(22, wait),
        1,
        "every thread can read a signal sent to the process"
    );

    assert_eq!(p.call(63, [fd as u64, SignalFdProc::BUF, 256, 0, 0, 0]), 256);
    assert_eq!(p.call(22, wait), 0, "nothing to differ about");
    p.proc.retire_thread(2, super::syscalls::PID as u32);
    p.raise(10, true);
    assert_eq!(p.outcome(22, wait), stop, "the thread that is gone may have looked");
}

/// Which members of a queued `siginfo_t` reach the `signalfd_siginfo`, by signal and `si_code`, as
/// `signalfd_copyinfo` picks them on the host kernel (`x86_64` Linux 6.18; `qemu-aarch64` 8.2.2 reshapes some).
#[test]
fn signalfd_records_follow_the_siginfo_layouts() {
    // (offset in the record, offset in siginfo_t, length)
    type Fields = &'static [(usize, usize, usize)];
    const KILL: Fields = &[(12, 16, 4), (16, 20, 4)];
    const TIMER: Fields = &[(24, 16, 4), (32, 20, 4), (44, 24, 4), (48, 24, 8)];
    const POLL: Fields = &[(28, 16, 4), (20, 24, 4)];
    const FAULT: Fields = &[(72, 16, 8)];
    const MCEERR: Fields = &[(72, 16, 8), (80, 24, 2)];
    const CHILD: Fields = &[(12, 16, 4), (16, 20, 4), (40, 24, 4), (56, 32, 8), (64, 40, 8)];
    const QUEUED: Fields = &[(12, 16, 4), (16, 20, 4), (44, 24, 4), (48, 24, 8)];
    const SYS: Fields = &[(88, 16, 8), (84, 24, 4), (96, 28, 4)];
    let cases: &[(u64, i32, Fields)] = &[
        (40, -1, QUEUED),
        (40, -2, TIMER),
        (40, -5, POLL),
        (40, -6, QUEUED),
        (40, -60, QUEUED),
        (40, 0, KILL),
        (40, 128, KILL),
        (40, 129, KILL),
        (40, 1, POLL),
        (40, 6, POLL),
        (40, 7, KILL),
        (17, 1, CHILD),
        (17, 6, CHILD),
        (17, 7, KILL),
        (11, 1, FAULT),
        (11, 10, FAULT),
        (11, 11, KILL),
        (7, 3, FAULT),
        (7, 4, MCEERR),
        (7, 5, MCEERR),
        (7, 6, POLL),
        (4, 11, FAULT),
        (4, 12, KILL),
        (8, 15, FAULT),
        (8, 16, KILL),
        (5, 6, FAULT),
        (31, 2, SYS),
        (31, 3, POLL),
        (29, 6, POLL),
        (29, 7, KILL),
        (10, 2, POLL),
    ];
    let mut p = SignalFdProc::new();
    p.block_all();
    let fd = p.signalfd4(-1, 0, 0o4000); // SFD_NONBLOCK
    for &(sig, code, fields) in cases {
        let mut sent: [u8; 48] = std::array::from_fn(|i| if i < 16 { 0 } else { i as u8 });
        sent[4..8].copy_from_slice(&5i32.to_le_bytes()); // si_errno
        sent[8..12].copy_from_slice(&code.to_le_bytes());
        p.mem.write_bytes(SignalFdProc::SIGINFO, &sent).unwrap();
        assert_eq!(p.signalfd4(fd, 1 << (sig - 1), 0), fd);
        assert_eq!(
            p.call(138, [super::syscalls::PID, sig, SignalFdProc::SIGINFO, 0, 0, 0]),
            0
        );
        assert_eq!(p.call(63, [fd as u64, SignalFdProc::BUF, 128, 0, 0, 0]), 128);
        let mut got = [0u8; 128];
        p.mem.read_bytes(SignalFdProc::BUF, &mut got).unwrap();
        let mut want = [0u8; 128];
        want[0..4].copy_from_slice(&(sig as u32).to_le_bytes());
        want[4..12].copy_from_slice(&sent[4..12]);
        for &(to, from, len) in fields {
            want[to..to + len].copy_from_slice(&sent[from..from + len]);
        }
        assert_eq!(got, want, "signal {sig} code {code}");
    }
}

/// A read that only an alarm can end is real time, so it counts against the run's sleep limit.
#[test]
fn a_signalfd_read_past_the_real_sleep_limit_stops_the_run() {
    use super::syscalls::Outcome;
    let mut p = SignalFdProc::new();
    p.block_all();
    let fd = p.signalfd4(-1, 1 << 13, 0); // SIGALRM
    p.mem.write_u64(SignalFdProc::BUF + 16, 7200).unwrap(); // it_value.tv_sec
    assert_eq!(p.call(103, [0, SignalFdProc::BUF, 0, 0, 0, 0]), 0); // setitimer(ITIMER_REAL)
    let read = [fd as u64, SignalFdProc::BUF, 128, 0, 0, 0];
    assert_eq!(
        p.proc.dispatch(63, read, &mut p.mem, &mut p.out),
        Outcome::WaitForSignal
    );
    p.proc.wait_expired = true;
    assert!(matches!(
        p.proc.dispatch(63, read, &mut p.mem, &mut p.out),
        Outcome::BudgetExhausted(why) if why.starts_with("real sleep limit")
    ));
}

/// With no handler, an exclusive that crosses a 16-byte block ends in SIGBUS (status 128 + 7), as on the Apple M3
/// (docs/verify/sigill-sigbus/). A misaligned one inside a block runs.
#[test]
fn misaligned_exclusives_without_a_handler_end_in_sigbus_on_every_tier() {
    let sp_plus = |n: u32| 0x9100_03E0 | (n << 10); // add x0, sp, #n
    for (name, code) in [
        ("ldxr x +9", vec![sp_plus(9), 0xc85f_7c01]),
        ("ldxr w +13", vec![sp_plus(13), 0x885f_7c01]),
        ("ldxrh +15", vec![sp_plus(15), 0x485f_7c01]),
        ("stxr x +12", vec![sp_plus(12), 0xc802_7c01]),
        ("ldxp x +8", vec![sp_plus(8), 0xc87f_0801]),
        ("ldaxp w +12", vec![sp_plus(12), 0x887f_8801]),
        ("stlxp w +12", vec![sp_plus(12), 0x8823_8801]),
    ] {
        for tier in TIERS {
            let (r, _) = go(&tiny_elf(&code), &["bus"], tier);
            let Stop::Failed { diagnosis, status } = &r.stop else {
                panic!("{name} on {tier:?}: {r:?}")
            };
            assert_eq!(*status, 135, "{name} on {tier:?}: {diagnosis}");
            assert!(diagnosis.contains("SIGBUS"), "{diagnosis}");
        }
    }
}

/// Issue #750 (Apple M3: SIGBUS, `si_addr` = buf+12, for all three): misaligned LDAPR/LDAPUR/STLUR end in
/// SIGBUS like LDAR/STLR when they cross a 16-byte block (a misaligned one inside a block runs, as the M3 does).
#[test]
fn misaligned_rcpc_accesses_without_a_handler_end_in_sigbus_on_every_tier() {
    let x8_sp_plus = |n: u32| 0x9100_03E8 | (n << 10); // add x8, sp, #n
    for (name, code) in [
        ("ldapr x8, [x8] at +12", vec![x8_sp_plus(12), 0xf8bf_c108]),
        ("ldapur x8, [x8, #4] at +8", vec![x8_sp_plus(8), 0xd940_4108]),
        ("stlur x9, [x8, #4] at +8", vec![x8_sp_plus(8), 0xd900_4109]),
    ] {
        for tier in TIERS {
            let (r, _) = go(&tiny_elf(&code), &["bus"], tier);
            let Stop::Failed { diagnosis, status } = &r.stop else {
                panic!("{name} on {tier:?}: {r:?}")
            };
            assert_eq!(*status, 135, "{name} on {tier:?}: {diagnosis}");
            assert!(diagnosis.contains("SIGBUS"), "{diagnosis}");
        }
    }
}

/// #1089: an atomic, `LDAR` or `STLR` that has run in a loop long enough to be compiled and then crosses a
/// 16-byte block (SIGBUS) or hits a page it may not access (SIGSEGV) stops with the interpreter's signal and
/// address on every tier.
#[test]
fn faulting_atomics_in_a_hot_loop_stop_alike_on_every_tier() {
    let crossing: &[u32] = &[0x9100_3295]; // add x21, x20, #12
    let unmapped: &[u32] = &[0xd282_0015]; // mov x21, #4096
    #[rustfmt::skip]
    let read_only: &[u32] = &[
        0xd280_0000, 0xd282_0001, 0xd280_0022, 0xd280_0443, 0x9280_0004, 0xd280_0005, // mmap(0, 4096, PROT_READ,
        0xd280_1bc8, 0xd400_0001, 0xaa00_03f5, //   MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) into x21
    ];
    let (ldaddal, stlr, ldar) = (0xf8e2_0023, 0xc89f_fc23, 0xc8df_fc23); // x2, x3 / x3 / x3, [x1]
    for (bad, insn, expected) in [
        (crossing, ldaddal, 135),
        (crossing, stlr, 135),
        (crossing, ldar, 135),
        (unmapped, ldaddal, 71),
        (unmapped, stlr, 71),
        (unmapped, ldar, 71),
        (read_only, ldaddal, 71),
        (read_only, stlr, 71),
        (read_only, ldar, 0),
    ] {
        let mut code = vec![0x9100_03f4, 0xd101_0294]; // mov x20, sp; sub x20, x20, #64
        code.extend_from_slice(bad);
        code.extend([
            0xd280_0c89, // mov x9, #100
            0xf100_053f, // loop: cmp x9, #1
            0x9a94_02a1, // csel x1, x21, x20, eq
            insn,
            0xf100_0529, // subs x9, x9, #1
            0x54ff_ff81, // b.ne loop
            0xd280_0000, // mov x0, #0
            0xd280_0ba8, // mov x8, #93
            0xd400_0001, // svc #0
        ]);
        let elf = tiny_elf(&code);
        let (reference, _) = go(&elf, &["atomic"], CpuTier::Interpreter);
        assert_eq!(reference.exit_status(), expected, "{insn:08x}: {reference:?}");
        for tier in TIERS {
            let (r, _) = go(&elf, &["atomic"], tier);
            assert_eq!(r.stop, reference.stop, "{insn:08x} on {tier:?}");
        }
    }
}

/// #1089: an exclusive pair or a `CAS` that has run in a loop long enough to be compiled and then crosses a
/// 16-byte block (SIGBUS) or hits a page it may not access (SIGSEGV) stops with the interpreter's signal and
/// address on every tier.
#[test]
fn faulting_exclusives_and_cas_in_a_hot_loop_stop_alike_on_every_tier() {
    let crossing: &[u32] = &[0x9100_3295]; // add x21, x20, #12
    let unmapped: &[u32] = &[0xd282_0015]; // mov x21, #4096
    #[rustfmt::skip]
    let read_only: &[u32] = &[
        0xd280_0000, 0xd282_0001, 0xd280_0022, 0xd280_0443, 0x9280_0004, 0xd280_0005, // mmap(0, 4096, PROT_READ,
        0xd280_1bc8, 0xd400_0001, 0xaa00_03f5, //   MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) into x21
    ];
    let pair: &[u32] = &[0xc85f_fc23, 0xc804_fc23]; // ldaxr x3, [x1]; stlxr w4, x3, [x1]
    let store: &[u32] = &[0xc804_fc23]; // stlxr w4, x3, [x1], with the monitor open
    // x5 is 0: `casal x5, x6, [x1]` compares equal with a zero page, `casal x7, x6, [x1]` (x7 = 1) does not.
    let cas_equal: &[u32] = &[0xd280_0005, 0xc8e5_fc26];
    let cas_differs: &[u32] = &[0xd280_0027, 0xc8e7_fc26];
    for (bad, insns, expected) in [
        (crossing, pair, 135),
        (crossing, store, 135),
        (crossing, cas_equal, 135),
        (unmapped, pair, 71),
        (unmapped, store, 71),
        (unmapped, cas_differs, 71),
        (read_only, pair, 71),
        (read_only, store, 71),
        (read_only, cas_equal, 71),
        (read_only, cas_differs, 0),
    ] {
        let mut code = vec![0x9100_03f4, 0xd101_0294]; // mov x20, sp; sub x20, x20, #64
        code.extend([0xf900_029f, 0xd280_0006]); // str xzr, [x20]; mov x6, #0
        code.extend_from_slice(bad);
        code.push(0xd280_0c89); // mov x9, #100
        let top = code.len();
        code.extend([
            0xf100_053f, // loop: cmp x9, #1
            0x9a94_02a1, // csel x1, x21, x20, eq
        ]);
        code.extend_from_slice(insns);
        code.push(0xf100_0529); // subs x9, x9, #1
        let back = (top as i32 - code.len() as i32) as u32 & 0x7_ffff;
        code.push(0x5400_0001 | back << 5); // b.ne loop
        code.extend([
            0xd280_0000, // mov x0, #0
            0xd280_0ba8, // mov x8, #93
            0xd400_0001, // svc #0
        ]);
        let elf = tiny_elf(&code);
        let (reference, _) = go(&elf, &["excl"], CpuTier::Interpreter);
        assert_eq!(reference.exit_status(), expected, "{insns:08x?}: {reference:?}");
        for tier in TIERS {
            let (r, _) = go(&elf, &["excl"], tier);
            assert_eq!(r.stop, reference.stop, "{insns:08x?} on {tier:?}");
        }
    }
}

/// Issue #751: LDTR*/STTR* run at EL0 as the LDUR/STUR access. With `[sp]` = 0x8182838485868788 the Apple M3
/// gives `ldtrb` +1 = 0x87, `ldtrsh` +3 = 0xffffffffffff8485 and `ldtrsw` +4 = 0xffffffff81828384 (ldtr2.c in the PR description),
/// and `ldtr` then `sttr` copy the doubleword (the issue's ldtr.c).
#[test]
fn unprivileged_loads_and_stores_run_as_unscaled_accesses_on_every_tier() {
    let mov64 = |rd: u32, v: u64| -> Vec<u32> {
        (0..4u32)
            .map(|hw| {
                [0xd280_0000, 0xf280_0000][(hw != 0) as usize] | hw << 21 | ((v >> (16 * hw)) as u32 & 0xffff) << 5 | rd
            })
            .collect()
    };
    let m0 = 0x8182_8384_8586_8788u64;
    for (name, body, expected) in [
        ("ldtrb w0, [x8, #1]", vec![0x3840_1900], 0x87),
        ("ldtrsh x0, [x8, #3]", vec![0x7880_3900], 0xffff_ffff_ffff_8485),
        ("ldtrsw x0, [x8, #4]", vec![0xb880_4900], 0xffff_ffff_8182_8384),
        // ldtr x1, [x8]; sttr x1, [x8, #8]; ldr x0, [x8, #8]
        ("ldtr; sttr", vec![0xf840_0901, 0xf800_8901, 0xf940_0500], m0),
    ] {
        let mut code = vec![0xd100_83ff, 0x9100_03e8]; // sub sp, sp, #32; mov x8, sp
        code.extend(mov64(2, m0));
        code.push(0xf900_0102); // str x2, [x8]
        code.extend(body);
        code.extend(mov64(9, expected));
        // cmp x0, x9; cset w0, ne; mov x8, #94; svc #0
        code.extend([0xeb09_001f, 0x1a9f_07e0, 0xd280_0bc8, 0xd400_0001]);
        for tier in TIERS {
            let (r, _) = go(&tiny_elf(&code), &["ldtr"], tier);
            assert_eq!(r.stop, Stop::Exited(0), "{name} on {tier:?}: {r:?}");
        }
    }
}

/// The local monitor tracks address and size. A store-exclusive of another size or to another address fails
/// (architecturally CONSTRAINED UNPREDICTABLE; the Apple M3 lets both succeed). An ordinary store in between
/// does not clear it (IMPLEMENTATION DEFINED; the M3 clears it for the same 16-byte granule): documented in LIMITS.md.
#[test]
fn exclusive_monitor_tracks_address_and_size_on_every_tier() {
    let exit_w2 = [0xaa02_03e0u32, 0xd280_0bc8, 0xd400_0001]; // mov x0, x2; mov x8, #94; svc #0
    let with = |body: &[u32]| {
        let mut code = vec![0xd100_83ff, 0x9100_03e0, 0x9100_23e4]; // sub sp, sp, #32; mov x0, sp; add x4, sp, #8
        code.extend_from_slice(body);
        code.extend_from_slice(&exit_w2);
        tiny_elf(&code)
    };
    for (name, body, status) in [
        ("ldxr x; stxr x", vec![0xc85f_7c01, 0xc802_7c01], 0),
        ("ldxr w; stxr x (size differs)", vec![0x885f_7c01, 0xc802_7c03], 1),
        ("ldxr x; stxr w (size differs)", vec![0xc85f_7c01, 0x8802_7c03], 1),
        (
            "ldxr [sp]; stxr [sp+8] (address differs)",
            vec![0xc85f_7c01, 0xc802_7c83],
            1,
        ),
        ("ldxr; clrex; stxr", vec![0xc85f_7c01, 0xd503_3f5f, 0xc802_7c01], 1),
        ("stxr alone", vec![0xc802_7c01], 1),
        ("ldxr; stxr; stxr", vec![0xc85f_7c01, 0xc802_7c01, 0xc802_7c01], 1),
        (
            "ldxr; str same address; stxr",
            vec![0xc85f_7c01, 0xf900_0001, 0xc802_7c01],
            0,
        ),
    ] {
        for tier in TIERS {
            let (r, _) = go(&with(&body), &["monitor"], tier);
            assert_eq!(r.stop, Stop::Exited(status), "{name} on {tier:?}: {r:?}");
        }
    }
}

#[test]
fn el0_system_register_access_is_explicitly_diagnosed_on_every_tier() {
    for (word, register, access) in [
        (0xd538_0100, "S3_0_C0_C1_0", "MRS"), // ID_PFR0_EL1; Linux does not emulate CRm=1.
        (0xd518_1000, "S3_0_C1_C0_0", "MSR"), // SCTLR_EL1 is privileged.
    ] {
        let elf = tiny_elf(&[word]);
        for tier in TIERS {
            let (r, _) = go(&elf, &["sysreg"], tier);
            let Stop::Failed { diagnosis, status } = r.stop else {
                panic!("expected failure: {r:?}")
            };
            assert_eq!(status, 132, "no handler: SIGILL");
            assert!(diagnosis.contains(register), "{diagnosis}");
            assert!(diagnosis.contains(access), "{diagnosis}");
        }
    }
}

#[test]
fn id_registers_read_stable_values_on_every_tier() {
    use crate::cpu::interpreter::{
        LINUX_ID_AA64ISAR0, LINUX_ID_AA64ISAR1, LINUX_ID_AA64MMFR0, LINUX_ID_AA64PFR0, LINUX_MIDR, LINUX_MPIDR,
    };
    // MRS x0, <reg>; LSR x0, x0, #shift; exit(x0). Exit status keeps the low 8 bits.
    for (name, mrs, shift, value) in [
        ("MIDR_EL1", 0xd538_0000, 16, LINUX_MIDR),
        ("MPIDR_EL1", 0xd538_00a0, 24, LINUX_MPIDR),
        ("REVIDR_EL1", 0xd538_00c0, 0, 0),
        ("ID_AA64PFR0_EL1", 0xd538_0400, 0, LINUX_ID_AA64PFR0),
        ("ID_AA64ISAR0_EL1", 0xd538_0600, 20, LINUX_ID_AA64ISAR0),
        ("ID_AA64ISAR1_EL1", 0xd538_0620, 16, LINUX_ID_AA64ISAR1),
        ("ID_AA64MMFR0_EL1", 0xd538_0700, 24, LINUX_ID_AA64MMFR0),
    ] {
        let lsr = 0xd340_fc00 | (shift << 16); // UBFM x0, x0, #shift, #63
        let elf = tiny_elf(&[mrs, lsr, 0xd280_0ba8, 0xd400_0001]);
        let want = ((value >> shift) & 0xff) as i32;
        for tier in TIERS {
            let (r, _) = go(&elf, &["cpuid"], tier);
            let Stop::Exited(code) = r.stop else {
                panic!("{name} on {tier:?}: {r:?}")
            };
            assert_eq!(code & 0xff, want, "{name} on {tier:?}");
        }
    }
    assert_eq!(LINUX_MIDR, 0x000f_0000);
    assert_eq!(LINUX_ID_AA64ISAR0, 0x0020_0111_1021_2120);
    assert_eq!(LINUX_ID_AA64ISAR1, 0x0010_1000_0001_0000);
    assert_eq!(LINUX_ID_AA64PFR0, 0x0011_0011);
    assert_eq!(LINUX_ID_AA64MMFR0, 0x0000_0111_ff00_0000);

    // AArch32 ID space (CRm=1..3) and reserved CRm=8..15 must raise SIGILL at EL0.
    for (name, mrs) in [("MVFR0_EL1", 0xd538_0300u32), ("S3_0_C0_C8_0", 0xd538_0800u32)] {
        let elf = tiny_elf(&[mrs, 0xd280_0ba8, 0xd400_0001]);
        for tier in TIERS {
            let (r, _) = go(&elf, &["cpuid"], tier);
            let Stop::Failed { status: 132, diagnosis } = &r.stop else {
                panic!("{name} on {tier:?}: {r:?}");
            };
            assert!(diagnosis.contains("SIGILL"), "{name} on {tier:?}: {diagnosis}");
        }
    }
}

#[test]
fn unaligned_pc_raises_sigbus_across_all_tiers() {
    // ADR X0, #5 (sets X0 = PC + 5, unaligned); BR X0; exit(0)
    let elf = tiny_elf(&[0x3000_0020, 0xD61F_0000, 0xD280_0BA8, 0xD400_0001]);
    for tier in TIERS {
        let (r, _) = go(&elf, &["pcalign"], tier);
        let Stop::Failed { status: 135, diagnosis } = &r.stop else {
            panic!("{tier:?}: {r:?}");
        };
        assert!(diagnosis.contains("SIGBUS"), "{tier:?}: {diagnosis}");
    }
}

#[test]
fn linux_counter_is_deterministic_and_advances_on_every_tier() {
    // MRS x2,CNTVCT_EL0; MRS x3,CNTVCT_EL0; SUB x0,x3,x2; exit(x0).
    let elf = tiny_elf(&[0xd53b_e042, 0xd53b_e043, 0xcb02_0060, 0xd280_0ba8, 0xd400_0001]);
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            deterministic: true,
            ..Options::default()
        };
        let r = run(&elf, &["counter".into()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(1), "{tier:?}: {r:?}");
    }
}

#[test]
fn non_linux_svc_is_rejected() {
    // svc #0x7
    let elf = tiny_elf(&[0xD400_00E1]);
    let (r, _) = go(&elf, &["svc7"], CpuTier::Tier3);
    let Stop::Failed { diagnosis, .. } = r.stop else {
        panic!("{r:?}")
    };
    assert!(diagnosis.contains("SVC #0x7"), "{diagnosis}");
}

#[test]
fn openat_and_readlinkat_are_enoent() {
    // mov x0,#-100 (AT_FDCWD); ldr x1,[sp,#8] (argv[0], a readable relative path that does not exist);
    // mov x8,#56; svc #0; neg x0; mov x8,#93; svc #0 -> exit(-x0)  (exit status = ENOENT = 2)
    let elf = tiny_elf(&[
        0x9280_0C60,
        0xF940_07E1,
        0xD280_0708,
        0xD400_0001,
        0x4B00_03E0,
        0xD280_0BA8,
        0xD400_0001,
    ]);
    let (r, _) = go(&elf, &["openat"], CpuTier::Tier3);
    assert_eq!(r.stop, Stop::Exited(2));
}

#[test]
fn runaway_loop_hits_the_budget() {
    let elf = tiny_elf(&[0x1400_0000]); // b .
    let argv = vec!["spin".to_string()];
    let opts = Options {
        max_instructions: 10_000,
        ..Options::default()
    };
    let r = run(&elf, &argv, &opts, &mut Capture::default(), &mut |_| {});
    assert!(matches!(r.stop, Stop::Failed { status: 73, .. }), "{r:?}");
}

#[test]
fn loader_rejects_bad_inputs() {
    let reject = |bytes: &[u8], needle: &str| {
        let (r, _) = go(bytes, &["x"], CpuTier::Tier3);
        let Stop::Failed { diagnosis, status } = r.stop else {
            panic!("accepted")
        };
        assert_eq!(status, 72);
        assert!(diagnosis.contains(needle), "{diagnosis}");
    };
    reject(b"not an elf at all", "not an ELF");
    let mut core = HELLO.to_vec();
    core[16] = 4; // ET_CORE
    reject(&core, "e_type 4");
    let mut x86 = HELLO.to_vec();
    x86[18] = 62; // EM_X86_64
    reject(&x86, "not AArch64");
    let mut be = HELLO.to_vec();
    be[5] = 2;
    reject(&be, "big-endian");
    let mut c32 = HELLO.to_vec();
    c32[4] = 1;
    reject(&c32, "32-bit");
    // Truncated: program headers claim data past EOF.
    reject(&HELLO[..70], "malformed");
    // PT_INTERP in the first program header.
    let mut interp = HELLO.to_vec();
    let phoff = u64::from_le_bytes(interp[32..40].try_into().unwrap()) as usize;
    interp[phoff..phoff + 4].copy_from_slice(&3u32.to_le_bytes());
    reject(&interp, "--root");
}

#[test]
fn loader_never_panics_on_corrupted_headers() {
    for i in 0..200usize {
        let mut b = HELLO.to_vec();
        let idx = (i * 7) % 176;
        b[idx] ^= 0xff ^ (i as u8);
        let (_r, _) = go(&b, &["fuzz"], CpuTier::Tier3);
    }
}

/// Minimal static ET_EXEC AArch64 ELF: one RWX PT_LOAD at 0x400000 holding `code`, entry at its start.
fn tiny_elf(code: &[u32]) -> Vec<u8> {
    let mut e = vec![0u8; 64 + 56];
    e[..4].copy_from_slice(b"\x7fELF");
    e[4] = 2;
    e[5] = 1;
    e[6] = 1;
    e[16..18].copy_from_slice(&2u16.to_le_bytes());
    e[18..20].copy_from_slice(&183u16.to_le_bytes());
    e[20..24].copy_from_slice(&1u32.to_le_bytes());
    let base = 0x40_0000u64;
    let code_off = 120u64;
    e[24..32].copy_from_slice(&(base + code_off).to_le_bytes());
    e[32..40].copy_from_slice(&64u64.to_le_bytes());
    e[52..54].copy_from_slice(&64u16.to_le_bytes());
    e[54..56].copy_from_slice(&56u16.to_le_bytes());
    e[56..58].copy_from_slice(&1u16.to_le_bytes());
    let size = code_off + code.len() as u64 * 4;
    let ph = 64;
    e[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes());
    e[ph + 4..ph + 8].copy_from_slice(&7u32.to_le_bytes());
    e[ph + 16..ph + 24].copy_from_slice(&base.to_le_bytes());
    e[ph + 24..ph + 32].copy_from_slice(&base.to_le_bytes());
    e[ph + 32..ph + 40].copy_from_slice(&size.to_le_bytes());
    e[ph + 40..ph + 48].copy_from_slice(&size.to_le_bytes());
    e[ph + 48..ph + 56].copy_from_slice(&4096u64.to_le_bytes());
    for w in code {
        e.extend_from_slice(&w.to_le_bytes());
    }
    e
}

#[test]
fn deterministic_clocks_replay_identically_across_engines() {
    let elf = include_bytes!("../../tests/linux-elf/bin/clock.elf");
    let expected = b"realtime=1700000000:0\nmonotonic=0:1000000\nraw=0:2000000\nboottime=0:3000000\n";
    for tier in TIERS {
        for _ in 0..2 {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic: true,
                ..Options::default()
            };
            let r = run(elf, &["clock".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(0), "{r:?}");
            assert_eq!(cap.out, expected);
        }
    }
}

#[test]
fn deterministic_clock_errors_do_not_consume_time_and_seconds_roll_over() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process, SYS_CLOCK_GETTIME};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new_deterministic(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    assert_eq!(
        proc.dispatch(SYS_CLOCK_GETTIME, [99, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOCK_GETTIME, [1, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    proc.set_retired_instructions(1_234_567_890);
    for clock in [2, 3] {
        assert_eq!(
            proc.dispatch(SYS_CLOCK_GETTIME, [clock, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        assert_eq!(mem.read_u64(0x1000).unwrap(), 1);
        assert_eq!(mem.read_u64(0x1008).unwrap(), 234_567_890);
    }
    for i in 0..1002u64 {
        assert_eq!(
            proc.dispatch(SYS_CLOCK_GETTIME, [1, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        assert_eq!(mem.read_u64(0x1000).unwrap(), i / 1000);
        assert_eq!(mem.read_u64(0x1008).unwrap(), (i % 1000) * 1_000_000);
    }
}

#[test]
fn sched_getaffinity_reports_one_cpu_and_validates_like_linux() {
    use super::syscalls::{EFAULT, EINVAL, ESRCH, Outcome, PID, Process, SYS_SCHED_GETAFFINITY};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, &[0xff; 16]).unwrap();
    let mut out = Capture::default();
    let mut call = |pid, len, mask, mem: &mut Memory| {
        proc.dispatch(SYS_SCHED_GETAFFINITY, [pid, len, mask, 0, 0, 0], mem, &mut out)
    };
    // musl's sysconf passes a 128-byte buffer; only the first 8 bytes are written.
    assert_eq!(call(0, 0x80, 0x1000, &mut mem), Outcome::Return(8));
    assert_eq!(mem.read_u64(0x1000).unwrap(), 1);
    assert_eq!(mem.read_u64(0x1008).unwrap(), u64::MAX);
    assert_eq!(call(PID, 8, 0x1000, &mut mem), Outcome::Return(8));
    assert_eq!(call(0, 4, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(call(0, 12, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(call(PID + 1, 8, 0x1000, &mut mem), Outcome::Return(-ESRCH));
    assert_eq!(call(0, 8, 0, &mut mem), Outcome::Return(-EFAULT));
}

#[test]
fn sched_setaffinity_validates_and_accepts_cpu_zero() {
    use super::syscalls::{EFAULT, EINVAL, ESRCH, Outcome, PID, Process, SYS_SCHED_SETAFFINITY};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |pid, len, mask, mem: &mut Memory| {
        proc.dispatch(SYS_SCHED_SETAFFINITY, [pid, len, mask, 0, 0, 0], mem, &mut out)
    };
    // Setting CPU 0 succeeds (mask = 1).
    mem.write_u64(0x1000, 1).unwrap();
    assert_eq!(call(0, 8, 0x1000, &mut mem), Outcome::Return(0));
    assert_eq!(call(PID, 128, 0x1000, &mut mem), Outcome::Return(0));
    // Setting mask with CPU 0 + other bits also includes CPU 0 and succeeds.
    mem.write_u64(0x1000, 3).unwrap();
    assert_eq!(call(0, 8, 0x1000, &mut mem), Outcome::Return(0));
    // Mask without CPU 0 fails with EINVAL (no allowed CPU requested).
    mem.write_u64(0x1000, 2).unwrap();
    assert_eq!(call(0, 8, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    mem.write_u64(0x1000, 0).unwrap();
    assert_eq!(call(0, 8, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    // Invalid length or pid.
    assert_eq!(call(0, 4, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(call(0, 12, 0x1000, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(call(PID + 1, 8, 0x1000, &mut mem), Outcome::Return(-ESRCH));
    // Invalid pointer.
    assert_eq!(call(0, 8, 0, &mut mem), Outcome::Return(-EFAULT));
}

#[test]
fn getcpu_reports_cpu_zero_and_node_zero() {
    use super::syscalls::{EFAULT, Outcome, Process, SYS_GETCPU};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |cpu, node, tcache, mem: &mut Memory| proc.dispatch(SYS_GETCPU, [cpu, node, tcache, 0, 0, 0], mem, &mut out);
    mem.write_u32(0x1000, 0xdead_beef).unwrap();
    mem.write_u32(0x1004, 0xbadc_0ffe).unwrap();
    assert_eq!(call(0x1000, 0x1004, 0, &mut mem), Outcome::Return(0));
    assert_eq!(mem.read_u32(0x1000).unwrap(), 0);
    assert_eq!(mem.read_u32(0x1004).unwrap(), 0);
    // Null pointers are permitted and ignored.
    assert_eq!(call(0, 0, 0, &mut mem), Outcome::Return(0));
    assert_eq!(call(0x1000, 0, 0, &mut mem), Outcome::Return(0));
    assert_eq!(call(0, 0x1004, 0, &mut mem), Outcome::Return(0));
    // Unmapped pointer fails with EFAULT.
    assert_eq!(call(0x9000, 0, 0, &mut mem), Outcome::Return(-EFAULT));
    assert_eq!(call(0, 0x9000, 0, &mut mem), Outcome::Return(-EFAULT));
}

#[test]
fn fork_style_clone_asks_the_runner_for_a_child_and_clone3_stays_enosys() {
    // Threads are created by the runner (`threads.rs`) before dispatch; what reaches dispatch is a fork-style
    // clone (no CLONE_THREAD), which now asks the runner for a second task, and clone3, which stays ENOSYS so
    // glibc falls back to clone.
    use super::syscalls::{EINVAL, ENOSYS, ForkSpec, Outcome, Process, SYS_CLONE, SYS_CLONE3};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let spec = |flags, stack, ptid, tls, ctid| ForkSpec {
        flags,
        stack,
        ptid,
        tls,
        ctid,
    };

    // fork(2): SIGCHLD only
    assert_eq!(
        proc.dispatch(SYS_CLONE, [0x11, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Fork(spec(0x11, 0, 0, 0, 0))
    );
    // what glibc's fork passes on aarch64: SIGCHLD | CLONE_CHILD_SETTID | CLONE_CHILD_CLEARTID
    assert_eq!(
        proc.dispatch(SYS_CLONE, [0x120_0011, 0, 0, 0x1000, 0x1004, 0], &mut mem, &mut out),
        Outcome::Fork(spec(0x120_0011, 0, 0, 0x1000, 0x1004))
    );
    // what vfork/posix_spawn passes: CLONE_VM | CLONE_VFORK | SIGCHLD
    assert_eq!(
        proc.dispatch(SYS_CLONE, [0x4111, 0x9000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Fork(spec(0x4111, 0x9000, 0, 0, 0))
    );
    // CLONE_SIGHAND needs CLONE_VM (the kernel's check), and flags this layer cannot honour are refused
    assert_eq!(
        proc.dispatch(SYS_CLONE, [0x811, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        // CLONE_NEWUSER
        proc.dispatch(SYS_CLONE, [0x1000_0011, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert!(
        out.err.is_empty(),
        "a fork is not refused any more: {:?}",
        String::from_utf8_lossy(&out.err)
    );

    assert_eq!(
        proc.dispatch(SYS_CLONE3, [0x1000, 88, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOSYS)
    );
}

#[test]
fn pidfd_open_returns_pidfdopen_outcome_for_nonexistent_pid() {
    use super::syscalls::{Outcome, Process, SYS_PIDFD_OPEN};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    // PID 999 doesn't exist - the Process layer returns PidFdOpen, runner resolves to ESRCH
    assert_eq!(
        proc.dispatch(SYS_PIDFD_OPEN, [999, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::PidFdOpen { pid: 999, flags: 0 }
    );
}

/// `pidfd_open`'s descriptor is `O_RDWR`, non-blocking only with `PIDFD_NONBLOCK`, and
/// close-on-exec, as Linux opens it; `write` is `EINVAL`, not `EBADF`.
#[test]
fn pidfd_descriptor_is_rdwr_nonblocking_on_request_and_cloexec() {
    use super::syscalls::{Outcome, PIDFD_NONBLOCK, Process, SYS_FCNTL, SYS_WRITE};
    use crate::mmu::Memory;
    const F_GETFD: u64 = 1;
    const F_GETFL: u64 = 3;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, crate::mmu::Permission::READ_WRITE);
    let mut out = Capture::default();
    let fd = proc.alloc_pidfd(77, 0).unwrap();
    assert_eq!(
        proc.dispatch(SYS_FCNTL, [fd.into(), F_GETFL, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0x2),
        "O_RDWR"
    );
    assert_eq!(
        proc.dispatch(SYS_FCNTL, [fd.into(), F_GETFD, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(1),
        "FD_CLOEXEC"
    );
    assert_eq!(
        proc.dispatch(SYS_WRITE, [fd.into(), 0x1000, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-22),
        "write on a pidfd is EINVAL"
    );
    let fd = proc.alloc_pidfd(77, PIDFD_NONBLOCK).unwrap();
    assert_eq!(
        proc.dispatch(SYS_FCNTL, [fd.into(), F_GETFL, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0x802),
        "O_RDWR | O_NONBLOCK"
    );
}

/// A pidfd's poll bits belong to its target, not to the holder's child list: a target that was
/// never the poller's child still reports its exit, and the readiness Linux keeps after a reap
/// (`POLLIN`, then `POLLIN|POLLHUP`) survives in the shared file state.
#[test]
fn pidfd_poll_reports_a_non_child_target_and_survives_its_reaping() {
    use super::syscalls::{Outcome, Process, SYS_PPOLL};
    use crate::mmu::{Memory, Permission};
    fn poll_once(proc: &mut Process, mem: &mut Memory, out: &mut Capture) -> (i64, i16) {
        let r = proc.dispatch(SYS_PPOLL, [0x1000, 1, 0, 0, 0, 0], mem, out);
        let Outcome::Return(n) = r else { panic!("ppoll: {r:?}") };
        let mut rev = [0u8; 2];
        mem.read_bytes(0x1006, &mut rev).unwrap();
        (n, i16::from_le_bytes(rev))
    }
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let fd = proc.alloc_pidfd(77, 0).unwrap();
    mem.write_bytes(0x1000, &(fd as i32).to_le_bytes()).unwrap();
    mem.write_bytes(0x1004, &1i16.to_le_bytes()).unwrap(); // POLLIN
    assert_eq!(
        poll_once(&mut proc, &mut mem, &mut out),
        (0, 0),
        "a live target is not ready"
    );
    proc.note_pid_exit(77, false);
    assert_eq!(
        poll_once(&mut proc, &mut mem, &mut out),
        (1, 0x0001),
        "an exited target is POLLIN"
    );
    proc.note_pid_exit(77, true);
    assert_eq!(
        poll_once(&mut proc, &mut mem, &mut out),
        (1, 0x0011),
        "a reaped target keeps POLLIN and adds POLLHUP"
    );
}

#[test]
fn waitid_p_pidfd_validates_fd_nonblock_and_reaps() {
    use super::syscalls::{
        EAGAIN, EBADF, ECHILD, EINVAL, Outcome, PIDFD_NONBLOCK, Process, SYS_WAITID, WEXITED, WNOHANG, WNOWAIT,
    };
    use crate::mmu::{Memory, Permission};
    const P_PIDFD: u64 = 3;
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let info = 0x1000u64;
    let mut waitid = |proc: &mut Process, id: u64, options: u32, mem: &mut Memory| {
        proc.dispatch(SYS_WAITID, [P_PIDFD, id, info, u64::from(options), 0, 0], mem, &mut out)
    };
    // negative fd is EINVAL; closed fd and non-pidfd (stdout = 1) are EBADF
    assert_eq!(
        waitid(&mut proc, u64::from(u32::MAX), WEXITED, &mut mem),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(waitid(&mut proc, 99, WEXITED, &mut mem), Outcome::Return(-EBADF));
    assert_eq!(waitid(&mut proc, 1, WEXITED, &mut mem), Outcome::Return(-EBADF));
    // pidfd to self / non-child is ECHILD
    let self_fd = proc.alloc_pidfd(proc.pid, 0).unwrap();
    assert_eq!(
        waitid(&mut proc, u64::from(self_fd), WEXITED, &mut mem),
        Outcome::Return(-ECHILD)
    );

    // blocking pidfd on a running child waits; WNOHANG zeroes siginfo and returns 0
    proc.add_child(7, 17);
    let fd_blk = proc.alloc_pidfd(7, 0).unwrap();
    let fd_nb = proc.alloc_pidfd(7, PIDFD_NONBLOCK).unwrap();
    assert_eq!(
        waitid(&mut proc, u64::from(fd_blk), WEXITED, &mut mem),
        Outcome::WaitForChild
    );
    mem.write_u32(info, 0xffff_ffff).unwrap();
    assert_eq!(
        waitid(&mut proc, u64::from(fd_blk), WEXITED | WNOHANG, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info).unwrap(), 0);
    // PIDFD_NONBLOCK without WNOHANG zeroes siginfo and returns EAGAIN (matching Linux 6.18.65)
    mem.write_u32(info, 0xffff_ffff).unwrap();
    assert_eq!(
        waitid(&mut proc, u64::from(fd_nb), WEXITED, &mut mem),
        Outcome::Return(-EAGAIN)
    );
    assert_eq!(mem.read_u32(info).unwrap(), 0);
    // PIDFD_NONBLOCK with WNOHANG returns 0
    assert_eq!(
        waitid(&mut proc, u64::from(fd_nb), WEXITED | WNOHANG, &mut mem),
        Outcome::Return(0)
    );

    // WNOWAIT reports the exited child without reaping it; second call reaps; third is ECHILD
    proc.record_child_exit(7, 42 << 8);
    assert_eq!(
        waitid(&mut proc, u64::from(fd_blk), WEXITED | WNOWAIT, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info).unwrap(), 17); // SIGCHLD
    assert_eq!(mem.read_u32(info + 8).unwrap(), 1); // CLD_EXITED
    assert_eq!(mem.read_u32(info + 16).unwrap(), 7);
    assert_eq!(mem.read_u32(info + 24).unwrap(), 42);
    assert_eq!(
        waitid(&mut proc, u64::from(fd_nb), WEXITED, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(
        waitid(&mut proc, u64::from(fd_blk), WEXITED, &mut mem),
        Outcome::Return(-ECHILD)
    );
}

#[test]
fn pidfd_send_signal_matches_linux_error_order_and_siginfo() {
    use super::syscalls::{EBADF, EFAULT, EINVAL, EPERM, Outcome, Process, SYS_PIDFD_SEND_SIGNAL};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let self_fd = proc.alloc_pidfd(proc.pid, 0).unwrap();
    let other_fd = proc.alloc_pidfd(77, 0).unwrap();
    let mut send = |proc: &mut Process, fd: u64, sig: u64, infop: u64, flags: u64, mem: &mut Memory| {
        proc.dispatch(SYS_PIDFD_SEND_SIGNAL, [fd, sig, infop, flags, 0, 0], mem, &mut out)
    };
    // flags checked before fd; fd checked before sig; info checked even when sig == 0
    assert_eq!(send(&mut proc, 99, 999, 0, 1, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(send(&mut proc, 99, 999, 0, 0, &mut mem), Outcome::Return(-EBADF));
    assert_eq!(
        send(&mut proc, u64::from(u32::MAX), 0, 0, 0, &mut mem),
        Outcome::Return(-EBADF)
    );
    assert_eq!(send(&mut proc, 1, 0, 0, 0, &mut mem), Outcome::Return(-EBADF));
    assert_eq!(
        send(&mut proc, u64::from(self_fd), 65, 0, 0, &mut mem),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        send(&mut proc, u64::from(self_fd), u64::from(u32::MAX), 0, 0, &mut mem),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        send(&mut proc, u64::from(self_fd), 0, 0x9000, 0, &mut mem),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        send(&mut proc, u64::from(self_fd), 0, 0, 0, &mut mem),
        Outcome::Return(0)
    );
    // si_code >= 0 or SI_TKILL (-6) refused for another process
    mem.write_bytes(0x1000, &[0u8; 128]).unwrap();
    mem.write_u32(0x1008, (-6i32) as u32).unwrap();
    assert_eq!(
        send(&mut proc, u64::from(other_fd), 15, 0x1000, 0, &mut mem),
        Outcome::Return(-EPERM)
    );
    mem.write_u32(0x1008, 1).unwrap();
    assert_eq!(
        send(&mut proc, u64::from(other_fd), 15, 0x1000, 0, &mut mem),
        Outcome::Return(-EPERM)
    );

    // null info synthesizes SI_USER with caller pid and uid 1000
    let kill = send(&mut proc, u64::from(other_fd), 15, 0, 0, &mut mem);
    let Outcome::Kill { pid, sig, info } = kill else {
        panic!("expected Outcome::Kill, got {kill:?}")
    };
    let info = info.expect("synthesised SI_USER info");
    assert_eq!((pid, sig), (77, 15));
    assert_eq!(i32::from_le_bytes(info[0..4].try_into().unwrap()), 15);
    assert_eq!(i32::from_le_bytes(info[8..12].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(info[16..20].try_into().unwrap()), proc.pid);
    assert_eq!(u32::from_le_bytes(info[20..24].try_into().unwrap()), 1000);

    // SI_QUEUE (-1) forwards custom si_value with si_signo overwritten to sig
    mem.write_bytes(0x1000, &[0u8; 128]).unwrap();
    mem.write_u32(0x1000, 99).unwrap();
    mem.write_u32(0x1008, (-1i32) as u32).unwrap();
    mem.write_u64(0x1018, 0x1234_5678).unwrap();
    let queued = send(&mut proc, u64::from(other_fd), 10, 0x1000, 0, &mut mem);
    let Outcome::Kill { pid, sig, info } = queued else {
        panic!("expected Outcome::Kill, got {queued:?}")
    };
    let info = info.expect("forwarded SI_QUEUE info");
    assert_eq!((pid, sig), (77, 10));
    assert_eq!(i32::from_le_bytes(info[0..4].try_into().unwrap()), 10);
    assert_eq!(u64::from_le_bytes(info[24..32].try_into().unwrap()), 0x1234_5678);

    // sig 0 probe on another process reaches the runner as Outcome::Kill { sig: 0 }
    assert!(matches!(
        send(&mut proc, u64::from(other_fd), 0, 0, 0, &mut mem),
        Outcome::Kill { pid: 77, sig: 0, .. }
    ));
}

#[test]
fn pidfd_waitid_and_send_signal_work_across_fork_on_every_tier() {
    let mut g = GuestAsm::new();
    let fds = g.scratch(8);
    let byte = g.scratch(4);
    let info = g.scratch(128);
    // pipe2(fds, 0)
    g.addr(0, fds);
    g.zero(1);
    g.syscall(59);
    g.expect_zero(0, 1);
    // fork: clone(SIGCHLD)
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220);
    let to_child = g.branch_if_zero(0);

    // parent: save child pid in x19
    g.mov(19, 0);
    // pidfd_open(child, PIDFD_NONBLOCK=0x800) -> x20
    g.mov(0, 19);
    g.movz(1, 0x800);
    g.syscall(434);
    g.mov(20, 0);
    // write sentinel 0x5555 into info[0], then waitid(P_PIDFD=3, pidfd, info, WEXITED=4, 0) -> -EAGAIN (-11)
    g.addr(11, info);
    g.movz(9, 0x5555);
    g.str_w(9, 11);
    g.movz(0, 3);
    g.mov(1, 20);
    g.mov(2, 11);
    g.movz(3, 4);
    g.zero(4);
    g.syscall(95);
    // x10 = -11 (movn x10, #10); check x0 == -11
    g.word(0x9280_014A);
    g.word(0xCA0A_0009); // eor x9, x0, x10
    g.expect_zero(9, 2);
    // info[0] was zeroed by waitid(P_PIDFD) with PIDFD_NONBLOCK
    g.ldr_w(9, 11);
    g.expect_zero(9, 3);
    // pidfd_send_signal(pidfd, SIGTERM=15, 0, 0) -> 0
    g.mov(0, 20);
    g.movz(1, 15);
    g.zero(2);
    g.zero(3);
    g.syscall(424);
    g.expect_zero(0, 4);
    // reap child via waitid(P_PIDFD=3, pidfd, info, WEXITED=4, 0) -> 0
    g.movz(0, 3);
    g.mov(1, 20);
    g.mov(2, 11);
    g.movz(3, 4);
    g.zero(4);
    g.syscall(95);
    g.expect_zero(0, 5);
    // check si_signo=17, si_code=2 (CLD_KILLED), si_pid=child, si_status=15 (SIGTERM)
    g.ldr_w(9, 11);
    g.movz(10, 17);
    g.eor_w(9, 10);
    g.expect_zero(9, 6);
    g.word(0xB940_0969); // ldr w9, [x11, #8]
    g.movz(10, 2);
    g.eor_w(9, 10);
    g.expect_zero(9, 7);
    g.word(0xB940_1169); // ldr w9, [x11, #16]
    g.eor_w(9, 19);
    g.expect_zero(9, 8);
    g.word(0xB940_1969); // ldr w9, [x11, #24]
    g.movz(10, 15);
    g.eor_w(9, 10);
    g.expect_zero(9, 9);
    // after reap: pidfd_send_signal(pidfd, 0, 0, 0) -> -ESRCH (-3)
    g.mov(0, 20);
    g.zero(1);
    g.zero(2);
    g.zero(3);
    g.syscall(424);
    g.word(0x9280_004A); // movn x10, #2 (-3)
    g.word(0xCA0A_0009); // eor x9, x0, x10
    g.expect_zero(9, 10);
    g.movz(0, 0);
    g.syscall(93);

    // child: block in read(fds[0], byte, 1) until SIGTERM terminates it
    let child = g.code.len();
    g.patch_branch(to_child, child);
    g.addr(11, fds);
    g.ldr_w(0, 11);
    g.addr(1, byte);
    g.movz(2, 1);
    g.syscall(63);
    g.movz(0, 99);
    g.syscall(93);

    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["pidfd"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}\n{out}");
    }
}

/// `epoll` follows the same pidfd state: nothing while the target runs, `EPOLLIN` once it exits
/// and `EPOLLIN|EPOLLHUP` once it is reaped.
#[test]
fn pidfd_epoll_reports_exit_and_hangup() {
    use super::syscalls::{Outcome, Process, SYS_EPOLL_CREATE1, SYS_EPOLL_CTL, SYS_EPOLL_PWAIT};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let epfd = match proc.dispatch(SYS_EPOLL_CREATE1, [0; 6], &mut mem, &mut out) {
        Outcome::Return(fd) => fd,
        other => panic!("epoll_create1: {other:?}"),
    };
    let pidfd = proc.alloc_pidfd(77, 0).unwrap();
    mem.write_u64(0x1000, 1).unwrap(); // EPOLLIN
    assert_eq!(
        proc.dispatch(
            SYS_EPOLL_CTL,
            [epfd as u64, 1, pidfd.into(), 0x1000, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    let mut wait = |proc: &mut Process, mem: &mut Memory| {
        let r = proc.dispatch(SYS_EPOLL_PWAIT, [epfd as u64, 0x1100, 1, 0, 0, 0], mem, &mut out);
        let Outcome::Return(n) = r else {
            panic!("epoll_pwait: {r:?}")
        };
        (n, if n > 0 { mem.read_u32(0x1100).unwrap() } else { 0 })
    };
    assert_eq!(wait(&mut proc, &mut mem), (0, 0), "a live target is not ready");
    proc.note_pid_exit(77, false);
    assert_eq!(wait(&mut proc, &mut mem), (1, 1), "EPOLLIN after exit");
    proc.note_pid_exit(77, true);
    assert_eq!(wait(&mut proc, &mut mem), (1, 0x11), "EPOLLIN|EPOLLHUP after reap");
}

/// Real Linux `pidfd_poll` sets both `POLLIN` (0x001) and `POLLRDNORM` (0x040) on exit, and adds
/// `POLLHUP` (0x010) once reaped; `ppoll` masks `POLLIN | POLLRDNORM` by `events` while always
/// reporting `POLLHUP`.
#[test]
fn pidfd_poll_reports_pollrdnorm_and_masks_by_requested_events() {
    use super::syscalls::{Outcome, Process, SYS_PPOLL};
    use crate::mmu::{Memory, Permission};
    fn poll_with(proc: &mut Process, mem: &mut Memory, out: &mut Capture, fd: u32, events: i16) -> (i64, i16) {
        mem.write_bytes(0x1000, &(fd as i32).to_le_bytes()).unwrap();
        mem.write_bytes(0x1004, &events.to_le_bytes()).unwrap();
        let r = proc.dispatch(SYS_PPOLL, [0x1000, 1, 0, 0, 0, 0], mem, out);
        let Outcome::Return(n) = r else { panic!("ppoll: {r:?}") };
        let mut rev = [0u8; 2];
        mem.read_bytes(0x1006, &mut rev).unwrap();
        (n, i16::from_le_bytes(rev))
    }
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let fd = proc.alloc_pidfd(77, 0).unwrap();

    proc.note_pid_exit(77, false);
    for &(ev, want) in &[
        (0x001, (1, 0x001)),
        (0x040, (1, 0x040)),
        (0x041, (1, 0x041)),
        (0x000, (0, 0x000)),
    ] {
        assert_eq!(
            poll_with(&mut proc, &mut mem, &mut out, fd, ev),
            want,
            "zombie ev={ev:#x}"
        );
    }

    proc.note_pid_exit(77, true);
    for &(ev, want) in &[
        (0x001, (1, 0x011)),
        (0x040, (1, 0x050)),
        (0x041, (1, 0x051)),
        (0x000, (1, 0x010)),
    ] {
        assert_eq!(
            poll_with(&mut proc, &mut mem, &mut out, fd, ev),
            want,
            "reaped ev={ev:#x}"
        );
    }
}

/// Real Linux `epoll` reports `EPOLLRDNORM` (0x40) on an exited/reaped pidfd when requested.
#[test]
fn pidfd_epoll_reports_epollrdnorm_when_requested() {
    use super::syscalls::{Outcome, Process, SYS_EPOLL_CREATE1, SYS_EPOLL_CTL, SYS_EPOLL_PWAIT};
    use crate::mmu::{Memory, Permission};
    fn check_mask(proc: &mut Process, mem: &mut Memory, out: &mut Capture, pidfd: u32, mask: u64) -> (i64, u32) {
        let Outcome::Return(epfd) = proc.dispatch(SYS_EPOLL_CREATE1, [0; 6], mem, out) else {
            panic!("epoll_create1 failed");
        };
        mem.write_u64(0x1000, mask).unwrap();
        assert_eq!(
            proc.dispatch(SYS_EPOLL_CTL, [epfd as u64, 1, pidfd.into(), 0x1000, 0, 0], mem, out),
            Outcome::Return(0)
        );
        let Outcome::Return(n) = proc.dispatch(SYS_EPOLL_PWAIT, [epfd as u64, 0x1100, 1, 0, 0, 0], mem, out) else {
            panic!("epoll_pwait failed");
        };
        (n, if n > 0 { mem.read_u32(0x1100).unwrap() } else { 0 })
    }
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let pidfd = proc.alloc_pidfd(77, 0).unwrap();

    proc.note_pid_exit(77, false);
    for &(mask, want) in &[(0x01, (1, 0x01)), (0x40, (1, 0x40)), (0x41, (1, 0x41))] {
        assert_eq!(
            check_mask(&mut proc, &mut mem, &mut out, pidfd, mask),
            want,
            "zombie mask={mask:#x}"
        );
    }

    proc.note_pid_exit(77, true);
    for &(mask, want) in &[(0x01, (1, 0x11)), (0x40, (1, 0x50)), (0x41, (1, 0x51))] {
        assert_eq!(
            check_mask(&mut proc, &mut mem, &mut out, pidfd, mask),
            want,
            "reaped mask={mask:#x}"
        );
    }
}

/// A forked child runs as a second task: the parent's `wait4` blocks until the child exits, the child's
/// store stays in its own address space, and its exit status comes back as 42 << 8.
#[test]
fn fork_child_runs_as_a_second_task_and_wait4_reaps_it() {
    // clone(SIGCHLD); child: store 0x22 at 0x400f00, exit 42; parent: wait4(child, &status),
    // status must be 42 << 8 and the store must not be visible, else exit 1.
    let code = [
        0xd2800220, 0xd2800001, 0xd2800002, 0xd2800003, 0xd2800004, 0xd2801b88, 0xd4000001, 0xb5000100, 0xd281e001,
        0xf2a00801, 0x52800442, 0xb9000022, 0xd2800540, 0xd2800ba8, 0xd4000001, 0xb4000240, 0xd281e081, 0xf2a00801,
        0xd2800002, 0xd2800003, 0xd2802088, 0xd4000001, 0xd281e005, 0xf2a00805, 0xb94000a6, 0x35000106, 0xb9400026,
        0x52854007, 0x6b0700df, 0x54000081, 0xd2800000, 0xd2800ba8, 0xd4000001, 0xd2800020, 0xd2800ba8, 0xd4000001,
    ];
    let elf = tiny_elf(&code);
    for tier in TIERS {
        let (r, out) = go(&elf, &["fork"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert!(out.is_empty());
    }
}

/// The `forkpipe` guest: a pipe written by the child after fork is read by the parent to EOF (status
/// `7 << 8` from `wait4`), a scratch file gets `AB` from the parent and `CD` from the child at the
/// shared offset, and a write with every read end closed answers `EPIPE`.
#[test]
fn forkpipe_guest_shares_descriptions_across_fork() {
    for tier in TIERS {
        let (r, out) = go(FORKPIPE, &["forkpipe"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "pipe hi\nstatus 1792\nfile ABCD\nepipe 32\n", "{tier:?}");
    }
}

/// End-to-end `fork + execve + pipe` (`a | b`): two forked children replace their images via
/// `execve`, communicate through an `O_CLOEXEC` pipe wired with `dup3`, and have both exit codes
/// reaped with `wait4`. Exercises both self-pipeline (`producer | upper`) and two distinct static
/// binaries (`hello | pipeline upper`) across every emulated engine.
#[test]
fn fork_exec_pipe_pipeline_matches_linux_on_every_tier() {
    let dir = std::env::temp_dir().join(format!("ounce_pipeline_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "pipeline", PIPELINE);
    write_exec(&dir, "hello", HELLO);
    let self_expected = normalize_newlines(include_str!("../../tests/linux-elf/pipeline.expected"));
    let ext_expected = normalize_newlines(include_str!("../../tests/linux-elf/pipeline_ext.expected"));
    for tier in TIERS {
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let mut cap = Capture::default();
        let r = run(PIPELINE, &["/pipeline".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?} self: {r:?}");
        assert_eq!(String::from_utf8_lossy(&cap.out), self_expected, "{tier:?} self");

        let mut cap_ext = Capture::default();
        let r_ext = run(
            PIPELINE,
            &[
                "/pipeline".to_string(),
                "ext".to_string(),
                "/hello".to_string(),
                "/pipeline".to_string(),
            ],
            &opts,
            &mut cap_ext,
            &mut |_| {},
        );
        assert_eq!(r_ext.stop, Stop::Exited(0), "{tier:?} ext: {r_ext:?}");
        assert_eq!(String::from_utf8_lossy(&cap_ext.out), ext_expected, "{tier:?} ext");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A forked child that execs another program replaces only its own `/proc/self/exe`: after `wait4`,
/// the parent still reads its own image through the link. The parent dumps 256 bytes at offset
/// `0x18` (the entry point and the code after it), which must be its own.
#[test]
fn a_child_exec_does_not_replace_the_parents_proc_self_exe() {
    let dir = std::env::temp_dir().join(format!("ounce_exe_fork_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // the child's program says nothing on stdout, so the parent's dump is all the output
    write_exec(&dir, "writer", &writer_guest(""));
    let mut g = GuestAsm::new();
    let path = g.text("/writer");
    let exe = g.text("/proc/self/exe");
    let buf = g.scratch(256);
    let status = g.scratch(4);
    // clone(SIGCHLD): a second process
    g.movz(0, 17);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    // parent: wait4(child, &status, 0, 0), then dump /proc/self/exe[0x18..0x118]
    g.addr(1, status);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4
    g.word(0x9280_0C60); // movn x0, #99 (AT_FDCWD = -100)
    g.addr(1, exe);
    g.zero(2);
    g.zero(3);
    g.syscall(56); // openat
    g.addr(1, buf);
    g.movz(2, 256);
    g.movz(3, 0x18);
    g.syscall(67); // pread64
    g.movz(0, 1);
    g.addr(1, buf);
    g.movz(2, 256);
    g.syscall(64); // write
    g.movz(0, 0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: exec the other program
    g.addr(0, path);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve
    g.movz(0, 1);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exefork".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            cap.out,
            elf[0x18..0x118],
            "{tier:?}: the parent's /proc/self/exe changed"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A tiny AArch64 guest builder for the vfork tests: `word` instructions plus `addr` placeholders for
/// string/scratch labels in the same RWX segment, resolved when `elf` is called (the data follows the code).
#[derive(Default)]
struct GuestAsm {
    code: Vec<u32>,
    data: Vec<u8>,
    /// `(first of three mov_imm words, register, offset in data)` to patch with the final address.
    labels: Vec<(usize, u32, u64)>,
    /// `(cbz word, register)` to patch with a branch target.
    branches: Vec<(usize, u32)>,
}

impl GuestAsm {
    fn new() -> Self {
        Self::default()
    }

    fn word(&mut self, w: u32) {
        self.code.push(w);
    }

    /// `movz x{reg}, #{imm}` (a 16-bit immediate).
    fn movz(&mut self, reg: u32, imm: u16) {
        self.word(0xD280_0000 | u32::from(imm) << 5 | reg);
    }

    /// `mov x{reg}, xzr`.
    fn zero(&mut self, reg: u32) {
        self.word(0xAA1F03E0 | reg);
    }

    /// `mov x{dst}, x{src}`.
    fn mov(&mut self, dst: u32, src: u32) {
        self.word(0xAA0003E0 | src << 16 | dst);
    }

    /// `ldr w{dst}, [x{base}]`.
    fn ldr_w(&mut self, dst: u32, base: u32) {
        self.word(0xB940_0000 | base << 5 | dst);
    }

    /// `str w{src}, [x{base}]`.
    fn str_w(&mut self, src: u32, base: u32) {
        self.word(0xB900_0000 | base << 5 | src);
    }

    /// `eor w{dst}, w{dst}, w{other}`: zero exactly when the two words are equal.
    fn eor_w(&mut self, dst: u32, other: u32) {
        self.word(0x4A00_0000 | other << 16 | dst << 5 | dst);
    }

    /// `exit(code)` unless `x{reg}` is zero.
    fn expect_zero(&mut self, reg: u32, code: u16) {
        let skip = self.branch_if_zero(reg);
        self.movz(0, code);
        self.syscall(93); // exit
        let here = self.code.len();
        self.patch_branch(skip, here);
    }

    /// `x{reg}` = the address of a data label (filled in by `elf`).
    fn addr(&mut self, reg: u32, label: u64) {
        self.labels.push((self.code.len(), reg, label));
        self.code.extend([0, 0, 0]);
    }

    /// A NUL-terminated string in the data area; returns its label.
    fn text(&mut self, s: &str) -> u64 {
        let at = self.data.len() as u64;
        self.data.extend(s.bytes());
        self.data.push(0);
        at
    }

    /// Zeroed scratch bytes in the data area, 4-byte aligned as a futex word must be; returns their label.
    fn scratch(&mut self, len: usize) -> u64 {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        let at = self.data.len() as u64;
        self.data.resize(self.data.len() + len, 0);
        at
    }

    /// `svc #0` with `x8 = {nr}`.
    fn syscall(&mut self, nr: u16) {
        self.movz(8, nr);
        self.word(0xD400_0001);
    }

    /// `cbz x{reg}, <target>`; returns a branch id for `patch_branch`.
    fn branch_if_zero(&mut self, reg: u32) -> usize {
        self.branches.push((self.code.len(), reg));
        self.code.push(0);
        self.branches.len() - 1
    }

    fn patch_branch(&mut self, branch: usize, target: usize) {
        let (at, reg) = self.branches[branch];
        let words = target.wrapping_sub(at) as u32;
        self.code[at] = 0xB400_0000 | (words & 0x7FFFF) << 5 | reg;
    }

    fn elf(&mut self) -> Vec<u8> {
        let data_start = 0x40_0000 + 120 + 4 * self.code.len() as u64;
        for (at, reg, offset) in std::mem::take(&mut self.labels) {
            self.code[at..at + 3].copy_from_slice(&load_imm(reg, data_start + offset));
        }
        let data = std::mem::take(&mut self.data);
        for chunk in data.chunks(4) {
            let mut w = [0u8; 4];
            w[..chunk.len()].copy_from_slice(chunk);
            self.code.push(u32::from_le_bytes(w));
        }
        tiny_elf(&self.code)
    }
}

/// The image a vfork child execs in the tests: writes `text` to stdout and exits 0.
fn writer_guest(text: &str) -> Vec<u8> {
    let mut g = GuestAsm::new();
    let msg = g.text(text);
    g.movz(0, 1);
    g.addr(1, msg);
    g.movz(2, text.len() as u16);
    g.syscall(64); // write
    g.movz(0, 0);
    g.syscall(93); // exit
    g.elf()
}

/// Emits `clone(CLONE_VM | CLONE_VFORK | SIGCHLD)` and a `cbz` the caller patches to a child block:
/// returns the branch id for `patch_branch`.
fn vfork_head(g: &mut GuestAsm) -> usize {
    g.movz(0, 0x4111);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    g.branch_if_zero(0)
}

/// Parent tail: `wait4(x9, &status, 0, 0)`, then exit with the child's exit code (`status >> 8`).
fn wait4_and_exit_status(g: &mut GuestAsm, status: u64) {
    g.mov(9, 0);
    g.mov(0, 9);
    g.addr(10, status);
    g.mov(1, 10);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4
    g.word(0xB940_0000 | 10 << 5); // ldr w0, [x10]
    g.word(0x5308_7C00); // lsr w0, w0, #8
    g.syscall(93); // exit
}

/// `fork` is copy-on-write end to end: the child's store is not seen by the parent and the parent's
/// store after the fork is not seen by the child, while each process sees its own write. The main
/// process exits 0 only when all of that holds (1: the child's store leaked, 2: the parent's own
/// store was lost, 3: the child's own checks failed).
#[test]
fn fork_isolates_writes_in_both_directions() {
    let mut g = GuestAsm::new();
    let parent_word = g.scratch(4);
    let child_word = g.scratch(4);
    let status = g.scratch(4);
    // fork: clone(SIGCHLD)
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    // parent: store, wait for the child, then check both words
    g.addr(11, parent_word);
    g.movz(9, 0x2222);
    g.str_w(9, 11);
    g.addr(10, status);
    g.mov(1, 10);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4(pid, &status, 0, 0)
    // its own store is there...
    g.addr(11, parent_word);
    g.ldr_w(9, 11);
    g.movz(10, 0x2222);
    g.eor_w(9, 10);
    g.expect_zero(9, 2);
    // ...the child's is not...
    g.addr(11, child_word);
    g.ldr_w(9, 11);
    g.expect_zero(9, 1);
    // ...and the child saw none of the parent's (its exit status is 0).
    g.addr(11, status);
    g.ldr_w(10, 11);
    g.expect_zero(10, 3);
    g.movz(0, 0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: store, see it, and see none of the parent's
    g.addr(11, child_word);
    g.movz(9, 0x1111);
    g.str_w(9, 11);
    g.ldr_w(9, 11);
    g.movz(10, 0x1111);
    g.eor_w(9, 10);
    g.expect_zero(9, 0x11);
    g.addr(11, parent_word);
    g.ldr_w(9, 11);
    g.expect_zero(9, 0x22);
    g.movz(0, 0);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["forkcow"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert!(out.is_empty(), "{tier:?}");
    }
}

/// A fork bomb stops at `MAX_LIVE_TASKS` live processes with `EAGAIN`, instead of exhausting host memory.
#[test]
fn fork_bomb_stops_at_max_live_tasks_with_eagain_on_every_tier() {
    use super::runner::MAX_LIVE_TASKS;
    let mut g = GuestAsm::new();
    g.movz(19, 0); // x19 = forked child count
    let loop_pc = g.code.len();
    // clone(SIGCHLD, 0, 0, 0, 0)
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // SYS_clone
    let to_child = g.branch_if_zero(0);
    // parent: stop when clone returns -EAGAIN (-11)
    g.word(0x9100_2C01); // add x1, x0, #11
    let to_done = g.branch_if_zero(1);
    g.word(0x9100_0673); // add x19, x19, #1
    // guard against spinning forever if clone stops failing cleanly
    let bound = u32::try_from(MAX_LIVE_TASKS + 5).unwrap();
    g.word(0xD100_0000 | (bound << 10) | (19 << 5) | 2); // sub x2, x19, #(MAX_LIVE_TASKS + 5)
    let hit_bound = g.branch_if_zero(2);
    let b_loop = g.code.len();
    let off = (loop_pc as isize) - (b_loop as isize);
    g.word(0x1400_0000 | ((off as u32) & 0x03FF_FFFF)); // b loop_pc
    let bound_at = g.code.len();
    g.patch_branch(hit_bound, bound_at);
    g.movz(0, 99);
    g.syscall(93); // exit(99)
    let done = g.code.len();
    g.patch_branch(to_done, done);
    g.movz(2, u16::try_from(MAX_LIVE_TASKS - 1).unwrap());
    g.eor_w(19, 2);
    g.expect_zero(19, 42);
    g.movz(0, 0);
    g.syscall(94); // exit_group(0)
    let child = g.code.len();
    g.patch_branch(to_child, child);
    g.movz(0, 0);
    g.syscall(93); // exit(0)
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["forkbomb"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert!(out.is_empty(), "{tier:?}");
    }
}

/// `CLONE_VM` (the flag `vfork` passes) keeps one address space: the parent's store is seen by the
/// child and the child's store is seen by the parent, unlike `fork`'s copy-on-write. The main
/// process exits 0 only when both directions hold (1: the child's store did not come back,
/// 0x22: the parent's store did not reach the child).
#[test]
fn clone_vm_shares_writes_between_parent_and_child() {
    let mut g = GuestAsm::new();
    let parent_word = g.scratch(4);
    let child_word = g.scratch(4);
    let status = g.scratch(4);
    // clone(CLONE_VM | SIGCHLD)
    g.movz(0, 0x111);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    // parent: store, wait for the child, then read the child's store
    g.addr(11, parent_word);
    g.movz(9, 0x2222);
    g.str_w(9, 11);
    g.addr(10, status);
    g.mov(1, 10);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4(pid, &status, 0, 0)
    g.addr(11, child_word);
    g.ldr_w(9, 11);
    g.movz(10, 0x1111);
    g.eor_w(9, 10);
    g.expect_zero(9, 1);
    g.movz(0, 0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: the parent's store is visible, and its own store is shared back
    g.addr(11, parent_word);
    g.ldr_w(9, 11);
    g.movz(10, 0x2222);
    g.eor_w(9, 10);
    g.expect_zero(9, 0x22);
    g.addr(11, child_word);
    g.movz(9, 0x1111);
    g.str_w(9, 11);
    g.movz(0, 0);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["clonevm"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert!(out.is_empty(), "{tier:?}");
    }
}

/// A vfork child runs the exec'd image while the parent waits: the parent's write only comes after the
/// child's `exec ok`, which is what CLONE_VFORK means (without it the parent writes first).
#[test]
fn a_vfork_parent_resumes_after_the_child_execs() {
    let dir = std::env::temp_dir().join(format!("ounce_vfork_exec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "writer", &writer_guest("exec ok\n"));
    let mut g = GuestAsm::new();
    let path = g.text("/writer");
    let parent_text = g.text("parent\n");
    let to_child = vfork_head(&mut g);
    // parent: runs only once the child has exec'd (or exited)
    g.movz(0, 1);
    g.addr(1, parent_text);
    g.movz(2, 7);
    g.syscall(64); // write
    g.movz(0, 0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: exec the writer; an exec that returns is a failure
    g.addr(0, path);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve
    g.movz(0, 1);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["vfork".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(String::from_utf8_lossy(&cap.out), "exec ok\nparent\n", "{tier:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A vfork child that exits without exec wakes the parent with a normal child exit: `wait4` returns its
/// pid and the status word is the child's exit code << 8, which the parent turns back into its own exit code.
#[test]
fn a_vfork_child_that_exits_without_exec_hands_its_status_to_wait4() {
    let mut g = GuestAsm::new();
    let child_text = g.text("child\n");
    let status = g.scratch(4);
    let to_child = vfork_head(&mut g);
    // parent: wait4(pid, &status, 0, 0), then exit(status >> 8)
    wait4_and_exit_status(&mut g, status);
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: write and exit 42 without exec
    g.movz(0, 1);
    g.addr(1, child_text);
    g.movz(2, 6);
    g.syscall(64); // write
    g.movz(0, 42);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["vfork"], tier);
        assert_eq!(r.stop, Stop::Exited(42), "{tier:?}: {r:?}");
        assert_eq!(out, "child\n", "{tier:?}");
    }
}

/// A failed exec in the child does not wake the parent: the child then waits on a futex nobody can wake,
/// so with the parent still blocked the run stops as the deadlock, and the parent's write never happens.
#[test]
fn a_vfork_parent_stays_blocked_when_the_child_fails_to_exec() {
    use super::runner::EXIT_BUDGET;
    let mut g = GuestAsm::new();
    let missing = g.text("/missing");
    let parent_text = g.text("parent\n");
    let word = g.scratch(4);
    let to_child = vfork_head(&mut g);
    // parent: must never run
    g.movz(0, 1);
    g.addr(1, parent_text);
    g.movz(2, 7);
    g.syscall(64); // write
    g.movz(0, 0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: exec fails, then FUTEX_WAIT on a word that stays 0 with no other thread to wake it
    g.addr(0, missing);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve
    g.addr(0, word);
    g.movz(1, 0); // FUTEX_WAIT
    g.movz(2, 0);
    g.syscall(98); // futex
    g.movz(0, 1);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["vfork"], tier);
        assert!(
            matches!(r.stop, Stop::Failed { status, .. } if status == EXIT_BUDGET),
            "{tier:?}: {r:?}"
        );
        assert_eq!(out, "", "{tier:?}: the parent ran before the child exited");
    }
}

/// A vfork child killed by a signal still wakes the parent, and `wait4` now reports Linux's
/// signalled wait status: the raw word is the signal's number (9), so the parent exits with
/// `WTERMSIG(status)` = 9, not with the old `128 + signal` exit encoding.
#[test]
fn a_vfork_child_killed_by_a_signal_wakes_the_parent() {
    let mut g = GuestAsm::new();
    let status = g.scratch(4);
    let to_child = vfork_head(&mut g);
    // parent: wait4(pid, &status, 0, 0), then exit(status & 0x7f), the WTERMSIG of the raw word
    g.mov(9, 0);
    g.mov(0, 9);
    g.addr(10, status);
    g.mov(1, 10);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4
    g.word(0xB940_0000 | 10 << 5); // ldr w0, [x10]
    g.word(0x1200_1800); // and w0, w0, #0x7f
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: kill(getpid(), SIGKILL)
    g.syscall(172); // getpid, the pid stays in x0
    g.movz(1, 9); // SIGKILL
    g.syscall(129); // kill
    g.movz(0, 1);
    g.syscall(93); // exit, if the kill did not end it
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["vfork"], tier);
        assert_eq!(r.stop, Stop::Exited(9), "{tier:?}: {r:?}");
        assert_eq!(out, "", "{tier:?}");
    }
}

/// A signalled child can leave its parent as the only task, still blocked in a timed futex. With no
/// runnable task left, the timed wait expires and the parent finishes instead of stopping as a deadlock.
#[test]
fn a_signalled_child_expires_a_timed_parent_wait_when_nothing_can_run() {
    let mut g = GuestAsm::new();
    let after = g.text("after\n");
    let word = g.scratch(4);
    let timeout = g.scratch(8);
    // fork: clone(SIGCHLD), branch on x0 (the child gets 0)
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    // parent: FUTEX_WAIT (timed), then prove that it resumed and finished
    g.addr(0, word);
    g.zero(1);
    g.zero(2);
    g.addr(3, timeout);
    g.syscall(98); // futex
    g.movz(0, 1);
    g.addr(1, after);
    g.movz(2, 6);
    g.syscall(64); // write
    g.zero(0);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: kill(getpid(), SIGKILL), leaving no runnable task until the parent's wait expires
    g.syscall(172); // getpid, the pid stays in x0
    g.movz(1, 9); // SIGKILL
    g.syscall(129); // kill
    g.movz(0, 1);
    g.syscall(93); // exit, if the kill did not end it
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["signalled-child-timed-parent"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "after\n", "{tier:?}");
    }
}

/// A child that kills the main process ends the run with the shell status `128 + signal`, as on
/// Linux: the main process is blocked in `wait4`, the child signals it, and the run ends with the
/// signal's shell status (137 for `SIGKILL`) instead of the child's own exit.
#[test]
fn a_child_that_kills_the_main_process_ends_the_run_with_the_shell_status() {
    let mut g = GuestAsm::new();
    let status = g.scratch(4);
    // fork: clone(SIGCHLD), branch on x0 (the child gets 0)
    g.movz(0, 0x11);
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    // parent: wait4(pid, &status, 0, 0); exit 1 only if the child never signalled it
    g.mov(9, 0);
    g.mov(0, 9);
    g.addr(10, status);
    g.mov(1, 10);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4
    g.movz(0, 1);
    g.syscall(93); // exit
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: kill(getppid(), SIGKILL); exit 1 only if the run did not end
    g.syscall(173); // getppid: the main process's pid stays in x0
    g.mov(9, 0);
    g.movz(1, 9); // SIGKILL
    g.syscall(129); // kill
    g.movz(0, 1);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, _) = go(&elf, &["killmain"], tier);
        assert_eq!(r.stop, Stop::Exited(128 + 9), "{tier:?}: {r:?}");
    }
}

/// A vfork child that fails to exec and then exits still wakes the parent, which reaps its status.
#[test]
fn a_vfork_child_that_fails_to_exec_then_exits_still_wakes_the_parent() {
    let mut g = GuestAsm::new();
    let missing = g.text("/missing");
    let status = g.scratch(4);
    let to_child = vfork_head(&mut g);
    // parent: wait4(pid, &status, 0, 0), then exit(status >> 8)
    wait4_and_exit_status(&mut g, status);
    let child = g.code.len();
    g.patch_branch(to_child, child);
    // child: the exec fails, then it exits 7
    g.addr(0, missing);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve
    g.movz(0, 7);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["vfork"], tier);
        assert_eq!(r.stop, Stop::Exited(7), "{tier:?}: {r:?}");
        assert_eq!(out, "", "{tier:?}");
    }
}

/// The shared head of the thread-plus-vfork guests below: clone a thread (its entry is the caller's to
/// append, reached by the returned branch), then vfork. The parent writes `parent\n` and exits 0; the
/// vfork child (the other returned branch) is the caller's to append. The raw thread code touches no
/// stack, so the clone passes `stack = 0`. Returns the builder, the two branch ids, the thread text's
/// label, and labels for a zero futex word and a timeout word.
fn thread_vfork_head(thread_text: &str) -> (GuestAsm, usize, usize, u64, u64, u64) {
    let mut g = GuestAsm::new();
    let parent_text = g.text("parent\n");
    let thread_msg = g.text(thread_text);
    let word = g.scratch(4);
    // a `struct timespec` of 50 ms
    let timeout = g.scratch(16);
    g.data[timeout as usize + 8..][..8].copy_from_slice(&50_000_000u64.to_le_bytes());
    // clone(CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM, 0, 0, 0, 0)
    for w in load_imm(0, 0x5_0f00) {
        g.word(w);
    }
    g.zero(1);
    g.zero(2);
    g.zero(3);
    g.zero(4);
    g.syscall(220); // clone
    let to_thread = g.branch_if_zero(0);
    let to_child = vfork_head(&mut g);
    // parent: runs only once the child has exited (the vfork block)
    g.movz(0, 1);
    g.addr(1, parent_text);
    g.movz(2, 7);
    g.syscall(64); // write
    g.movz(0, 0);
    g.syscall(93); // exit
    (g, to_thread, to_child, thread_msg, word, timeout)
}

/// Appends a thread entry that writes `thread_text` and exits the way glibc's thread exit does: the
/// `exit` svc inside a branch back to itself, so registers resumed there re-run the exit (the shape
/// that turned a clobbered parent into a silent process exit 0 in #1445).
fn thread_exit_tail(g: &mut GuestAsm, msg: u64, len: u16) {
    g.movz(0, 1);
    g.addr(1, msg);
    g.movz(2, len);
    g.syscall(64); // write
    g.movz(8, 93);
    let svc_at = g.code.len();
    g.word(0xD400_0001); // svc #0 (SYS_exit)
    let at = g.code.len();
    g.word(0x1400_0000 | ((svc_at as i64 - at as i64) as u32 & 0x03ff_ffff)); // b back to the svc
}

/// A thread that runs and exits while the main thread is blocked on a vfork child must not disturb
/// the parent: the child writes and exits 7, the parent then writes and exits 0. Before the fix the
/// exiting thread's registers overwrote the parent's saved state when the runner switched tasks, so
/// the parent resumed in the thread's exit loop and the process exited 0 with `parent` never written.
#[test]
fn a_thread_exiting_during_a_vfork_leaves_the_parent_intact() {
    let (mut g, to_thread, to_child, thread_msg, _, _) = thread_vfork_head("worker\n");
    let child_text = g.text("child\n");
    let thread_at = g.code.len();
    g.patch_branch(to_thread, thread_at);
    thread_exit_tail(&mut g, thread_msg, 7);
    let child_at = g.code.len();
    g.patch_branch(to_child, child_at);
    g.movz(0, 1);
    g.addr(1, child_text);
    g.movz(2, 6);
    g.syscall(64); // write
    g.movz(0, 7);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["thread-vfork"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "worker\nchild\nparent\n", "{tier:?}");
    }
}

/// A thread blocked in a timed futex wait must not expire while the main thread waits on a vfork
/// child that can still run and wake it: the child and parent go first, and the timed wait expires
/// only once no task can run (here, after the parent exits and the thread is all that is left).
#[test]
fn a_timed_futex_wait_does_not_expire_while_a_vfork_child_can_run() {
    let (mut g, to_thread, to_child, thread_msg, word, timeout) = thread_vfork_head("timer\n");
    let child_text = g.text("child\n");
    let thread_at = g.code.len();
    g.patch_branch(to_thread, thread_at);
    // thread: FUTEX_WAIT (timed) on the zero word, then write and exit
    g.addr(0, word);
    g.zero(1);
    g.zero(2);
    g.addr(3, timeout);
    g.syscall(98); // futex
    thread_exit_tail(&mut g, thread_msg, 6);
    let child_at = g.code.len();
    g.patch_branch(to_child, child_at);
    g.movz(0, 1);
    g.addr(1, child_text);
    g.movz(2, 6);
    g.syscall(64); // write
    g.movz(0, 7);
    g.syscall(93); // exit
    let elf = g.elf();
    for tier in TIERS {
        let (r, out) = go(&elf, &["thread-vfork-timed"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "child\nparent\ntimer\n", "{tier:?}");
    }
}

/// `movz`/`movk`: loads a 64-bit value into `reg` from its three low 16-bit halves.
fn load_imm(reg: u32, value: u64) -> [u32; 3] {
    let half = |i: u32| ((value >> (16 * i)) & 0xffff) as u32;
    [
        0xD280_0000 | half(0) << 5 | reg,           // movz x{reg}, #half0
        0xF280_0000 | 1 << 21 | half(1) << 5 | reg, // movk x{reg}, #half1, lsl 16
        0xF280_0000 | 2 << 21 | half(2) << 5 | reg, // movk x{reg}, #half2, lsl 32
    ]
}

/// A guest that `execve`s `path` with `argv` and an empty environment, exiting with `x0` (the
/// errno) if the exec returns. The path and strings live in its own RWX segment.
fn exec_guest(path: &str, argv: &[&str]) -> Vec<u8> {
    const BASE: u64 = 0x40_0000;
    const CODE_OFF: u64 = 120;
    const CODE_WORDS: u64 = 11;
    let data_start = BASE + CODE_OFF + CODE_WORDS * 4;
    let mut data: Vec<u8> = Vec::new();
    let path_addr = data_start + data.len() as u64;
    data.extend(path.bytes());
    data.push(0);
    let mut arg_addrs = Vec::new();
    for a in argv {
        arg_addrs.push(data_start + data.len() as u64);
        data.extend(a.bytes());
        data.push(0);
    }
    while !data.len().is_multiple_of(8) {
        data.push(0);
    }
    let argv_addr = data_start + data.len() as u64;
    for a in arg_addrs {
        data.extend(a.to_le_bytes());
    }
    data.extend(0u64.to_le_bytes());

    let mut code: Vec<u32> = Vec::new();
    code.extend(load_imm(0, path_addr));
    code.extend(load_imm(1, argv_addr));
    code.push(0xD280_0002); // mov x2, #0 (envp = NULL)
    code.push(0xD280_1BA8); // mov x8, #221 (execve)
    code.push(0xD400_0001); // svc #0
    code.push(0xD280_0BA8); // mov x8, #93 (exit)
    code.push(0xD400_0001); // svc #0
    assert_eq!(code.len() as u64, CODE_WORDS);
    for chunk in data.chunks(4) {
        let mut w = [0u8; 4];
        w[..chunk.len()].copy_from_slice(chunk);
        code.push(u32::from_le_bytes(w));
    }
    tiny_elf(&code)
}

/// A guest that calls `execve` (221) or `execveat` (281) with the given dirfd, path, argv, envp and
/// flags, exiting with x0 (the errno) if the call returns. An empty `envp` slice means a NULL envp
/// pointer, as on Linux. The strings and pointer arrays live in its own RWX segment, after the code.
fn exec_call_guest(nr: u16, dirfd: i64, path: &str, argv: &[&str], envp: &[&str], flags: u64) -> Vec<u8> {
    const BASE: u64 = 0x40_0000;
    const CODE_OFF: u64 = 120;
    let mut data: Vec<u8> = Vec::new();
    let path_off = data.len() as u64;
    data.extend(path.bytes());
    data.push(0);
    let mut arg_offs = Vec::new();
    for a in argv {
        arg_offs.push(data.len() as u64);
        data.extend(a.bytes());
        data.push(0);
    }
    let mut env_offs = Vec::new();
    for e in envp {
        env_offs.push(data.len() as u64);
        data.extend(e.bytes());
        data.push(0);
    }
    while !data.len().is_multiple_of(8) {
        data.push(0);
    }
    // The argv and envp pointer arrays are filled in below, once the code length (and so the data
    // start) is known; both end with a NULL pointer.
    let argv_off = data.len() as u64;
    data.resize(data.len() + 8 * (arg_offs.len() + 1), 0);
    let envp_off = data.len() as u64;
    data.resize(data.len() + 8 * (env_offs.len() + 1), 0);

    let build = |path_addr: u64, argv_addr: u64, envp_addr: u64| -> Vec<u32> {
        let mut code: Vec<u32> = Vec::new();
        if nr == 281 {
            if dirfd == -100 {
                code.push(0x9280_0C60); // movn x0, #99 (AT_FDCWD = -100)
            } else {
                code.extend(load_imm(0, dirfd as u64));
            }
            code.extend(load_imm(1, path_addr));
            code.extend(load_imm(2, argv_addr));
            code.extend(load_imm(3, envp_addr));
            code.extend(load_imm(4, flags));
        } else {
            code.extend(load_imm(0, path_addr));
            code.extend(load_imm(1, argv_addr));
            code.extend(load_imm(2, envp_addr));
        }
        code.push(0xD280_0000 | u32::from(nr) << 5 | 8); // mov x8, #nr
        code.push(0xD400_0001); // svc #0
        code.push(0xD280_0BA8); // mov x8, #93 (exit)
        code.push(0xD400_0001); // svc #0
        code
    };
    let code_words = build(0, 0, 0).len() as u64;
    let data_start = BASE + CODE_OFF + code_words * 4;
    for (i, off) in arg_offs.iter().enumerate() {
        data[(argv_off as usize + 8 * i)..(argv_off as usize + 8 * i + 8)]
            .copy_from_slice(&(data_start + off).to_le_bytes());
    }
    for (i, off) in env_offs.iter().enumerate() {
        data[(envp_off as usize + 8 * i)..(envp_off as usize + 8 * i + 8)]
            .copy_from_slice(&(data_start + off).to_le_bytes());
    }
    let envp_addr = if envp.is_empty() { 0 } else { data_start + envp_off };
    let mut code = build(data_start + path_off, data_start + argv_off, envp_addr);
    for chunk in data.chunks(4) {
        let mut w = [0u8; 4];
        w[..chunk.len()].copy_from_slice(chunk);
        code.push(u32::from_le_bytes(w));
    }
    tiny_elf(&code)
}

/// A guest that writes `image` to `/tmp/prog` in the scratch area (with `mode`) and execs it, exiting
/// with x0 (the errno) if the exec returns. This is the one way to exec a scratch program without
/// `--root`.
fn scratch_writer_guest(image: &[u8], mode: u64) -> Vec<u8> {
    scratch_writer_guest_with(image, mode, false)
}

/// [`scratch_writer_guest`], optionally running the written file by its descriptor instead:
/// `execveat(fd, "", NULL, NULL, AT_EMPTY_PATH)`, the call behind `fexecve`.
fn scratch_writer_guest_with(image: &[u8], mode: u64, fexec: bool) -> Vec<u8> {
    const BASE: u64 = 0x40_0000;
    const CODE_OFF: u64 = 120;
    let mut data: Vec<u8> = Vec::new();
    data.extend(b"/tmp/prog\0");
    let img_off = data.len() as u64;
    data.extend(image);
    let build = |path_addr: u64, img_addr: u64| -> Vec<u32> {
        let mut code: Vec<u32> = Vec::new();
        code.push(0x9280_0C60); // movn x0, #99 (AT_FDCWD = -100)
        code.extend(load_imm(10, path_addr));
        code.push(0xAA0A_03E1); // mov x1, x10
        code.extend(load_imm(2, 0o101)); // O_CREAT | O_WRONLY
        code.extend(load_imm(3, mode));
        code.push(0xD280_0000 | 56 << 5 | 8); // mov x8, #56 (openat)
        code.push(0xD400_0001); // svc #0
        code.push(0xAA00_03E9); // mov x9, x0 (the fd)
        code.push(0xAA09_03E0); // mov x0, x9
        code.extend(load_imm(1, img_addr));
        code.extend(load_imm(2, image.len() as u64));
        code.push(0xD280_0000 | 64 << 5 | 8); // mov x8, #64 (write)
        code.push(0xD400_0001); // svc #0
        if fexec {
            code.push(0xAA09_03E0); // mov x0, x9 (the fd)
            code.extend(load_imm(1, path_addr + 9)); // the NUL ending "/tmp/prog": an empty path
            code.push(0xAA1F_03E2); // mov x2, xzr (argv = NULL)
            code.push(0xAA1F_03E3); // mov x3, xzr (envp = NULL)
            code.extend(load_imm(4, 0x1000)); // AT_EMPTY_PATH
            code.push(0xD280_0000 | 281 << 5 | 8); // mov x8, #281 (execveat)
        } else {
            code.push(0xAA0A_03E0); // mov x0, x10
            code.push(0xAA1F_03E1); // mov x1, xzr (argv = NULL)
            code.push(0xAA1F_03E2); // mov x2, xzr (envp = NULL)
            code.push(0xD280_0000 | 221 << 5 | 8); // mov x8, #221 (execve)
        }
        code.push(0xD400_0001); // svc #0
        code.push(0xD280_0BA8); // mov x8, #93 (exit)
        code.push(0xD400_0001); // svc #0
        code
    };
    let code_words = build(0, 0).len() as u64;
    let data_start = BASE + CODE_OFF + code_words * 4;
    let mut code = build(data_start, data_start + img_off);
    for chunk in data.chunks(4) {
        let mut w = [0u8; 4];
        w[..chunk.len()].copy_from_slice(chunk);
        code.push(u32::from_le_bytes(w));
    }
    tiny_elf(&code)
}

/// `execve` replaces the running program: the new image runs with the new argv and envp, on every
/// engine, and the process keeps its pid and files.
#[test]
fn execve_replaces_the_image_and_runs_it_with_new_args() {
    let dir = std::env::temp_dir().join(format!("ounce_exec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "args", ARGS);
    let elf = exec_guest("/args", &["args", "one", "two words"]);
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(3), "{tier:?}: {r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "argc=3\nargv: args\nargv: one\nargv: two words\npagesz=4096\n",
            "{tier:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Each process runs its own code, also after another one has exited. The first child execs a program
/// with other instructions at the address where the second child resumes, runs them and exits. The
/// second child then takes its place in the task table and must not run them.
#[test]
fn a_process_never_runs_the_cached_code_of_one_that_exited() {
    const CODE: u64 = 0x40_0000 + 120;
    const WORDS: u64 = 36;
    const RESUME: usize = 11;
    let data = CODE + WORDS * 4;
    let argv = data + 8;
    let mut code: Vec<u32> = vec![
        0xD280_0220, // mov x0, #17 (SIGCHLD)
        0xD280_0001, // mov x1, #0
        0xD280_0002, // mov x2, #0
        0xD280_0003, // mov x3, #0
        0xD280_0004, // mov x4, #0
        0xD280_1B88, // mov x8, #220 (clone)
        0xD400_0001, // svc #0: fork the first child
        0xB400_0240, // cbz x0, +18 words (first child)
        0xD280_0220, // mov x0, #17
        0xD280_1B88, // mov x8, #220
        0xD400_0001, // svc #0: fork the second child
        0xB400_0160, // cbz x0, +11 words (second child), at RESUME
        0xD100_43FF, // sub sp, sp, #16
        0x9100_03E1, // mov x1, sp
        0xD280_0002, // mov x2, #0
        0xD280_0003, // mov x3, #0
        0xD280_2088, // mov x8, #260 (wait4)
        0xD400_0001, // svc #0: wait for the second child
        0xB940_03E0, // ldr w0, [sp]
        0x5308_7C00, // lsr w0, w0, #8
        0xD280_0BA8, // mov x8, #93 (exit)
        0xD400_0001, // svc #0: exit with the second child's status
        0xD280_0060, // mov x0, #3 (second child)
        0xD280_0BA8, // mov x8, #93
        0xD400_0001, // svc #0
    ];
    code.extend(load_imm(0, data)); // first child
    code.extend(load_imm(1, argv));
    code.extend([
        0xD280_0002, // mov x2, #0 (envp = NULL)
        0xD280_1BA8, // mov x8, #221 (execve)
        0xD400_0001, // svc #0
        0xD280_0BA8, // mov x8, #93
        0xD400_0001, // svc #0
    ]);
    assert_eq!(code.len() as u64, WORDS);
    code.push(u32::from_le_bytes(*b"/p\0\0"));
    code.push(0);
    for word in [data, 0] {
        code.extend([word as u32, (word >> 32) as u32]);
    }

    // The exec'd program: a branch to RESUME, where it exits 7.
    let mut other = vec![0xD503_201F; RESUME]; // nop
    other[0] = 0x1400_000B; // b +11 words
    other.extend([0xD280_00E0, 0xD280_0BA8, 0xD400_0001]); // mov x0, #7; exit
    let dir = std::env::temp_dir().join(format!("ounce_task_cache_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "p", &tiny_elf(&other));

    let elf = tiny_elf(&code);
    for tier in TIERS {
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["t".to_string()], &opts, &mut Capture::default(), &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(3), "{tier:?}: {r:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file that is not a runnable ELF: `execve` returns `ENOEXEC` and the old program keeps running.
#[test]
fn execve_of_a_non_elf_returns_enoexec_and_the_old_image_runs() {
    use super::syscalls::ENOEXEC;
    let dir = std::env::temp_dir().join(format!("ounce_exec_bad_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "bad", b"not an elf\n");
    let elf = exec_guest("/bad", &["bad"]);
    let mut cap = Capture::default();
    let opts = Options {
        root: Some(dir.clone()),
        ..Options::default()
    };
    let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
    // the guest exits with x0, the errno execve returned
    assert_eq!(r.stop, Stop::Exited(-(ENOEXEC as i32)), "{r:?}");
    assert_eq!(r.exit_status(), 248);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `execve` from a process with live threads, on every engine: the calling thread survives as the
/// leader and the others are gone, however they were blocked. `mtexec.c` mode `main` execs from the
/// main thread with one worker blocked in a futex wait and one blocked reading an empty pipe; mode
/// `worker` execs from a non-leader thread. The new image (`after`) checks `gettid == getpid` and
/// `kill(old_tid, 0) == ESRCH`. Mode `badexec` checks that a failed exec leaves the blocked worker
/// alive and joinable.
#[test]
fn execve_from_a_multi_thread_process_kills_the_other_threads() {
    let dir = std::env::temp_dir().join(format!("ounce_mtexec_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "mtexec", MTEXEC);
    for tier in TIERS {
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        for (mode, want) in [
            ("main", "tid==pid\nold tid gone\nafter ok\n"),
            ("worker", "tid==pid\nold tid gone\nafter ok\n"),
            ("badexec", "badexec ok\n"),
        ] {
            let mut cap = Capture::default();
            let r = run(
                MTEXEC,
                &["mtexec".to_string(), mode.to_string()],
                &opts,
                &mut cap,
                &mut |_| {},
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} mode {mode}: {r:?}");
            assert_eq!(String::from_utf8_lossy(&cap.out), want, "{tier:?} mode {mode}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn execve_of_a_missing_path_is_enoent() {
    use super::syscalls::{ENOENT, Outcome, Process, SYS_EXECVE};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/nope\0").unwrap();
    let mut out = Capture::default();
    let r = proc.dispatch(SYS_EXECVE, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(r, Outcome::Return(-ENOENT));
}

#[test]
fn exec_closes_o_cloexec_descriptors_and_keeps_the_rest() {
    use super::syscalls::{Outcome, Process, SYS_FCNTL, SYS_OPENAT};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/tmp/a\0").unwrap();
    mem.write_bytes(0x1010, b"/tmp/b\0").unwrap();
    let mut out = Capture::default();
    // AT_FDCWD, O_CREAT | O_RDWR
    let at_fdcwd = (-100i64) as u64;
    let mut open = |proc: &mut Process, mem: &mut Memory, path| match proc.dispatch(
        SYS_OPENAT,
        [at_fdcwd, path, 0o102, 0, 0, 0],
        mem,
        &mut out,
    ) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("open failed: {other:?}"),
    };
    let kept = open(&mut proc, &mut mem, 0x1000);
    let closed = open(&mut proc, &mut mem, 0x1010);
    // F_SETFD with FD_CLOEXEC on one of them
    assert_eq!(
        proc.dispatch(SYS_FCNTL, [closed, 2, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    proc.exec_reset(0x2000, "/args", &[], Vec::new());
    assert!(proc.is_fd_open(kept), "a descriptor without O_CLOEXEC survives exec");
    assert!(!proc.is_fd_open(closed), "O_CLOEXEC closes it");
}

/// An armed `alarm`/`setitimer` timer stays with the parent at `fork` and is not inherited by the child, while
/// `execve` keeps it, as `setitimer(2)` says ("A child created via fork does not inherit its parent's interval
/// timers. Interval timers are preserved across execve").
#[test]
fn fork_clears_the_interval_timer_and_exec_keeps_it() {
    use super::syscalls::{Outcome, Process, SYS_GETITIMER, SYS_SETITIMER};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    // struct itimerval { interval: {0 s, 0 us}, value: {100 s, 0 us} }
    for (i, word) in [0u64, 0, 100, 0].into_iter().enumerate() {
        mem.write_u64(0x1000 + i as u64 * 8, word).unwrap();
    }
    assert_eq!(
        proc.dispatch(SYS_SETITIMER, [0, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // seconds left on ITIMER_REAL, read back through getitimer
    let secs_left = |p: &mut Process, mem: &mut Memory, out: &mut Capture| {
        assert_eq!(
            p.dispatch(SYS_GETITIMER, [0, 0x1100, 0, 0, 0, 0], mem, out),
            Outcome::Return(0)
        );
        mem.read_u64(0x1100 + 16).unwrap()
    };
    assert!(
        secs_left(&mut proc, &mut mem, &mut out) >= 99,
        "the parent's timer is armed"
    );

    let mut child = proc.forked(2);
    assert_eq!(
        secs_left(&mut child, &mut mem, &mut out),
        0,
        "the forked child has no timer"
    );
    assert!(
        secs_left(&mut proc, &mut mem, &mut out) >= 99,
        "fork leaves the parent's timer armed"
    );

    proc.exec_reset(0x2000, "/args", &[], Vec::new());
    assert!(secs_left(&mut proc, &mut mem, &mut out) >= 99, "execve keeps the timer");
}

/// `execveat` with a plain path and `flags = 0` replaces the image exactly like `execve`.
#[test]
fn execveat_with_a_plain_path_replaces_the_image() {
    let dir = std::env::temp_dir().join(format!("ounce_execat_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "args", ARGS);
    let elf = exec_call_guest(281, -100, "/args", &["args", "one", "two words"], &[], 0);
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(3), "{tier:?}: {r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "argc=3\nargv: args\nargv: one\nargv: two words\npagesz=4096\n",
            "{tier:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `AT_SYMLINK_NOFOLLOW` (0x100) is still `EOPNOTSUPP` (#1437): it must not silently exec, and the old
/// image keeps running. `AT_EMPTY_PATH` is supported (see the fexecve tests); an unknown flag bit is `EINVAL`.
#[test]
fn execveat_with_unsupported_flags_fails_and_the_old_image_runs() {
    use super::syscalls::{EINVAL, EOPNOTSUPP};
    let dir = std::env::temp_dir().join(format!("ounce_execflags_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "args", ARGS);
    for (flags, errno) in [(0x100u64, EOPNOTSUPP), (0x2000, EINVAL)] {
        let elf = exec_call_guest(281, -100, "/args", &["args"], &[], flags);
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(dir.clone()),
                ..Options::default()
            };
            let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
            // the guest exits with x0, the errno execveat returned; ARGS would exit 1 and print
            assert_eq!(
                r.stop,
                Stop::Exited(-(errno as i32)),
                "flags={flags:#x} {tier:?}: {r:?}"
            );
            assert!(cap.out.is_empty(), "flags={flags:#x} {tier:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The new image gets the new `envp` (not the environment the run started with) and the caller keeps
/// its working directory, as on Linux: ENVCWD prints both from inside the exec'd program.
#[test]
fn execve_passes_the_new_environment_and_keeps_the_working_directory() {
    let dir = std::env::temp_dir().join(format!("ounce_execenv_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("work/sub")).unwrap();
    write_exec(&dir, "envcwd", ENVCWD);
    let elf = exec_call_guest(221, 0, "/envcwd", &["envcwd"], &["NEW=2", "B=3"], 0);
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            envp: vec!["OLD=1".to_string()],
            root: Some(dir.clone()),
            cwd: Some("/work/sub".to_string()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "env: NEW=2\nenv: B=3\ncwd: /work/sub\n",
            "{tier:?}: OLD=1 must not survive the exec, and the cwd must"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Exec keeps the process identity: the new image's `getpid` (and `getppid`, 0 for the first
/// process) is the caller's, not a fresh process's.
#[test]
fn exec_keeps_the_process_identity() {
    let dir = std::env::temp_dir().join(format!("ounce_execpid_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, nr, want) in [("mypid", 172u16, 1), ("myppid", 173, 0)] {
        let mut g = GuestAsm::new();
        g.syscall(nr); // getpid / getppid: the result stays in x0
        g.syscall(93); // exit(x0)
        write_exec(&dir, file, &g.elf());
        let elf = exec_guest(&format!("/{file}"), &[file]);
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(dir.clone()),
                ..Options::default()
            };
            let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(want), "{file} {tier:?}: {r:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Every load failure returns its own errno and the old program keeps running (it exits with x0,
/// which only the code after the `execve` reaches): a `#!` script whose interpreter is not under `--root`
/// is `ENOENT` (as on Linux; before scripts were followed it was `ENOEXEC`), a dynamic program whose
/// interpreter is not under `--root` is `ENOENT`, and a directory is `EACCES`.
#[test]
fn exec_failures_return_their_errno_and_keep_the_old_image_running() {
    use super::syscalls::{EACCES, ENOENT};
    let dir = std::env::temp_dir().join(format!("ounce_execfail_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("somedir")).unwrap();
    write_exec(&dir, "script", b"#!/bin/sh\necho hi\n");
    write_exec(&dir, "dynmain", DYNMAIN); // needs /lib/fake-ld.so, absent here
    for (path, errno, status) in [
        ("/script", ENOENT, 254),
        ("/dynmain", ENOENT, 254),
        ("/somedir", EACCES, 243),
    ] {
        let elf = exec_guest(path, &[path]);
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(dir.clone()),
                ..Options::default()
            };
            let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(-(errno as i32)), "{path} {tier:?}: {r:?}");
            assert_eq!(r.exit_status(), status, "{path} {tier:?}");
            assert!(cap.out.is_empty(), "{path} {tier:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Writes an executable fixture under `dir`. A file from `fs::write` is 0644, which Linux refuses to
/// exec (`EACCES`), so give it execute bits where the host has them (a host without POSIX modes has no
/// execute permission to grant or check).
fn write_exec(dir: &std::path::Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Runs `exec_guest(path, argv)` on every engine with `files` written under a fresh `--root`, and returns
/// the guest's exit status and output (identical on every engine, or the test fails).
fn run_exec_with_files(name: &str, files: &[(&str, &[u8])], path: &str, argv: &[&str]) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!("ounce_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, bytes) in files {
        write_exec(&dir, file, bytes);
    }
    let elf = exec_guest(path, argv);
    let mut seen: Option<(i32, String)> = None;
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        let Stop::Exited(code) = r.stop else {
            panic!("{tier:?}: {r:?}")
        };
        let got = (code, String::from_utf8_lossy(&cap.out).into_owned());
        if let Some(first) = &seen {
            assert_eq!(first, &got, "{tier:?} disagrees with the first engine");
        }
        seen = Some(got);
    }
    std::fs::remove_dir_all(&dir).unwrap();
    seen.unwrap()
}

/// `execve` of a `#!` script runs its interpreter with Linux's argv: the interpreter, the line's single
/// optional argument (spaces kept), the script path as the caller gave it, then the caller's argv[1..].
/// `args.elf` is the interpreter and prints what it got; its exit status is its argc.
#[test]
fn execve_of_a_shebang_script_runs_the_interpreter_with_linux_argv() {
    let files: &[(&str, &[u8])] = &[
        ("args", ARGS),
        ("with_arg", b"#!/args -x  y z \nbody ignored\n"),
        ("no_arg", b"#!/args\n"),
        ("blanks", b"#! \t/args \t-q\t\n"),
    ];
    let page = |lines: &[&str]| {
        format!(
            "argc={}\n{}pagesz=4096\n",
            lines.len(),
            lines.iter().map(|l| format!("argv: {l}\n")).collect::<String>()
        )
    };
    let (stop, out) = run_exec_with_files("shebang1", files, "/with_arg", &["with_arg", "one"]);
    assert_eq!(stop, 4);
    assert_eq!(out, page(&["/args", "-x  y z", "/with_arg", "one"]));
    let (stop, out) = run_exec_with_files("shebang2", files, "/no_arg", &["whatever"]);
    assert_eq!(stop, 2);
    assert_eq!(out, page(&["/args", "/no_arg"]));
    let (stop, out) = run_exec_with_files("shebang3", files, "/blanks", &["blanks", "a", "b"]);
    assert_eq!(stop, 5);
    assert_eq!(out, page(&["/args", "-q", "/blanks", "a", "b"]));
}

/// An interpreter that is itself a script is followed: each level rebuilds argv. Five nested scripts run;
/// the sixth is `ELOOP`, and a script whose interpreter is missing or not an ELF or script fails with
/// the errno Linux gives (`ENOENT`, `ENOEXEC`) with the old program still running.
#[test]
fn execve_follows_nested_shebangs_up_to_linux_s_limit() {
    use super::syscalls::{ELOOP, ENOENT, ENOEXEC};
    let nested = |n: usize| -> Vec<(String, Vec<u8>)> {
        let mut files = vec![("args".to_string(), ARGS.to_vec())];
        for i in 0..n {
            let next = if i + 1 == n {
                "/args".to_string()
            } else {
                format!("/s{}", i + 1)
            };
            files.push((format!("s{i}"), format!("#!{next} -{i}\n").into_bytes()));
        }
        files
    };
    let run_chain = |name: &str, n: usize| {
        let owned = nested(n);
        let files: Vec<(&str, &[u8])> = owned.iter().map(|(a, b)| (a.as_str(), b.as_slice())).collect();
        run_exec_with_files(name, &files, "/s0", &["s0", "end"])
    };
    // two levels: s1's interpreter line is applied to s0's rebuilt argv
    let (stop, out) = run_chain("shebang_n2", 2);
    assert_eq!(stop, 6);
    assert_eq!(
        out,
        "argc=6\nargv: /args\nargv: -1\nargv: /s1\nargv: -0\nargv: /s0\nargv: end\npagesz=4096\n"
    );
    let (stop, _) = run_chain("shebang_n5", 5);
    assert_eq!(stop, 2 + 2 * 5); // each level adds the interpreter and its argument
    let (stop, out) = run_chain("shebang_n6", 6);
    assert_eq!(stop, -(ELOOP as i32));
    assert!(out.is_empty(), "{out:?}");
    let files: &[(&str, &[u8])] = &[
        ("gone", b"#!/nowhere\n"),
        ("junk", b"not an elf\n"),
        ("viajunk", b"#!/junk\n"),
        ("empty", b"#!\n"),
    ];
    for (path, errno) in [("/gone", ENOENT), ("/viajunk", ENOEXEC), ("/empty", ENOEXEC)] {
        let (stop, out) = run_exec_with_files("shebang_err", files, path, &[path]);
        assert_eq!(stop, -(errno as i32), "{path}");
        assert!(out.is_empty(), "{path}: {out:?}");
    }
}

/// The first-line reader: the interpreter is the first word, the rest of the line is one argument, blanks
/// around the line go, and a line that is empty, not UTF-8 or longer than 256 bytes without a newline is
/// `ENOEXEC`.
#[test]
fn parse_shebang_reads_the_first_line_like_linux() {
    use super::syscalls::{ENOEXEC, parse_shebang};
    let ok = |text: &[u8]| parse_shebang(text);
    assert_eq!(ok(b"#!/bin/sh\nrest"), Ok(("/bin/sh".to_string(), None)));
    assert_eq!(ok(b"#!/bin/sh"), Ok(("/bin/sh".to_string(), None)));
    assert_eq!(
        ok(b"#!  /usr/bin/env python3 -u  \n"),
        Ok(("/usr/bin/env".to_string(), Some("python3 -u".to_string())))
    );
    assert_eq!(
        ok(b"#!\t/a\t\t-b\tc\n"),
        Ok(("/a".to_string(), Some("-b\tc".to_string())))
    );
    assert_eq!(ok(b"#!\n"), Err(-ENOEXEC));
    assert_eq!(ok(b"#! \t \n"), Err(-ENOEXEC));
    assert_eq!(ok(b"#!/\xff\n"), Err(-ENOEXEC));
    let mut long = b"#!/".to_vec();
    long.extend(std::iter::repeat_n(b'a', 400));
    assert_eq!(ok(&long), Err(-ENOEXEC));
    long.insert(100, b'\n');
    assert_eq!(ok(&long).map(|(i, _)| i.len()), Ok(98));
}

/// A path that escapes `--root` must not exec the host file behind it: neither `..` in the guest
/// path nor a symlink inside the root pointing out of it. Both are `ENOENT` and the writer outside
/// the root never runs (its text is `escaped`, so empty output proves it).
#[cfg(unix)]
#[test]
fn exec_cannot_escape_the_root() {
    use super::syscalls::ENOENT;
    let base = std::env::temp_dir().join(format!("ounce_execescape_{}", std::process::id()));
    let root = base.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(base.join("writer"), writer_guest("escaped\n")).unwrap();
    std::os::unix::fs::symlink("../writer", root.join("link")).unwrap();
    for path in ["/../writer", "/link"] {
        let elf = exec_guest(path, &[path]);
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(root.clone()),
                ..Options::default()
            };
            let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(-(ENOENT as i32)), "{path} {tier:?}: {r:?}");
            assert!(cap.out.is_empty(), "{path} {tier:?}: the file outside --root ran");
        }
    }
    std::fs::remove_dir_all(&base).unwrap();
}

/// A failed exec must leave the old image's state alone: the `O_CLOEXEC` descriptor is still open
/// (with its flag set) after an `ENOEXEC`, so `F_GETFD` on it still returns 1. If the failed exec
/// had closed it, `F_GETFD` would return `-EBADF` and the guest would exit 247 instead.
#[test]
fn a_failed_exec_does_not_close_a_cloexec_descriptor() {
    let dir = std::env::temp_dir().join(format!("ounce_execfd_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "bad", b"not an elf\n");
    let mut g = GuestAsm::new();
    let file = g.text("/tmp/data");
    let bad = g.text("/bad");
    g.word(0x9280_0C60); // movn x0, #99 (AT_FDCWD = -100)
    g.addr(1, file);
    g.movz(2, 0o102); // O_CREAT | O_RDWR
    g.movz(3, 0o644);
    g.syscall(56); // openat
    g.mov(9, 0);
    g.mov(0, 9);
    g.movz(1, 2); // F_SETFD
    g.movz(2, 1); // FD_CLOEXEC
    g.syscall(25); // fcntl
    g.addr(0, bad);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve: returns -ENOEXEC, x0 is overwritten below
    g.mov(0, 9);
    g.movz(1, 1); // F_GETFD
    g.movz(2, 0);
    g.syscall(25); // fcntl: x0 = 1 if the descriptor survived with its flag, -EBADF if closed
    g.syscall(93); // exit(x0)
    let elf = g.elf();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(1), "{tier:?}: {r:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A descriptor without `O_CLOEXEC` survives a successful exec with its file offset and contents:
/// the guest writes `kept` to a scratch file, seeks back, execs a reader, and the new image reads
/// the same descriptor (fd 3) and writes what it finds. A closed fd would read `-EBADF` instead.
#[test]
fn exec_keeps_a_plain_descriptor_open_with_its_contents() {
    let dir = std::env::temp_dir().join(format!("ounce_execkeep_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut reader = GuestAsm::new();
    let buf = reader.scratch(16);
    reader.movz(0, 3);
    reader.addr(1, buf);
    reader.movz(2, 16);
    reader.syscall(63); // read(3, buf, 16)
    reader.mov(9, 0);
    reader.movz(0, 1);
    reader.addr(1, buf);
    reader.mov(2, 9);
    reader.syscall(64); // write(1, buf, n)
    reader.movz(0, 0);
    reader.syscall(93); // exit(0)
    write_exec(&dir, "reader", &reader.elf());

    let mut g = GuestAsm::new();
    let file = g.text("/tmp/data");
    let contents = g.text("kept\n");
    let target = g.text("/reader");
    g.word(0x9280_0C60); // movn x0, #99 (AT_FDCWD = -100)
    g.addr(1, file);
    g.movz(2, 0o102); // O_CREAT | O_RDWR
    g.movz(3, 0o644);
    g.syscall(56); // openat
    g.mov(9, 0);
    g.mov(0, 9);
    g.addr(1, contents);
    g.movz(2, 5);
    g.syscall(64); // write(fd, "kept\n", 5)
    g.mov(0, 9);
    g.movz(1, 0);
    g.movz(2, 0); // SEEK_SET
    g.syscall(62); // lseek back to the start, so the new image reads the contents
    g.addr(0, target);
    g.zero(1);
    g.zero(2);
    g.syscall(221); // execve
    g.movz(0, 9); // only reached if the exec returned
    g.syscall(93);
    let elf = g.elf();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(String::from_utf8_lossy(&cap.out), "kept\n", "{tier:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Exec works from the scratch area too, not only under `--root`: the guest writes a whole program
/// to `/tmp/prog` and execs it.
#[test]
fn execve_runs_a_program_written_to_the_scratch_area() {
    let elf = scratch_writer_guest(&writer_guest("from scratch\n"), 0o755);
    for tier in TIERS {
        let (r, out) = go(&elf, &["exec"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "from scratch\n", "{tier:?}");
    }
}

/// `fexecve`: `execveat(fd, "", ..., AT_EMPTY_PATH)` runs the file the descriptor refers to, on every
/// engine (#1092). The guest writes a program to `/tmp/prog`, keeps the descriptor open, and runs it by fd.
#[test]
fn execveat_with_at_empty_path_runs_the_file_behind_a_descriptor() {
    let elf = scratch_writer_guest_with(&writer_guest("from fd\n"), 0o755, true);
    for tier in TIERS {
        let (r, out) = go(&elf, &["exec"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(out, "from fd\n", "{tier:?}");
    }
}

/// `fexecve` checks the file behind the descriptor too: a scratch program without execute
/// permission is `EACCES`, as for a path.
#[test]
fn execveat_with_at_empty_path_of_a_non_executable_file_is_eacces() {
    use super::syscalls::EACCES;
    let elf = scratch_writer_guest_with(&writer_guest("must not run\n"), 0o644, true);
    for tier in TIERS {
        let (r, out) = go(&elf, &["exec"], tier);
        assert_eq!(r.stop, Stop::Exited(-(EACCES as i32)), "{tier:?}: {r:?}");
        assert_eq!(out, "", "{tier:?}");
    }
}

/// A scratch program without execute permission is not run: Linux's `do_open_execat` checks
/// `MAY_EXEC` before reading the image, so the guest's `execve` returns `EACCES` and the old image
/// exits with it, printing nothing.
#[test]
fn execve_of_a_scratch_program_without_execute_permission_is_eacces() {
    use super::syscalls::EACCES;
    let elf = scratch_writer_guest(&writer_guest("must not run\n"), 0o644);
    for tier in TIERS {
        let (r, out) = go(&elf, &["exec"], tier);
        assert_eq!(r.stop, Stop::Exited(-(EACCES as i32)), "{tier:?}: {r:?}");
        assert_eq!(out, "", "{tier:?}");
    }
}

/// The same for a host file under `--root`: 0644 is `EACCES`, and 0755 runs it (`ARGS` exits with
/// its argc, 1). The mode comes from the host entry, as `stat` reports it.
#[cfg(unix)]
#[test]
fn execve_of_a_host_file_without_execute_permission_is_eacces() {
    use super::syscalls::EACCES;
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ounce_execperm_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("args");
    std::fs::write(&file, ARGS).unwrap();
    let elf = exec_guest("/args", &["args"]);
    for (mode, want, out) in [
        (0o644, -(EACCES as i32), ""),
        (0o755, 1, "argc=1\nargv: args\npagesz=4096\n"),
    ] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(dir.clone()),
                ..Options::default()
            };
            let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(want), "{mode:o} {tier:?}: {r:?}");
            assert_eq!(String::from_utf8_lossy(&cap.out), out, "{mode:o} {tier:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Under `--cpu=native` a segment's bytes would stay in the host window through a detach and be lost, so the calls
/// are not offered there: with `--strict-syscalls` the first `shmget` stops the run.
#[cfg(all(target_arch = "aarch64", target_os = "linux", feature = "nce"))]
#[test]
fn system_v_shared_memory_is_not_offered_to_a_native_run() {
    use super::runner::EXIT_UNIMPLEMENTED_SYSCALL;
    let elf = include_bytes!("../../tests/linux-elf/bin/sysvshm.elf");
    let mut cap = Capture::default();
    let opts = Options {
        tier: CpuTier::Native,
        strict_syscalls: true,
        ..Options::default()
    };
    let r = run(elf, &["sysvshm".into()], &opts, &mut cap, &mut |_| {});
    let Stop::Failed { diagnosis, status } = &r.stop else {
        panic!("expected the stop at shmget: {r:?}");
    };
    assert_eq!(*status, EXIT_UNIMPLEMENTED_SYSCALL, "{r:?}");
    assert!(diagnosis.contains("syscall 194"), "{diagnosis}");
    assert!(cap.out.is_empty(), "{r:?}");
}

/// `--cpu=native` has one fixed host window for its address space, so an exec there stops the run
/// as unimplemented instead of replacing the image (#1437). Only a Linux AArch64 build with the
/// `nce` feature can run the native tier at all; the scratch guest above is the control.
#[cfg(all(target_arch = "aarch64", target_os = "linux", feature = "nce"))]
#[test]
fn execve_under_the_native_tier_is_unimplemented() {
    use super::runner::EXIT_UNIMPLEMENTED_SYSCALL;
    let elf = scratch_writer_guest(&writer_guest("from scratch\n"), 0o755);
    let mut cap = Capture::default();
    let opts = Options {
        tier: CpuTier::Native,
        ..Options::default()
    };
    let r = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
    let Stop::Failed { diagnosis, status } = &r.stop else {
        panic!("expected the native exec stop: {r:?}");
    };
    assert_eq!(*status, EXIT_UNIMPLEMENTED_SYSCALL, "{r:?}");
    assert!(diagnosis.contains("execve under --cpu=native"), "{diagnosis}");
    assert!(cap.out.is_empty(), "the exec'd program must not run natively");
}

/// Linux's exec signal state, at the `Process` level: caught handlers reset to the default (0),
/// ignored ones (`SIG_IGN` = 1) stay ignored, pending signals are dropped, the blocked mask is
/// kept, and the alternate stack is disabled. Each half is read back through the syscall that
/// reports it, so dropping any one line of `exec_reset` fails this test.
#[test]
fn exec_reset_signal_state_matches_linux() {
    use super::syscalls::{Outcome, PID, Process, SYS_RT_SIGACTION, SYS_RT_SIGPROCMASK};
    const SYS_RT_SIGPENDING: u64 = 136;
    const SYS_SIGALTSTACK: u64 = 132;
    const SIGUSR1: u64 = 10;
    const SIGUSR2: u64 = 12;
    const SET: u64 = 0x10000;
    const PEND: u64 = 0x10100;
    const ACT: u64 = 0x10200;
    const OLD: u64 = 0x10300;
    const SS: u64 = 0x10400;
    const OSS: u64 = 0x10500;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // a caught handler for SIGUSR1 and SIG_IGN for SIGUSR2, both blocked, SIGUSR1 raised pending
    mem.write_u64(ACT, 0x4000).unwrap(); // sa_handler = a guest address
    assert_eq!(
        proc.dispatch(SYS_RT_SIGACTION, [SIGUSR1, ACT, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.write_u64(ACT, 1).unwrap(); // sa_handler = SIG_IGN
    assert_eq!(
        proc.dispatch(SYS_RT_SIGACTION, [SIGUSR2, ACT, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let both = (1 << (SIGUSR1 - 1)) | (1 << (SIGUSR2 - 1));
    mem.write_u64(SET, both).unwrap();
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [0, SET, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(131, [PID, PID, SIGUSR1, 0, 0, 0], &mut mem, &mut out), // tgkill
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [PEND, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        mem.read_u64(PEND).unwrap(),
        1 << (SIGUSR1 - 1),
        "SIGUSR1 pending before exec"
    );
    // an alternate stack, so exec must disable it
    mem.write_u64(SS, 0x18000).unwrap();
    mem.write_u32(SS + 8, 0).unwrap();
    mem.write_u64(SS + 16, 8192).unwrap();
    assert_eq!(
        proc.dispatch(SYS_SIGALTSTACK, [SS, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    proc.exec_reset(0x2000, "/args", &[], Vec::new());

    // caught -> default (handler 0); ignored -> still ignored (handler 1)
    assert_eq!(
        proc.dispatch(SYS_RT_SIGACTION, [SIGUSR1, 0, OLD, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        mem.read_u64(OLD).unwrap(),
        0,
        "a caught handler must reset to the default on exec"
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGACTION, [SIGUSR2, 0, OLD, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        mem.read_u64(OLD).unwrap(),
        1,
        "an ignored signal must stay ignored on exec"
    );
    // pending dropped: the mask still blocks SIGUSR1, so a surviving pending bit would still report
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPENDING, [PEND, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        mem.read_u64(PEND).unwrap(),
        0,
        "pending signals must be dropped on exec"
    );
    // the blocked mask is kept
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [0, 0, OLD, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(OLD).unwrap(), both, "the signal mask must survive exec");
    // the alternate stack is disabled: sigaltstack reports [0, SS_DISABLE, 0]
    assert_eq!(
        proc.dispatch(SYS_SIGALTSTACK, [0, OSS, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        (
            mem.read_u64(OSS).unwrap(),
            mem.read_u64(OSS + 8).unwrap(),
            mem.read_u64(OSS + 16).unwrap()
        ),
        (0, 2, 0),
        "the alternate stack must be disabled on exec"
    );
}

/// The address-space bookkeeping restarts where the new image starts: `brk` comes back at the new
/// `brk_start`, and the first `mmap` after the exec reuses the address the first `mmap` before it
/// got (the mmap cursor is back at its base, not where the old image left it).
#[test]
fn exec_reset_restarts_the_address_space_bookkeeping() {
    use super::syscalls::{Outcome, Process, SYS_BRK, SYS_MMAP};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mmap = |proc: &mut Process, mem: &mut Memory, out: &mut Capture| match proc.dispatch(
        SYS_MMAP,
        [0, 0x1000, 3, 0x22, u64::MAX, 0],
        mem,
        out,
    ) {
        Outcome::Return(addr) if addr > 0 => addr as u64,
        other => panic!("mmap failed: {other:?}"),
    };
    assert_eq!(
        proc.dispatch(SYS_BRK, [0x10_1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0x10_1000)
    );
    let first = mmap(&mut proc, &mut mem, &mut out);
    let second = mmap(&mut proc, &mut mem, &mut out);
    assert_ne!(first, second);

    proc.exec_reset(0x20_0000, "/args", &[], Vec::new());

    assert_eq!((proc.brk_start, proc.brk_cur), (0x20_0000, 0x20_0000));
    assert_eq!(
        proc.dispatch(SYS_BRK, [0, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0x20_0000),
        "the break must restart at the new image's brk_start"
    );
    let after = mmap(&mut proc, &mut mem, &mut out);
    assert_eq!(after, first, "the mmap cursor must restart at its base on exec");
}

/// Exec keeps the process: pid and ppid, the working directory, `--root`, and the children (an
/// exited child recorded before the exec is still reapable by `wait4` after it).
#[test]
fn exec_reset_keeps_pid_ppid_cwd_root_and_children() {
    use super::syscalls::{
        ECHILD, Outcome, Process, SYS_CHDIR, SYS_GETCWD, SYS_GETPID, SYS_GETPPID, SYS_MKDIRAT, SYS_WAIT4,
    };
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    proc.pid = 7;
    proc.ppid = 5;
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let dir = std::env::temp_dir().join(format!("ounce_execroot_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    proc.set_host_root(&dir).unwrap();
    mem.write_bytes(0x1000, b"/tmp/work\0").unwrap();
    assert_eq!(
        proc.dispatch(SYS_MKDIRAT, [AT_FDCWD, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CHDIR, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    proc.add_child(9, 17);
    // the raw wait status of a normal exit: code << 8
    proc.record_child_exit(9, 42 << 8);

    proc.exec_reset(0x2000, "/args", &[], Vec::new());

    assert_eq!((proc.pid, proc.ppid), (7, 5));
    assert_eq!(
        proc.dispatch(SYS_GETPID, [0; 6], &mut mem, &mut out),
        Outcome::Return(7),
        "getpid must report the same pid after exec"
    );
    assert_eq!(
        proc.dispatch(SYS_GETPPID, [0; 6], &mut mem, &mut out),
        Outcome::Return(5)
    );
    assert_eq!(
        proc.dispatch(SYS_GETCWD, [0x1100, 256, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(10) // "/tmp/work" plus its NUL
    );
    let mut cwd = [0u8; 9];
    mem.read_bytes(0x1100, &mut cwd).unwrap();
    assert_eq!(&cwd, b"/tmp/work", "the working directory must survive exec");
    assert_eq!(
        proc.host_root(),
        Some(std::fs::canonicalize(&dir).unwrap().as_path()),
        "--root must survive exec"
    );
    mem.write_u32(0x1200, 0).unwrap();
    assert_eq!(
        proc.dispatch(SYS_WAIT4, [9, 0x1200, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(9),
        "a child recorded before the exec must still be reapable after it"
    );
    assert_eq!(mem.read_u32(0x1200).unwrap(), 42 << 8);
    assert_eq!(
        proc.dispatch(SYS_WAIT4, [9, 0x1200, 1, 0, 0, 0], &mut mem, &mut out), // WNOHANG
        Outcome::Return(-ECHILD),
        "the child was reaped by the wait above"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Exec keeps the limits the guest set, as Linux does: `execve` does not reset rlimits, so after
/// `exec_reset` the same soft and hard values are still reported.
#[test]
fn exec_reset_keeps_guest_set_rlimits() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const GETRLIMIT: u64 = 163;
    const SETRLIMIT: u64 = 164;
    const RLIMIT_NOFILE: u64 = 7;
    const BUF: u64 = 0x2000;

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(
        BUF,
        0x1000,
        Permission {
            read: true,
            write: true,
            execute: false,
        },
    );
    let mut out = Capture::default();
    mem.write_u64(BUF, 64).unwrap();
    mem.write_u64(BUF + 8, 128).unwrap();
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_NOFILE, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    proc.exec_reset(0x2000, "/args", &[], Vec::new());

    assert_eq!(
        proc.dispatch(GETRLIMIT, [RLIMIT_NOFILE, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(BUF).unwrap(), 64);
    assert_eq!(mem.read_u64(BUF + 8).unwrap(), 128);
}

/// A descriptor opened with `O_CLOEXEC` in its open flags (not only via `F_SETFD` afterwards, as
/// `exec_closes_o_cloexec_descriptors_and_keeps_the_rest` covers) closes on exec, while a plain
/// descriptor and the scratch file behind it keep working.
#[test]
fn exec_closes_a_descriptor_opened_with_o_cloexec_and_keeps_scratch_files() {
    use super::syscalls::{Outcome, Process, SYS_LSEEK, SYS_OPENAT, SYS_READ, SYS_WRITE};
    const AT_FDCWD: u64 = -100i64 as u64;
    const O_CLOEXEC: u64 = 0o2000000;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/tmp/a\0").unwrap();
    mem.write_bytes(0x1010, b"/tmp/b\0").unwrap();
    mem.write_bytes(0x2000, b"hi").unwrap();
    let mut out = Capture::default();
    let open = |proc: &mut Process, mem: &mut Memory, path: u64, flags: u64, out: &mut Capture| match proc.dispatch(
        SYS_OPENAT,
        [AT_FDCWD, path, flags, 0o644, 0, 0],
        mem,
        out,
    ) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("open failed: {other:?}"),
    };
    let kept = open(&mut proc, &mut mem, 0x1000, 0o102, &mut out);
    let closed = open(&mut proc, &mut mem, 0x1010, 0o102 | O_CLOEXEC, &mut out);
    assert_eq!(
        proc.dispatch(SYS_WRITE, [kept, 0x2000, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );

    proc.exec_reset(0x2000, "/args", &[], Vec::new());

    assert!(proc.is_fd_open(kept), "a descriptor without O_CLOEXEC survives exec");
    assert!(
        !proc.is_fd_open(closed),
        "a descriptor opened with O_CLOEXEC closes on exec"
    );
    // the scratch file is still there and still holds what was written before the exec
    let reopened = open(&mut proc, &mut mem, 0x1000, 0, &mut out);
    assert_eq!(
        proc.dispatch(SYS_READ, [reopened, 0x2100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    let mut bytes = [0u8; 2];
    mem.read_bytes(0x2100, &mut bytes).unwrap();
    assert_eq!(&bytes, b"hi", "scratch files and their contents survive exec");
    // and the kept descriptor is at the offset the write left it (lseek still works on it)
    assert_eq!(
        proc.dispatch(SYS_LSEEK, [kept, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
}

/// The `execveat` edges at the dispatch level: `AT_SYMLINK_NOFOLLOW` is `EOPNOTSUPP` (before the path
/// is even read), an empty path is `ENOENT`, and an over-long path or argv string is
/// `ENAMETOOLONG`. None of them reaches the runner, so the old image is untouched.
#[test]
fn execveat_flags_empty_path_and_overlong_strings_are_rejected() {
    use super::syscalls::{ENAMETOOLONG, ENOENT, EOPNOTSUPP, Outcome, Process, SYS_EXECVE, SYS_EXECVEAT, SYS_OPENAT};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x10000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/tmp/prog\0").unwrap();
    let mut out = Capture::default();
    assert!(matches!(
        proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out),
        Outcome::Return(fd) if fd >= 3
    ));

    assert_eq!(
        proc.dispatch(SYS_EXECVEAT, [AT_FDCWD, 0x1000, 0, 0, 0x100, 0], &mut mem, &mut out),
        Outcome::Return(-EOPNOTSUPP),
        "execveat AT_SYMLINK_NOFOLLOW"
    );
    // an empty path is ENOENT (already covered for a missing file by execve_of_a_missing_path_is_enoent)
    mem.write_bytes(0x1100, b"\0").unwrap();
    assert_eq!(
        proc.dispatch(SYS_EXECVE, [0x1100, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    // a path with no NUL inside the 4 KiB cap, and so too an argv string
    for i in 0..4100 {
        mem.write_bytes(0x2000 + i, b"a").unwrap();
    }
    assert_eq!(
        proc.dispatch(SYS_EXECVE, [0x2000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENAMETOOLONG),
        "an over-long path"
    );
    mem.write_u64(0x3000, 0x2000).unwrap(); // argv = { long_string, NULL }
    assert_eq!(
        proc.dispatch(SYS_EXECVE, [0x1000, 0x3000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENAMETOOLONG),
        "an over-long argv string"
    );
}

/// `execveat` with a directory descriptor resolves a relative path against that directory, and
/// hands the runner the normalized path, the argv/envp it was given, and the file's bytes.
#[test]
fn execveat_resolves_a_relative_path_against_its_dirfd() {
    use super::syscalls::{Outcome, Process, SYS_EXECVEAT, SYS_MKDIRAT, SYS_OPENAT, SYS_WRITE};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x10000, Permission::READ_WRITE);
    let mut out = Capture::default();
    mem.write_bytes(0x1000, b"/tmp/sub\0").unwrap();
    mem.write_bytes(0x1010, b"/tmp/sub/prog\0").unwrap();
    mem.write_bytes(0x1100, b"prog\0").unwrap();
    mem.write_bytes(0x1300, b"x\0").unwrap();
    mem.write_bytes(0x1400, b"A=1\0").unwrap();
    mem.write_u64(0x1200, 0x1100).unwrap(); // argv = {"prog", "x", NULL}
    mem.write_u64(0x1208, 0x1300).unwrap();
    mem.write_u64(0x1210, 0).unwrap();
    mem.write_u64(0x1280, 0x1400).unwrap(); // envp = {"A=1", NULL}
    mem.write_u64(0x1288, 0).unwrap();
    assert_eq!(
        proc.dispatch(SYS_MKDIRAT, [AT_FDCWD, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let image = writer_guest("hi\n");
    mem.write_bytes(0x4000, &image).unwrap();
    let file = match proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1010, 0o102, 0o755, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("open failed: {other:?}"),
    };
    assert_eq!(
        proc.dispatch(
            SYS_WRITE,
            [file, 0x4000, image.len() as u64, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(image.len() as i64)
    );
    // O_DIRECTORY = 0o200000
    let dirfd = match proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o200000, 0, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) if fd >= 3 => fd,
        other => panic!("open of the directory failed: {other:?}"),
    };

    let r = proc.dispatch(
        SYS_EXECVEAT,
        [dirfd as u64, 0x1100, 0x1200, 0x1280, 0, 0],
        &mut mem,
        &mut out,
    );
    let Outcome::Exec(spec) = r else {
        panic!("execveat against a dirfd must reach the runner: {r:?}");
    };
    assert_eq!(spec.path, "/tmp/sub/prog", "the path is normalized against the dirfd");
    assert_eq!(spec.argv, ["prog", "x"]);
    assert_eq!(spec.envp, ["A=1"]);
    assert_eq!(spec.image, image, "the runner gets the file's bytes");
}

/// `execveat(fd, "", ..., AT_EMPTY_PATH)` at the dispatch level: the descriptor's file reaches the runner
/// under its scratch path; a bad descriptor, `AT_FDCWD`, a directory and a pipe are refused with Linux's
/// errnos; an unknown flag bit is `EINVAL`; a `#!` script gets `/dev/fd/N` as its script argument, and is
/// `ENOENT` when the descriptor closes on exec (the interpreter could not reopen it).
#[test]
fn execveat_at_empty_path_dispatch_edges() {
    use super::syscalls::{
        EACCES, EBADF, EINVAL, ENOENT, Outcome, Process, SYS_EXECVEAT, SYS_OPENAT, SYS_PIPE2, SYS_WRITE,
    };
    const AT_FDCWD: u64 = -100i64 as u64;
    const AT_EMPTY_PATH: u64 = 0x1000;
    const O_CLOEXEC: u64 = 0o2000000;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x10000, Permission::READ_WRITE);
    let mut out = Capture::default();
    mem.write_bytes(0x1000, b"/tmp/prog\0").unwrap();
    mem.write_bytes(0x1100, b"\0").unwrap(); // the empty path
    mem.write_bytes(0x1200, b"prog\0").unwrap();
    mem.write_u64(0x1280, 0x1200).unwrap(); // argv = {"prog", NULL}
    mem.write_u64(0x1288, 0).unwrap();
    let image = writer_guest("hi\n");
    mem.write_bytes(0x4000, &image).unwrap();
    let open_and_fill = |proc: &mut Process, mem: &mut Memory, flags: u64, bytes: &[u8], at: u64| -> u64 {
        mem.write_bytes(at, bytes).unwrap();
        let fd = match proc.dispatch(
            SYS_OPENAT,
            [AT_FDCWD, 0x1000, 0o102 | flags, 0o755, 0, 0],
            mem,
            &mut Capture::default(),
        ) {
            Outcome::Return(fd) if fd >= 3 => fd as u64,
            other => panic!("open failed: {other:?}"),
        };
        assert_eq!(
            proc.dispatch(
                SYS_WRITE,
                [fd, at, bytes.len() as u64, 0, 0, 0],
                mem,
                &mut Capture::default()
            ),
            Outcome::Return(bytes.len() as i64)
        );
        fd
    };

    let fd = open_and_fill(&mut proc, &mut mem, 0, &image, 0x4000);
    let r = proc.dispatch(
        SYS_EXECVEAT,
        [fd, 0x1100, 0x1280, 0, AT_EMPTY_PATH, 0],
        &mut mem,
        &mut out,
    );
    let Outcome::Exec(spec) = r else {
        panic!("fexecve of a scratch file must reach the runner: {r:?}");
    };
    assert_eq!(spec.path, "/tmp/prog", "named by the scratch path that holds the inode");
    assert_eq!(spec.argv, ["prog"]);
    assert_eq!(spec.image, image);

    // an empty path without AT_EMPTY_PATH stays ENOENT
    assert_eq!(
        proc.dispatch(SYS_EXECVEAT, [fd, 0x1100, 0x1280, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    // a non-empty path with AT_EMPTY_PATH is a plain path lookup; dirfd is not used as the file
    assert!(matches!(
        proc.dispatch(
            SYS_EXECVEAT,
            [AT_FDCWD, 0x1000, 0x1280, 0, AT_EMPTY_PATH, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Exec(_)
    ));
    let call = |proc: &mut Process, mem: &mut Memory, fd: u64, flags: u64| {
        proc.dispatch(
            SYS_EXECVEAT,
            [fd, 0x1100, 0x1280, 0, flags, 0],
            mem,
            &mut Capture::default(),
        )
    };
    assert_eq!(
        call(&mut proc, &mut mem, 99, AT_EMPTY_PATH),
        Outcome::Return(-EBADF),
        "unopened fd"
    );
    assert_eq!(
        call(&mut proc, &mut mem, AT_FDCWD, AT_EMPTY_PATH),
        Outcome::Return(-EACCES),
        "the cwd"
    );
    assert_eq!(
        call(&mut proc, &mut mem, fd, AT_EMPTY_PATH | 0x2000),
        Outcome::Return(-EINVAL),
        "unknown bit"
    );
    mem.write_bytes(0x1300, b"/tmp\0").unwrap();
    let dirfd = match proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1300, 0o200000, 0, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("open of the directory failed: {other:?}"),
    };
    assert_eq!(
        call(&mut proc, &mut mem, dirfd, AT_EMPTY_PATH),
        Outcome::Return(-EACCES),
        "a directory"
    );
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x1400, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let pipe_rd = u64::from(mem.read_u32(0x1400).unwrap());
    assert_eq!(
        call(&mut proc, &mut mem, pipe_rd, AT_EMPTY_PATH),
        Outcome::Return(-EACCES),
        "a pipe"
    );

    // a script: the interpreter's script argument is /dev/fd/N, and a close-on-exec fd cannot be one
    mem.write_bytes(0x1500, b"/tmp/interp\0").unwrap();
    let interp = proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1500, 0o102, 0o755, 0, 0], &mut mem, &mut out);
    let Outcome::Return(ifd) = interp else {
        panic!("{interp:?}")
    };
    mem.write_bytes(0x4800, &image).unwrap();
    proc.dispatch(
        SYS_WRITE,
        [ifd as u64, 0x4800, image.len() as u64, 0, 0, 0],
        &mut mem,
        &mut out,
    );
    let script = b"#!/tmp/interp\n";
    let sfd = open_and_fill(&mut proc, &mut mem, 0, script, 0x4900);
    match call(&mut proc, &mut mem, sfd, AT_EMPTY_PATH) {
        Outcome::Exec(spec) => {
            assert_eq!(spec.path, "/tmp/interp");
            assert_eq!(spec.argv, ["/tmp/interp".to_string(), format!("/dev/fd/{sfd}")]);
        }
        other => panic!("a script by fd must run its interpreter: {other:?}"),
    }
    let cfd = open_and_fill(&mut proc, &mut mem, O_CLOEXEC, script, 0x4900);
    assert_eq!(
        call(&mut proc, &mut mem, cfd, AT_EMPTY_PATH),
        Outcome::Return(-ENOENT),
        "cloexec script"
    );
}

/// Exec reaches the runner from a process with more than one live thread as from the only thread:
/// the runner kills the other threads and the caller runs the new image as the leader (#1092;
/// this pinned #1437's multi-thread stop until that slice landed). Exercised through `handle_svc`.
#[test]
fn execve_with_more_than_one_thread_reaches_the_runner() {
    use super::runner::{SvcAction, handle_svc};
    use super::syscalls::{Outcome, PID, Process, SYS_EXECVE, SYS_OPENAT, SYS_WRITE};
    use super::threads::Threads;
    use crate::cpu::Cpu;
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x5000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/tmp/prog\0").unwrap();
    let image = writer_guest("hi\n");
    mem.write_bytes(0x4000, &image).unwrap();
    let mut out = Capture::default();
    let fd = match proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o102, 0o755, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("open failed: {other:?}"),
    };
    assert_eq!(
        proc.dispatch(SYS_WRITE, [fd, 0x4000, image.len() as u64, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(image.len() as i64)
    );

    let mut cpu = Cpu::new();
    cpu.regs.sp = 0x5000;
    let mut threads = Threads::new(PID as u32);
    let mut syscalls = 0u64;
    let mut call = |nr: u64, args: [u64; 6], cpu: &mut Cpu, threads: &mut Threads| {
        cpu.regs.write_x(8, nr);
        for (i, a) in args.iter().enumerate() {
            cpu.regs.write_x(i as u8, *a);
        }
        handle_svc(0, cpu, &mut mem, &mut proc, threads, &mut out, &mut syscalls, None)
    };
    // single-threaded: the exec reaches the runner
    match call(SYS_EXECVE, [0x1000, 0, 0, 0, 0, 0], &mut cpu, &mut threads) {
        SvcAction::Exec(spec) => {
            assert_eq!(spec.path, "/tmp/prog");
            assert_eq!(spec.image, image);
        }
        _other => panic!("a single-threaded exec must reach the runner"),
    }
    // with a second live thread (pthread_create's clone flags): the exec still reaches the runner,
    // which drops the other thread when it loads the new image
    let cloned = call(
        220,
        [0x3d0f00, 0x3000, 0x2000, 0x2100, 0x2200, 0],
        &mut cpu,
        &mut threads,
    );
    assert!(matches!(cloned, SvcAction::Continue));
    assert!(!threads.is_single());
    match call(SYS_EXECVE, [0x1000, 0, 0, 0, 0, 0], &mut cpu, &mut threads) {
        SvcAction::Exec(spec) => {
            assert_eq!(spec.path, "/tmp/prog");
            assert_eq!(spec.image, image);
        }
        _other => panic!("a multi-threaded exec must reach the runner"),
    }
}

#[test]
fn single_cpu_and_clone_syscalls_execute_across_all_tiers() {
    // AArch64 machine code that exercises:
    // 1. sched_getaffinity(0, 8, sp) -> returns 8, writes mask 1
    // 2. sched_setaffinity(0, 8, sp) -> returns 0
    // 3. getcpu(sp, sp + 4, 0) -> returns 0, writes cpu 0 and node 0
    // 4. clone(CLONE_THREAD, 0, 0, 0, 0) without CLONE_VM/CLONE_SIGHAND -> returns -22 (EINVAL, as on Linux)
    // 5. exit 0 (or exit 42 on any failure)
    let code: [u32; 42] = [
        0xd2800f68, 0xd2800000, 0xd2800101, 0x910003e2, 0xd4000001, 0xf100201f, 0x54000421, 0xf94003e3, 0xf100047f,
        0x540003c1, 0xd2800f48, 0xd2800000, 0xd2800101, 0x910003e2, 0xd4000001, 0xb5000300, 0xd2801508, 0x910003e0,
        0x910013e1, 0xd2800002, 0xd4000001, 0xb5000240, 0xb94003e4, 0x35000204, 0xb94007e5, 0x350001c5, 0xd2801b88,
        0xd2a00020, 0xd2800001, 0xd2800002, 0xd2800003, 0xd2800004, 0xd2800005, 0xd4000001, 0xb100581f, 0x54000081,
        0xd2800ba8, 0xd2800000, 0xd4000001, 0xd2800ba8, 0xd2800540, 0xd4000001,
    ];
    let elf = tiny_elf(&code);
    for tier in TIERS {
        let (r, _) = go(&elf, &["affinity_test"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: expected clean exit 0, got {r:?}");
    }
}

#[test]
fn mremap_shrinks_in_place_and_grows_by_moving_with_contents() {
    use super::syscalls::{EINVAL, ENOMEM, Outcome, Process, SYS_MMAP, SYS_MREMAP};
    use crate::mmu::Memory;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let Outcome::Return(a) = proc.dispatch(SYS_MMAP, [0, 0x4000, 3, 0x22, u64::MAX, 0], &mut mem, &mut out) else {
        panic!()
    };
    let a = a as u64;
    mem.write_u64(a, 0x1122_3344_5566_7788).unwrap();
    mem.write_u64(a + 0x3ff8, 42).unwrap();
    // without MAYMOVE growth is refused, bad flags are invalid
    assert_eq!(
        proc.dispatch(SYS_MREMAP, [a, 0x4000, 0x8000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOMEM)
    );
    assert_eq!(
        proc.dispatch(SYS_MREMAP, [a, 0x4000, 0x8000, 2, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // grow with MAYMOVE: contents preserved at the new address, old range unmapped
    let Outcome::Return(b) = proc.dispatch(SYS_MREMAP, [a, 0x4000, 0x8000, 1, 0, 0], &mut mem, &mut out) else {
        panic!()
    };
    let b = b as u64;
    assert_ne!(a, b);
    assert_eq!(mem.read_u64(b).unwrap(), 0x1122_3344_5566_7788);
    assert_eq!(mem.read_u64(b + 0x3ff8).unwrap(), 42);
    assert_eq!(mem.read_u64(b + 0x7ff8).unwrap(), 0);
    assert!(!mem.is_mapped(a));
    // shrink in place
    assert_eq!(
        proc.dispatch(SYS_MREMAP, [b, 0x8000, 0x1000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(b as i64)
    );
    assert!(mem.is_mapped(b) && !mem.is_mapped(b + 0x1000));
}

#[test]
fn guarded_virtual_memory_and_linux_signal_return() {
    let elf = include_bytes!("../../tests/linux-elf/bin/guarded_memory.elf");
    for tier in TIERS {
        let (report, out) = go(elf, &["guarded_memory"], tier);
        assert_eq!(report.stop, Stop::Exited(0), "{tier:?}: {report:?}");
        assert_eq!(out, "guarded reservation, commit, fault, return, decommit: ok\n");
    }
}

#[test]
fn reservations_are_sparse_bounded_and_preserve_holes() {
    use super::syscalls::{EINVAL, ENOMEM, Outcome, Process, SYS_MMAP, SYS_MPROTECT, SYS_MUNMAP};
    use crate::mmu::Memory;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let n = 0x10000100000;
    let Outcome::Return(base) = proc.dispatch(SYS_MMAP, [0, n, 0, 0x4022, u64::MAX, 0], &mut mem, &mut out) else {
        panic!()
    };
    assert!(base > 0);
    let base = base as u64;
    assert_eq!(mem.bucket_stats().total_pages, 0);
    assert_eq!(
        proc.dispatch(SYS_MPROTECT, [base, n, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOMEM)
    );
    assert_eq!(
        proc.dispatch(SYS_MPROTECT, [base + 4096, 1, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.bucket_stats().total_pages, 1);
    assert_eq!(
        proc.dispatch(SYS_MUNMAP, [base + 8192, 4096, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_MPROTECT, [base + 4096, 8192, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOMEM)
    );
    assert_eq!(mem.bucket_stats().total_pages, 1);
    assert_eq!(
        proc.dispatch(SYS_MMAP, [0, u64::MAX, 0, 0x4022, u64::MAX, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_MUNMAP, [base, n, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.bucket_stats().total_pages, 0);
}

#[test]
fn mmap_hints_do_not_overlap_reservations_and_fixed_maps_trim_them() {
    use super::syscalls::{ENOMEM, Outcome, Process, SYS_MMAP, SYS_MPROTECT, SYS_MUNMAP};
    use crate::mmu::Memory;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut map = |hint, len, prot, flags, mem: &mut Memory| {
        let Outcome::Return(addr) = proc.dispatch(SYS_MMAP, [hint, len, prot, flags, u64::MAX, 0], mem, &mut out)
        else {
            panic!()
        };
        assert!(addr > 0);
        addr as u64
    };
    let a = map(0, 0x100000000, 0, 0x4022, &mut mem);
    let b = map(a + 4096, 4096, 3, 0x22, &mut mem);
    assert!(b >= a + 0x100000000);
    assert_eq!(map(a + 8192, 4096, 3, 0x32, &mut mem), a + 8192);
    assert_eq!(mem.bucket_stats().total_pages, 2);
    assert_eq!(
        proc.dispatch(SYS_MPROTECT, [a, 4096, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_MUNMAP, [a + 4096, 4096, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_MPROTECT, [a, 12288, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOMEM)
    );
}

#[test]
fn mmap_fixed_noreplace_returns_eexist_without_clobbering_and_maps_free_addresses() {
    use super::syscalls::{EEXIST, EINVAL, Outcome, Process, SYS_MMAP, SYS_MUNMAP};
    use crate::mmu::Memory;
    const MAP_FIXED_NOREPLACE: u64 = 0x100000;
    const MAP_FIXED: u64 = 0x10;
    const MAP_PRIVATE_ANON: u64 = 0x22;

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let Outcome::Return(p) = proc.dispatch(
        SYS_MMAP,
        [0, 8192, 3, MAP_PRIVATE_ANON, u64::MAX, 0],
        &mut mem,
        &mut out,
    ) else {
        panic!()
    };
    assert!(p > 0);
    let p = p as u64;
    mem.write_u8(p, 0x5a).unwrap();
    mem.write_u8(p + 4096, 0x7b).unwrap();

    // Overlapping the start, second page, or combining MAP_FIXED | MAP_FIXED_NOREPLACE must return -EEXIST.
    for (addr, flags) in [
        (p, MAP_PRIVATE_ANON | MAP_FIXED_NOREPLACE),
        (p + 4096, MAP_PRIVATE_ANON | MAP_FIXED_NOREPLACE),
        (p, MAP_PRIVATE_ANON | MAP_FIXED | MAP_FIXED_NOREPLACE),
    ] {
        assert_eq!(
            proc.dispatch(SYS_MMAP, [addr, 4096, 3, flags, u64::MAX, 0], &mut mem, &mut out),
            Outcome::Return(-EEXIST),
            "addr={addr:#x} flags={flags:#x}"
        );
    }
    assert_eq!(mem.read_u8(p).unwrap(), 0x5a);
    assert_eq!(mem.read_u8(p + 4096).unwrap(), 0x7b);

    // PROT_NONE reservation must also block MAP_FIXED_NOREPLACE.
    let Outcome::Return(r) = proc.dispatch(
        SYS_MMAP,
        [0, 4096, 0, MAP_PRIVATE_ANON, u64::MAX, 0],
        &mut mem,
        &mut out,
    ) else {
        panic!()
    };
    assert_eq!(
        proc.dispatch(
            SYS_MMAP,
            [r as u64, 4096, 3, MAP_PRIVATE_ANON | MAP_FIXED_NOREPLACE, u64::MAX, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-EEXIST)
    );

    // Unaligned address returns -EINVAL.
    assert_eq!(
        proc.dispatch(
            SYS_MMAP,
            [p + 128, 4096, 3, MAP_PRIVATE_ANON | MAP_FIXED_NOREPLACE, u64::MAX, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-EINVAL)
    );

    // Freeing the second page lets MAP_FIXED_NOREPLACE succeed at that exact address.
    assert_eq!(
        proc.dispatch(SYS_MUNMAP, [p + 4096, 4096, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(
            SYS_MMAP,
            [p + 4096, 4096, 3, MAP_PRIVATE_ANON | MAP_FIXED_NOREPLACE, u64::MAX, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return((p + 4096) as i64)
    );
    assert_eq!(mem.read_u8(p).unwrap(), 0x5a);
}

// ---- ounce.run.v1 Tier-4 instruction mix ----

#[test]
fn only_tier4_reports_an_instruction_mix() {
    for tier in [CpuTier::Interpreter, CpuTier::Tier3] {
        let (r, _) = go(HELLO, &["hello"], tier);
        let json = r.to_run_report(tier).to_json();
        for key in ["insns_native", "insns_fallback"] {
            assert_eq!(json.get(key), Some(&serde_json::Value::Null), "{tier:?} {key}");
        }
    }
}

#[cfg(feature = "native-jit")]
fn tier4_deterministic(elf: &[u8], max_instructions: u64) -> crate::run_report::RunReport {
    let opts = Options {
        tier: CpuTier::Tier4,
        deterministic: true,
        max_instructions,
        ..Options::default()
    };
    let r = run(elf, &["t".to_string()], &opts, &mut Capture::default(), &mut |_| {});
    let report = r.to_run_report(CpuTier::Tier4);
    assert_eq!(report.tier, "tier4");
    report
}

#[cfg(feature = "native-jit")]
#[test]
fn tier4_reports_a_cold_program_as_all_fallback_including_on_a_budget_stop() {
    let exited = tier4_deterministic(HELLO, 100_000_000);
    assert_eq!(exited.stop_kind, "clean_exit");
    assert_eq!((exited.insns_native, exited.insns_fallback), (Some(0), Some(17)));

    let stopped = tier4_deterministic(HELLO, 5);
    assert_eq!(stopped.stop_kind, "budget_exhausted");
    assert_eq!((stopped.insns_native, stopped.insns_fallback), (Some(0), Some(5)));
}

#[cfg(feature = "native-jit")]
#[test]
fn tier4_instruction_mix_adds_up_to_the_instructions_executed() {
    let elf = include_bytes!("../../tests/linux-elf/bin/crypto_kat.elf");
    let report = tier4_deterministic(elf, 100_000_000);
    assert_eq!(report.stop_kind, "clean_exit");
    let (native, fallback) = (report.insns_native.unwrap(), report.insns_fallback.unwrap());
    eprintln!("crypto_kat tier4: insns_native={native} insns_fallback={fallback}");
    assert!(native > 0, "nothing ran natively");
    assert_eq!(native + fallback, report.insns_executed);
    // Observed on x86_64 after regions stopped compiling a block that already has a translation: the freed room takes
    // in other blocks, so 129 more instructions run natively (previously 7_712_720, 62_131; total unchanged at
    // 7_774_851). Before that, lowering the #1089 M1 integer classes moved it from 7_712_237, 62_614.
    assert_eq!((native, fallback), (7_712_849, 62_002));
}

// ---- ounce.run.v1 stop details (#473) ----

fn go_t3(elf: &[u8]) -> Report {
    let opts = Options {
        max_instructions: 10_000,
        ..Options::default()
    };
    run(elf, &["t".to_string()], &opts, &mut Capture::default(), &mut |_| {})
}

#[test]
fn clean_exit_reports_the_guest_status_separately_from_the_engine_exit_code() {
    for t in TIERS {
        let (r, _) = go(EXITCODE, &["exitcode"], t);
        let report = r.to_run_report(t);
        assert_eq!(
            (report.stop_kind, report.exit_code, report.guest_exit_status),
            ("clean_exit", 0, Some(42)),
            "{t:?}"
        );
        assert_eq!(
            r.detail.regs.map(|regs| regs.x0),
            Some(42),
            "x0 holds the exit status at the exit syscall"
        );
        assert!(report.message.is_none());
    }
}

#[test]
fn unimplemented_syscall_reports_its_number_as_svc_id() {
    let (r, _) = go_strict(BADSYS, &["badsyscall"], CpuTier::Tier3);
    let report = r.to_run_report(CpuTier::Tier3);
    assert_eq!(
        (report.stop_kind, report.exit_code, report.svc_id),
        ("unhandled_svc", 14, Some(280))
    );
    assert!(report.message.unwrap().contains("bpf"));
    assert_eq!(report.pc, r.detail.regs.map(|regs| regs.pc));
}

#[test]
fn non_linux_svc_reports_its_immediate_as_svc_id() {
    let r = go_t3(&tiny_elf(&[0xD400_00E1])); // svc #0x7
    assert_eq!((r.detail.stop_kind, r.detail.svc_id), ("unhandled_svc", Some(7)));
}

#[test]
fn unimplemented_instruction_reports_its_opcode() {
    let r = go_t3(&tiny_elf(&[SME_ZERO]));
    let report = r.to_run_report(CpuTier::Tier3);
    assert_eq!(
        (report.stop_kind, report.exit_code, report.opcode),
        ("unimplemented_insn", 10, Some(SME_ZERO))
    );
    assert_eq!(report.pc, Some(r.detail.regs.unwrap().pc));
}

#[test]
fn unmapped_load_reports_the_fault_address() {
    // mov x1, #0x10; ldr x0, [x1]
    let r = go_t3(&tiny_elf(&[0xD280_0201, 0xF940_0020]));
    let report = r.to_run_report(CpuTier::Tier3);
    assert_eq!(
        (report.stop_kind, report.exit_code, report.fault_addr),
        ("memory_fault", 11, Some(0x10)),
        "{r:?}"
    );
}

#[test]
fn budget_and_loader_stops_map_to_their_stop_kinds() {
    let spin = go_t3(&tiny_elf(&[0x1400_0000])); // b .
    assert_eq!(spin.to_run_report(CpuTier::Tier3).exit_code, 16);
    assert_eq!(spin.detail.stop_kind, "budget_exhausted");
    let bad = go_t3(b"not an elf at all");
    let report = bad.to_run_report(CpuTier::Tier3);
    assert_eq!(
        (report.stop_kind, report.exit_code, report.tier, report.silent_fallback),
        ("loader_error", 17, "tier3", false)
    );
    assert!(bad.detail.regs.is_none());
    assert_eq!(
        describe_regs(bad.detail.regs),
        "registers at stop: unavailable (the program did not start)"
    );
}

#[test]
fn dump_regs_line_has_pc_x0_d0_and_nzcv() {
    let (r, _) = go(EXITCODE, &["exitcode"], CpuTier::Tier3);
    let line = describe_regs(r.detail.regs);
    assert!(line.starts_with("registers at stop: pc=0x"), "{line}");
    assert!(line.contains(" x0=0x000000000000002a "), "{line}");
    assert!(line.contains(" d0=0x") && line.contains(" nzcv="), "{line}");
}

#[test]
fn identity_and_process_syscalls() {
    use super::syscalls::{
        EBADF, GID, Outcome, PID, Process, SYS_CLOSE, SYS_GETEGID, SYS_GETEUID, SYS_GETGID, SYS_GETPID, SYS_GETPPID,
        SYS_GETTID, SYS_GETUID, SYS_SCHED_YIELD, UID,
    };
    use crate::mmu::Memory;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();

    assert_eq!(
        proc.dispatch(SYS_GETPID, [0; 6], &mut mem, &mut out),
        Outcome::Return(PID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETTID, [0; 6], &mut mem, &mut out),
        Outcome::Return(PID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETPPID, [0; 6], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_GETUID, [0; 6], &mut mem, &mut out),
        Outcome::Return(UID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETEUID, [0; 6], &mut mem, &mut out),
        Outcome::Return(UID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETGID, [0; 6], &mut mem, &mut out),
        Outcome::Return(GID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETEGID, [0; 6], &mut mem, &mut out),
        Outcome::Return(GID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_SCHED_YIELD, [0; 6], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [0, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [1, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [2, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [3, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
}

/// `getrusage` writes a 144-byte AArch64 `struct rusage` (all zero: no accounting, no children) for
/// `RUSAGE_SELF` and `RUSAGE_CHILDREN`, `-EINVAL` for any other `who`, and `-EFAULT` for a bad pointer.
#[test]
fn getrusage_self_children_einval_and_efault() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const GETRUSAGE: u64 = 165;
    const BUF: u64 = 0x2000;
    const SIZE: u64 = 144;
    const RUSAGE_SELF: u64 = 0;
    const RUSAGE_CHILDREN: u64 = -1i64 as u64;

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(
        BUF,
        4096,
        Permission {
            read: true,
            write: true,
            execute: false,
        },
    );
    let mut out = Capture::default();
    let dirty = |mem: &mut Memory| mem.write_bytes(BUF, &[0xAA; 160]).unwrap();
    let region = |mem: &Memory| {
        let mut b = [0u8; 160];
        mem.read_bytes(BUF, &mut b).unwrap();
        b
    };

    // `who` is a C int: a 32-bit `mov w0, #-1` leaves x0 = 0x0000_0000_ffff_ffff, and the upper half of x0 is
    // not part of the argument, so both encodings of each valid value are accepted
    for who in [
        RUSAGE_SELF,
        RUSAGE_CHILDREN,
        0x0000_0000_ffff_ffff,
        0xdead_beef_0000_0000,
        0xdead_beef_ffff_ffff,
    ] {
        dirty(&mut mem);
        assert_eq!(
            proc.dispatch(GETRUSAGE, [who, BUF, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0),
            "who {who}"
        );
        let b = region(&mem);
        assert!(
            b[..SIZE as usize].iter().all(|&x| x == 0),
            "who {who}: struct not zeroed"
        );
        assert!(
            b[SIZE as usize..].iter().all(|&x| x == 0xAA),
            "who {who}: wrote past 144 bytes"
        );
    }

    // RUSAGE_THREAD (1) and other values are unsupported; the buffer is left alone
    for who in [
        1u64,
        2,
        3,
        100,
        -2i64 as u64,
        0x7fff_ffff_0000_0003,
        0x0000_0001_0000_0000 | 1,
        0x0000_0000_ffff_fffe,
    ] {
        dirty(&mut mem);
        assert_eq!(
            proc.dispatch(GETRUSAGE, [who, BUF, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-EINVAL),
            "who {who}"
        );
        assert!(region(&mem).iter().all(|&x| x == 0xAA), "who {who}: buffer touched");
    }

    // invalid pointers: null, unmapped, and a struct that straddles the end of the mapping
    for ptr in [0, 0x9000_0000, BUF + 4096 - 8] {
        for who in [RUSAGE_SELF, RUSAGE_CHILDREN] {
            assert_eq!(
                proc.dispatch(GETRUSAGE, [who, ptr, 0, 0, 0, 0], &mut mem, &mut out),
                Outcome::Return(-EFAULT),
                "who {who} ptr {ptr:#x}"
            );
        }
    }
    // a bad `who` wins over a bad pointer
    assert_eq!(
        proc.dispatch(GETRUSAGE, [7, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
}

/// `getrlimit` and `prlimit64` report the caps the runner already enforces: `RLIMIT_NOFILE` is 1024,
/// `RLIMIT_STACK` is the guest stack, CPU/FSIZE/DATA/NPROC/AS are infinite, CORE is 0 and MEMLOCK is
/// 65536. A guest can lower its own limits and read them back, but cannot raise a hard limit, and an
/// unknown resource or another pid is rejected.
#[test]
fn getrlimit_and_prlimit64_report_and_change_limits() {
    const STACK_SIZE: u64 = super::layout::Layout::emulated().stack_size;
    use super::syscalls::{EFAULT, EINVAL, EPERM, ESRCH, Outcome, PID, Process};
    use crate::mmu::{Memory, Permission};
    const GETRLIMIT: u64 = 163;
    const SETRLIMIT: u64 = 164;
    const PRLIMIT64: u64 = 261;
    const RLIMIT_CPU: u64 = 0;
    const RLIMIT_CORE: u64 = 4;
    const RLIMIT_STACK: u64 = 3;
    const RLIMIT_NOFILE: u64 = 7;
    const RLIMIT_MEMLOCK: u64 = 8;
    const RLIMIT_AS: u64 = 9;
    const RLIMIT_RTTIME: u64 = 15;
    const INFINITY: u64 = u64::MAX;
    const BUF: u64 = 0x2000;

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(
        BUF,
        4096,
        Permission {
            read: true,
            write: true,
            execute: false,
        },
    );
    let mut out = Capture::default();
    let pair = |mem: &Memory| (mem.read_u64(BUF).unwrap(), mem.read_u64(BUF + 8).unwrap());
    let set_pair = |mem: &mut Memory, cur: u64, max: u64| {
        mem.write_u64(BUF, cur).unwrap();
        mem.write_u64(BUF + 8, max).unwrap();
    };
    let get = |proc: &mut Process, mem: &mut Memory, out: &mut Capture, resource: u64| {
        assert_eq!(
            proc.dispatch(GETRLIMIT, [resource, BUF, 0, 0, 0, 0], mem, out),
            Outcome::Return(0)
        );
        pair(mem)
    };

    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_NOFILE), (1024, 1024));
    assert_eq!(
        get(&mut proc, &mut mem, &mut out, RLIMIT_STACK),
        (STACK_SIZE, STACK_SIZE)
    );
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_CPU), (INFINITY, INFINITY));
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_AS), (INFINITY, INFINITY));
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_MEMLOCK), (65536, 65536));
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_CORE), (0, 0));
    assert_eq!(
        proc.dispatch(GETRLIMIT, [RLIMIT_RTTIME, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(GETRLIMIT, [RLIMIT_NOFILE, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    for pid in [0, PID] {
        assert_eq!(
            proc.dispatch(PRLIMIT64, [pid, RLIMIT_NOFILE, 0, BUF, 0, 0], &mut mem, &mut out),
            Outcome::Return(0),
            "pid {pid}"
        );
        assert_eq!(pair(&mem), (1024, 1024));
    }
    assert_eq!(
        proc.dispatch(PRLIMIT64, [PID, RLIMIT_STACK, 0, BUF, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(pair(&mem), (STACK_SIZE, STACK_SIZE));
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // lowering the soft and hard limit works and is read back
    set_pair(&mut mem, 100, 200);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_NOFILE), (100, 200));
    // a write with old_limit reports the values from before the change
    set_pair(&mut mem, 10, 20);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, BUF, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(pair(&mem), (100, 200));
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_NOFILE), (10, 20));
    // ... and a forked child inherits them
    let mut child = proc.forked(99);
    assert_eq!(get(&mut child, &mut mem, &mut out, RLIMIT_NOFILE), (10, 20));

    // cur > max is EINVAL, and raising the hard limit above the one in force is EPERM
    set_pair(&mut mem, 30, 20);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    set_pair(&mut mem, 20, 30);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPERM)
    );
    // the exact boundary: cur == max is accepted, cur == max + 1 is EINVAL
    set_pair(&mut mem, 20, 20);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(get(&mut proc, &mut mem, &mut out, RLIMIT_NOFILE), (20, 20));
    set_pair(&mut mem, 21, 20);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, BUF, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // setrlimit takes the same writes, rejects the same cases and the unsupported resources
    set_pair(&mut mem, STACK_SIZE / 2, STACK_SIZE / 2);
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_STACK, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        get(&mut proc, &mut mem, &mut out, RLIMIT_STACK),
        (STACK_SIZE / 2, STACK_SIZE / 2)
    );
    set_pair(&mut mem, 100, 50);
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_STACK, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // NOFILE's hard limit is 20 by now, so its lowered limits stay one-way
    set_pair(&mut mem, 15, 20);
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_NOFILE, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    set_pair(&mut mem, 20, 21);
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_NOFILE, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPERM)
    );
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_RTTIME, BUF, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SETRLIMIT, [RLIMIT_NOFILE, 0x9000_0000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_RTTIME, 0, BUF, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(PRLIMIT64, [PID + 1, RLIMIT_NOFILE, 0, BUF, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESRCH)
    );
    assert_eq!(
        proc.dispatch(PRLIMIT64, [PID, RLIMIT_STACK, 0, 0x9000_0000, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    set_pair(&mut mem, 1, 1);
    assert_eq!(
        proc.dispatch(PRLIMIT64, [0, RLIMIT_NOFILE, 0x9000_0000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
}

#[test]
fn gettimeofday_writes_timeval_and_supports_deterministic_mode() {
    use super::syscalls::{EFAULT, Outcome, Process, SYS_GETTIMEOFDAY};
    use crate::mmu::Memory;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();

    // Null pointer returns 0 without writing
    assert_eq!(
        proc.dispatch(SYS_GETTIMEOFDAY, [0, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Unmapped pointer returns -EFAULT
    assert_eq!(
        proc.dispatch(SYS_GETTIMEOFDAY, [0x2000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    // Mapped buffer receives seconds and microseconds
    mem.map_range(
        0x2000,
        4096,
        crate::mmu::Permission {
            read: true,
            write: true,
            execute: false,
        },
    );
    assert_eq!(
        proc.dispatch(SYS_GETTIMEOFDAY, [0x2000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let sec = mem.read_u64(0x2000).unwrap();
    let usec = mem.read_u64(0x2008).unwrap();
    assert!(sec > 0);
    assert!(usec < 1_000_000);

    // Deterministic mode produces reproducible progressive virtual time
    let mut det_proc = Process::new_deterministic(0x1000);
    assert_eq!(
        det_proc.dispatch(SYS_GETTIMEOFDAY, [0x2000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let sec1 = mem.read_u64(0x2000).unwrap();
    let usec1 = mem.read_u64(0x2008).unwrap();
    assert_eq!(sec1, 1_700_000_000);
    assert_eq!(usec1, 0);

    assert_eq!(
        det_proc.dispatch(SYS_GETTIMEOFDAY, [0x2000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let sec2 = mem.read_u64(0x2000).unwrap();
    let usec2 = mem.read_u64(0x2008).unwrap();
    assert_eq!(sec2, 1_700_000_000);
    assert_eq!(usec2, 1_000); // 1 ms tick = 1000 microseconds
}

/// `abort()` in musl is: block every signal, `tkill(tid, SIGABRT)` (glibc: `tgkill`), restore the mask. The kernel keeps the blocked
/// signal pending and, with the default action, ends the process when the mask is restored, which a shell reports as
/// status 134. Before this, `tkill` (130) and `tgkill` (131) stopped `run-elf` as an unimplemented syscall (exit 70).
/// libc-test and gcc.c-torture programs that call `abort()` showed it: qemu-aarch64 exits 134, ounce-core exited 70.
#[test]
fn tgkill_abort_sequence_ends_the_guest_with_status_134() {
    use super::syscalls::{ESRCH, Outcome, PID, Process, SYS_RT_SIGPROCMASK};
    use crate::mmu::{Memory, Permission};
    const DATA: u64 = 0x1000;
    const TGKILL: u64 = 131;
    const TKILL: u64 = 130;
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(DATA, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    // sigprocmask(SIG_BLOCK, &all, &old, 8): block everything the guest may block
    mem.write_u64(DATA, u64::MAX).unwrap();
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [0, DATA, DATA + 8, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(DATA + 8).unwrap(), 0, "the old mask was empty");
    // tgkill(pid, pid, SIGABRT) while blocked: accepted, nothing happens yet
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // restoring the old mask (SIG_SETMASK) delivers it: default action, terminated by SIGABRT.
    // The signal layer answers `Signalled(sig)`; the runner turns it into status 134, as before.
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [2, DATA + 8, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Signalled(6)
    );

    // unblocked, the default action takes effect at once
    let mut proc = Process::new(0x10_0000);
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Signalled(6)
    );
    let mut proc = Process::new(0x10_0000);
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 15, 0, 0, 0], &mut mem, &mut out),
        Outcome::Signalled(15)
    );
    // musl's raise() uses tkill(tid, sig) rather than tgkill: the same effect, the same checks
    let mut proc = Process::new(0x10_0000);
    assert_eq!(
        proc.dispatch(TKILL, [PID, 6, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Signalled(6)
    );
    assert_eq!(
        proc.dispatch(TKILL, [PID + 1, 6, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESRCH)
    );
    assert_eq!(
        proc.dispatch(TKILL, [PID, 65, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EINVAL)
    );

    // signals that are ignored by default, signal 0 (an existence check) and a wrong target change nothing
    let mut proc = Process::new(0x10_0000);
    for sig in [17, 18, 23, 28, 0] {
        assert_eq!(
            proc.dispatch(TGKILL, [PID, PID, sig, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0),
            "{sig}"
        );
    }
    assert_eq!(
        proc.dispatch(TGKILL, [PID + 1, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESRCH)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID + 1, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESRCH)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 65, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EINVAL)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [0, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EINVAL)
    );

    // SIG_IGN installed with rt_sigaction: the signal is discarded, also when it was blocked first
    let mut proc = Process::new(0x10_0000);
    mem.write_u64(DATA + 0x100, 1).unwrap(); // handler = SIG_IGN, flags/restorer/mask left zero
    for off in [8, 16, 24] {
        mem.write_u64(DATA + 0x100 + off, 0).unwrap();
    }
    assert_eq!(
        proc.dispatch(
            super::syscalls::SYS_RT_SIGACTION,
            [6, DATA + 0x100, 0, 8, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.write_u64(DATA + 0x200, 1 << 5).unwrap(); // block SIGABRT, raise, unblock
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [0, DATA + 0x200, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_RT_SIGPROCMASK, [1, DATA + 0x200, 0, 8, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // a guest handler: the syscall succeeds, and the signal waits for the runner, which has the CPU to enter it
    let mut proc = Process::new(0x10_0000);
    mem.write_u64(DATA + 0x100, 0x4000).unwrap();
    assert_eq!(
        proc.dispatch(
            super::syscalls::SYS_RT_SIGACTION,
            [6, DATA + 0x100, 0, 8, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(TGKILL, [PID, PID, 6, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.map_range(0x8000, 0x8000, Permission::READ_WRITE);
    let mut cpu = crate::cpu::Cpu::new();
    cpu.regs.sp = 0x1_0000;
    assert_eq!(proc.deliver_raised(&mut cpu, &mut mem), None);
    assert_eq!((cpu.regs.pc, cpu.regs.x[0]), (0x4000, 6), "in the handler");
}

/// MicroPython (and many other programs) look for a file with `stat` before using a built-in: it calls
/// `newfstatat(AT_FDCWD, "random.py", ...)` and treats "no such file" as "not there". `run-elf` has no filesystem and
/// already answers `openat` with ENOENT, but `newfstatat` stopped the run as an unimplemented syscall (exit 70).
/// A stat by path now finds nothing; a stat of a descriptor (AT_EMPTY_PATH with an empty path) stays unimplemented.
#[test]
fn newfstatat_by_path_finds_nothing_but_fstat_of_a_descriptor_is_still_unimplemented() {
    use super::syscalls::{EFAULT, ENOENT, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const DATA: u64 = 0x1000;
    const NEWFSTATAT: u64 = 79;
    const AT_FDCWD: u64 = -100i64 as u64;
    const AT_EMPTY_PATH: u64 = 0x1000;
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(DATA, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    mem.write_bytes(DATA, b"random.py\0").unwrap();
    mem.write_bytes(DATA + 0x100, b"\0").unwrap();
    // newfstatat(AT_FDCWD, "random.py", &st, 0): nothing there
    assert_eq!(
        proc.dispatch(NEWFSTATAT, [AT_FDCWD, DATA, DATA + 0x200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    // an empty path without AT_EMPTY_PATH is ENOENT in Linux too
    assert_eq!(
        proc.dispatch(
            NEWFSTATAT,
            [AT_FDCWD, DATA + 0x100, DATA + 0x200, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-ENOENT)
    );
    // a bad path pointer is EFAULT
    assert_eq!(
        proc.dispatch(
            NEWFSTATAT,
            [AT_FDCWD, 0x9000_0000, DATA + 0x200, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-EFAULT)
    );
    // fstat(1, &st) as newfstatat(1, "", &st, AT_EMPTY_PATH) asks about a descriptor: now implemented
    assert_eq!(
        proc.dispatch(
            NEWFSTATAT,
            [1, DATA + 0x100, DATA + 0x200, AT_EMPTY_PATH, 0, 0],
            &mut mem,
            &mut out,
        ),
        Outcome::Return(0)
    );
}

#[test]
fn hardware_fast_path_instructions_execute_across_all_tiers() {
    assert_eq!(
        crate::linux::elf::HWCAP_VALUE,
        0x8ae_5ffb,
        "AT_HWCAP must expose verified bits: FP | ASIMD | AES | PMULL | SHA1 | SHA2 | CRC32 | ATOMICS | FPHP | ASIMDHP | CPUID | ASIMDRDM | FCMA | SHA3 | SM3 | SM4 | SHA512 | ASIMDFHM | FLAGM"
    );
    assert_eq!(
        crate::linux::elf::HWCAP2_VALUE,
        (1 << 7) | (1 << 13) | (1 << 14),
        "AT_HWCAP2 must expose FLAGM2, I8MM, and BF16 (Linux uapi hwcap.h bits 7, 13, and 14)"
    );

    // Assembly sequence testing PMULL, CRC32, and SHA3:
    // pmull v0.8h, v1.8b, v2.8b    (0x0E22E020)
    // pmull2 v0.8h, v1.16b, v2.16b  (0x4E22E020)
    // pmull v0.1q, v1.1d, v2.1d     (0x0EE2E020)
    // pmull2 v0.1q, v1.2d, v2.2d    (0x4EE2E020)
    // crc32b w0, w1, w2             (0x1AC24020)
    // crc32h w0, w1, w2             (0x1AC24420)
    // crc32w w0, w1, w2             (0x1AC24820)
    // crc32x w0, w1, x2             (0x9AC24C20)
    // crc32cb w0, w1, w2            (0x1AC25020)
    // crc32ch w0, w1, w2            (0x1AC25420)
    // crc32cw w0, w1, w2            (0x1AC25820)
    // crc32cx w0, w1, x2            (0x9AC25C20)
    // eor3 v0.16b, v1.16b, v2.16b, v3.16b (0xCE020020)
    // bcax v0.16b, v1.16b, v2.16b, v3.16b (0xCE220020)
    // rax1 v0.2d, v1.2d, v2.2d      (0xCE628C20)
    // xar v0.2d, v1.2d, v2.2d, #1   (0xCE820420)
    // bfcvt h0, s1                  (0x1E634020)
    // usdot v0.4s, v1.16b, v2.16b   (0x4E829C20)
    // mov x8, #93 (exit); mov x0, #0; svc #0 (0xD2800BA8, 0xD2800000, 0xD4000001)
    let code: [u32; 21] = [
        0x0E22_E020,
        0x4E22_E020,
        0x0EE2_E020,
        0x4EE2_E020,
        0x1AC2_4020,
        0x1AC2_4420,
        0x1AC2_4820,
        0x9AC2_4C20,
        0x1AC2_5020,
        0x1AC2_5420,
        0x1AC2_5820,
        0x9AC2_5C20,
        0xCE02_0020,
        0xCE22_0020,
        0xCE62_8C20,
        0xCE82_0420,
        0x1E63_4020,
        0x4E82_9C20,
        0xD280_0BA8,
        0xD280_0000,
        0xD400_0001,
    ];
    let elf = tiny_elf(&code);
    for tier in TIERS {
        let (r, _) = go(&elf, &["hwcap_probe"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "Failed on {tier:?}: {r:?}");
    }
}

/// Known answers for PMULL/PMULL2 (8B, 1D), CRC32{B,H,W,X}, CRC32C{B,H,W,X}, EOR3, BCAX, RAX1 and XAR,
/// three input sets each. `hwcap_kat.expected` was produced by the same source (`hwcap_kat_core.h`)
/// compiled natively with clang on an Apple M3, so a wrong result on any tier fails here.
#[test]
fn hwcap_instructions_match_native_known_answers_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/hwcap_kat.elf");
    let expected = include_str!("../../tests/linux-elf/hwcap_kat.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["hwcap_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from native hardware"
        );
    }
}

/// Known answers for LDXP/LDAXP/STXP/STLXP (W and X pairs, XZR operands, a consumed monitor, 128-bit
/// increment and CAS loops) and every FEAT_LSE form (`CAS{B,H,}`, `CASP`, `LD<op>`, `ST<op>`, `SWP`, `LDAPR`),
/// compiled natively with clang on an Apple M3 from the same source (`lse_kat_core.h`).
#[test]
fn exclusive_pairs_and_lse_match_native_known_answers_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/lse_kat.elf");
    let expected = include_str!("../../tests/linux-elf/lse_kat.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["lse_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from native hardware"
        );
    }
}

/// `LDXP x1, x1, [x0]` is UNDEFINED on the M3 (SIGILL), and an exclusive pair that crosses a 16-byte block
/// faults (SIGBUS): these stop the run on every tier instead of loading wrong data.
#[test]
fn exclusive_pair_undefined_and_misaligned_forms_stop() {
    let mov_x0_sp = 0x9100_03E0u32;
    let add_x0_sp_8 = 0x9100_23E0u32;
    let ldxp_x1_x1 = 0xC87F_0401u32; // ldxp x1, x1, [x0]
    let ldaxp_w1_w1 = 0x887F_8401u32; // ldaxp w1, w1, [x0]
    let ldxp_xzr_xzr = 0xC87F_7C1Fu32; // ldxp xzr, xzr, [x0]
    let ldxp_x1_x2 = 0xC87F_0801u32; // ldxp x1, x2, [x0]
    let ldaxp_w1_w2 = 0x887F_8801u32; // ldaxp w1, w2, [x0]
    let stxp_w3_x1_x2 = 0xC823_0801u32; // stxp w3, x1, x2, [x0]
    for (name, word) in [
        ("ldxp x1, x1", ldxp_x1_x1),
        ("ldaxp w1, w1", ldaxp_w1_w1),
        ("ldxp xzr, xzr", ldxp_xzr_xzr),
    ] {
        for tier in TIERS {
            let (r, _) = go(&tiny_elf(&[mov_x0_sp, word]), &["pair"], tier);
            let Stop::Failed { diagnosis, status } = r.stop else {
                panic!("expected failure for {name} on {tier:?}: {r:?}")
            };
            assert_eq!(status, 132, "{name} on {tier:?}: {diagnosis}");
            assert!(diagnosis.contains("SIGILL"), "{name} on {tier:?}: {diagnosis}");
            assert!(
                diagnosis.contains(&format!("instruction word {word:#010x}")),
                "{name} on {tier:?}: {diagnosis}"
            );
        }
    }
    for (name, code) in [
        ("ldxp x, misaligned by 8", vec![add_x0_sp_8, ldxp_x1_x2]),
        ("stxp x, misaligned by 8", vec![add_x0_sp_8, stxp_w3_x1_x2]),
        ("ldaxp w, crossing at +12", vec![0x9100_33E0, ldaxp_w1_w2]),
    ] {
        for tier in TIERS {
            let (r, _) = go(&tiny_elf(&code), &["pair"], tier);
            let Stop::Failed { diagnosis, status } = r.stop else {
                panic!("expected failure for {name} on {tier:?}: {r:?}")
            };
            assert_eq!(status, 135, "{name} on {tier:?}: {diagnosis}");
            assert!(diagnosis.contains("SIGBUS"), "{name} on {tier:?}: {diagnosis}");
        }
    }
    // The aligned forms of the same instructions run.
    for tier in TIERS {
        let code = [mov_x0_sp, ldxp_x1_x2, 0xD280_0BA8, 0xD280_0000, 0xD400_0001];
        let (r, _) = go(&tiny_elf(&code), &["pair"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "aligned ldxp on {tier:?}: {r:?}");
    }
}

/// A system call clears the local exclusive monitor (audit M1): the STXR after it fails, so an interrupted
/// LDXR/STXR pair retries. Measured on an Apple M3: the same pair succeeded 10000/10000 without a syscall
/// and 0/10000 with `getpid` in between.
#[test]
fn a_syscall_clears_the_exclusive_monitor() {
    let mov_x1_sp = 0x9100_03E1u32; // mov x1, sp
    let ldxr_x0_x1 = 0xC85F_7C20u32; // ldxr x0, [x1]
    let stxr_w2_x0_x1 = 0xC802_7C20u32; // stxr w2, x0, [x1]
    let mov_x0_x2 = 0xAA02_03E0u32; // mov x0, x2
    let mov_x8_exit = 0xD280_0BA8u32; // mov x8, #93
    let mov_x8_getpid = 0xD280_1588u32; // mov x8, #172
    let svc0 = 0xD400_0001u32;
    for tier in TIERS {
        // Control: no system call between the pair, so the store-exclusive succeeds (exit status 0).
        let code = [mov_x1_sp, ldxr_x0_x1, stxr_w2_x0_x1, mov_x0_x2, mov_x8_exit, svc0];
        let (r, _) = go(&tiny_elf(&code), &["excl"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "control without a syscall on {tier:?}: {r:?}");
        // With getpid in between the monitor is gone, so it fails (exit status 1).
        let code = [
            mov_x1_sp,
            ldxr_x0_x1,
            mov_x8_getpid,
            svc0,
            stxr_w2_x0_x1,
            mov_x0_x2,
            mov_x8_exit,
            svc0,
        ];
        let (r, _) = go(&tiny_elf(&code), &["excl"], tier);
        assert_eq!(r.stop, Stop::Exited(1), "after a syscall on {tier:?}: {r:?}");
    }
}

/// FEAT_AES, FEAT_SHA1, FEAT_SHA2 and FEAT_SHA512 (`HWCAP_AES`, `HWCAP_SHA1`, `HWCAP_SHA2`, `HWCAP_SHA512`): a full
/// AES-128 encryption and decryption of the FIPS-197 appendix B block, SHA-1, SHA-256 and SHA-512 digests of "abc"
/// built only from the instructions, and a hash of 2048 pseudo-random inputs per instruction. `crypto_kat.expected`
/// was produced by the same source (`crypto_kat_core.h`) compiled natively with clang on an Apple M3.
#[test]
fn crypto_extensions_match_native_known_answers_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/crypto_kat.elf");
    let expected = include_str!("../../tests/linux-elf/crypto_kat.expected");
    // FIPS-197 appendix B ciphertext and the FIPS-180 "abc" digests, independent of the hardware output.
    for known in [
        "3925841d02dc09fbdc118597196a0b32",
        "3243f6a8885a308d313198a2e0370734",
        "a9993e364706816aba3e25717850c26c9cd0d89d",
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
    ] {
        assert!(expected.contains(known), "{known} missing from the expected output");
    }
    for tier in TIERS {
        let (r, out) = go(elf, &["crypto_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from native hardware"
        );
    }
}

#[test]
fn ppoll_handles_descriptors_and_bounds() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process, SYS_PPOLL};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // nfds > 1024 returns -EINVAL
    assert_eq!(
        proc.dispatch(SYS_PPOLL, [0x1000, 1025, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // sigmask with sigsetsize != 8 returns -EINVAL
    assert_eq!(
        proc.dispatch(SYS_PPOLL, [0x1000, 1, 0, 0x1500, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // Bad sigmask pointer returns -EFAULT
    assert_eq!(
        proc.dispatch(SYS_PPOLL, [0x1000, 1, 0, 0x9000_0000, 8, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    // Setup pollfd array:
    // Entry 0: fd = -1, events = POLLIN (0x1) -> expect revents = 0
    // Entry 1: fd = 50 (closed), events = POLLIN (0x1) -> expect revents = POLLNVAL (0x20)
    // Entry 2: fd = 1 (stdout open), events = POLLOUT (0x4) -> expect revents = POLLOUT (0x4)
    // Entry 3: fd = 0 (stdin open), events = POLLIN (0x1) -> expect revents = POLLIN (0x1)
    let pfd = [
        (-1i32, 0x0001i16, 0i16),
        (50i32, 0x0001i16, 0i16),
        (1i32, 0x0004i16, 0i16),
        (0i32, 0x0001i16, 0i16),
    ];
    for (i, (fd, ev, rev)) in pfd.iter().enumerate() {
        let base = 0x1000 + i as u64 * 8;
        mem.write_bytes(base, &fd.to_le_bytes()).unwrap();
        mem.write_bytes(base + 4, &ev.to_le_bytes()).unwrap();
        mem.write_bytes(base + 6, &rev.to_le_bytes()).unwrap();
    }

    let ret = proc.dispatch(SYS_PPOLL, [0x1000, 4, 0, 0, 0, 0], &mut mem, &mut out);
    // Entries 1, 2, 3 have non-zero revents -> count = 3
    assert_eq!(ret, Outcome::Return(3));

    let mut rev0 = [0u8; 2];
    let mut rev1 = [0u8; 2];
    let mut rev2 = [0u8; 2];
    let mut rev3 = [0u8; 2];
    mem.read_bytes(0x1006, &mut rev0).unwrap();
    mem.read_bytes(0x100e, &mut rev1).unwrap();
    mem.read_bytes(0x1016, &mut rev2).unwrap();
    mem.read_bytes(0x101e, &mut rev3).unwrap();

    assert_eq!(i16::from_le_bytes(rev0), 0);
    assert_eq!(i16::from_le_bytes(rev1), 0x0020); // POLLNVAL
    assert_eq!(i16::from_le_bytes(rev2), 0x0004); // POLLOUT
    assert_eq!(i16::from_le_bytes(rev3), 0x0001); // POLLIN
}

#[test]
fn proc_self_auxv_virtual_file_is_read_only_and_matches_stack() {
    use super::syscalls::{EACCES, Outcome, Process, SYS_FSTAT, SYS_LSEEK, SYS_OPENAT, SYS_READ};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    let fake_auxv = vec![0x12u8; 256];
    proc.set_auxv(fake_auxv.clone());

    mem.write_bytes(0x1000, b"/proc/self/auxv\0").unwrap();

    // Opening with O_WRONLY (1) or O_RDWR (2) fails EACCES
    assert_eq!(
        proc.dispatch(SYS_OPENAT, [-100i64 as u64, 0x1000, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EACCES)
    );

    // Opening with O_RDONLY (0) succeeds
    let fd = match proc.dispatch(SYS_OPENAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) => fd as u64,
        other => panic!("expected fd, got {other:?}"),
    };

    // fstat reports 256 bytes size
    assert_eq!(
        proc.dispatch(SYS_FSTAT, [fd, 0x1500, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut size_bytes = [0u8; 8];
    mem.read_bytes(0x1500 + 48, &mut size_bytes).unwrap();
    assert_eq!(i64::from_le_bytes(size_bytes), 256);

    // read 256 bytes
    let read_n = proc.dispatch(SYS_READ, [fd, 0x1100, 512, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(read_n, Outcome::Return(256));
    let mut buf = vec![0u8; 256];
    mem.read_bytes(0x1100, &mut buf).unwrap();
    assert_eq!(buf, fake_auxv);

    // second read is at EOF
    assert_eq!(
        proc.dispatch(SYS_READ, [fd, 0x1100, 512, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // lseek back to start
    assert_eq!(
        proc.dispatch(SYS_LSEEK, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // read again succeeds
    assert_eq!(
        proc.dispatch(SYS_READ, [fd, 0x1100, 10, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(10)
    );
}

#[test]
fn ephemeral_scratch_vfs_supports_tmpfile_unlink_and_reclaims_memory() {
    use super::syscalls::{
        EBADF, ENOENT, Outcome, Process, SYS_CLOSE, SYS_LSEEK, SYS_OPENAT, SYS_READ, SYS_UNLINKAT, SYS_WRITE,
    };
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    mem.write_bytes(0x1000, b"/tmp/probe_temp.txt\0").unwrap();

    // 1. openat O_CREAT | O_RDWR (0x42)
    let fd = match proc.dispatch(
        SYS_OPENAT,
        [-100i64 as u64, 0x1000, 0o102, 0o666, 0, 0],
        &mut mem,
        &mut out,
    ) {
        Outcome::Return(fd) => fd as u64,
        other => panic!("expected fd, got {other:?}"),
    };

    // 2. write data
    let payload = b"ephemeral scratch buffer test";
    mem.write_bytes(0x1200, payload).unwrap();
    assert_eq!(
        proc.dispatch(
            SYS_WRITE,
            [fd, 0x1200, payload.len() as u64, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(payload.len() as i64)
    );

    // 3. unlinkat while open (POSIX tmpfile pattern)
    assert_eq!(
        proc.dispatch(SYS_UNLINKAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Path lookup now fails ENOENT
    assert_eq!(
        proc.dispatch(SYS_OPENAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );

    // 4. Descriptor is STILL open, readable, seekable
    assert_eq!(
        proc.dispatch(SYS_LSEEK, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut readback = vec![0u8; payload.len()];
    assert_eq!(
        proc.dispatch(
            SYS_READ,
            [fd, 0x1400, payload.len() as u64, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(payload.len() as i64)
    );
    mem.read_bytes(0x1400, &mut readback).unwrap();
    assert_eq!(readback, payload);

    // 5. Close reclaims inode
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Reading closed fd fails EBADF
    assert_eq!(
        proc.dispatch(SYS_READ, [fd, 0x1400, 10, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
}

#[test]
fn path_traversal_outside_sandbox_is_rejected_with_enoent() {
    use super::syscalls::{ENOENT, Outcome, Process, SYS_NEWFSTATAT, SYS_OPENAT, SYS_UNLINKAT};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    let outside_paths: [&[u8]; 4] = [
        b"/tmp/../etc/passwd\0",
        b"/tmp/../../var/log\0",
        b"/etc/shadow\0",
        b"../secret.txt\0",
    ];

    for path in outside_paths {
        mem.write_bytes(0x1000, path).unwrap();
        assert_eq!(
            proc.dispatch(SYS_OPENAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-ENOENT)
        );
        assert_eq!(
            proc.dispatch(
                SYS_NEWFSTATAT,
                [-100i64 as u64, 0x1000, 0x1500, 0, 0, 0],
                &mut mem,
                &mut out
            ),
            Outcome::Return(-ENOENT)
        );
        assert_eq!(
            proc.dispatch(SYS_UNLINKAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-ENOENT)
        );
    }
}

#[test]
fn sandboxed_stdin_returns_eof_by_default_and_reads_provided_data() {
    use super::runner::run_with_stdin;
    // Assembly:
    // read(0, sp, 16):
    //   mov x0, #0
    //   mov x1, sp
    //   mov x2, #16
    //   mov x8, #63 (read)
    //   svc #0
    // exit(x0):
    //   mov x8, #93
    //   svc #0
    let code = [
        0xD280_0000, // mov x0, #0
        0x9100_03E1, // mov x1, sp
        0xD280_0202, // mov x2, #16
        0xD280_07E8, // mov x8, #63
        0xD400_0001, // svc #0
        0xD280_0BA8, // mov x8, #93
        0xD400_0001, // svc #0
    ];
    let elf = tiny_elf(&code);
    let opts = Options::default();
    let mut cap = Capture::default();

    // Default: no stdin -> read returns 0 (EOF) -> exit(0)
    let r = run_with_stdin(&elf, &["test".into()], &opts, &[], &mut cap, &mut |_| {});
    assert_eq!(r.stop, Stop::Exited(0));

    // With stdin -> read returns 16 -> exit(16)
    let r2 = run_with_stdin(
        &elf,
        &["test".into()],
        &opts,
        b"hello 16-byte!!\n",
        &mut cap,
        &mut |_| {},
    );
    assert_eq!(r2.stop, Stop::Exited(16));
}

#[test]
fn run_elf_cli_double_dash_argument_handling() {
    use super::runner::cli;
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/args.elf").to_string();

    // ounce-core run-elf -- <elf>
    assert_eq!(cli(&["--".into(), fixture.clone()]), 1);

    // ounce-core run-elf -- <elf> arg1 arg2
    assert_eq!(cli(&["--".into(), fixture, "a".into(), "b".into()]), 3);

    // ounce-core run-elf -- (no elf) exits 2
    assert_eq!(cli(&["--".into()]), 2);
}

#[test]
fn getrandom_is_deterministic_validated_and_capped() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut run = |deterministic: bool| {
        let mut p = if deterministic {
            Process::new_deterministic(0x10_0000)
        } else {
            Process::new(0x10_0000)
        };
        assert_eq!(
            p.dispatch(278, [0x1000, 16, 4, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(16)
        );
        let mut b = [0u8; 16];
        mem.read_bytes(0x1000, &mut b).unwrap();
        b
    };
    let (a, b) = (run(true), run(true));
    assert_eq!(a, b, "fixed seed under --deterministic: identical bytes every run");
    assert!(a.iter().any(|&x| x != 0));
    assert_ne!(run(false), run(false), "without --deterministic the stream varies");
    let mut p = Process::new(0x10_0000);
    for flags in [0, 1, 2, 4, 7] {
        assert_eq!(
            p.dispatch(278, [0x1000, 8, flags, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(8)
        );
    }
    assert_eq!(
        p.dispatch(278, [0x1000, 8, 8, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        p.dispatch(278, [0x9000_0000, 8, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        p.dispatch(278, [0x1000, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(256)
    );
}

/// `--root=DIR`: guest paths outside the scratch area name files under DIR, read-only, and nothing outside DIR
/// (lexical `..` stops at the root; a symlink that leads out is refused).
#[test]
#[allow(non_snake_case)]
fn host_root_exposes_a_read_only_folder_and_nothing_outside_it() {
    use super::syscalls::{EINVAL, EISDIR, ENOTDIR, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let (OPENAT, READ, LSEEK, PREAD64, NEWFSTATAT, GETDENTS64) = (56u64, 63u64, 62u64, 67u64, 79u64, 61u64);
    let (O_WRONLY, O_CREAT, O_DIRECTORY) = (1u64, 0o100u64, 0o40000u64);
    let (ENOENT, EROFS) = (2i64, 30i64);
    let base = std::env::temp_dir().join(format!("ounce_root_test_{}", std::process::id()));
    let (root, outside) = (base.join("root"), base.join("outside"));
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(root.join("etc/motd"), b"hello from the host\n").unwrap();
    std::fs::write(root.join("data/n.bin"), [1u8, 2, 3, 4, 5]).unwrap();
    std::fs::write(outside.join("secret"), b"must not be readable").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("secret"), root.join("escape")).unwrap();

    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x10000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let path = |mem: &mut Memory, p: &str| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        0x10000u64
    };
    let mut proc = Process::new(0x1000);
    let p = path(&mut mem, "/etc/motd");
    assert_eq!(
        proc.dispatch(OPENAT, [AT_FDCWD, p, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT),
        "no root: host files stay hidden"
    );

    proc.set_host_root(&root).unwrap();
    let open = |proc: &mut Process, mem: &mut Memory, out: &mut Capture, p: &str, flags: u64| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        match proc.dispatch(OPENAT, [AT_FDCWD, 0x10000, flags, 0o644, 0, 0], mem, out) {
            Outcome::Return(v) => v,
            other => panic!("{p}: {other:?}"),
        }
    };
    let fd = open(&mut proc, &mut mem, &mut out, "/etc/motd", 0) as u64;
    assert!(fd >= 3);
    // arm64 O_DIRECTORY (0o40000) on a file is ENOTDIR (even with O_WRONLY); 0o200000 is arm64's O_DIRECT, which opens it
    assert_eq!(open(&mut proc, &mut mem, &mut out, "/etc/motd", O_DIRECTORY), -ENOTDIR);
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/etc/motd", O_WRONLY | O_DIRECTORY),
        -ENOTDIR
    );
    assert_eq!(
        open(
            &mut proc,
            &mut mem,
            &mut out,
            "/etc/new",
            O_WRONLY | O_CREAT | O_DIRECTORY
        ),
        -EINVAL
    );
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/data", O_WRONLY | O_DIRECTORY),
        -EISDIR
    );
    assert!(open(&mut proc, &mut mem, &mut out, "/etc/motd", 0o200000) >= 3);
    assert_eq!(
        proc.dispatch(READ, [fd, 0x11000, 64, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(20)
    );
    let mut got = [0u8; 20];
    mem.read_bytes(0x11000, &mut got).unwrap();
    assert_eq!(&got, b"hello from the host\n");
    assert_eq!(
        proc.dispatch(LSEEK, [fd, 0, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(20),
        "SEEK_END"
    );
    assert_eq!(
        proc.dispatch(PREAD64, [fd, 0x11000, 4, 6, 0, 0], &mut mem, &mut out),
        Outcome::Return(4)
    );
    mem.read_bytes(0x11000, &mut got[..4]).unwrap();
    assert_eq!(&got[..4], b"from");
    // relative to the root (the guest's working directory is /), and `..` cannot climb above it
    for p in ["etc/motd", "/etc/../etc/motd", "/../../../etc/motd"] {
        assert!(open(&mut proc, &mut mem, &mut out, p, 0) >= 3, "{p}");
    }
    // read-only, nothing created, nothing outside, nothing missing
    assert_eq!(open(&mut proc, &mut mem, &mut out, "/etc/motd", O_WRONLY), -EROFS);
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/etc/new", O_WRONLY | O_CREAT),
        -EROFS
    );
    assert_eq!(open(&mut proc, &mut mem, &mut out, "/nope", 0), -ENOENT);
    #[cfg(unix)]
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/escape", 0),
        -ENOENT,
        "a symlink out of the root is refused"
    );
    // stat by path: a 5-byte regular file and a directory
    let p = path(&mut mem, "/data/n.bin");
    assert_eq!(
        proc.dispatch(NEWFSTATAT, [AT_FDCWD, p, 0x12000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        (
            mem.read_u32(0x12010).unwrap() & 0o170000,
            mem.read_u64(0x12030).unwrap()
        ),
        (0o100000, 5)
    );
    let p = path(&mut mem, "/data");
    assert_eq!(
        proc.dispatch(NEWFSTATAT, [AT_FDCWD, p, 0x12000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(0x12010).unwrap() & 0o170000, 0o040000);
    // getdents64 lists the directory: linux_dirent64 records (d_ino, d_off, d_reclen, d_type, name)
    let dfd = open(&mut proc, &mut mem, &mut out, "/data", O_DIRECTORY) as u64;
    let Outcome::Return(n) = proc.dispatch(GETDENTS64, [dfd, 0x13000, 4096, 0, 0, 0], &mut mem, &mut out) else {
        panic!()
    };
    let mut names = Vec::new();
    let mut off = 0u64;
    while off < n as u64 {
        let reclen = mem.read_u16(0x13000 + off + 16).unwrap() as u64;
        let mut name = Vec::new();
        let mut i = 19;
        while let Ok(c) = mem.read_u8(0x13000 + off + i) {
            if c == 0 {
                break;
            }
            name.push(c);
            i += 1;
        }
        names.push(String::from_utf8(name).unwrap());
        off += reclen;
    }
    names.sort();
    assert_eq!(names, [".", "..", "n.bin"]);
    assert_eq!(
        proc.dispatch(GETDENTS64, [dfd, 0x13000, 4096, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0),
        "then end of directory"
    );
    // the scratch area is unchanged: /tmp stays writable
    assert!(open(&mut proc, &mut mem, &mut out, "/tmp/x", O_WRONLY | O_CREAT) >= 3);
    std::fs::remove_dir_all(&base).unwrap();
}

/// `Options::root` reaches the guest: a program reads a host file by its guest path, on every engine.
/// `--root` reads each opened host file in full, so open host files share one memory budget: past it `openat`
/// is `ENOMEM`, and closing a descriptor gives its bytes back. Files over 256 MiB are `EFBIG` on open and are
/// refused as a program interpreter before being read.
#[test]
#[allow(non_snake_case)]
fn root_host_files_share_a_memory_budget() {
    use super::syscalls::{ENOMEM, Outcome, Process, read_under_root};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let (OPENAT, CLOSE) = (56u64, 57u64);
    let EFBIG = 27i64;
    let root = std::env::temp_dir().join(format!("ounce_root_budget_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("blob"), [7u8; 100]).unwrap();
    let big = std::fs::File::create(root.join("huge")).unwrap();
    big.set_len((256 << 20) + 1).unwrap(); // sparse: no disk or memory is used
    drop(big);

    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x10000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut proc = Process::new(0x1000);
    proc.set_host_root(&root).unwrap();
    proc.set_host_files_limit(250);
    let mut open = |proc: &mut Process, p: &str| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        match proc.dispatch(OPENAT, [AT_FDCWD, 0x10000, 0, 0, 0, 0], &mut mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{p}: {other:?}"),
        }
    };
    let a = open(&mut proc, "/blob");
    let b = open(&mut proc, "/blob");
    assert!(a >= 3 && b > a, "{a} {b}");
    assert_eq!(
        open(&mut proc, "/blob"),
        -ENOMEM,
        "a third 100-byte copy passes the 250-byte budget"
    );
    assert_eq!(open(&mut proc, "/huge"), -EFBIG);
    let mut mem2 = Memory::new();
    assert_eq!(
        proc.dispatch(CLOSE, [a as u64, 0, 0, 0, 0, 0], &mut mem2, &mut Capture::default()),
        Outcome::Return(0)
    );
    assert!(open(&mut proc, "/blob") >= 3, "closing a descriptor frees its bytes");
    let e = read_under_root(&root, "/huge").unwrap_err();
    assert!(e.to_string().contains("larger than 256 MiB"), "{e}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn run_elf_root_option_lets_a_guest_read_host_files() {
    let dir = std::env::temp_dir().join(format!("ounce_readfile_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    std::fs::write(dir.join("conf/app.cfg"), "answer = 42\n").unwrap();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let argv = ["readfile".to_string(), "/conf/app.cfg".to_string()];
        let r = run(READFILE, &argv, &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(String::from_utf8_lossy(&cap.out), "answer = 42\n");
    }
    // without a root the same path does not exist
    let (r, out) = go(READFILE, &["readfile", "/conf/app.cfg"], CpuTier::Tier3);
    assert_eq!((r.stop, out.as_str()), (Stop::Exited(1), "open failed: -2\n"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `--root` and no environment passed in: a fixed `PATH`, and on a tree without a passwd file `HOME=/tmp`, the
/// same under `--deterministic`. An environment that is passed in arrives as it is.
#[test]
fn a_root_run_with_no_environment_gets_a_path_and_a_home_on_every_tier() {
    let root = std::env::temp_dir().join(format!("ounce_rootenv_{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    const DEFAULTS: &str =
        "env: PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nenv: HOME=/tmp\ncwd: /\n";
    for tier in TIERS {
        for (deterministic, envp, expected) in [
            (false, vec![], DEFAULTS),
            (true, vec![], DEFAULTS),
            (false, vec!["A=1".to_string()], "env: A=1\ncwd: /\n"),
        ] {
            let opts = Options {
                tier,
                deterministic,
                envp,
                root: Some(root.clone()),
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(ENVCWD, &["envcwd".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
            assert_eq!(String::from_utf8_lossy(&cap.out), expected, "{tier:?}");
        }
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `HOME` is the home directory that the tree's passwd gives the guest's uid, so that it agrees with `getpwuid`.
/// Without one, it is `/tmp`.
#[test]
fn a_root_run_takes_home_from_the_trees_entry_for_the_guests_uid_on_every_tier() {
    let root = std::env::temp_dir().join(format!("ounce_roothome_{}", std::process::id()));
    std::fs::create_dir_all(root.join("etc")).unwrap();
    for (case, (passwd, home)) in [
        // the first entry counts, as for `getpwuid`; a comment is not one
        (
            "root:x:0:0:root:/root:/bin/sh\n#old:x:1000:1000::/old:/bin/sh\ndev:x:1000:1000::/home/dev:/bin/sh\n\
             later:x:1000:1000::/later:/bin/sh\n",
            "/home/dev",
        ),
        // an empty home, a line that ends before it, and no entry for the uid
        ("dev:x:1000:1000:::/bin/sh\n", "/tmp"),
        ("dev:x:1000:1000:\n", "/tmp"),
        ("other:x:405:1000::/home/other:/bin/sh\n", "/tmp"),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(root.join("etc/passwd"), passwd).unwrap();
        let expected = format!(
            "env: PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\nenv: HOME={home}\ncwd: /\n"
        );
        for tier in TIERS {
            for deterministic in [false, true] {
                let opts = Options {
                    tier,
                    deterministic,
                    root: Some(root.clone()),
                    ..Options::default()
                };
                let mut cap = Capture::default();
                let r = run(ENVCWD, &["envcwd".into()], &opts, &mut cap, &mut |_| {});
                assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
                assert_eq!(String::from_utf8_lossy(&cap.out), expected, "{tier:?} case {case}");
            }
        }
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `--root` and no environment passed in, on a tree with no entry for the guest's ids: the guest reads a passwd
/// and a group file that have one, also after `execve`. The host files stay as they were.
#[test]
fn a_root_without_the_guests_ids_shows_a_user_and_a_group_for_them_on_every_tier() {
    let dir = std::env::temp_dir().join(format!("ounce_rootuser_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("etc")).unwrap();
    write_exec(&dir, "readfile", READFILE);
    // 1000 is there, but never as the id looked for; the last line has no newline
    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\n#old:x:1000:1000::/:\nother:x:405:1000:1000:/:/bin/sh";
    const GROUP: &str = "root:x:0:1000\n";
    let write = |passwd: &str, group: &str| {
        std::fs::write(dir.join("etc/passwd"), passwd).unwrap();
        std::fs::write(dir.join("etc/group"), group).unwrap();
    };
    let read = |tier: CpuTier, path: &str, envp: &[&str]| {
        let opts = Options {
            tier,
            envp: envp.iter().map(|s| s.to_string()).collect(),
            root: Some(dir.clone()),
            ..Options::default()
        };
        let argv = ["readfile".to_string(), path.to_string()];
        let mut cap = Capture::default();
        let r = run(READFILE, &argv, &opts, &mut cap, &mut |_| {});
        let out = String::from_utf8_lossy(&cap.out).into_owned();
        // a program started by `execve` sees the same
        let mut cap = Capture::default();
        let elf = exec_guest("/readfile", &["readfile", path]);
        let execed = run(&elf, &["exec".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(execed.stop, r.stop, "{tier:?} {path}");
        assert_eq!(String::from_utf8_lossy(&cap.out), out, "{tier:?} {path}");
        (r.stop, out)
    };
    let ok = |text: &str| (Stop::Exited(0), text.to_string());
    for tier in TIERS {
        write(PASSWD, GROUP);
        let added = format!("{PASSWD}\nounce:x:1000:1000:ounce:/tmp:/bin/sh\n");
        assert_eq!(read(tier, "/etc/passwd", &[]), ok(&added), "{tier:?}");
        assert_eq!(
            read(tier, "/etc/group", &[]),
            ok(&format!("{GROUP}ounce:x:1000:\n")),
            "{tier:?}"
        );
        // with an environment passed in the tree is shown as it is
        assert_eq!(read(tier, "/etc/passwd", &["A=1"]), ok(PASSWD), "{tier:?}");
        assert_eq!(read(tier, "/etc/group", &["A=1"]), ok(GROUP), "{tier:?}");
        // and nothing wrote to the host files
        assert_eq!(std::fs::read_to_string(dir.join("etc/passwd")).unwrap(), PASSWD);
        assert_eq!(std::fs::read_to_string(dir.join("etc/group")).unwrap(), GROUP);
        // entries that are there already are left alone
        let (mine, ours) = ("me:x:1000:1000::/home/me:/bin/sh\n", "users:x:1000:\n");
        write(mine, ours);
        assert_eq!(read(tier, "/etc/passwd", &[]), ok(mine), "{tier:?}");
        assert_eq!(read(tier, "/etc/group", &[]), ok(ours), "{tier:?}");
    }
    // a tree without the files gets none
    std::fs::remove_dir_all(dir.join("etc")).unwrap();
    let missing = (Stop::Exited(1), "open failed: -2\n".to_string());
    assert_eq!(read(CpuTier::Tier3, "/etc/passwd", &[]), missing);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A passwd file with an added entry has one size, by path (`newfstatat`, `statx`, also through a link), by
/// descriptor and by what a read returns.
#[test]
fn a_passwd_file_with_an_added_entry_has_the_size_the_guest_reads_from_it() {
    use super::syscalls::{Outcome, Process, SYS_FSTAT, SYS_NEWFSTATAT, SYS_OPENAT, SYS_READ};
    use crate::mmu::{Memory, Permission};
    const SYS_STATX: u64 = 291;
    const AT_FDCWD: u64 = -100i64 as u64;
    const HOST: &str = "root:x:0:0:root:/root:/bin/sh\n";
    let dir = std::env::temp_dir().join(format!("ounce_passwdsize_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("etc")).unwrap();
    std::fs::write(dir.join("etc/passwd"), HOST).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", dir.join("link")).unwrap();
    let paths: &[&str] = if cfg!(unix) {
        &["/etc/passwd", "/link"]
    } else {
        &["/etc/passwd"]
    };
    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    proc.add_guest_user();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut Capture::default()) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    for (fd, path) in (3..).zip(paths) {
        mem.write_bytes(0x1000, format!("{path}\0").as_bytes()).unwrap();
        assert_eq!(call(SYS_OPENAT, [AT_FDCWD, 0x1000, 0, 0, 0, 0], &mut mem), fd);
        let read = call(SYS_READ, [fd as u64, 0x2000, 0x1000, 0, 0, 0], &mut mem) as u64;
        assert!(read > HOST.len() as u64, "{path}: {read}");
        assert_eq!(call(SYS_FSTAT, [fd as u64, 0x3000, 0, 0, 0, 0], &mut mem), 0);
        assert_eq!(mem.read_u64(0x3000 + 48).unwrap(), read, "{path}: fstat");
        assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, 0x1000, 0x3000, 0, 0, 0], &mut mem), 0);
        assert_eq!(mem.read_u64(0x3000 + 48).unwrap(), read, "{path}: newfstatat");
        assert_eq!(call(SYS_STATX, [AT_FDCWD, 0x1000, 0, 0x7ff, 0x3000, 0], &mut mem), 0);
        assert_eq!(mem.read_u64(0x3000 + 40).unwrap(), read, "{path}: statx");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A static PIE (ET_DYN without PT_INTERP) is placed at a load base and runs there.
#[test]
fn pie_executables_load_at_a_base_address() {
    for t in TIERS {
        let (r, out) = go(PIE, &["pie"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{t:?}: {r:?}");
        assert_eq!(out, "pie runs at its load base\n");
    }
}

/// PT_INTERP: the interpreter comes from `--root`, runs first at its own base with AT_BASE, AT_ENTRY and AT_PHDR
/// set, and jumps to the main program, as ld.so does.
#[test]
fn an_interpreter_from_the_root_starts_first_and_jumps_to_main() {
    let dir = std::env::temp_dir().join(format!("ounce_interp_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/fake-ld.so"), FAKELD).unwrap();
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(dir.clone()),
            ..Options::default()
        };
        let r = run(DYNMAIN, &["dynmain".to_string()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "ld: running at AT_BASE\nld: AT_ENTRY and AT_PHDR set\nmain: reached through the interpreter\n"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Without `--root` a dynamic executable cannot be started; the diagnosis names the interpreter it needs.
#[test]
fn a_dynamic_executable_without_root_names_its_interpreter() {
    let (r, _) = go(DYNMAIN, &["dynmain"], CpuTier::Tier3);
    let Stop::Failed { diagnosis, status } = r.stop else {
        panic!("{r:?}")
    };
    assert_eq!(status, 72);
    assert!(
        diagnosis.contains("/lib/fake-ld.so") && diagnosis.contains("--root"),
        "{diagnosis}"
    );
}

/// The guest is an unprivileged user with no network: it may only "change" to its own ids, it has no supplementary
/// groups, `socket` makes an `AF_UNIX` stream socket and fails for `AF_INET6` as for an unsupported family, and
/// `sendfile` is EINVAL so callers copy with read/write.
#[test]
fn identity_socket_and_sendfile_answers() {
    use super::syscalls::{EAFNOSUPPORT, EINVAL, EPERM, GID, Outcome, Process, UID};
    use crate::mmu::Memory;
    let (mut proc, mut mem, mut out) = (Process::new(0x1000), Memory::new(), Capture::default());
    let mut call = |nr: u64, a: [u64; 6]| proc.dispatch(nr, a, &mut mem, &mut out);
    let keep = u32::MAX as u64;
    assert_eq!(call(146, [UID, 0, 0, 0, 0, 0]), Outcome::Return(0), "setuid to self");
    assert_eq!(call(146, [0, 0, 0, 0, 0, 0]), Outcome::Return(-EPERM), "setuid(0)");
    assert_eq!(call(144, [GID, 0, 0, 0, 0, 0]), Outcome::Return(0), "setgid to self");
    assert_eq!(
        call(147, [keep, UID, keep, 0, 0, 0]),
        Outcome::Return(0),
        "setresuid keeping two"
    );
    assert_eq!(
        call(149, [GID, 0, GID, 0, 0, 0]),
        Outcome::Return(-EPERM),
        "setresgid to root"
    );
    assert_eq!(call(158, [0, 0, 0, 0, 0, 0]), Outcome::Return(0), "getgroups: none");
    assert_eq!(
        call(198, [10, 0x80001, 0, 0, 0, 0]),
        Outcome::Return(-EAFNOSUPPORT),
        "socket(AF_INET6)"
    );
    assert_eq!(
        call(198, [1, 0x80001, 0, 0, 0, 0]),
        Outcome::Return(3),
        "socket(AF_UNIX)"
    );
    assert_eq!(call(57, [3, 0, 0, 0, 0, 0]), Outcome::Return(0), "close it again");
    // sendfile from the terminal (not a file) is EINVAL; from a descriptor that is not open it is EBADF
    assert_eq!(
        call(71, [1, 0, 0, 1 << 24, 0, 0]),
        Outcome::Return(-EINVAL),
        "sendfile from stdin"
    );
    assert_eq!(
        call(71, [1, 3, 0, 1 << 24, 0, 0]),
        Outcome::Return(-9),
        "sendfile from a closed fd"
    );
}

/// `sendfile` between scratch files, one check per case, each compared with what the Apple M3 (an arm64 Linux
/// container) printed for the same call: the numbers below are from that run.
#[test]
fn sendfile_between_files_matches_the_chip() {
    use super::syscalls::{EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;
    let open = |proc: &mut Process, mem: &mut Memory, path: &[u8], flags: u64| {
        mem.write_bytes(0x1000, path).unwrap();
        let Outcome::Return(fd) =
            proc.dispatch(56, [at_fdcwd, 0x1000, flags, 0o600, 0, 0], mem, &mut Capture::default())
        else {
            panic!("open");
        };
        assert!(fd >= 0, "open {path:?}");
        fd as u64
    };
    let src = open(&mut proc, &mut mem, b"/tmp/sfa\0", 0o102);
    let dst = open(&mut proc, &mut mem, b"/tmp/sfo\0", 0o102);
    let appender = open(&mut proc, &mut mem, b"/tmp/sfp\0", 0o102 | 0o2000);
    let read_only = open(&mut proc, &mut mem, b"/tmp/sfa\0", 0);
    let dir = open(&mut proc, &mut mem, b"/tmp\0", 0);
    mem.write_bytes(0x2000, b"0123456789abcdef").unwrap();
    assert_eq!(
        proc.dispatch(64, [src, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(16)
    );
    // explicit offset 4, count past the end: 12 bytes, offset moves to 16, the input position is untouched
    mem.write_u64(0x2100, 4).unwrap();
    assert_eq!(
        proc.dispatch(71, [dst, src, 0x2100, 100, 0, 0], &mut mem, &mut out),
        Outcome::Return(12)
    );
    assert_eq!(mem.read_u64(0x2100).unwrap(), 16);
    proc.dispatch(62, [dst, 0, 0, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(
        proc.dispatch(63, [dst, 0x2200, 39, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(12)
    );
    let mut got = [0u8; 12];
    mem.read_bytes(0x2200, &mut got).unwrap();
    assert_eq!(&got, b"456789abcdef");
    // no offset: both positions move (input 2 to 7, output end 12 to 17)
    proc.dispatch(62, [src, 2, 0, 0, 0, 0], &mut mem, &mut out);
    proc.dispatch(62, [dst, 0, 2, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(
        proc.dispatch(71, [dst, src, 0, 5, 0, 0], &mut mem, &mut out),
        Outcome::Return(5)
    );
    assert_eq!(
        proc.dispatch(62, [src, 0, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(7)
    );
    assert_eq!(
        proc.dispatch(62, [dst, 0, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(17)
    );
    // the same file as input and output, overlapping, is allowed
    mem.write_u64(0x2100, 0).unwrap();
    proc.dispatch(62, [src, 2, 0, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(
        proc.dispatch(71, [src, src, 0x2100, 6, 0, 0], &mut mem, &mut out),
        Outcome::Return(6)
    );
    // append-mode output, directory input: EINVAL; read-only output, bad descriptors: EBADF
    mem.write_u64(0x2100, 0).unwrap();
    assert_eq!(
        proc.dispatch(71, [appender, src, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(71, [dst, dir, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(71, [read_only, src, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-9)
    );
    assert_eq!(
        proc.dispatch(71, [dst, 99, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-9)
    );
    assert_eq!(
        proc.dispatch(71, [99, src, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-9)
    );
    // offset past the end copies nothing and leaves the offset alone; count 0 is 0; a negative offset is EINVAL
    mem.write_u64(0x2100, 100).unwrap();
    assert_eq!(
        proc.dispatch(71, [dst, src, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(0x2100).unwrap(), 100);
    mem.write_u64(0x2100, 0).unwrap();
    assert_eq!(
        proc.dispatch(71, [dst, src, 0x2100, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.write_u64(0x2100, u64::MAX).unwrap();
    assert_eq!(
        proc.dispatch(71, [dst, src, 0x2100, 3, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
}

#[test]
fn wait4_reaps_an_exited_child_and_blocks_while_it_runs() {
    use super::syscalls::{ECHILD, EINVAL, Outcome, Process, SYS_WAIT4, WNOHANG};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let any = -1i64 as u64;
    let mut wait = |proc: &mut Process, pid: u64, options: u32, mem: &mut Memory| {
        proc.dispatch(
            SYS_WAIT4,
            [pid, 0x1000, u64::from(options), 0x2000, 0, 0],
            mem,
            &mut out,
        )
    };

    // no children: ECHILD, before any blocking
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::Return(-ECHILD));
    proc.add_child(7, 17);
    // a child that still runs: the thread must wait, unless WNOHANG
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::WaitForChild);
    assert_eq!(wait(&mut proc, 7, WNOHANG, &mut mem), Outcome::Return(0));
    // a pid that is not a child of this process
    assert_eq!(wait(&mut proc, 8, 0, &mut mem), Outcome::Return(-ECHILD));
    // unknown option bits
    assert_eq!(wait(&mut proc, any, 0x10, &mut mem), Outcome::Return(-EINVAL));

    // the raw Linux wait status a normal exit records: exit code << 8
    proc.record_child_exit(7, 42 << 8);
    assert_eq!(wait(&mut proc, 7, 0, &mut mem), Outcome::Return(7));
    // wait4 writes the recorded status unchanged; rusage is zeroed
    assert_eq!(mem.read_u32(0x1000).unwrap(), 42 << 8);
    assert_eq!(mem.read_u64(0x2000).unwrap(), 0);
    // reaped once: the child is gone
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::Return(-ECHILD));
}

/// `waitid` shares the child table with `wait4`: it fills a real 128-byte `siginfo`, `WNOWAIT` leaves the
/// child for a later `wait4`, `WNOHANG` returns 0 (and zeroes the siginfo) while the child runs, and a bad
/// `infop` is `EFAULT` after the reap, as on Linux.
#[test]
fn waitid_reports_a_child_with_a_siginfo_and_wnohang_does_not_block() {
    use super::syscalls::{ECHILD, EFAULT, EINVAL, Outcome, Process, SYS_WAIT4, SYS_WAITID, WEXITED, WNOHANG, WNOWAIT};
    use crate::mmu::{Memory, Permission};
    const P_ALL: u64 = 0;
    const P_PID: u64 = 1;
    const P_PGID: u64 = 2;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    // one page for wait4's status, one for the siginfo; 0x9000 stays unmapped
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut out4 = Capture::default();
    let info = 0x2000u64;
    let mut waitid = |proc: &mut Process, idtype: u64, id: u64, infop: u64, options: u32, mem: &mut Memory| {
        proc.dispatch(SYS_WAITID, [idtype, id, infop, u64::from(options), 0, 0], mem, &mut out)
    };
    let mut wait4 = |proc: &mut Process, pid: u64, mem: &mut Memory| {
        proc.dispatch(SYS_WAIT4, [pid, 0x1000, 0, 0, 0, 0], mem, &mut out4)
    };

    // no children: ECHILD
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, info, WEXITED, &mut mem),
        Outcome::Return(-ECHILD)
    );
    // at least one event to wait for is required, and unknown option bits or id types are EINVAL
    assert_eq!(waitid(&mut proc, P_ALL, 0, info, 0, &mut mem), Outcome::Return(-EINVAL));
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, info, WEXITED | 0x10, &mut mem),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        waitid(&mut proc, 9, 0, info, WEXITED, &mut mem),
        Outcome::Return(-EINVAL)
    );
    // Linux checks id before children: P_PID needs a positive id and P_PGID/P_PIDFD a non-negative
    // one, so a bad id is EINVAL even with no children at all (not ECHILD)
    for (idtype, id) in [
        (P_PID, 0),
        (P_PID, u64::from(u32::MAX)),
        (P_PGID, u64::from(u32::MAX)),
        (3, u64::from(u32::MAX)),
    ] {
        assert_eq!(
            waitid(&mut proc, idtype, id, info, WEXITED, &mut mem),
            Outcome::Return(-EINVAL)
        );
    }

    proc.add_child(7, 17);
    // a child that still runs: WNOHANG returns 0 at once and zeroes the siginfo
    mem.write_u32(info, 0xffff_ffff).unwrap();
    assert_eq!(
        waitid(&mut proc, P_PID, 7, info, WEXITED | WNOHANG, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info).unwrap(), 0);
    // without WNOHANG the thread must wait; a pid that is not a child is ECHILD
    assert_eq!(
        waitid(&mut proc, P_PID, 7, info, WEXITED, &mut mem),
        Outcome::WaitForChild
    );
    assert_eq!(
        waitid(&mut proc, P_PID, 8, info, WEXITED | WNOHANG, &mut mem),
        Outcome::Return(-ECHILD)
    );

    // the raw wait status of a normal exit (code << 8): CLD_EXITED with the exit code
    proc.record_child_exit(7, 42 << 8);
    // no stopped/continued state is modelled: a WSTOPPED-only (2) wait never reports the zombie
    assert_eq!(
        waitid(&mut proc, P_PID, 7, info, 2 | WNOHANG, &mut mem),
        Outcome::Return(0)
    );
    // WNOWAIT reports the child but leaves it waitable
    assert_eq!(
        waitid(&mut proc, P_PID, 7, info, WEXITED | WNOWAIT, &mut mem),
        Outcome::Return(0)
    );
    // a real siginfo: SIGCHLD, CLD_EXITED, the child's pid, uid 1000, status 42
    assert_eq!(mem.read_u32(info).unwrap(), 17);
    assert_eq!(mem.read_u32(info + 8).unwrap(), 1);
    assert_eq!(mem.read_u32(info + 16).unwrap(), 7);
    assert_eq!(mem.read_u32(info + 20).unwrap(), 1000);
    assert_eq!(mem.read_u32(info + 24).unwrap(), 42);
    // still there: wait4 reaps it
    assert_eq!(wait4(&mut proc, 7, &mut mem), Outcome::Return(7));
    assert_eq!(mem.read_u32(0x1000).unwrap(), 42 << 8);
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, info, WEXITED, &mut mem),
        Outcome::Return(-ECHILD)
    );

    // a second child, ended by SIGKILL (raw status 9): WNOHANG with a zombie still reports and reaps
    // it, as CLD_KILLED with the signal as si_status
    proc.add_child(9, 17);
    proc.record_child_exit(9, 9);
    assert_eq!(
        waitid(&mut proc, P_PGID, 0, info, WEXITED | WNOHANG, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info + 8).unwrap(), 2);
    assert_eq!(mem.read_u32(info + 16).unwrap(), 9);
    assert_eq!(mem.read_u32(info + 24).unwrap(), 9);
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, info, WEXITED, &mut mem),
        Outcome::Return(-ECHILD)
    );

    // an unwritable infop is EFAULT, and the child was reaped before the copyout
    proc.add_child(11, 17);
    proc.record_child_exit(11, 3);
    assert_eq!(
        waitid(&mut proc, P_PID, 11, 0x9000, WEXITED, &mut mem),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        waitid(&mut proc, P_PID, 11, info, WEXITED | WNOHANG, &mut mem),
        Outcome::Return(-ECHILD)
    );
}

/// Linux's `eligible_child` clone filter for plain `wait4`: a child cloned with an exit signal other
/// than `SIGCHLD` (0 included) is a "clone child" and is never reported without `__WCLONE`, even by
/// pid; its existence does not turn `ECHILD` into a block or a `WNOHANG` 0.
#[test]
fn wait4_without_clone_options_skips_clone_children() {
    use super::syscalls::{ECHILD, Outcome, Process, SYS_WAIT4, WNOHANG};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut wait = |proc: &mut Process, pid: u64, options: u32, mem: &mut Memory| {
        proc.dispatch(SYS_WAIT4, [pid, 0x1000, u64::from(options), 0, 0, 0], mem, &mut out)
    };
    let any = -1i64 as u64;

    // a clone child (exit signal SIGUSR1) that still runs is not a child plain wait4 can see: ECHILD,
    // not a block, and WNOHANG is ECHILD too, not 0
    proc.add_child(8, 10);
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::Return(-ECHILD));
    assert_eq!(wait(&mut proc, any, WNOHANG, &mut mem), Outcome::Return(-ECHILD));
    // nor by its pid
    assert_eq!(wait(&mut proc, 8, 0, &mut mem), Outcome::Return(-ECHILD));
    // a still-running normal child is eligible, so plain wait4 blocks (a clone zombie is ignored)
    proc.add_child(7, 17);
    proc.record_child_exit(8, 42 << 8);
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::WaitForChild);
    // the normal child exits: plain wait4 reaps it, the clone zombie stays
    proc.record_child_exit(7, 7 << 8);
    assert_eq!(wait(&mut proc, any, 0, &mut mem), Outcome::Return(7));
    assert_eq!(wait(&mut proc, any, WNOHANG, &mut mem), Outcome::Return(-ECHILD));
}

/// `__WCLONE` inverts the filter: only clone children (exit signal not `SIGCHLD`) are reported, and a
/// normal child is `ECHILD` to it. `__WALL` overrides it and reports both.
#[test]
fn wait4_wclone_reports_only_clone_children() {
    use super::syscalls::{ECHILD, Outcome, Process, SYS_WAIT4, WALL, WCLONE, WNOHANG};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut wait = |proc: &mut Process, options: u32, mem: &mut Memory| {
        proc.dispatch(
            SYS_WAIT4,
            [-1i64 as u64, 0x1000, u64::from(options), 0, 0, 0],
            mem,
            &mut out,
        )
    };

    // a normal child is invisible to __WCLONE, running or exited
    proc.add_child(7, 17);
    assert_eq!(wait(&mut proc, WCLONE, &mut mem), Outcome::Return(-ECHILD));
    proc.record_child_exit(7, 7 << 8);
    assert_eq!(wait(&mut proc, WCLONE | WNOHANG, &mut mem), Outcome::Return(-ECHILD));
    // __WALL beats __WCLONE: the normal child is reported
    assert_eq!(wait(&mut proc, WCLONE | WALL, &mut mem), Outcome::Return(7));

    // a clone child (exit signal 0) is __WCLONE's, and plain wait4 cannot see it
    proc.add_child(8, 0);
    proc.record_child_exit(8, 3 << 8);
    assert_eq!(wait(&mut proc, 0, &mut mem), Outcome::Return(-ECHILD));
    assert_eq!(wait(&mut proc, WCLONE, &mut mem), Outcome::Return(8));
    assert_eq!(mem.read_u32(0x1000).unwrap(), 3 << 8);
    assert_eq!(wait(&mut proc, WCLONE, &mut mem), Outcome::Return(-ECHILD));
}

/// `__WALL` reports every child, clone or not, in child-list order; it is also the only way one call
/// reaps both kinds.
#[test]
fn wait4_wall_reports_clone_and_normal_children() {
    use super::syscalls::{ECHILD, Outcome, Process, SYS_WAIT4, WALL};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut wait = |proc: &mut Process, mem: &mut Memory| {
        proc.dispatch(
            SYS_WAIT4,
            [-1i64 as u64, 0x1000, u64::from(WALL), 0, 0, 0],
            mem,
            &mut out,
        )
    };

    proc.add_child(7, 17);
    proc.add_child(8, 10);
    proc.record_child_exit(7, 1 << 8);
    proc.record_child_exit(8, 2 << 8);
    assert_eq!(wait(&mut proc, &mut mem), Outcome::Return(7));
    assert_eq!(mem.read_u32(0x1000).unwrap(), 1 << 8);
    assert_eq!(wait(&mut proc, &mut mem), Outcome::Return(8));
    assert_eq!(mem.read_u32(0x1000).unwrap(), 2 << 8);
    assert_eq!(wait(&mut proc, &mut mem), Outcome::Return(-ECHILD));
}

/// `waitid` shares `eligible_child`, so the clone filter applies to it too: `P_ALL` ignores the id but
/// does not report a clone child without `__WCLONE`, and an explicit `P_PID` naming it is `ECHILD` as
/// well. `__WCLONE` reports it (with its siginfo), leaving the normal child for a plain call.
#[test]
fn waitid_applies_the_clone_filter_even_for_p_all() {
    use super::syscalls::{ECHILD, Outcome, Process, SYS_WAITID, WALL, WCLONE, WEXITED};
    use crate::mmu::{Memory, Permission};
    const P_ALL: u64 = 0;
    const P_PID: u64 = 1;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let info = 0x1000u64;
    let mut waitid = |proc: &mut Process, idtype: u64, id: u64, options: u32, mem: &mut Memory| {
        proc.dispatch(SYS_WAITID, [idtype, id, info, u64::from(options), 0, 0], mem, &mut out)
    };

    // both children exited: a normal one and a clone one
    proc.add_child(7, 17);
    proc.add_child(8, 10);
    proc.record_child_exit(7, 7 << 8);
    proc.record_child_exit(8, 8 << 8);

    // P_ALL without __WCLONE only sees the normal child; the clone child is not even a child to block
    // on, so naming it explicitly is ECHILD too
    assert_eq!(waitid(&mut proc, P_ALL, 0, WEXITED, &mut mem), Outcome::Return(0));
    assert_eq!(mem.read_u32(info + 16).unwrap(), 7);
    assert_eq!(waitid(&mut proc, P_PID, 8, WEXITED, &mut mem), Outcome::Return(-ECHILD));
    // __WCLONE now reports the clone child, P_ALL or P_PID alike; __WALL would also see it
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, WEXITED | WCLONE, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info + 16).unwrap(), 8);
    assert_eq!(mem.read_u32(info + 24).unwrap(), 8);
    assert_eq!(waitid(&mut proc, P_ALL, 0, WEXITED, &mut mem), Outcome::Return(-ECHILD));

    // __WALL sees both kinds: a fresh pair, clone child first in the child list
    proc.add_child(9, 0);
    proc.add_child(10, 17);
    proc.record_child_exit(9, 9 << 8);
    proc.record_child_exit(10, 10 << 8);
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, WEXITED | WALL, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info + 16).unwrap(), 9);
    assert_eq!(
        waitid(&mut proc, P_ALL, 0, WEXITED | WALL, &mut mem),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(info + 16).unwrap(), 10);
}

/// `threads.elf`'s output: the race-free result is the same whatever the schedule. The expected
/// output is what the same ELF prints under `qemu-aarch64` on Linux.
const THREADS_OUTPUT: &str = "distinct tids\nparent settid ok\nwait on a changed word: EAGAIN\njoined\ncounter=200000\ntls ok\n\
                gettid ok\nwake with no waiters: 0\n";

/// Two guest threads from a raw `clone` (musl's pthread flags plus CLONE_CHILD_SETTID): futex hand-off, 200,000
/// racing LDXR/STXR increments, TLS and gettid per thread, and a join through CLONE_CHILD_CLEARTID. The expected
/// output is what the same ELF prints under `qemu-aarch64` on Linux.
#[test]
fn guest_threads_share_memory_block_on_futexes_and_join() {
    let want = THREADS_OUTPUT;
    for t in TIERS {
        let (r, out) = go(THREADS, &["threads"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{t:?}: {r:?}\n{out}");
        assert_eq!(out, want, "{t:?}");
    }
}

/// `--seed`: the seeded scheduler replays one interleaving exactly - two runs of the same seed give
/// the same output and the same instruction count - and a different seed interleaves differently
/// (the instruction count is the observable fingerprint), so dropping the seed on the way to the
/// scheduler fails here. The program's race-free result is unchanged, and the no-seed schedule stays
/// pinned by the test above.
#[test]
fn guest_threads_with_a_seed_replay_the_same_run() {
    let once = |t: CpuTier, seed: u64| {
        let argv = vec!["threads".to_string()];
        let mut cap = Capture::default();
        let opts = Options {
            tier: t,
            seed: Some(seed),
            ..Options::default()
        };
        let r = run(THREADS, &argv, &opts, &mut cap, &mut |_| {});
        (r, String::from_utf8_lossy(&cap.out).into_owned())
    };
    for t in TIERS {
        let (a, out_a) = once(t, 42);
        let (b, out_b) = once(t, 42);
        assert_eq!(a.stop, Stop::Exited(0), "{t:?}: {a:?}\n{out_a}");
        assert_eq!(out_a, THREADS_OUTPUT, "{t:?}");
        assert_eq!(out_a, out_b, "{t:?}: the same seed replays the same output");
        // Tier-4 instruction counts are not deterministic (docs/LIMITS.md), so the counts are only
        // compared on the engines that count exactly.
        if t != CpuTier::Tier4 {
            assert_eq!(
                a.instructions, b.instructions,
                "{t:?}: the same seed replays the same instruction count"
            );
            // A seed the runner never handed to the scheduler would leave both runs on the
            // creation-order schedule, with one instruction count.
            let (c, out_c) = once(t, 7);
            assert_eq!(out_c, THREADS_OUTPUT, "{t:?}");
            assert_ne!(
                a.instructions, c.instructions,
                "{t:?}: seeds 42 and 7 must interleave the racing threads differently"
            );
        }
    }
}

/// `statfs`/`fstatfs` fill arm64's 120-byte `struct statfs`: the scratch area is a tmpfs with its own limits and
/// live free space, `--root` a read-only file system of unknown type with no free space, `/proc/self/auxv` procfs
/// and standard output a devpts terminal.
#[test]
fn statfs_reports_scratch_limits_and_a_read_only_root() {
    use super::syscalls::{EBADF, EFAULT, ENOENT, Outcome, Process, SYS_FSTATFS, SYS_STATFS};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let base = std::env::temp_dir().join(format!("ounce_statfs_test_{}", std::process::id()));
    std::fs::create_dir_all(base.join("etc")).unwrap();
    std::fs::write(base.join("etc/hostname"), b"guest\n").unwrap();
    let mut proc = Process::new(0x1000);
    proc.set_host_root(&base).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    let path = |mem: &mut Memory, p: &str| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        0x10000
    };
    let words = |mem: &Memory| {
        (0..15)
            .map(|i| mem.read_u64(0x11000 + 8 * i).unwrap())
            .collect::<Vec<_>>()
    };
    let p = path(&mut mem, "/tmp");
    // Pre-fill 128 bytes with 0xff to verify all 120 bytes (including f_spare[4]) are written and byte 120 is untouched.
    mem.write_bytes(0x11000, &[0xff; 128]).unwrap();
    assert_eq!(call(SYS_STATFS, [p, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    // f_type f_bsize f_blocks f_bfree f_bavail f_files f_ffree f_fsid f_namelen f_frsize f_flags f_spare[4]
    assert_eq!(
        &words(&mem)[..],
        &[
            0x0102_1994,
            4096,
            65536,
            65536,
            65536,
            4096,
            4096,
            0,
            255,
            4096,
            0x26,
            0,
            0,
            0,
            0
        ]
    );
    assert_eq!(mem.read_u64(0x11078).unwrap(), u64::MAX);
    // a 5000-byte scratch file takes two blocks and one of the 4096 files
    let p = path(&mut mem, "/tmp/f.bin");
    let fd = call(56, [AT_FDCWD, p, 0o102, 0o644, 0, 0], &mut mem) as u64;
    assert_eq!(call(64, [fd, 0x10800, 5000, 0, 0, 0], &mut mem), 5000);
    assert_eq!(call(SYS_FSTATFS, [fd, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(&words(&mem)[2..7], &[65536, 65534, 65534, 4096, 4095]);
    // --root: unknown type (0), ST_VALID|ST_RDONLY|ST_NOSUID|ST_NODEV, nothing free
    let p = path(&mut mem, "/etc/hostname");
    assert_eq!(call(SYS_STATFS, [p, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(&words(&mem)[..11], &[0, 4096, 0, 0, 0, 0, 0, 0, 255, 4096, 0x27]);
    let hfd = call(56, [AT_FDCWD, p, 0, 0, 0, 0], &mut mem) as u64;
    assert_eq!(call(SYS_FSTATFS, [hfd, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(words(&mem)[10], 0x27);
    let p = path(&mut mem, "/proc/self/auxv");
    assert_eq!(call(SYS_STATFS, [p, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(words(&mem)[0], 0x9fa0);
    assert_eq!(call(SYS_FSTATFS, [1, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(words(&mem)[0], 0x1cd1);
    // errors: empty path under --root, missing path, closed descriptor, unmapped pathname/buffer
    let empty = path(&mut mem, "");
    assert_eq!(call(SYS_STATFS, [empty, 0x11000, 0, 0, 0, 0], &mut mem), -ENOENT);
    let p = path(&mut mem, "/etc/missing");
    assert_eq!(call(SYS_STATFS, [p, 0x11000, 0, 0, 0, 0], &mut mem), -ENOENT);
    assert_eq!(call(SYS_STATFS, [0x9000_0000, 0x11000, 0, 0, 0, 0], &mut mem), -EFAULT);
    let p = path(&mut mem, "/tmp");
    assert_eq!(call(SYS_STATFS, [p, 0x9000_0000, 0, 0, 0, 0], &mut mem), -EFAULT);
    assert_eq!(call(SYS_FSTATFS, [77, 0x11000, 0, 0, 0, 0], &mut mem), -EBADF);
    assert_eq!(call(SYS_FSTATFS, [fd, 0x9000_0000, 0, 0, 0, 0], &mut mem), -EFAULT);
    std::fs::remove_dir_all(&base).unwrap();
}

/// File-backed `mmap` of scratch files (`tests/linux-elf/src/mapfile.c`): private copies, offsets, the zero tail,
/// PROT_NONE then `mprotect`, a read-only shared mapping, code run from a mapped file and replaced by a MAP_FIXED
/// mapping of another (the engines must drop the old translation), and the errors in Linux's order. The expected
/// output is what the same ELF prints under `qemu-aarch64` on Linux with stdout a pipe.
#[test]
fn mmap_of_a_file_maps_its_bytes_and_runs_its_code() {
    let want = [
        "private mapping has the file bytes",
        "tail page is zero past the end of the file",
        "a store to a private mapping leaves the file alone",
        "offset 4096 maps the second page",
        "PROT_NONE mapping keeps the bytes for mprotect",
        "read-only shared mapping",
        "writable shared mapping of a read-only fd: EACCES",
        "mapping a write-only fd: EACCES",
        "mapping write-only stdout: EACCES",
        "mapping a directory: ENODEV",
        "mapping a closed fd: EBADF",
        "unaligned offset: EINVAL",
        "neither MAP_SHARED nor MAP_PRIVATE: EINVAL",
        "code runs from an executable file mapping after its fd is closed",
        "a MAP_FIXED mapping of another file replaces the code",
    ]
    .map(|line| format!("{line}: ok\n"))
    .concat();
    for t in TIERS {
        let (r, out) = go(MAPFILE, &["mapfile"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{t:?}: {r:?}\n{out}");
        assert_eq!(out, want, "{t:?}");
    }
}

/// A writable MAP_SHARED file mapping succeeds on a descriptor open for reading and writing, and the argument
/// errors still come first.
#[test]
fn writable_shared_file_mapping_succeeds_after_the_errno_checks() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x10000, b"/tmp/shared.bin\0").unwrap();
    let mut out = Capture::default();
    // openat(AT_FDCWD, path, O_RDWR | O_CREAT, 0644)
    let Outcome::Return(fd) = proc.dispatch(56, [AT_FDCWD, 0x10000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("openat")
    };
    assert!(fd >= 3, "{fd}");
    // mmap(0, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0)
    let mapped = proc.dispatch(222, [0, 4096, 3, 1, fd as u64, 0], &mut mem, &mut out);
    assert!(matches!(mapped, Outcome::Return(a) if a > 0), "{mapped:?}");
    // Invalid len or MAP_FIXED address is -EINVAL.
    assert_eq!(
        proc.dispatch(222, [0, 0, 3, 1, fd as u64, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EINVAL)
    );
    assert_eq!(
        proc.dispatch(222, [0x123, 4096, 3, 0x11, fd as u64, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EINVAL)
    );
    // Negative off_t (-4096) overflows file offset; unknown MAP_SHARED_VALIDATE flag is EOPNOTSUPP.
    assert_eq!(
        proc.dispatch(222, [0, 4096, 1, 2, fd as u64, (-4096i64) as u64], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EOVERFLOW)
    );
    assert_eq!(
        proc.dispatch(222, [0, 4096, 1, 3 | 0x80000, fd as u64, 0], &mut mem, &mut out),
        Outcome::Return(-super::syscalls::EOPNOTSUPP)
    );
}

#[test]
fn file_mmap_populates_full_page_for_unaligned_len_handles_host_root_and_umask() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let base = std::env::temp_dir().join(format!("ounce_mmap_host_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("lib")).unwrap();
    let mut payload = vec![0x5Au8; 4096];
    payload[0] = 0x11;
    payload[2000] = 0x77;
    std::fs::write(base.join("lib/sample.bin"), &payload).unwrap();

    let mut proc = Process::new(0x1000);
    proc.set_host_root(&base).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // umask defaults to 0o022, returns previous mask, and masks newly created scratch file modes.
    assert_eq!(
        proc.dispatch(166, [0o077, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0o022)
    );
    assert_eq!(
        proc.dispatch(166, [0o027, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0o077)
    );
    mem.write_bytes(0x10000, b"/tmp/masked.bin\0").unwrap();
    let Outcome::Return(sfd) = proc.dispatch(56, [AT_FDCWD, 0x10000, 0o102, 0o666, 0, 0], &mut mem, &mut out) else {
        panic!("openat scratch")
    };
    assert!(sfd >= 3);
    assert_eq!(
        proc.dispatch(80, [sfd as u64, 0x11000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let st_mode = mem.read_u32(0x11000 + 16).unwrap();
    assert_eq!(st_mode & 0o777, 0o666 & !0o027);

    // Mapping 100 bytes of a 4096-byte --root file must populate the full 4 KiB page (like Linux do_mmap).
    mem.write_bytes(0x10000, b"/lib/sample.bin\0").unwrap();
    let Outcome::Return(hfd) = proc.dispatch(56, [AT_FDCWD, 0x10000, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("openat host")
    };
    assert!(hfd >= 3);
    let Outcome::Return(addr) = proc.dispatch(222, [0, 100, 1, 2, hfd as u64, 0], &mut mem, &mut out) else {
        panic!("mmap host")
    };
    assert!(addr > 0);
    let mut first = [0u8; 1];
    let mut mid = [0u8; 1];
    mem.read_bytes(addr as u64, &mut first).unwrap();
    mem.read_bytes(addr as u64 + 2000, &mut mid).unwrap();
    assert_eq!(first[0], 0x11);
    assert_eq!(mid[0], 0x77);
    let _ = std::fs::remove_dir_all(&base);
}

/// `O_DIRECTORY` (arm64's `0o40000`) on scratch paths, with the results the same requests get from Linux under
/// `qemu-aarch64` (qemu emulates `/proc/self/auxv` itself and ignores the flag there; Linux returns `ENOTDIR`).
#[test]
#[allow(non_snake_case)]
fn open_with_o_directory_matches_linux() {
    use super::syscalls::{EINVAL, EISDIR, ENOTDIR, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let (O_WRONLY, O_RDWR, O_CREAT, O_TRUNC, O_DIRECTORY, O_DIRECT) =
        (1u64, 2u64, 0o100u64, 0o1000u64, 0o40000u64, 0o200000u64);
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut open = |p: &str, flags: u64| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        match proc.dispatch(56, [AT_FDCWD, 0x10000, flags, 0o644, 0, 0], &mut mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{p}: {other:?}"),
        }
    };
    assert_eq!(open("/dev/null", O_DIRECTORY), -ENOTDIR);
    assert_eq!(open("/proc/self/auxv", O_DIRECTORY), -ENOTDIR);
    assert!(open("/tmp/f.bin", O_RDWR | O_CREAT) >= 3);
    assert_eq!(open("/tmp/f.bin", O_DIRECTORY), -ENOTDIR);
    assert!(open("/tmp/f.bin", O_DIRECT) >= 3);
    assert_eq!(open("/tmp/new.bin", O_RDWR | O_CREAT | O_DIRECTORY), -EINVAL);
    assert!(open("/tmp", O_DIRECTORY) >= 3);
    assert_eq!(open("/tmp", O_WRONLY | O_DIRECTORY), -EISDIR);
    assert_eq!(open("/tmp", O_WRONLY), -EISDIR);
    assert_eq!(open("/tmp", O_TRUNC), -EISDIR);
    assert_eq!(open("/tmp", O_TRUNC | O_DIRECTORY), -EISDIR);
    assert!(open("/tmp", 0) >= 3);
}

/// `open(dir, O_TMPFILE | O_RDWR)` (arm64's `0o20040000`) gives a nameless scratch file, as on the real chip, which
/// returns a usable descriptor for `/tmp` (probe `proc_fs_prctl_splice_probe`, FINDINGS).
#[test]
#[allow(non_snake_case)]
fn open_with_o_tmpfile_gives_a_nameless_scratch_file() {
    use super::syscalls::{EINVAL, ENOENT, ENOTDIR, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    fn call(proc: &mut Process, mem: &mut Memory, out: &mut Capture, nr: u64, a: [u64; 6]) -> i64 {
        match proc.dispatch(nr, a, mem, out) {
            Outcome::Return(v) => v,
            other => panic!("syscall {nr}: {other:?}"),
        }
    }
    fn open(proc: &mut Process, mem: &mut Memory, out: &mut Capture, p: &str, flags: u64) -> i64 {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        call(proc, mem, out, 56, [AT_FDCWD, 0x10000, flags, 0o600, 0, 0])
    }
    let (O_RDONLY, O_RDWR, O_CREAT, O_TMPFILE) = (0u64, 2u64, 0o100u64, 0o20040000u64);
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    // /tmp: a descriptor we can write to and read back from
    let fd = open(&mut proc, &mut mem, &mut out, "/tmp", O_TMPFILE | O_RDWR);
    assert!(fd >= 3, "O_TMPFILE on /tmp returned {fd}");
    mem.write_bytes(0x10800, b"TMPFILE_OK").unwrap();
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 64, [fd as u64, 0x10800, 10, 0, 0, 0]),
        10
    );
    assert_eq!(call(&mut proc, &mut mem, &mut out, 62, [fd as u64, 0, 0, 0, 0, 0]), 0); // lseek(fd, 0, SEEK_SET)
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 63, [fd as u64, 0x10900, 10, 0, 0, 0]),
        10
    );
    let mut back = [0u8; 10];
    mem.read_bytes(0x10900, &mut back).unwrap();
    assert_eq!(&back, b"TMPFILE_OK");
    // a second one is a different file, not the first one again
    let fd2 = open(&mut proc, &mut mem, &mut out, "/tmp", O_TMPFILE | O_RDWR);
    assert!(fd2 >= 3 && fd2 != fd);
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 63, [fd2 as u64, 0x10900, 10, 0, 0, 0]),
        0
    );
    // adding O_CREAT is allowed and still makes a nameless file
    assert!(open(&mut proc, &mut mem, &mut out, "/tmp", O_TMPFILE | O_RDWR | O_CREAT) >= 3);
    // read-only O_TMPFILE is refused (EINVAL); a regular file or a missing path are not directories
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/tmp", O_TMPFILE | O_RDONLY),
        -EINVAL
    );
    assert!(open(&mut proc, &mut mem, &mut out, "/tmp/f.bin", O_RDWR | O_CREAT) >= 3);
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/tmp/f.bin", O_TMPFILE | O_RDWR),
        -ENOTDIR
    );
    assert_eq!(
        open(&mut proc, &mut mem, &mut out, "/tmp/nope", O_TMPFILE | O_RDWR | O_CREAT),
        -ENOENT
    );
    assert_eq!(open(&mut proc, &mut mem, &mut out, "/tmp/nope", O_RDWR), -ENOENT);
}

/// The scratch area allows 4096 files, 64 MiB per file and 256 MiB in total (it was 256 files), and
/// refuses the next one past each edge with the Linux error: `ENOSPC` for the 4097th file and for the total, `EFBIG` for
/// one file over 64 MiB. `ftruncate` is used to grow files so the test is quick (the same limits apply to `write`).
#[test]
fn scratch_area_limits_are_4096_files_64_mib_per_file_and_256_mib_total() {
    use super::syscalls::{EFBIG, ENOSPC, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    const MIB: u64 = 1024 * 1024;
    fn call(proc: &mut Process, mem: &mut Memory, out: &mut Capture, nr: u64, a: [u64; 6]) -> i64 {
        match proc.dispatch(nr, a, mem, out) {
            Outcome::Return(v) => v,
            other => panic!("syscall {nr}: {other:?}"),
        }
    }
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let create = |proc: &mut Process, mem: &mut Memory, out: &mut Capture, name: &str| -> i64 {
        mem.write_bytes(0x10000, name.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + name.len() as u64, &[0]).unwrap();
        // openat(AT_FDCWD, name, O_RDWR | O_CREAT, 0o600)
        call(proc, mem, out, 56, [AT_FDCWD, 0x10000, 0o102, 0o600, 0, 0])
    };
    // one file up to exactly 64 MiB works; one byte more is EFBIG (it was 16 MiB)
    let big = create(&mut proc, &mut mem, &mut out, "/tmp/big0");
    assert!(big >= 3, "creating /tmp/big0 returned {big}");
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 46, [big as u64, 64 * MIB, 0, 0, 0, 0]),
        0
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            &mut out,
            46,
            [big as u64, 64 * MIB + 1, 0, 0, 0, 0]
        ),
        -EFBIG
    );
    // three more full files bring the total to exactly 256 MiB; any growth after that is ENOSPC
    for i in 1..4 {
        let fd = create(&mut proc, &mut mem, &mut out, &format!("/tmp/big{i}"));
        assert!(fd >= 3, "creating /tmp/big{i} returned {fd}");
        assert_eq!(
            call(&mut proc, &mut mem, &mut out, 46, [fd as u64, 64 * MIB, 0, 0, 0, 0]),
            0
        );
        assert_eq!(call(&mut proc, &mut mem, &mut out, 57, [fd as u64, 0, 0, 0, 0, 0]), 0); // close
    }
    let extra = create(&mut proc, &mut mem, &mut out, "/tmp/extra");
    assert!(extra >= 3);
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 46, [extra as u64, 1, 0, 0, 0, 0]),
        -ENOSPC
    );
    // empty files: with 5 already (4 big + extra), up to 4096 are allowed and the 4097th is ENOSPC (it was 256)
    for i in 5..4096 {
        let fd = create(&mut proc, &mut mem, &mut out, &format!("/tmp/f{i}"));
        assert!(fd >= 3, "creating file number {i} returned {fd}");
        assert_eq!(call(&mut proc, &mut mem, &mut out, 57, [fd as u64, 0, 0, 0, 0, 0]), 0);
    }
    assert_eq!(create(&mut proc, &mut mem, &mut out, "/tmp/one-too-many"), -ENOSPC);
}

/// A program can hold 1024 descriptors open at once (0, 1 and 2 plus 1021 more), the same number `getrlimit` reports as
/// `RLIMIT_NOFILE`; it was 64. The 1022nd extra open, a `dup` and a `pipe2` past that fail with `EMFILE`, and closing one
/// descriptor makes room again.
#[test]
fn a_program_can_hold_1024_descriptors_open_at_once() {
    use super::syscalls::{EMFILE, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    fn call(proc: &mut Process, mem: &mut Memory, out: &mut Capture, nr: u64, a: [u64; 6]) -> i64 {
        match proc.dispatch(nr, a, mem, out) {
            Outcome::Return(v) => v,
            other => panic!("syscall {nr}: {other:?}"),
        }
    }
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x10000, b"/dev/null\0").unwrap();
    let mut out = Capture::default();
    // openat(AT_FDCWD, "/dev/null", O_RDONLY): descriptors 3 to 1023 are the 1021 that fit
    for want in 3..1024i64 {
        let fd = call(&mut proc, &mut mem, &mut out, 56, [AT_FDCWD, 0x10000, 0, 0, 0, 0]);
        assert_eq!(fd, want, "open number {}", want - 2);
    }
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 56, [AT_FDCWD, 0x10000, 0, 0, 0, 0]),
        -EMFILE
    );
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 23, [3, 0, 0, 0, 0, 0]),
        -EMFILE,
        "dup"
    );
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 59, [0x10100, 0, 0, 0, 0, 0]),
        -EMFILE,
        "pipe2"
    );
    // RLIMIT_NOFILE (getrlimit = 163, resource 7) says the same number
    assert_eq!(call(&mut proc, &mut mem, &mut out, 163, [7, 0x10200, 0, 0, 0, 0]), 0);
    assert_eq!(mem.read_u64(0x10200).unwrap(), 1024);
    // closing one frees exactly one slot
    assert_eq!(call(&mut proc, &mut mem, &mut out, 57, [500, 0, 0, 0, 0, 0]), 0);
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 56, [AT_FDCWD, 0x10000, 0, 0, 0, 0]),
        500
    );
    assert_eq!(
        call(&mut proc, &mut mem, &mut out, 56, [AT_FDCWD, 0x10000, 0, 0, 0, 0]),
        -EMFILE
    );
}

/// The working directory and `dirfd`: relative paths in `openat`, `newfstatat`, `faccessat` and `unlinkat` resolve
/// against the working directory (`AT_FDCWD`) or the directory open as `dirfd`; absolute paths ignore `dirfd`.
#[test]
fn relative_paths_follow_the_working_directory_and_dirfd() {
    use super::syscalls::{
        EBADF, ENOENT, ENOTDIR, ERANGE, Outcome, Process, SYS_CHDIR, SYS_FACCESSAT, SYS_FCHDIR, SYS_GETCWD,
        SYS_NEWFSTATAT,
    };
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    const OPENAT: u64 = 56;
    const UNLINKAT: u64 = 35;
    let base = std::env::temp_dir().join(format!("ounce_cwd_test_{}", std::process::id()));
    std::fs::create_dir_all(base.join("etc")).unwrap();
    std::fs::write(base.join("etc/motd"), b"hi\n").unwrap();
    let mut proc = Process::new(0x1000);
    proc.set_host_root(&base).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    let path = |mem: &mut Memory, p: &str| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        0x10000
    };
    let cwd = |mem: &Memory, n: i64| {
        let mut b = vec![0u8; n as usize];
        mem.read_bytes(0x11000, &mut b).unwrap();
        String::from_utf8(b).unwrap()
    };
    assert_eq!(call(SYS_GETCWD, [0x11000, 64, 0, 0, 0, 0], &mut mem), 2);
    assert_eq!(cwd(&mem, 2), "/\0");
    // chdir to the scratch area; a relative create lands there and resolves back by its full path
    let p = path(&mut mem, "/tmp");
    assert_eq!(call(SYS_CHDIR, [p, 0, 0, 0, 0, 0], &mut mem), 0);
    let p = path(&mut mem, "./notes.txt");
    let fd = call(OPENAT, [AT_FDCWD, p, 0o102, 0o644, 0, 0], &mut mem) as u64;
    assert!(fd >= 3);
    let p = path(&mut mem, "/tmp/notes.txt");
    assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, p, 0x12000, 0, 0, 0], &mut mem), 0);
    let p = path(&mut mem, "notes.txt");
    assert_eq!(call(SYS_CHDIR, [p, 0, 0, 0, 0, 0], &mut mem), -ENOTDIR);
    let p = path(&mut mem, "/etc/missing");
    assert_eq!(call(SYS_CHDIR, [p, 0, 0, 0, 0, 0], &mut mem), -ENOENT);
    // chdir under --root with `..`, then getcwd, including a buffer too small for it
    let p = path(&mut mem, "../etc");
    assert_eq!(call(SYS_CHDIR, [p, 0, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(call(SYS_GETCWD, [0x11000, 64, 0, 0, 0, 0], &mut mem), 5);
    assert_eq!(cwd(&mem, 5), "/etc\0");
    assert_eq!(call(SYS_GETCWD, [0x11000, 4, 0, 0, 0, 0], &mut mem), -ERANGE);
    let p = path(&mut mem, "motd");
    assert_eq!(call(SYS_FACCESSAT, [AT_FDCWD, p, 4, 0, 0, 0], &mut mem), 0);
    // `dfd` is a C `int`: only the low 32 bits count (musl passes AT_FDCWD zero-extended as 0xffffff9c).
    assert_eq!(call(SYS_FACCESSAT, [0xffff_ff9c, p, 4, 0, 0, 0], &mut mem), 0);
    // a directory descriptor anchors relative paths after the working directory moves on
    let p = path(&mut mem, "/etc");
    let dfd = call(OPENAT, [AT_FDCWD, p, 0o40000, 0, 0, 0], &mut mem) as u64;
    let p = path(&mut mem, "/tmp");
    assert_eq!(call(SYS_CHDIR, [p, 0, 0, 0, 0, 0], &mut mem), 0);
    let p = path(&mut mem, "motd");
    assert!(call(OPENAT, [dfd, p, 0, 0, 0, 0], &mut mem) >= 3);
    assert_eq!(call(SYS_NEWFSTATAT, [dfd, p, 0x12000, 0, 0, 0], &mut mem), 0);
    assert_eq!(call(SYS_FACCESSAT, [dfd, p, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(call(OPENAT, [AT_FDCWD, p, 0, 0, 0, 0], &mut mem), -ENOENT);
    assert_eq!(call(OPENAT, [fd, p, 0, 0, 0, 0], &mut mem), -ENOTDIR);
    assert_eq!(call(OPENAT, [77, p, 0, 0, 0, 0], &mut mem), -EBADF);
    let p = path(&mut mem, "/etc/motd");
    assert!(
        call(OPENAT, [77, p, 0, 0, 0, 0], &mut mem) >= 3,
        "an absolute path ignores dirfd"
    );
    // unlinkat relative to the working directory (/tmp)
    let p = path(&mut mem, "notes.txt");
    assert_eq!(call(UNLINKAT, [AT_FDCWD, p, 0, 0, 0, 0], &mut mem), 0);
    let p = path(&mut mem, "/tmp/notes.txt");
    assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, p, 0x12000, 0, 0, 0], &mut mem), -ENOENT);
    // fchdir: a directory descriptor works, a file descriptor is ENOTDIR
    assert_eq!(call(SYS_FCHDIR, [dfd, 0, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(call(SYS_GETCWD, [0x11000, 64, 0, 0, 0, 0], &mut mem), 5);
    assert_eq!(call(SYS_FCHDIR, [fd, 0, 0, 0, 0, 0], &mut mem), -ENOTDIR);
    std::fs::remove_dir_all(&base).unwrap();
}

/// `dup`, `dup3` and `F_DUPFD` share the open file description (its offset and status flags) and give each
/// descriptor its own close-on-exec flag; the description outlives the descriptor it was opened on. Every value
/// below is what the same calls return on Linux under `qemu-aarch64` with `ulimit -n 1024`.
#[test]
#[allow(non_snake_case)]
fn dup_shares_the_open_file_description() {
    use super::syscalls::{EBADF, EINVAL, Outcome, Process, SYS_DUP, SYS_DUP3, SYS_FCNTL};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let (OPENAT, CLOSE, LSEEK, READ, WRITE) = (56u64, 57u64, 62u64, 63u64, 64u64);
    let (F_DUPFD, F_GETFD, F_GETFL, F_SETFL, O_APPEND, O_CLOEXEC) = (0u64, 1u64, 3u64, 4u64, 0o2000u64, 0o2000000u64);
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x10000, b"/tmp/dup.bin\0abcdefgh").unwrap();
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, &mut mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    let fd = call(OPENAT, [AT_FDCWD, 0x10000, 0o1102, 0o644, 0, 0]) as u64;
    assert_eq!(call(WRITE, [fd, 0x1000d, 8, 0, 0, 0]), 8);
    assert_eq!(call(LSEEK, [fd, 0, 0, 0, 0, 0]), 0);
    let d = call(SYS_DUP, [fd, 0, 0, 0, 0, 0]) as u64;
    assert_eq!(d, fd + 1);
    // one offset: a read on the original moves the duplicate
    assert_eq!(call(READ, [fd, 0x10800, 1, 0, 0, 0]), 1);
    assert_eq!(call(LSEEK, [d, 0, 1, 0, 0, 0]), 1);
    assert_eq!(call(READ, [d, 0x10800, 1, 0, 0, 0]), 1);
    // close-on-exec is per descriptor; status flags are shared
    assert_eq!(call(SYS_DUP3, [fd, 10, O_CLOEXEC, 0, 0, 0]), 10);
    assert_eq!(call(SYS_FCNTL, [10, F_GETFD, 0, 0, 0, 0]), 1);
    assert_eq!(call(SYS_FCNTL, [d, F_GETFD, 0, 0, 0, 0]), 0);
    assert_eq!(call(SYS_FCNTL, [fd, F_SETFL, O_APPEND, 0, 0, 0]), 0);
    assert_eq!(call(SYS_FCNTL, [10, F_GETFL, 0, 0, 0, 0]) as u64 & O_APPEND, O_APPEND);
    assert_eq!(call(SYS_FCNTL, [fd, F_DUPFD, 20, 0, 0, 0]), 20);
    assert_eq!(call(LSEEK, [20, 0, 1, 0, 0, 0]), 2);
    // the kernel's order of checks: flags and old == new first, then the descriptors
    assert_eq!(call(SYS_DUP3, [fd, fd, 0, 0, 0, 0]), -EINVAL);
    assert_eq!(call(SYS_DUP3, [99, 99, 0, 0, 0, 0]), -EINVAL);
    assert_eq!(call(SYS_DUP3, [fd, 11, 1, 0, 0, 0]), -EINVAL);
    assert_eq!(call(SYS_DUP3, [99, 11, 0, 0, 0, 0]), -EBADF);
    assert_eq!(call(SYS_DUP, [99, 0, 0, 0, 0, 0]), -EBADF);
    // the description outlives the descriptor it was opened on; dup3 replaces an open target
    assert_eq!(call(CLOSE, [fd, 0, 0, 0, 0, 0]), 0);
    assert_eq!(call(LSEEK, [d, 0, 2, 0, 0, 0]), 8);
    assert_eq!(call(SYS_DUP3, [d, 10, 0, 0, 0, 0]), 10);
    assert_eq!(call(SYS_FCNTL, [10, F_GETFD, 0, 0, 0, 0]), 0);
    assert_eq!(call(SYS_FCNTL, [d, F_DUPFD, 5000, 0, 0, 0]), -EINVAL);
}

/// Extended attributes: no guest file has any and none can be given one. `listxattr` is an empty list and
/// `getxattr` `ENODATA`; `setxattr`/`removexattr` are `EROFS` under `--root` and `EOPNOTSUPP`/`ENODATA` in the
/// scratch area. A missing path is `ENOENT` and a closed descriptor `EBADF`.
#[test]
fn files_have_no_extended_attributes() {
    use super::syscalls::{EBADF, ENODATA, ENOENT, EOPNOTSUPP, EROFS, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let (setx, getx, listx, removex, fsetx, flistx) = (5u64, 8u64, 11u64, 14u64, 7u64, 13u64);
    let base = std::env::temp_dir().join(format!("ounce_xattr_test_{}", std::process::id()));
    std::fs::create_dir_all(base.join("etc")).unwrap();
    std::fs::write(base.join("etc/motd"), b"hi\n").unwrap();
    let mut proc = Process::new(0x1000);
    proc.set_host_root(&base).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x10000, b"/tmp/x.bin\0/etc/motd\0/etc/nope\0user.k\0")
        .unwrap();
    let (scratch, host, missing, name) = (0x10000u64, 0x1000b, 0x10015, 0x1001f);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, &mut mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    let fd = call(56, [AT_FDCWD, scratch, 0o102, 0o644, 0, 0]) as u64;
    assert_eq!(call(listx, [scratch, 0x10800, 256, 0, 0, 0]), 0);
    assert_eq!(call(flistx, [fd, 0x10800, 256, 0, 0, 0]), 0);
    assert_eq!(call(getx, [scratch, name, 0x10800, 256, 0, 0]), -ENODATA);
    assert_eq!(call(setx, [scratch, name, 0x10800, 1, 0, 0]), -EOPNOTSUPP);
    assert_eq!(call(fsetx, [fd, name, 0x10800, 1, 0, 0]), -EOPNOTSUPP);
    assert_eq!(call(removex, [scratch, name, 0, 0, 0, 0]), -ENODATA);
    assert_eq!(call(listx, [host, 0x10800, 256, 0, 0, 0]), 0);
    assert_eq!(call(getx, [host, name, 0x10800, 256, 0, 0]), -ENODATA);
    assert_eq!(call(setx, [host, name, 0x10800, 1, 0, 0]), -EROFS);
    assert_eq!(call(removex, [host, name, 0, 0, 0, 0]), -EROFS);
    assert_eq!(call(listx, [missing, 0x10800, 256, 0, 0, 0]), -ENOENT);
    assert_eq!(call(flistx, [77, 0x10800, 256, 0, 0, 0]), -EBADF);
    std::fs::remove_dir_all(&base).unwrap();
}

/// Symlinks under `--root` resolve as in a chroot: an absolute target starts again at the root, `..` stops there,
/// so no link reaches the host outside it. `newfstatat` follows a final link unless `AT_SYMLINK_NOFOLLOW`,
/// `readlinkat` returns the link text, `O_NOFOLLOW` on a link is `ELOOP`, and so are 41 links in a row.
#[cfg(unix)]
#[test]
fn root_symlinks_resolve_inside_the_root() {
    use super::syscalls::{EINVAL, ELOOP, ENOENT, ENOTDIR, Outcome, Process, SYS_NEWFSTATAT, SYS_READLINKAT};
    use crate::mmu::{Memory, Permission};
    use std::os::unix::fs::symlink;
    const AT_FDCWD: u64 = -100i64 as u64;
    const OPENAT: u64 = 56;
    const READ: u64 = 63;
    const AT_SYMLINK_NOFOLLOW: u64 = 0x100;
    const O_NOFOLLOW: u64 = 0o100000;
    let base = std::env::temp_dir().join(format!("ounce_symlink_test_{}", std::process::id()));
    let (root, outside) = (base.join("root"), base.join("outside"));
    for d in ["bin", "etc/ssl/certs", "etc/sub"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(root.join("bin/busybox"), b"BUSYBOX").unwrap();
    std::fs::write(root.join("etc/ssl/certs/ca.crt"), b"CERT").unwrap();
    std::fs::write(outside.join("secret"), b"must not be readable").unwrap();
    symlink("/bin/busybox", root.join("bin/cat")).unwrap(); // absolute: inside the root
    symlink("certs/ca.crt", root.join("etc/ssl/cert.pem")).unwrap(); // relative
    symlink("/etc", root.join("etc-link")).unwrap(); // a directory, in the middle of a path
    symlink("../../outside/secret", root.join("etc/sub/up")).unwrap(); // `..` stops at the root
    symlink(outside.join("secret"), root.join("abs-host")).unwrap(); // a host path names a root path
    symlink("loop", root.join("loop")).unwrap();
    let mut proc = Process::new(0x1000);
    proc.set_host_root(&root).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    let path = |mem: &mut Memory, p: &str| {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        0x10000
    };
    let mut read_all = |mem: &mut Memory, p: &str| {
        let ptr = path(mem, p);
        let fd = call(OPENAT, [AT_FDCWD, ptr, 0, 0, 0, 0], mem);
        if fd < 0 {
            return Err(fd);
        }
        let n = call(READ, [fd as u64, 0x10800, 64, 0, 0, 0], mem);
        let mut b = vec![0u8; n as usize];
        mem.read_bytes(0x10800, &mut b).unwrap();
        Ok(b)
    };
    assert_eq!(read_all(&mut mem, "/bin/cat"), Ok(b"BUSYBOX".to_vec()));
    assert_eq!(read_all(&mut mem, "/etc/ssl/cert.pem"), Ok(b"CERT".to_vec()));
    assert_eq!(read_all(&mut mem, "/etc-link/ssl/cert.pem"), Ok(b"CERT".to_vec()));
    assert_eq!(read_all(&mut mem, "/etc/sub/up"), Err(-ENOENT));
    assert_eq!(read_all(&mut mem, "/abs-host"), Err(-ENOENT));
    assert_eq!(read_all(&mut mem, "/loop"), Err(-ELOOP));
    assert_eq!(read_all(&mut mem, "/bin/busybox/x"), Err(-ENOTDIR));
    // stat follows the link; lstat (AT_SYMLINK_NOFOLLOW) reports the link: S_IFLNK, size = text length
    let mode = |mem: &Memory| mem.read_u32(0x11010).unwrap();
    let size = |mem: &Memory| mem.read_u64(0x11030).unwrap();
    let p = path(&mut mem, "/bin/cat");
    assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, p, 0x11000, 0, 0, 0], &mut mem), 0);
    assert_eq!((mode(&mem) & 0o170000, size(&mem)), (0o100000, 7));
    assert_eq!(
        call(
            SYS_NEWFSTATAT,
            [AT_FDCWD, p, 0x11000, AT_SYMLINK_NOFOLLOW, 0, 0],
            &mut mem
        ),
        0
    );
    assert_eq!((mode(&mem), size(&mem)), (0o120777, 12));
    // readlinkat: the text, cut to bufsiz; a regular file is EINVAL; O_NOFOLLOW on a link is ELOOP
    assert_eq!(call(SYS_READLINKAT, [AT_FDCWD, p, 0x10800, 64, 0, 0], &mut mem), 12);
    let mut text = [0u8; 12];
    mem.read_bytes(0x10800, &mut text).unwrap();
    assert_eq!(&text, b"/bin/busybox");
    assert_eq!(call(SYS_READLINKAT, [AT_FDCWD, p, 0x10800, 4, 0, 0], &mut mem), 4);
    assert_eq!(call(OPENAT, [AT_FDCWD, p, O_NOFOLLOW, 0, 0, 0], &mut mem), -ELOOP);
    let p = path(&mut mem, "/bin/busybox");
    assert_eq!(
        call(SYS_READLINKAT, [AT_FDCWD, p, 0x10800, 64, 0, 0], &mut mem),
        -EINVAL
    );
    assert!(call(OPENAT, [AT_FDCWD, p, O_NOFOLLOW, 0, 0, 0], &mut mem) >= 3);
    std::fs::remove_dir_all(&base).unwrap();
}

/// `getdents64` lists `/tmp`: `.`, `..` and the scratch files directly in it.
#[test]
fn getdents64_lists_the_scratch_area() {
    use super::syscalls::{Outcome, Process, SYS_GETDENTS64};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    for p in ["/tmp/b.txt", "/tmp/a.txt", "/var/tmp/other"] {
        mem.write_bytes(0x10000, p.as_bytes()).unwrap();
        mem.write_bytes(0x10000 + p.len() as u64, &[0]).unwrap();
        assert!(call(56, [AT_FDCWD, 0x10000, 0o102, 0o644, 0, 0], &mut mem) >= 3);
    }
    mem.write_bytes(0x10000, b"/tmp\0").unwrap();
    let dfd = call(56, [AT_FDCWD, 0x10000, 0o40000, 0, 0, 0], &mut mem) as u64;
    let n = call(SYS_GETDENTS64, [dfd, 0x10800, 2048, 0, 0, 0], &mut mem) as u64;
    let mut names = Vec::new();
    let mut off = 0;
    while off < n {
        let reclen = mem.read_u16(0x10800 + off + 16).unwrap() as u64;
        let d_type = mem.read_u8(0x10800 + off + 18).unwrap();
        let mut name = vec![0u8; (reclen - 19) as usize];
        mem.read_bytes(0x10800 + off + 19, &mut name).unwrap();
        let name = String::from_utf8(name.split(|&b| b == 0).next().unwrap().to_vec()).unwrap();
        names.push((name, d_type));
        off += reclen;
    }
    let want: Vec<(String, u8)> = [(".", 4), ("..", 4), ("a.txt", 8), ("b.txt", 8)]
        .iter()
        .map(|&(n, t)| (n.to_string(), t))
        .collect();
    assert_eq!(names, want);
    assert_eq!(
        call(SYS_GETDENTS64, [dfd, 0x10800, 2048, 0, 0, 0], &mut mem),
        0,
        "end of the directory"
    );
}

/// A futex wait that no thread can ever wake hangs on Linux; the runner stops it with a diagnosis instead.
#[test]
fn futex_wait_with_no_thread_left_to_wake_it_is_a_diagnosed_deadlock() {
    // ldr w2, [sp]; mov x0, sp; mov x1, #FUTEX_WAIT_PRIVATE; mov x8, #SYS_futex; svc #0
    let elf = tiny_elf(&[0xB940_03E2, 0x9100_03E0, 0xD280_1001, 0xD280_0C48, 0xD400_0001]);
    for t in TIERS {
        let (r, _) = go(&elf, &["deadlock"], t);
        let Stop::Failed { diagnosis, .. } = r.stop else {
            panic!("expected a diagnosed failure: {r:?}")
        };
        assert!(diagnosis.contains("deadlock"), "{t:?}: {diagnosis}");
    }
}

/// Without `--deterministic` a guest sleep is a real host sleep. One that would pass the per-run limit (here
/// 0xffff0000 s, about 136 years) stops the run at once with a diagnosis instead of hanging the host.
#[test]
fn real_nanosleep_past_the_run_limit_stops_without_waiting() {
    // movz x9, #0xffff, lsl #16; str x9, [sp, #-16]!; str xzr, [sp, #8]; mov x0, sp; mov x1, #0;
    // mov x8, #SYS_nanosleep; svc #0
    let elf = tiny_elf(&[
        0xD2BF_FFE9,
        0xF81F_0FE9,
        0xF900_07FF,
        0x9100_03E0,
        0xD280_0001,
        0xD280_0CA8,
        0xD400_0001,
    ]);
    for t in TIERS {
        let started = std::time::Instant::now();
        let (r, _) = go(&elf, &["sleeper"], t);
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "{t:?} waited");
        let Stop::Failed { diagnosis, .. } = r.stop else {
            panic!("expected a diagnosed failure: {r:?}")
        };
        assert!(diagnosis.contains("real sleep limit"), "{t:?}: {diagnosis}");
        assert_eq!(r.detail.stop_kind, "budget_exhausted", "{t:?}");
    }
}

/// A short real sleep still waits and returns 0; the limit counts real sleep time across the run.
#[test]
fn short_real_nanosleep_waits_and_counts_toward_the_limit() {
    use super::syscalls::{MAX_REAL_SLEEP_NS, Outcome, Process, SYS_NANOSLEEP};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    // 2 ms
    mem.write_bytes(0x1000, &[0u8; 8]).unwrap();
    mem.write_bytes(0x1008, &2_000_000u64.to_le_bytes()).unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        proc.dispatch(SYS_NANOSLEEP, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert!(started.elapsed() >= std::time::Duration::from_millis(2));
    // the rest of the limit, minus 1 ns, would still fit; 2 ms of it is already spent, so it stops
    let left = MAX_REAL_SLEEP_NS - 1;
    mem.write_bytes(0x1000, &((left / 1_000_000_000) as u64).to_le_bytes())
        .unwrap();
    mem.write_bytes(0x1008, &((left % 1_000_000_000) as u64).to_le_bytes())
        .unwrap();
    let r = proc.dispatch(SYS_NANOSLEEP, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out);
    assert!(
        matches!(&r, Outcome::BudgetExhausted(why) if why.contains("real sleep limit")),
        "{r:?}"
    );
}

/// Guest memory is allocated when it is written: `guest_bytes` grows by whole pages only then.
#[test]
fn anonymous_memory_is_allocated_only_when_written() {
    use super::syscalls::{Outcome, Process, SYS_BRK, SYS_MADVISE, SYS_MMAP, SYS_MPROTECT, SYS_MREMAP, SYS_MUNMAP};
    use crate::mmu::{Memory, memory::guest_bytes};
    const MIB: u64 = 1 << 20;
    const PRIVATE_ANON: u64 = 0x22;
    const SHARED_ANON: u64 = 0x21;
    const BRK: u64 = 0x10_0000;
    let mut proc = Process::new_deterministic(BRK);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut call = |mem: &mut Memory, nr, args| match proc.dispatch(nr, args, mem, &mut out) {
        Outcome::Return(v) => v as u64,
        other => panic!("syscall {nr}: {other:?}"),
    };
    // What a page's record costs is far less than the page.
    let start = guest_bytes();
    let held = || guest_bytes() - start;
    let records = |bytes: u64| bytes / 32;

    // mmap: 2.5 GiB of it, more than fits if each page took memory.
    let maps: Vec<u64> = (0..5)
        .map(|_| call(&mut mem, SYS_MMAP, [0, 512 * MIB, 3, PRIVATE_ANON, u64::MAX, 0]))
        .collect();
    assert!(maps.iter().all(|&m| (m as i64) > 0), "{maps:x?}");
    assert!(held() < records(2560 * MIB), "{}", held());
    mem.write_u64(maps[4] + 0x1008, 7).unwrap();
    assert_eq!(mem.read_u64(maps[4] + 0x1008).unwrap(), 7);
    assert_eq!(mem.read_u64(maps[4] + 0x2008).unwrap(), 0);
    assert_eq!(mem.read_u64(maps[0] + 0x1008).unwrap(), 0);
    for &m in &maps {
        assert_eq!(call(&mut mem, SYS_MUNMAP, [m, 512 * MIB, 0, 0, 0, 0]), 0);
    }
    assert!(held() < MIB, "{}", held());

    // mprotect of a reservation
    let reserved = call(&mut mem, SYS_MMAP, [0, 64 * MIB, 0, PRIVATE_ANON, u64::MAX, 0]);
    assert_eq!(
        call(&mut mem, SYS_MPROTECT, [reserved + 0x1000, 32 * MIB, 3, 0, 0, 0]),
        0
    );
    assert!(held() < records(64 * MIB), "{}", held());

    // brk
    assert_eq!(call(&mut mem, SYS_BRK, [BRK + 64 * MIB, 0, 0, 0, 0, 0]), BRK + 64 * MIB);
    assert!(held() < records(128 * MIB), "{}", held());
    mem.write_u64(BRK, 1).unwrap();
    assert_eq!(mem.read_u64(BRK + 0x1000).unwrap(), 0);

    // mremap: what was written moves, and nothing else is allocated
    let old = call(&mut mem, SYS_MMAP, [0, 64 * MIB, 3, PRIVATE_ANON, u64::MAX, 0]);
    mem.write_u64(old + 3 * 0x1000, 0x1234).unwrap();
    let before = held();
    let new = call(&mut mem, SYS_MREMAP, [old, 64 * MIB, 128 * MIB, 1, 0, 0]);
    assert_ne!(new, old);
    assert!(held() - before < records(128 * MIB), "{} to {}", before, held());
    assert_eq!(mem.read_u64(new + 3 * 0x1000).unwrap(), 0x1234);
    assert_eq!(mem.read_u64(new + 2 * 0x1000).unwrap(), 0);
    assert_eq!(mem.read_u64(new + 128 * MIB - 8).unwrap(), 0);
    assert!(!mem.is_mapped(old));

    // MADV_DONTNEED gives written pages back, read-only ones too
    let before = held();
    for page in 0..256 {
        mem.write_u64(new + page * 0x1000, page + 1).unwrap();
    }
    assert!(held() - before >= 255 * 4096);
    assert_eq!(call(&mut mem, SYS_MPROTECT, [new, 0x1000, 1, 0, 0, 0]), 0);
    assert_eq!(call(&mut mem, SYS_MADVISE, [new, MIB, 4, 0, 0, 0]), 0);
    assert_eq!(held(), before - 4096, "the page written before mremap goes too");
    assert_eq!(mem.read_u64(new).unwrap(), 0);
    assert_eq!(mem.read_u64(new + 255 * 0x1000).unwrap(), 0);
    assert!(mem.write_u64(new, 1).is_err(), "still read-only");
    mem.write_u64(new + 0x1000, 9).unwrap();
    assert_eq!(mem.read_u64(new + 0x1000).unwrap(), 9);
    assert_eq!(mem.read_u64(new + 0x2000).unwrap(), 0);

    // A shared mapping has its pages from the start.
    let before = held();
    call(&mut mem, SYS_MMAP, [0, MIB, 3, SHARED_ANON, u64::MAX, 0]);
    assert!(held() - before >= MIB);
}

/// A write to an untouched page belongs to the process that made it, whichever side of the fork.
#[test]
fn untouched_pages_stay_apart_after_a_fork() {
    use super::syscalls::{Outcome, Process, SYS_MADVISE, SYS_MMAP};
    use crate::mmu::Memory;
    let mut proc = Process::new_deterministic(0x10_0000);
    let mut parent = Memory::new();
    let mut out = Capture::default();
    let Outcome::Return(at) = proc.dispatch(SYS_MMAP, [0, 0x3000, 3, 0x22, u64::MAX, 0], &mut parent, &mut out) else {
        panic!("mmap failed");
    };
    let at = at as u64;
    parent.write_u64(at, 1).unwrap();
    let mut child = parent.clone();
    child.write_u64(at + 0x1000, 2).unwrap();
    parent.write_u64(at + 0x2000, 3).unwrap();
    assert_eq!(parent.read_u64(at + 0x1000).unwrap(), 0);
    assert_eq!(child.read_u64(at + 0x2000).unwrap(), 0);
    assert_eq!(
        proc.dispatch(SYS_MADVISE, [at, 0x3000, 4, 0, 0, 0], &mut child, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(child.read_u64(at).unwrap(), 0);
    assert_eq!(parent.read_u64(at).unwrap(), 1);
}

#[test]
fn madvise_dontneed_zeroes_private_anonymous_pages_and_preserves_other_mappings() {
    use super::syscalls::{EINVAL, Outcome, Process, SYS_BRK, SYS_CLOSE, SYS_MADVISE, SYS_MMAP, SYS_OPENAT, SYS_WRITE};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    const MADV_DONTNEED: u64 = 4;
    const PROT_RW: u64 = 3;
    const MAP_PRIVATE_ANON: u64 = 0x22;
    const MAP_PRIVATE_FILE: u64 = 0x02;
    let mut proc = Process::new_deterministic(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1_0000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // 1. MAP_PRIVATE | MAP_ANONYMOUS: non-DONTNEED advice leaves bytes intact; MADV_DONTNEED zeroes them.
    let Outcome::Return(anon_addr) = proc.dispatch(
        SYS_MMAP,
        [0, 0x2000, PROT_RW, MAP_PRIVATE_ANON, u64::MAX, 0],
        &mut mem,
        &mut out,
    ) else {
        panic!("anon mmap failed");
    };
    let anon = anon_addr as u64;
    mem.write_u64(anon, 0xDEAD_BEEF).unwrap();
    mem.write_u64(anon + 0x1000, 0xCAFE_BABE).unwrap();
    assert_eq!(
        proc.dispatch(SYS_MADVISE, [anon, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(anon).unwrap(), 0xDEAD_BEEF);
    assert_eq!(
        proc.dispatch(SYS_MADVISE, [anon, 0x1000, MADV_DONTNEED, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(anon).unwrap(), 0);
    assert_eq!(mem.read_u64(anon + 0x1000).unwrap(), 0xCAFE_BABE);

    // 2. brk heap page: MADV_DONTNEED zeroes it.
    assert_eq!(
        proc.dispatch(SYS_BRK, [0x10_1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0x10_1000)
    );
    mem.write_u64(0x10_0000, 0x1122_3344_5566_7788).unwrap();
    assert_eq!(
        proc.dispatch(
            SYS_MADVISE,
            [0x10_0000, 0x1000, MADV_DONTNEED, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(0x10_0000).unwrap(), 0);

    // 3. File-backed mmap: MADV_DONTNEED preserves its contents.
    mem.write_bytes(0x1_0000, b"/tmp/madv.bin\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1_0000, 0o102, 0o644, 0, 0], &mut mem, &mut out)
    else {
        panic!("openat failed");
    };
    mem.write_u64(0x1_0100, 0xA1B2_C3D4_E5F6_0718).unwrap();
    assert_eq!(
        proc.dispatch(SYS_WRITE, [fd as u64, 0x1_0100, 8, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(8)
    );
    let Outcome::Return(file_addr) = proc.dispatch(
        SYS_MMAP,
        [0, 0x1000, PROT_RW, MAP_PRIVATE_FILE, fd as u64, 0],
        &mut mem,
        &mut out,
    ) else {
        panic!("file mmap failed");
    };
    assert_eq!(
        proc.dispatch(
            SYS_MADVISE,
            [file_addr as u64, 0x1000, MADV_DONTNEED, 0, 0, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(file_addr as u64).unwrap(), 0xA1B2_C3D4_E5F6_0718);
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // 4. Unaligned address or overflowing length returns EINVAL.
    assert_eq!(
        proc.dispatch(SYS_MADVISE, [0x1001, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_MADVISE, [0x1000, u64::MAX - 0x800, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
}

#[test]
fn fsync_and_fdatasync_succeed_on_an_open_descriptor() {
    use super::syscalls::{EBADF, Outcome, Process, SYS_CLOSE, SYS_FDATASYNC, SYS_FSYNC, SYS_OPENAT};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x10000, b"/tmp/sync.bin\0").unwrap();
    let mut out = Capture::default();
    // stdout (fd 1) and stdin (a read-only descriptor) are open
    assert_eq!(
        proc.dispatch(SYS_FSYNC, [1, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_FDATASYNC, [1, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_FSYNC, [0, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // a file opened in /tmp
    let fd = match proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x10000, 0o102, 0o644, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) if fd >= 3 => fd as u64,
        other => panic!("openat: {other:?}"),
    };
    assert_eq!(
        proc.dispatch(SYS_FSYNC, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_FDATASYNC, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // a closed descriptor, and one that was never opened
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_FSYNC, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    assert_eq!(
        proc.dispatch(SYS_FDATASYNC, [99, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
}

#[test]
fn nanosleep_moves_the_deterministic_clock_instead_of_waiting() {
    use super::syscalls::{EINVAL, Outcome, Process, SYS_CLOCK_NANOSLEEP, SYS_NANOSLEEP};
    use crate::mmu::{Memory, Permission};
    const SYS_CLOCK_GETTIME: u64 = 113;
    let mut proc = Process::new_deterministic(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut now = |proc: &mut Process, mem: &mut Memory| {
        assert_eq!(
            proc.dispatch(SYS_CLOCK_GETTIME, [1, 0x1100, 0, 0, 0, 0], mem, &mut out),
            Outcome::Return(0)
        );
        mem.read_u64(0x1100).unwrap() * 1_000_000_000 + mem.read_u64(0x1108).unwrap()
    };
    let before = now(&mut proc, &mut mem);
    // 1.5 s: the monotonic clock jumps by at least that much, with no host wait
    mem.write_u64(0x1000, 1).unwrap();
    mem.write_u64(0x1008, 500_000_000).unwrap();
    let mut out2 = Capture::default();
    assert_eq!(
        proc.dispatch(SYS_NANOSLEEP, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out2),
        Outcome::Return(0)
    );
    let after = now(&mut proc, &mut mem);
    assert!(after - before >= 1_500_000_000, "{before} -> {after}");
    // TIMER_ABSTIME in the past returns at once; a tv_nsec of 10^9 is EINVAL
    mem.write_u64(0x1000, 0).unwrap();
    mem.write_u64(0x1008, 0).unwrap();
    assert_eq!(
        proc.dispatch(SYS_CLOCK_NANOSLEEP, [1, 1, 0x1000, 0, 0, 0], &mut mem, &mut out2),
        Outcome::Return(0)
    );
    let past = now(&mut proc, &mut mem);
    assert!(past - after < 10_000_000, "an absolute time in the past does not sleep");
    mem.write_u64(0x1008, 1_000_000_000).unwrap();
    assert_eq!(
        proc.dispatch(SYS_NANOSLEEP, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out2),
        Outcome::Return(-EINVAL)
    );
}

/// `writev` reaches every kind of open file, as `write` does. Before, it accepted only the literal descriptors 1
/// and 2: on a scratch file it returned `EBADF`, so TinyCC (whose `fwrite` uses musl's `writev`) wrote an empty
/// object file and still exited 0, and a `dup` of stdout could not be written with `writev` either.
#[test]
fn writev_writes_scratch_files_and_duplicated_stdout() {
    use super::syscalls::{
        EBADF, EFAULT, Outcome, Process, SYS_CLOSE, SYS_DUP, SYS_LSEEK, SYS_OPENAT, SYS_READ, SYS_WRITEV,
    };
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // Two iovecs at 0x1100: "hello, " and "writev\n".
    mem.write_bytes(0x1200, b"hello, ").unwrap();
    mem.write_bytes(0x1300, b"writev\n").unwrap();
    let iov = |mem: &mut Memory| {
        for (i, (base, len)) in [(0x1200u64, 7u64), (0x1300, 7)].into_iter().enumerate() {
            mem.write_bytes(0x1100 + i as u64 * 16, &base.to_le_bytes()).unwrap();
            mem.write_bytes(0x1108 + i as u64 * 16, &len.to_le_bytes()).unwrap();
        }
    };
    iov(&mut mem);

    // A scratch file opened O_WRONLY | O_CREAT | O_TRUNC, as fopen(path, "wb") does.
    mem.write_bytes(0x1000, b"/tmp/writev.o\0").unwrap();
    let fd = match proc.dispatch(
        SYS_OPENAT,
        [-100i64 as u64, 0x1000, 0o1101, 0o644, 0, 0],
        &mut mem,
        &mut out,
    ) {
        Outcome::Return(fd) => fd as u64,
        other => panic!("expected fd, got {other:?}"),
    };
    assert_eq!(
        proc.dispatch(SYS_WRITEV, [fd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );
    // A bad iovec fails the whole call and writes nothing.
    mem.write_bytes(0x1120, &0xdead_0000u64.to_le_bytes()).unwrap();
    mem.write_bytes(0x1128, &4u64.to_le_bytes()).unwrap();
    assert_eq!(
        proc.dispatch(SYS_WRITEV, [fd, 0x1110, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    let fd = match proc.dispatch(SYS_OPENAT, [-100i64 as u64, 0x1000, 0, 0, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) => fd as u64,
        other => panic!("expected fd, got {other:?}"),
    };
    // writev on a read-only descriptor is EBADF, as on Linux.
    assert_eq!(
        proc.dispatch(SYS_WRITEV, [fd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    assert_eq!(
        proc.dispatch(SYS_READ, [fd, 0x1400, 64, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );
    let mut back = [0u8; 14];
    mem.read_bytes(0x1400, &mut back).unwrap();
    assert_eq!(&back, b"hello, writev\n");
    assert_eq!(
        proc.dispatch(SYS_LSEEK, [fd, 0, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );

    // A dup of stdout takes writev too.
    iov(&mut mem);
    let dup = match proc.dispatch(SYS_DUP, [1, 0, 0, 0, 0, 0], &mut mem, &mut out) {
        Outcome::Return(fd) => fd as u64,
        other => panic!("expected fd, got {other:?}"),
    };
    assert_eq!(
        proc.dispatch(SYS_WRITEV, [dup, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );
    assert_eq!(out.out, b"hello, writev\n");
    // A closed descriptor is EBADF.
    assert_eq!(
        proc.dispatch(SYS_WRITEV, [99, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
}

/// A host panic while the guest runs (here a unit-test-only syscall that panics) is a failed run with a diagnosis,
/// pc and instruction word, on every engine: never a dead process, never a pass.
#[test]
fn host_panic_in_a_syscall_is_a_structured_failure() {
    use super::syscalls::TEST_PANIC_SYSCALL;
    // movz x8, #TEST_PANIC_SYSCALL ; svc #0
    let movz_x8 = 0xD280_0000 | ((TEST_PANIC_SYSCALL as u32) << 5) | 8;
    let elf = tiny_elf(&[movz_x8, 0xD400_0001]);
    for t in TIERS {
        let (r, _) = go(&elf, &["panic"], t);
        let Stop::Failed { diagnosis, status } = &r.stop else {
            panic!("expected a failed run on {t:?}: {r:?}")
        };
        assert_eq!(*status, super::runner::EXIT_FAULT, "{t:?}");
        assert!(
            diagnosis.starts_with("internal error: ounce-core panicked in the syscall"),
            "{diagnosis}"
        );
        assert!(
            diagnosis.contains("test-only panic syscall in syscall 2047"),
            "{diagnosis}"
        );
        assert!(diagnosis.contains("pc=0x"), "{diagnosis}");
        assert_eq!(r.detail.stop_kind, "cpu_error");
        let report = r.to_run_report(t);
        assert_eq!(report.exit_code, 12);
        assert_eq!(report.stop_kind, "cpu_error");
        assert!(report.message.as_deref().is_some_and(|m| m.contains("ounce-core bug")));
    }
}

/// Guest pointers and lengths at the top of the address space fail the call (`EFAULT`/`EINVAL`) instead of
/// overflowing host arithmetic, which panics in builds with overflow checks.
#[test]
fn syscall_pointers_near_the_address_space_end_fail_cleanly() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process, SYS_NANOSLEEP, SYS_READV, SYS_WRITEV};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new_deterministic(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let top = u64::MAX - 3;
    for nr in [SYS_READV, SYS_WRITEV] {
        assert_eq!(
            proc.dispatch(nr, [1, top, 2, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-EFAULT),
            "{nr}"
        );
    }
    assert_eq!(
        proc.dispatch(SYS_NANOSLEEP, [top, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    // sigaltstack(ss, old_ss) with either pointer at the top
    assert_eq!(
        proc.dispatch(132, [top, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    assert_eq!(
        proc.dispatch(132, [0, top, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    // mremap with a length that page-aligns past the end of the address space
    assert_eq!(
        proc.dispatch(216, [0x1000, u64::MAX, 0x1000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(216, [0x1000, 0x1000, u64::MAX - 2, 1, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
}

/// libc startup calls `set_robust_list` (99) and glibc 2.35+ calls `rseq` (293). Both stopped `run-elf` as an
/// unimplemented syscall (exit 70). Now `set_robust_list` succeeds (EINVAL for a wrong size, as on Linux) and
/// `rseq` returns ENOSYS, as a kernel without CONFIG_RSEQ does, so libc carries on without it.
#[test]
fn set_robust_list_and_rseq_return_and_the_guest_continues() {
    use super::syscalls::{EINVAL, ENOSYS, Outcome, Process};
    use crate::mmu::Memory;
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    assert_eq!(
        proc.dispatch(99, [0x2000, 24, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(99, [0x2000, 16, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(293, [0x3000, 32, 0, 0x5305_3053, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOSYS)
    );
    // the process keeps running: a later syscall still answers
    assert_eq!(
        proc.dispatch(99, [0, 24, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
}

#[test]
fn landlock_syscalls_return_enosys_and_are_named() {
    use super::syscalls::{ENOSYS, Outcome, Process, syscall_name};
    use crate::mmu::Memory;
    assert_eq!(syscall_name(444), Some("landlock_create_ruleset"));
    assert_eq!(syscall_name(445), Some("landlock_add_rule"));
    assert_eq!(syscall_name(446), Some("landlock_restrict_self"));
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    for nr in [444, 445, 446] {
        assert_eq!(
            proc.dispatch(nr, [0, 0, 1, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-ENOSYS)
        );
    }
}

const DIRENTINO: &[u8] = include_bytes!("../../tests/linux-elf/bin/direntino.elf");

/// `direntino.c`: a directory listing gives each name the inode number `fstatat` gives it. `direntino.expected` is
/// what this same ELF prints under `qemu-aarch64` 8.2.2.
#[test]
fn a_directory_listing_gives_the_inode_numbers_stat_gives_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/direntino.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                ..Options::default()
            };
            let r = run(DIRENTINO, &["direntino".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

const DIRPOS: &[u8] = include_bytes!("../../tests/linux-elf/bin/dirpos.elf");

/// `dirpos.c`: lists a scratch directory of 300 files while removing them, as `rm` does, and seeks back to a
/// `d_off`. `dirpos.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2 as uid 1000.
#[test]
fn a_directory_listing_skips_no_name_while_files_are_removed_on_every_tier() {
    let want = normalize_newlines(include_str!("../../tests/linux-elf/dirpos.expected"));
    for tier in TIERS {
        for deterministic in [false, true] {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                deterministic,
                ..Options::default()
            };
            let r = run(DIRPOS, &["dirpos".to_string()], &opts, &mut cap, &mut |_| {});
            let out = String::from_utf8_lossy(&cap.out);
            assert_eq!(out, want, "{tier:?} deterministic={deterministic}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} deterministic={deterministic}: {r:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn host_root_listing_gives_the_host_inode_numbers() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    use std::os::unix::fs::MetadataExt;
    let dir = std::env::temp_dir().join(format!("ounce-dirent-ino-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sub = dir.join("sub");
    std::fs::create_dir_all(sub.join("inner")).unwrap();
    std::fs::write(sub.join("file"), b"x").unwrap();
    std::os::unix::fs::symlink("file", sub.join("link")).unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/sub\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o40000, 0, 0, 0], &mut mem, &mut out) else {
        panic!("openat failed");
    };
    let Outcome::Return(len) = proc.dispatch(61, [fd as u64, 0x2000, 0x1000, 0, 0, 0], &mut mem, &mut out) else {
        panic!("getdents64 failed");
    };
    let mut buf = vec![0u8; len as usize];
    mem.read_bytes(0x2000, &mut buf).unwrap();
    let mut listed = Vec::new();
    let mut at = 0;
    while at < buf.len() {
        let ino = u64::from_le_bytes(buf[at..at + 8].try_into().unwrap());
        let reclen = usize::from(u16::from_le_bytes([buf[at + 16], buf[at + 17]]));
        let name: Vec<u8> = buf[at + 19..at + reclen]
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .collect();
        listed.push((String::from_utf8(name).unwrap(), ino));
        at += reclen;
    }
    let want: Vec<(String, u64)> = [".", "..", "file", "inner", "link"]
        .iter()
        .map(|&name| {
            let path = match name {
                "." => sub.clone(),
                ".." => dir.clone(),
                _ => sub.join(name),
            };
            (name.to_string(), std::fs::symlink_metadata(path).unwrap().ino())
        })
        .collect();
    assert_eq!(listed, want);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn host_root_fstat_matches_newfstatat_dev_ino_and_nlink() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-fstat-ino-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("hello.txt"), b"ounce-core").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    for path in [b"/sub/hello.txt\0".as_slice(), b"/sub\0".as_slice()] {
        mem.write_bytes(0x1000, path).unwrap();
        assert_eq!(
            proc.dispatch(79, [at_fdcwd, 0x1000, 0x2000, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out) else {
            panic!("openat failed");
        };
        assert!(fd >= 3);
        assert_eq!(
            proc.dispatch(80, [fd as u64, 0x2100, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        let mut s_at = [0u8; 128];
        let mut s_fd = [0u8; 128];
        mem.read_bytes(0x2000, &mut s_at).unwrap();
        mem.read_bytes(0x2100, &mut s_fd).unwrap();
        // dev, ino, mode, nlink, size must match between newfstatat and fstat
        assert_eq!(s_at[0..8], s_fd[0..8], "st_dev mismatch for {:?}", path);
        assert_eq!(s_at[8..16], s_fd[8..16], "st_ino mismatch for {:?}", path);
        assert_eq!(s_at[16..20], s_fd[16..20], "st_mode mismatch for {:?}", path);
        assert_eq!(s_at[20..24], s_fd[20..24], "st_nlink mismatch for {:?}", path);
        assert_eq!(s_at[48..56], s_fd[48..56], "st_size mismatch for {:?}", path);
        let _ = proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn host_root_stat_reports_the_host_permission_bits() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ounce-root-mode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("tool"), b"x").unwrap();
    for (name, mode) in [("tool", 0o751), ("sub", 0o710)] {
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(mode)).unwrap();
    }

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    for (path, want) in [(b"/tool\0".as_slice(), 0o100751u32), (b"/sub\0".as_slice(), 0o40710)] {
        mem.write_bytes(0x1000, path).unwrap();
        assert_eq!(
            proc.dispatch(79, [at_fdcwd, 0x1000, 0x2000, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out) else {
            panic!("openat failed");
        };
        assert_eq!(
            proc.dispatch(80, [fd as u64, 0x2100, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        for statbuf in [0x2000u64, 0x2100] {
            let mut mode = [0u8; 4];
            mem.read_bytes(statbuf + 16, &mut mode).unwrap();
            assert_eq!(u32::from_le_bytes(mode), want, "st_mode of {path:?}");
        }
        let _ = proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copy_file_range_copies_between_files_and_validates_args() {
    use super::syscalls::{EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/tmp/src.bin\0").unwrap();
    mem.write_bytes(0x1100, b"/tmp/dst.bin\0").unwrap();
    let Outcome::Return(src_fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open src");
    };
    let Outcome::Return(dst_fd) = proc.dispatch(56, [at_fdcwd, 0x1100, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open dst");
    };
    mem.write_bytes(0x2000, b"0123456789abcdef").unwrap();
    assert_eq!(
        proc.dispatch(64, [src_fd as u64, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(16)
    );
    // Reset src offset to 0 and copy 10 bytes using implicit offsets.
    assert_eq!(
        proc.dispatch(62, [src_fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(285, [src_fd as u64, 0, dst_fd as u64, 0, 10, 0], &mut mem, &mut out),
        Outcome::Return(10)
    );
    // Copy remaining 6 bytes via explicit off_in=10, off_out=10.
    mem.write_u64(0x2100, 10).unwrap();
    mem.write_u64(0x2108, 10).unwrap();
    assert_eq!(
        proc.dispatch(
            285,
            [src_fd as u64, 0x2100, dst_fd as u64, 0x2108, 100, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(6)
    );
    assert_eq!(mem.read_u64(0x2100).unwrap(), 16);
    assert_eq!(mem.read_u64(0x2108).unwrap(), 16);
    // Non-zero flags -> EINVAL; overlapping same-inode copy -> EINVAL.
    assert_eq!(
        proc.dispatch(285, [src_fd as u64, 0, dst_fd as u64, 0, 4, 1], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    mem.write_u64(0x2100, 0).unwrap();
    mem.write_u64(0x2108, 2).unwrap();
    assert_eq!(
        proc.dispatch(
            285,
            [src_fd as u64, 0x2100, src_fd as u64, 0x2108, 4, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-EINVAL)
    );
    // Verify copied bytes in dst_fd.
    assert_eq!(
        proc.dispatch(62, [dst_fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(63, [dst_fd as u64, 0x2200, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(16)
    );
    let mut got = [0u8; 16];
    mem.read_bytes(0x2200, &mut got).unwrap();
    assert_eq!(&got, b"0123456789abcdef");
}

#[test]
fn copy_file_range_checks_ebadf_o_append_eisdir_eoverflow_and_host_root() {
    use super::syscalls::{EBADF, EINVAL, EISDIR, EOVERFLOW, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    let dir = std::env::temp_dir().join(format!("ounce-cfr-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("host.txt"), b"from-host-root").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/tmp/cfr_src.bin\0").unwrap();
    mem.write_bytes(0x1100, b"/tmp/cfr_dst.bin\0").unwrap();
    mem.write_bytes(0x1200, b"/tmp\0").unwrap();
    mem.write_bytes(0x1300, b"/host.txt\0").unwrap();

    let Outcome::Return(src_rw) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open src");
    };
    mem.write_bytes(0x2000, b"payload").unwrap();
    assert_eq!(
        proc.dispatch(64, [src_rw as u64, 0x2000, 7, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(7)
    );
    let Outcome::Return(src_wo) = proc.dispatch(56, [at_fdcwd, 0x1000, 1, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open src O_WRONLY");
    };
    let Outcome::Return(dst_ro) = proc.dispatch(56, [at_fdcwd, 0x1100, 0o100, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open dst O_RDONLY");
    };
    let Outcome::Return(dst_append) = proc.dispatch(56, [at_fdcwd, 0x1100, 0o2002, 0o644, 0, 0], &mut mem, &mut out)
    else {
        panic!("open dst O_APPEND");
    };
    let Outcome::Return(dst_rw) = proc.dispatch(56, [at_fdcwd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open dst O_RDWR");
    };
    let Outcome::Return(dir_fd) = proc.dispatch(56, [at_fdcwd, 0x1200, 0o40000, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp dir");
    };
    let Outcome::Return(host_fd) = proc.dispatch(56, [at_fdcwd, 0x1300, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open /host.txt");
    };

    // O_WRONLY fd_in, O_RDONLY fd_out, and O_APPEND fd_out -> EBADF.
    assert_eq!(
        proc.dispatch(285, [src_wo as u64, 0, dst_rw as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    assert_eq!(
        proc.dispatch(285, [src_rw as u64, 0, dst_ro as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    assert_eq!(
        proc.dispatch(285, [src_rw as u64, 0, dst_append as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );

    // Directory as fd_in or fd_out (always O_RDONLY) -> EISDIR, not EBADF.
    assert_eq!(
        proc.dispatch(285, [dir_fd as u64, 0, dst_rw as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EISDIR)
    );
    assert_eq!(
        proc.dispatch(285, [src_rw as u64, 0, dir_fd as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EISDIR)
    );

    // loff_t overflow on out_off + n -> EOVERFLOW.
    mem.write_u64(0x2100, 0).unwrap();
    mem.write_u64(0x2108, i64::MAX as u64 - 2).unwrap();
    assert_eq!(
        proc.dispatch(
            285,
            [src_rw as u64, 0x2100, dst_rw as u64, 0x2108, 4, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(-EOVERFLOW)
    );

    // Non-file stream -> EINVAL.
    assert_eq!(
        proc.dispatch(285, [0, 0, dst_rw as u64, 0, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // Copy from --root host file into scratch /tmp file.
    assert_eq!(
        proc.dispatch(285, [host_fd as u64, 0, dst_rw as u64, 0, 14, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );
    assert_eq!(
        proc.dispatch(62, [dst_rw as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(63, [dst_rw as u64, 0x2200, 14, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(14)
    );
    let mut got = [0u8; 14];
    mem.read_bytes(0x2200, &mut got).unwrap();
    assert_eq!(&got, b"from-host-root");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mkdirat_creates_scratch_dirs_and_rejects_rofs_or_invalid_parents() {
    use super::syscalls::{EEXIST, EISDIR, ENOENT, ENOTDIR, ENOTEMPTY, EROFS, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    // Without --root: "/" and "/var" exist as fixed parent dirs (so `mkdir -p /var/tmp/a` works);
    // other paths outside scratch return ENOENT.
    mem.write_bytes(0x1000, b"/\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    mem.write_bytes(0x1000, b"/var\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    mem.write_bytes(0x1000, b"/usr/lib/__pycache__\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    // Missing parent -> ENOENT (both mkdirat and openat(O_CREAT))
    mem.write_bytes(0x1000, b"/tmp/missing/child\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    // Create /tmp/dir and nested /tmp/dir/sub
    mem.write_bytes(0x1000, b"/tmp/dir\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    // openat(O_CREAT | O_RDONLY) on existing directory -> EISDIR
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1000, 0o100, 0o644, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EISDIR)
    );
    mem.write_bytes(0x1100, b"/tmp/dir/sub\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1100, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // chdir into /tmp/dir succeeds
    assert_eq!(
        proc.dispatch(49, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // unlink without AT_REMOVEDIR -> EISDIR; AT_REMOVEDIR on non-empty -> ENOTEMPTY
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EISDIR)
    );
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1000, 0x200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTEMPTY)
    );
    // Removing child then parent succeeds
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1100, 0x200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1000, 0x200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // File as parent -> ENOTDIR (both mkdirat and openat(O_CREAT))
    mem.write_bytes(0x1200, b"/tmp/f\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1200, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open file");
    };
    let _ = proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out);
    mem.write_bytes(0x1300, b"/tmp/f/child\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1300, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTDIR)
    );
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1300, 0o102, 0o644, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTDIR)
    );

    // With --root: EEXIST, ENOENT, ENOTDIR, and EROFS match Linux mount semantics.
    let dir = std::env::temp_dir().join(format!("ounce-mkdirat-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("usr/lib")).unwrap();
    std::fs::write(dir.join("usr/lib/mod.py"), b"x = 1\n").unwrap();
    proc.set_host_root(&dir).unwrap();

    mem.write_bytes(0x1000, b"/usr/lib\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    mem.write_bytes(0x1000, b"/usr/lib/__pycache__\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );
    mem.write_bytes(0x1000, b"/usr/missing/sub\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    mem.write_bytes(0x1000, b"/usr/lib/mod.py/sub\0").unwrap();
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1000, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTDIR)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn numa_mempolicy_syscalls_return_enosys_and_are_named() {
    use super::syscalls::{ENOSYS, Outcome, Process, syscall_name};
    use crate::mmu::Memory;
    assert_eq!(syscall_name(235), Some("mbind"));
    assert_eq!(syscall_name(236), Some("get_mempolicy"));
    assert_eq!(syscall_name(237), Some("set_mempolicy"));
    assert_eq!(syscall_name(450), Some("set_mempolicy_home_node"));
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    for nr in [235, 236, 237, 450] {
        assert_eq!(
            proc.dispatch(nr, [0x4000_0000, 0x200_0000, 1, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-ENOSYS)
        );
    }
}

#[cfg(unix)]
#[test]
fn open_host_refuses_character_devices_like_dev_urandom_without_oom() {
    use super::syscalls::{ENODEV, Outcome, Process, read_under_root};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(std::path::Path::new("/")).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    for dev in ["/dev/urandom\0", "/dev/zero\0"] {
        mem.write_bytes(0x1000, dev.as_bytes()).unwrap();
        assert_eq!(
            proc.dispatch(56, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(-ENODEV),
            "opening {dev} under --root=/ must return -ENODEV instead of reading unbounded bytes"
        );
    }
    assert!(read_under_root(std::path::Path::new("/"), "/dev/zero").is_err());
}

#[cfg(unix)]
#[test]
fn open_host_refuses_fifo_under_root_without_blocking() {
    use super::syscalls::{ENODEV, Outcome, Process, read_under_root};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pipe");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success(), "mkfifo must succeed");

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;
    mem.write_bytes(0x1000, b"/pipe\0").unwrap();
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENODEV)
    );
    let err = read_under_root(&dir, "/pipe").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn memfd_create_allocates_anonymous_rw_file_and_validates_args() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // NULL name -> EFAULT; unknown flag -> EINVAL; name > 249 bytes -> EINVAL.
    assert_eq!(
        proc.dispatch(279, [0, 1, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
    mem.write_bytes(0x1000, b"libffi\0").unwrap();
    assert_eq!(
        proc.dispatch(279, [0x1000, 0x400, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    let mut long_name = vec![b'a'; 251];
    long_name[250] = 0;
    mem.write_bytes(0x1100, &long_name).unwrap();
    assert_eq!(
        proc.dispatch(279, [0x1100, 1, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // Valid memfd_create with MFD_CLOEXEC returns an open read/write fd.
    let Outcome::Return(fd) = proc.dispatch(279, [0x1000, 1, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("memfd_create failed");
    };
    assert!(fd >= 3);
    // F_GETFD reports FD_CLOEXEC (1).
    assert_eq!(
        proc.dispatch(25, [fd as u64, 1, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(1)
    );
    mem.write_bytes(0x2000, b"hello-memfd").unwrap();
    assert_eq!(
        proc.dispatch(64, [fd as u64, 0x2000, 11, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(11)
    );
    assert_eq!(
        proc.dispatch(62, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(63, [fd as u64, 0x2100, 11, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(11)
    );
    let mut got = [0u8; 11];
    mem.read_bytes(0x2100, &mut got).unwrap();
    assert_eq!(&got, b"hello-memfd");
    assert_eq!(
        proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
}

#[test]
fn utimensat_handles_futimens_paths_and_validation() {
    use super::syscalls::{EBADF, EINVAL, ENOENT, EROFS, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-utimensat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ro.txt"), b"ro").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    // Create /tmp/t and call futimens(fd, NULL) and utimensat(AT_FDCWD, "/tmp/t", times, 0)
    mem.write_bytes(0x1000, b"/tmp/t\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/t");
    };
    assert_eq!(
        proc.dispatch(88, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Valid timespec array (sec=100, nsec=500; sec=0, nsec=UTIME_NOW)
    mem.write_u64(0x2000, 100).unwrap();
    mem.write_u64(0x2008, 500).unwrap();
    mem.write_u64(0x2010, 0).unwrap();
    mem.write_u64(0x2018, 0x3fff_ffff).unwrap();
    assert_eq!(
        proc.dispatch(88, [at_fdcwd, 0x1000, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Invalid tv_nsec -> EINVAL; bad flags -> EINVAL; bad fd -> EBADF
    mem.write_u64(0x2008, 2_000_000_000).unwrap();
    assert_eq!(
        proc.dispatch(88, [at_fdcwd, 0x1000, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(88, [at_fdcwd, 0x1000, 0, 0x1, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(88, [99, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    // Missing scratch file -> ENOENT; --root file -> EROFS
    mem.write_bytes(0x1100, b"/tmp/nope\0").unwrap();
    assert_eq!(
        proc.dispatch(88, [at_fdcwd, 0x1100, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    mem.write_bytes(0x1200, b"/ro.txt\0").unwrap();
    assert_eq!(
        proc.dispatch(88, [at_fdcwd, 0x1200, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fchmod_and_fchmodat_update_scratch_mode_and_reject_rofs() {
    use super::syscalls::{EBADF, EINVAL, ENOENT, EROFS, Outcome, Process, syscall_name};
    use crate::mmu::{Memory, Permission};
    assert_eq!(syscall_name(452), Some("fchmodat2"));
    let dir = std::env::temp_dir().join(format!("ounce-fchmod-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ro.txt"), b"ro").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/tmp/m\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/m");
    };
    assert_eq!(
        proc.dispatch(52, [fd as u64, 0o750, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(80, [fd as u64, 0x2000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut st = [0u8; 128];
    mem.read_bytes(0x2000, &mut st).unwrap();
    assert_eq!(u32::from_le_bytes(st[16..20].try_into().unwrap()), 0o100750);

    // fchmodat and fchmodat2 update mode; invalid flags on fchmodat2 -> EINVAL
    assert_eq!(
        proc.dispatch(53, [at_fdcwd, 0x1000, 0o600, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(452, [at_fdcwd, 0x1000, 0o640, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(452, [at_fdcwd, 0x1000, 0o640, 0x1, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(52, [99, 0o644, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    mem.write_bytes(0x1100, b"/tmp/missing\0").unwrap();
    assert_eq!(
        proc.dispatch(53, [at_fdcwd, 0x1100, 0o644, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    mem.write_bytes(0x1200, b"/ro.txt\0").unwrap();
    assert_eq!(
        proc.dispatch(53, [at_fdcwd, 0x1200, 0o644, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renameat_and_renameat2_move_replace_exchange_and_validate() {
    use super::syscalls::{EBUSY, EEXIST, EINVAL, EISDIR, ENOENT, ENOTDIR, ENOTEMPTY, EROFS, EXDEV, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-renameat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ro.txt"), b"ro").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    let write_str = |m: &mut Memory, addr: u64, s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        m.write_bytes(addr, &b).unwrap();
    };
    let create_file = |p: &mut Process, m: &mut Memory, o: &mut Capture, path: &str, data: &[u8]| {
        write_str(m, 0x1000, path);
        let Outcome::Return(fd) = p.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], m, o) else {
            panic!("open {path}");
        };
        m.write_bytes(0x2800, data).unwrap();
        assert_eq!(
            p.dispatch(64, [fd as u64, 0x2800, data.len() as u64, 0, 0, 0], m, o),
            Outcome::Return(data.len() as i64)
        );
        assert_eq!(p.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], m, o), Outcome::Return(0));
    };
    let read_file = |p: &mut Process, m: &mut Memory, o: &mut Capture, path: &str| -> Vec<u8> {
        write_str(m, 0x1000, path);
        let Outcome::Return(fd) = p.dispatch(56, [at_fdcwd, 0x1000, 0, 0, 0, 0], m, o) else {
            panic!("open {path}");
        };
        let Outcome::Return(n) = p.dispatch(63, [fd as u64, 0x2800, 64, 0, 0, 0], m, o) else {
            panic!("read {path}");
        };
        assert_eq!(p.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], m, o), Outcome::Return(0));
        let mut buf = vec![0u8; n as usize];
        m.read_bytes(0x2800, &mut buf).unwrap();
        buf
    };

    // Basic file rename and replacement
    create_file(&mut proc, &mut mem, &mut out, "/tmp/a.txt", b"alpha");
    create_file(&mut proc, &mut mem, &mut out, "/tmp/b.txt", b"beta");
    write_str(&mut mem, 0x1100, "/tmp/a.txt");
    write_str(&mut mem, 0x1200, "/tmp/b.txt");
    // RENAME_NOREPLACE rejects existing target (and same path)
    assert_eq!(
        proc.dispatch(276, [at_fdcwd, 0x1100, at_fdcwd, 0x1200, 1, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    assert_eq!(
        proc.dispatch(276, [at_fdcwd, 0x1100, at_fdcwd, 0x1100, 1, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    // Invalid flags -> EINVAL
    assert_eq!(
        proc.dispatch(276, [at_fdcwd, 0x1100, at_fdcwd, 0x1200, 3, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(276, [at_fdcwd, 0x1100, at_fdcwd, 0x1200, 4, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // RENAME_EXCHANGE swaps contents
    assert_eq!(
        proc.dispatch(276, [at_fdcwd, 0x1100, at_fdcwd, 0x1200, 2, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(read_file(&mut proc, &mut mem, &mut out, "/tmp/a.txt"), b"beta");
    assert_eq!(read_file(&mut proc, &mut mem, &mut out, "/tmp/b.txt"), b"alpha");
    // renameat replaces target and removes source
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1100, at_fdcwd, 0x1200, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(read_file(&mut proc, &mut mem, &mut out, "/tmp/b.txt"), b"beta");
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1100, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );

    // Directory rename updates descendants and cwd, rejects moving into self or over non-empty dir
    write_str(&mut mem, 0x1300, "/tmp/d1");
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1300, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    create_file(&mut proc, &mut mem, &mut out, "/tmp/d1/child.txt", b"nested");
    assert_eq!(
        proc.dispatch(49, [0x1300, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    write_str(&mut mem, 0x1400, "/tmp/d1/sub");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1300, at_fdcwd, 0x1400, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    write_str(&mut mem, 0x1400, "/tmp/d2");
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1400, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    create_file(&mut proc, &mut mem, &mut out, "/tmp/d2/keep.txt", b"k");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1300, at_fdcwd, 0x1400, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTEMPTY)
    );
    // File over dir -> EISDIR; dir over file -> ENOTDIR
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1200, at_fdcwd, 0x1400, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EISDIR)
    );
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1300, at_fdcwd, 0x1200, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOTDIR)
    );
    // Move /tmp/d1 -> /tmp/d3 updates child and cwd
    write_str(&mut mem, 0x1500, "/tmp/d3");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1300, at_fdcwd, 0x1500, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(read_file(&mut proc, &mut mem, &mut out, "/tmp/d3/child.txt"), b"nested");
    let Outcome::Return(n) = proc.dispatch(17, [0x2900, 64, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("getcwd");
    };
    let mut cwd = vec![0u8; n as usize];
    mem.read_bytes(0x2900, &mut cwd).unwrap();
    assert_eq!(&cwd, b"/tmp/d3\0");

    // Mount roots -> EBUSY; --root -> --root -> EROFS; --root -> /tmp -> EXDEV
    write_str(&mut mem, 0x1600, "/tmp");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1600, at_fdcwd, 0x1500, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBUSY)
    );
    write_str(&mut mem, 0x1600, "/ro.txt");
    write_str(&mut mem, 0x1700, "/ro2.txt");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1600, at_fdcwd, 0x1700, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );
    write_str(&mut mem, 0x1700, "/tmp/moved.txt");
    assert_eq!(
        proc.dispatch(38, [at_fdcwd, 0x1600, at_fdcwd, 0x1700, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EXDEV)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn linkat_creates_hard_links_and_preserves_inode_across_unlink() {
    use super::syscalls::{EEXIST, EINVAL, ENOENT, EPERM, EROFS, EXDEV, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-linkat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ro.txt"), b"ro").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    let write_str = |m: &mut Memory, addr: u64, s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        m.write_bytes(addr, &b).unwrap();
    };

    // Create /tmp/orig with content
    write_str(&mut mem, 0x1000, "/tmp/orig");
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/orig");
    };
    mem.write_bytes(0x2800, b"shared-inode").unwrap();
    assert_eq!(
        proc.dispatch(64, [fd as u64, 0x2800, 12, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(12)
    );
    assert_eq!(
        proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Hard link /tmp/orig -> /tmp/hard
    write_str(&mut mem, 0x1100, "/tmp/hard");
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1000, at_fdcwd, 0x1100, 0x400, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Duplicate destination -> EEXIST; invalid flags -> EINVAL
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1000, at_fdcwd, 0x1100, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1000, at_fdcwd, 0x1100, 0x1, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // Both paths share st_ino and report st_nlink == 2
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1000, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1100, 0x2100, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut s1 = [0u8; 128];
    let mut s2 = [0u8; 128];
    mem.read_bytes(0x2000, &mut s1).unwrap();
    mem.read_bytes(0x2100, &mut s2).unwrap();
    assert_eq!(&s1[8..16], &s2[8..16]);
    assert_eq!(u32::from_le_bytes(s1[20..24].try_into().unwrap()), 2);

    // Unlink original; hard link still reads content and now has st_nlink == 1
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1100, 0x2100, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.read_bytes(0x2100, &mut s2).unwrap();
    assert_eq!(u32::from_le_bytes(s2[20..24].try_into().unwrap()), 1);
    let Outcome::Return(fd2) = proc.dispatch(56, [at_fdcwd, 0x1100, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/hard");
    };
    let mut got = [0u8; 12];
    assert_eq!(
        proc.dispatch(63, [fd2 as u64, 0x2900, 12, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(12)
    );
    mem.read_bytes(0x2900, &mut got).unwrap();
    assert_eq!(&got, b"shared-inode");

    // AT_EMPTY_PATH links an open scratch fd to a new path
    write_str(&mut mem, 0x1200, "");
    write_str(&mut mem, 0x1300, "/tmp/from_fd");
    assert_eq!(
        proc.dispatch(
            37,
            [fd2 as u64, 0x1200, at_fdcwd, 0x1300, 0x1000, 0],
            &mut mem,
            &mut out
        ),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(57, [fd2 as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Directories -> EPERM; missing source -> ENOENT; --root -> --root -> EROFS; --root -> /tmp -> EXDEV
    write_str(&mut mem, 0x1400, "/tmp/dir");
    assert_eq!(
        proc.dispatch(34, [at_fdcwd, 0x1400, 0o755, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    write_str(&mut mem, 0x1500, "/tmp/dir_link");
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1400, at_fdcwd, 0x1500, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPERM)
    );
    write_str(&mut mem, 0x1600, "/tmp/missing");
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1600, at_fdcwd, 0x1500, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    write_str(&mut mem, 0x1600, "/ro.txt");
    write_str(&mut mem, 0x1700, "/ro_link.txt");
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1600, at_fdcwd, 0x1700, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );
    assert_eq!(
        proc.dispatch(37, [at_fdcwd, 0x1600, at_fdcwd, 0x1500, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EXDEV)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn symlinkat_creates_reads_follows_and_detects_loops_in_scratch() {
    use super::syscalls::{EEXIST, ELOOP, ENOENT, EROFS, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let dir = std::env::temp_dir().join(format!("ounce-symlinkat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ro.txt"), b"from-root").unwrap();

    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    let write_str = |m: &mut Memory, addr: u64, s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        m.write_bytes(addr, &b).unwrap();
    };

    // Create /tmp/real.txt with content
    write_str(&mut mem, 0x1000, "/tmp/real.txt");
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/real.txt");
    };
    mem.write_bytes(0x2800, b"symlink-ok").unwrap();
    assert_eq!(
        proc.dispatch(64, [fd as u64, 0x2800, 10, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(10)
    );
    assert_eq!(
        proc.dispatch(57, [fd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Relative symlink /tmp/rel -> real.txt
    write_str(&mut mem, 0x1100, "real.txt");
    write_str(&mut mem, 0x1200, "/tmp/rel");
    assert_eq!(
        proc.dispatch(36, [0x1100, at_fdcwd, 0x1200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Duplicate -> EEXIST; under --root -> EROFS
    assert_eq!(
        proc.dispatch(36, [0x1100, at_fdcwd, 0x1200, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    write_str(&mut mem, 0x1300, "/ro_link");
    assert_eq!(
        proc.dispatch(36, [0x1100, at_fdcwd, 0x1300, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EROFS)
    );

    // readlinkat returns "real.txt"
    assert_eq!(
        proc.dispatch(78, [at_fdcwd, 0x1200, 0x2000, 64, 0, 0], &mut mem, &mut out),
        Outcome::Return(8)
    );
    let mut got = [0u8; 8];
    mem.read_bytes(0x2000, &mut got).unwrap();
    assert_eq!(&got, b"real.txt");

    // lstat reports S_IFLNK (0o120777) and size 8; stat follows to regular file of size 10
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1200, 0x2100, 0x100, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut st = [0u8; 128];
    mem.read_bytes(0x2100, &mut st).unwrap();
    assert_eq!(u32::from_le_bytes(st[16..20].try_into().unwrap()), 0o120777);
    assert_eq!(i64::from_le_bytes(st[48..56].try_into().unwrap()), 8);

    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1200, 0x2100, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.read_bytes(0x2100, &mut st).unwrap();
    assert_eq!(u32::from_le_bytes(st[16..20].try_into().unwrap()) & 0o170000, 0o100000);
    assert_eq!(i64::from_le_bytes(st[48..56].try_into().unwrap()), 10);

    // O_NOFOLLOW -> ELOOP; O_CREAT|O_EXCL -> EEXIST; normal open reads target
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1200, 0o100000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ELOOP)
    );
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1200, 0o302, 0o644, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EEXIST)
    );
    let Outcome::Return(lfd) = proc.dispatch(56, [at_fdcwd, 0x1200, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open symlink");
    };
    let mut data = [0u8; 10];
    assert_eq!(
        proc.dispatch(63, [lfd as u64, 0x2900, 10, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(10)
    );
    mem.read_bytes(0x2900, &mut data).unwrap();
    assert_eq!(&data, b"symlink-ok");
    assert_eq!(
        proc.dispatch(57, [lfd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Symlink in scratch pointing into --root opens the host file
    write_str(&mut mem, 0x1400, "/ro.txt");
    write_str(&mut mem, 0x1500, "/tmp/to_root");
    assert_eq!(
        proc.dispatch(36, [0x1400, at_fdcwd, 0x1500, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let Outcome::Return(rfd) = proc.dispatch(56, [at_fdcwd, 0x1500, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/to_root");
    };
    let mut rdata = [0u8; 9];
    assert_eq!(
        proc.dispatch(63, [rfd as u64, 0x2900, 9, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(9)
    );
    mem.read_bytes(0x2900, &mut rdata).unwrap();
    assert_eq!(&rdata, b"from-root");
    assert_eq!(
        proc.dispatch(57, [rfd as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // Symlink loop -> ELOOP; unlink removes symlink without removing target
    write_str(&mut mem, 0x1600, "/tmp/loop_b");
    write_str(&mut mem, 0x1700, "/tmp/loop_a");
    assert_eq!(
        proc.dispatch(36, [0x1600, at_fdcwd, 0x1700, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(36, [0x1700, at_fdcwd, 0x1600, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(56, [at_fdcwd, 0x1700, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ELOOP)
    );
    assert_eq!(
        proc.dispatch(35, [at_fdcwd, 0x1200, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1200, 0x2100, 0x100, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
    assert_eq!(
        proc.dispatch(79, [at_fdcwd, 0x1000, 0x2100, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `flock_kat.expected` is what this same ELF printed on real Linux 7.0 on arm64: conflicts between open file
/// descriptions, `dup`, refused upgrades, bad arguments, and a second thread that waits for the lock.
#[test]
fn flock_matches_linux_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/flock_kat.elf");
    let expected = include_str!("../../tests/linux-elf/flock_kat.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["flock_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from real Linux"
        );
    }
}

#[test]
fn fcntl_getlk_reports_f_unlck_and_validates_flock() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/tmp/lock.db\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/lock.db");
    };

    // Valid F_GETLK with F_WRLCK (1) rewrites l_type to F_UNLCK (2)
    let mut flock = [0u8; 32];
    flock[0..2].copy_from_slice(&1i16.to_le_bytes()); // F_WRLCK
    flock[2..4].copy_from_slice(&0i16.to_le_bytes()); // SEEK_SET
    mem.write_bytes(0x2000, &flock).unwrap();
    assert_eq!(
        proc.dispatch(25, [fd as u64, 5, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut out_type = [0u8; 2];
    mem.read_bytes(0x2000, &mut out_type).unwrap();
    assert_eq!(i16::from_le_bytes(out_type), 2);

    // F_OFD_GETLK (36) requires l_pid == 0 and writes F_UNLCK
    flock[0..2].copy_from_slice(&0i16.to_le_bytes()); // F_RDLCK
    flock[24..28].copy_from_slice(&123i32.to_le_bytes());
    mem.write_bytes(0x2000, &flock).unwrap();
    assert_eq!(
        proc.dispatch(25, [fd as u64, 36, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    flock[24..28].copy_from_slice(&0i32.to_le_bytes());
    mem.write_bytes(0x2000, &flock).unwrap();
    assert_eq!(
        proc.dispatch(25, [fd as u64, 36, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    mem.read_bytes(0x2000, &mut out_type).unwrap();
    assert_eq!(i16::from_le_bytes(out_type), 2);

    // F_UNLCK as input to F_GETLK -> EINVAL; unmapped pointer -> EFAULT
    flock[0..2].copy_from_slice(&2i16.to_le_bytes());
    mem.write_bytes(0x2000, &flock).unwrap();
    assert_eq!(
        proc.dispatch(25, [fd as u64, 5, 0x2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(25, [fd as u64, 5, 0x9999_0000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
}

#[test]
fn fcntl_undefined_command_returns_einval_and_keeps_defined_ones_zero() {
    use super::syscalls::{EBADF, EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let at_fdcwd = (-100i64) as u64;

    mem.write_bytes(0x1000, b"/tmp/lock.db\0").unwrap();
    let Outcome::Return(fd) = proc.dispatch(56, [at_fdcwd, 0x1000, 0o102, 0o644, 0, 0], &mut mem, &mut out) else {
        panic!("open /tmp/lock.db");
    };
    let fd = fd as u64;

    // A command number Linux does not define answers EINVAL, as a real kernel does.
    assert_eq!(
        proc.dispatch(25, [fd, 9999, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );

    // Every command number Linux defines but the guest holds no state for still returns 0.
    for cmd in [
        6, 7, 8, 9, 10, 11, 15, 17, 37, 38, 1024, 1025, 1026, 1027, 1029, 1031, 1032, 1033, 1034, 1035, 1036, 1037,
        1038,
    ] {
        assert_eq!(
            proc.dispatch(25, [fd, cmd, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0),
            "fcntl cmd {cmd} should return 0"
        );
    }

    // F_GETOWN_EX writes out the owner, which the guest now keeps: a null pointer is EFAULT, as on Linux.
    assert_eq!(
        proc.dispatch(25, [fd, 16, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    // An unknown command on a bad descriptor still reports EBADF first.
    assert_eq!(
        proc.dispatch(25, [0x7fff_ffff, 9999, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
}

const SYSCALLS_ELF: &[u8] = include_bytes!("../../tests/linux-elf/bin/syscalls.elf");

/// `tests/linux-elf/src/syscalls.c`, run with the deterministic clock. Every printed line is one
/// syscall result; `done` is followed by `tgkill(SIGABRT)`, which ends the guest with status 134.
fn run_guest(args: &[&str], tier: CpuTier, root: Option<std::path::PathBuf>) -> (Report, String, String) {
    let argv: Vec<String> = args.iter().copied().map(str::to_string).collect();
    let mut cap = Capture::default();
    let opts = Options {
        tier,
        deterministic: true,
        root,
        ..Options::default()
    };
    let report = run(SYSCALLS_ELF, &argv, &opts, &mut cap, &mut |_| {});
    (
        report,
        String::from_utf8_lossy(&cap.out).into_owned(),
        String::from_utf8_lossy(&cap.err).into_owned(),
    )
}

fn assert_guest_syscall_lines(report: &Report, out: &str, err: &str, checks: usize) {
    assert_eq!(report.stop, Stop::Exited(134), "{:?}\n{out}\n{err}", report.stop);
    // clone3 is still ENOSYS, and no longer worth a note now that clone can fork
    assert!(err.is_empty(), "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), checks + 1, "{out}");
    assert_eq!(lines[checks], "done", "{out}");
    for line in &lines[..checks] {
        assert!(line.ends_with(": ok"), "{line}\n{out}");
    }
}

/// Syscalls that no other guest fixture reaches. Each one is checked for its result and, where the
/// emulator can fail the call, for one error. `getpid`/`getppid`/`getuid`/`geteuid`/`getgid`/
/// `getegid`, `getgroups`, `sched_yield`, `set_tid_address` and `umask` have no failure return;
/// `socket`, `sendfile` and `clone3` only fail, and that failure is the result.
#[test]
fn guest_syscall_suite_checks_results_and_errors() {
    for tier in TIERS {
        let (report, out, err) = run_guest(&["syscalls"], tier, None);
        assert_guest_syscall_lines(&report, &out, &err, 176);
    }
}

/// `readlinkat` of a real symlink, and the read-only `--root` errors (`EROFS`, `EACCES`).
#[cfg(unix)]
#[test]
fn guest_syscall_suite_covers_root_symlink_and_read_only_errors() {
    for tier in TIERS {
        let dir = std::env::temp_dir().join(format!("ounce_syscall_root_{}_{tier:?}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("motd"), b"hi\n").unwrap();
        std::os::unix::fs::symlink("inside", dir.join("link")).unwrap();
        let (report, out, err) = run_guest(&["syscalls", "root"], tier, Some(dir.clone()));
        assert_guest_syscall_lines(&report, &out, &err, 182);
        assert!(out.contains("\nreadlinkat: ok\n"), "{out}");
        assert!(out.contains("\nsetxattr EROFS: ok\n"), "{out}");
        assert!(out.contains("\nfaccessat EROFS: ok\n"), "{out}");
        assert!(out.contains("\nfaccessat EACCES: ok\n"), "{out}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A `brk` page in the mmap window was never charged. `mremap` used to subtract its
/// length from a zero budget and panic. Linux moves that vma; the bytes move with it,
/// and only bytes the mmap ledger charged are released.
#[test]
fn mremap_moves_a_brk_page_without_underflowing_the_budget() {
    use super::elf::PAGE;
    use super::layout::Layout;
    use super::syscalls::{Outcome, Process, SYS_BRK, SYS_MMAP, SYS_MREMAP};
    use crate::mmu::Memory;

    let mmap_base = Layout::emulated().mmap_base;

    let mut proc = Process::new(mmap_base);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    assert_eq!(
        proc.dispatch(SYS_BRK, [mmap_base + 2 * PAGE, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return((mmap_base + 2 * PAGE) as i64)
    );
    mem.write_u8(mmap_base, 0xAB).unwrap();
    mem.write_u8(mmap_base + PAGE, 0xCD).unwrap();
    // Shrink in place: the kept byte stays, the tail page is released, the budget is untouched.
    assert_eq!(
        proc.dispatch(SYS_MREMAP, [mmap_base, 2 * PAGE, PAGE, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(mmap_base as i64)
    );
    assert_eq!(mem.read_u8(mmap_base).unwrap(), 0xAB);
    assert!(!mem.is_mapped(mmap_base + PAGE));
    // Grow with MAYMOVE. The old address is the mmap cursor, so the block has to move or the
    // following unmap would drop the copy.
    let Outcome::Return(moved) = proc.dispatch(SYS_MREMAP, [mmap_base, PAGE, 2 * PAGE, 1, 0, 0], &mut mem, &mut out)
    else {
        panic!("mremap of a brk page did not return an address")
    };
    let moved = moved as u64;
    assert_ne!(moved, mmap_base);
    assert_eq!(mem.read_u8(moved).unwrap(), 0xAB);
    assert_eq!(mem.read_u8(moved + PAGE).unwrap(), 0);
    assert!(!mem.is_mapped(mmap_base));
    // The new block is charged at two pages, not a wrapped counter: a fresh mmap still fits.
    let Outcome::Return(extra) = proc.dispatch(SYS_MMAP, [0, PAGE, 3, 0x22, u64::MAX, 0], &mut mem, &mut out) else {
        panic!("mmap after mremap failed")
    };
    assert!(extra > 0);
}

/// A native request that cannot run here (no `nce` feature, or not an AArch64 Linux/macOS host) fails and says why.
/// It never runs on another engine.
#[cfg(not(all(
    feature = "nce",
    target_arch = "aarch64",
    any(target_os = "linux", target_os = "macos")
)))]
#[test]
fn a_native_request_that_cannot_run_here_is_refused_not_run_elsewhere() {
    let (r, out) = go(HELLO, &["hello"], CpuTier::Native);
    assert_eq!(out, "", "nothing ran");
    assert_eq!((r.exit_status(), r.engine, r.instructions), (72, "none", 0));
    let Stop::Failed { diagnosis, .. } = &r.stop else {
        panic!("a refused native run must fail: {:?}", r.stop)
    };
    let expected = if cfg!(feature = "nce") {
        "runs only on AArch64 Linux and macOS hosts"
    } else {
        "needs a build with --features nce"
    };
    assert!(diagnosis.contains(expected), "{diagnosis}");
    let report = r.to_run_report(CpuTier::Native);
    assert_eq!(
        (report.tier, report.silent_fallback, report.stop_kind, report.exit_code),
        ("nce", false, "loader_error", 17)
    );
    assert!(!report.insns_counted);
    assert_eq!(report.guest_exit_status, None);
}

#[test]
fn native_options_that_need_the_emulated_runtime_are_refused() {
    for opts in [
        Options {
            tier: CpuTier::Native,
            deterministic: true,
            ..Options::default()
        },
        Options {
            tier: CpuTier::Native,
            trace_syscalls: true,
            ..Options::default()
        },
        Options {
            tier: CpuTier::Native,
            root: Some(std::path::PathBuf::from(".")),
            ..Options::default()
        },
        Options {
            tier: CpuTier::Native,
            envp: vec!["A=1".into()],
            ..Options::default()
        },
        Options {
            tier: CpuTier::Native,
            cwd: Some("/".into()),
            ..Options::default()
        },
    ] {
        let r = run(HELLO, &["hello".into()], &opts, &mut Capture::default(), &mut |_| {});
        let Stop::Failed { diagnosis, .. } = &r.stop else {
            panic!("expected a refusal: {:?}", r.stop)
        };
        assert!(diagnosis.contains("--cpu=native does not support"), "{diagnosis}");
        assert_eq!(r.exit_status(), 72);
    }
}

#[test]
fn a_native_run_reports_tier_nce_and_no_instruction_count() {
    let native = Report {
        stop: Stop::Exited(7),
        instructions: 0,
        syscalls: 3,
        engine: "Native",
        detail: super::runner::StopDetail {
            stop_kind: "clean_exit",
            ..Default::default()
        },
        insns_native: None,
        insns_fallback: None,
        tier4_fallback_hist: None,
    };
    let report = native.to_run_report(CpuTier::Native);
    assert_eq!(
        (
            report.tier,
            report.silent_fallback,
            report.guest_exit_status,
            report.exit_code
        ),
        ("nce", false, Some(7), 0)
    );
    assert!(!report.insns_counted);
    assert_eq!(report.to_json()["insns_counted"], false);
    // a native request answered by another engine is a fallback, and says so
    let (r, _) = go(EXITCODE, &["exitcode"], CpuTier::Interpreter);
    let fallback = r.to_run_report(CpuTier::Native);
    assert_eq!((fallback.tier, fallback.silent_fallback), ("interpreter", true));
    assert!(fallback.insns_counted);
}

#[test]
fn clock_getres_matches_supported_clocks_and_rejects_bad_clock() {
    use super::syscalls::{EFAULT, EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new_deterministic(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();

    for clk in [0u64, 1, 2, 3, 4, 7] {
        assert_eq!(
            proc.dispatch(114, [clk, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
            Outcome::Return(0)
        );
        assert_eq!(mem.read_u64(0x1000).unwrap(), 0);
        assert_eq!(mem.read_u64(0x1008).unwrap(), 1);
    }
    // NULL res validates clock_id without writing
    assert_eq!(
        proc.dispatch(114, [1, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Unsupported clock_id -> -EINVAL
    assert_eq!(
        proc.dispatch(114, [999, 0x1000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // Unmapped res -> -EFAULT
    assert_eq!(
        proc.dispatch(114, [0, 0x9000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
}

#[test]
fn statx_reports_scratch_and_fd_metadata() {
    use super::syscalls::{ENOENT, Outcome, Process, SYS_OPENAT, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    mem.write_bytes(0x1000, b"/tmp/stx.txt\0").unwrap();
    mem.write_bytes(0x1100, b"hello").unwrap();
    mem.write_bytes(0x1200, b"\0").unwrap();
    mem.write_bytes(0x1300, b"/tmp/missing.txt\0").unwrap();

    // openat(AT_FDCWD=-100, "/tmp/stx.txt", O_CREAT|O_RDWR=0o102, 0o644)
    let Outcome::Return(fd) = proc.dispatch(
        SYS_OPENAT,
        [(-100i64) as u64, 0x1000, 0o102, 0o644, 0, 0],
        &mut mem,
        &mut out,
    ) else {
        panic!("openat failed");
    };
    assert!(fd >= 3);
    assert_eq!(
        proc.dispatch(SYS_WRITE, [fd as u64, 0x1100, 5, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(5)
    );

    // statx(AT_FDCWD, "/tmp/stx.txt", 0, 0x7ff, 0x2000)
    assert_eq!(
        proc.dispatch(291, [(-100i64) as u64, 0x1000, 0, 0x7ff, 0x2000, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u32(0x2000).unwrap(), 0x7ff); // stx_mask
    assert_eq!(mem.read_u32(0x2004).unwrap(), 4096); // stx_blksize
    assert_eq!(mem.read_u32(0x2014).unwrap(), 1000); // stx_uid
    assert_eq!(mem.read_u32(0x2018).unwrap(), 1000); // stx_gid
    assert_eq!(mem.read_u16(0x201c).unwrap() & 0o170000, 0o100000); // S_IFREG
    let ino = mem.read_u64(0x2020).unwrap();
    assert_eq!(mem.read_u64(0x2028).unwrap(), 5); // stx_size
    assert_eq!(mem.read_u64(0x2030).unwrap(), 1); // stx_blocks

    // statx(fd, "", AT_EMPTY_PATH=0x1000, 0x7ff, 0x2200)
    assert_eq!(
        proc.dispatch(291, [fd as u64, 0x1200, 0x1000, 0x7ff, 0x2200, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(mem.read_u64(0x2220).unwrap(), ino);
    assert_eq!(mem.read_u64(0x2228).unwrap(), 5);

    // Missing path -> -ENOENT
    assert_eq!(
        proc.dispatch(291, [(-100i64) as u64, 0x1300, 0, 0x7ff, 0x2400, 0], &mut mem, &mut out),
        Outcome::Return(-ENOENT)
    );
}

#[test]
fn pipe2_transfers_bytes_and_handles_close_flags_and_faults() {
    use super::syscalls::{
        EAGAIN, EBADF, EFAULT, EINVAL, EPIPE, ESPIPE, Outcome, Process, SYS_CLOSE, SYS_DUP, SYS_LSEEK, SYS_PIPE2,
        SYS_READ, SYS_WRITE,
    };
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    ignore_sigpipe(&mut proc, &mut mem);
    let mut out = Capture::default();

    // Unknown flag -> EINVAL, bad pointer -> EFAULT
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x1000, 1, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x9000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );

    // Create pipe with O_CLOEXEC | O_NONBLOCK
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x1000, 0o2004000, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd = mem.read_u32(0x1000).unwrap() as u64;
    let wfd = mem.read_u32(0x1004).unwrap() as u64;
    assert_ne!(rfd, wfd);
    assert!(proc.is_fd_writable(wfd));
    assert!(!proc.is_fd_readable(rfd)); // empty with writer open

    // Empty pipe with open write end returns EAGAIN; lseek returns ESPIPE.
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EAGAIN)
    );
    assert_eq!(
        proc.dispatch(SYS_LSEEK, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESPIPE)
    );

    // Write bytes on wfd, read them back in chunks on rfd.
    mem.write_bytes(0x1100, b"hello pipe!").unwrap();
    assert_eq!(
        proc.dispatch(SYS_WRITE, [wfd, 0x1100, 11, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(11)
    );
    assert!(proc.is_fd_readable(rfd));
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2000, 5, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(5)
    );
    let mut head = [0u8; 5];
    mem.read_bytes(0x2000, &mut head).unwrap();
    assert_eq!(&head, b"hello");
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2005, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(6)
    );
    let mut tail = [0u8; 6];
    mem.read_bytes(0x2005, &mut tail).unwrap();
    assert_eq!(&tail, b" pipe!");

    // Duplicating write end keeps pipe open until both write fds close; then read returns 0 (EOF).
    let Outcome::Return(wfd2) = proc.dispatch(SYS_DUP, [wfd, 0, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("dup failed");
    };
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [wfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2000, 8, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EAGAIN)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [wfd2 as u64, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2000, 8, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_WRITE, [wfd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_READ, [rfd, 0x2000, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );

    // Closing the read end makes writes fail with EPIPE.
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd2 = mem.read_u32(0x1000).unwrap() as u64;
    let wfd3 = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [rfd2, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_WRITE, [wfd3, 0x1100, 4, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPIPE)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [wfd3, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
}

/// Fork shares open file descriptions: the child writes into the parent's pipe, the parent closing its
/// write end does not close the child's, and EOF comes only when the last write end in any sharing
/// process closes. Symmetrically, `EPIPE` comes only when the last read end closes.
#[test]
fn fork_shares_a_pipe_and_closes_it_together() {
    use super::syscalls::{EAGAIN, EPIPE, Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    let mut parent = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    ignore_sigpipe(&mut parent, &mut mem);
    let mut out = Capture::default();
    assert_eq!(
        parent.dispatch(SYS_PIPE2, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd = u64::from(mem.read_u32(0x1000).unwrap());
    let wfd = u64::from(mem.read_u32(0x1004).unwrap());
    let mut child = parent.forked(2);

    mem.write_bytes(0x1100, b"hi\nyo").unwrap();
    assert_eq!(
        child.dispatch(SYS_WRITE, [wfd, 0x1100, 3, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(3)
    );
    // the parent's close of its write end leaves the child's description open
    assert_eq!(
        parent.dispatch(SYS_CLOSE, [wfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        child.dispatch(SYS_WRITE, [wfd, 0x1103, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    assert_eq!(
        parent.dispatch(SYS_READ, [rfd, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(5)
    );
    let mut got = [0u8; 5];
    mem.read_bytes(0x2000, &mut got).unwrap();
    assert_eq!(&got, b"hi\nyo");
    // the child's write end is still open, so an empty read waits instead of reporting EOF
    assert_eq!(
        parent.dispatch(SYS_READ, [rfd, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EAGAIN)
    );
    assert_eq!(
        child.dispatch(SYS_CLOSE, [wfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_READ, [rfd, 0x2000, 16, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );

    // the same, mirrored: writes keep succeeding while any read end is open, then `EPIPE`
    assert_eq!(
        parent.dispatch(SYS_PIPE2, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd = u64::from(mem.read_u32(0x1000).unwrap());
    let wfd = u64::from(mem.read_u32(0x1004).unwrap());
    let mut child = parent.forked(3);
    assert_eq!(
        child.dispatch(SYS_CLOSE, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_WRITE, [wfd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(1)
    );
    assert_eq!(
        parent.dispatch(SYS_CLOSE, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_WRITE, [wfd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPIPE)
    );
}

/// Fork shares file offsets and the scratch file system: the child sees the parent's offset and writes
/// where it points, a close in one process leaves the other's descriptor usable, and a file the child
/// creates is there for the parent to open.
#[test]
fn fork_shares_offsets_and_created_scratch_files() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_LSEEK, SYS_OPENAT, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const AT_FDCWD: u64 = -100i64 as u64;
    let mut parent = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let open = |proc: &mut Process, mem: &mut Memory, out: &mut Capture, path: &[u8]| {
        mem.write_bytes(0x1000, path).unwrap();
        let Outcome::Return(fd) = proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o102, 0, 0, 0], mem, out) else {
            panic!("openat failed");
        };
        assert!(fd >= 0, "openat returned {fd}");
        u64::try_from(fd).unwrap()
    };
    let fd = open(&mut parent, &mut mem, &mut out, b"/tmp/ofdtest\0");
    mem.write_bytes(0x1100, b"ABCDE").unwrap();
    assert_eq!(
        parent.dispatch(SYS_WRITE, [fd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    let mut child = parent.forked(2);
    // `SEEK_CUR` is 1: the shared offset is already 2
    assert_eq!(
        child.dispatch(SYS_LSEEK, [fd, 0, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    assert_eq!(
        child.dispatch(SYS_WRITE, [fd, 0x1102, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    assert_eq!(
        parent.dispatch(SYS_LSEEK, [fd, 0, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(4)
    );
    // closing the child's descriptor does not close the parent's description of the same file
    assert_eq!(
        child.dispatch(SYS_CLOSE, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_LSEEK, [fd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_READ, [fd, 0x2000, 4, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(4)
    );
    let mut got = [0u8; 4];
    mem.read_bytes(0x2000, &mut got).unwrap();
    assert_eq!(&got, b"ABCD");

    let mut child = parent.forked(3);
    let cfd = open(&mut child, &mut mem, &mut out, b"/tmp/ofdmade\0");
    assert_eq!(
        child.dispatch(SYS_WRITE, [cfd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    let pfd = open(&mut parent, &mut mem, &mut out, b"/tmp/ofdmade\0");
    assert_eq!(
        parent.dispatch(SYS_READ, [pfd, 0x2000, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    mem.read_bytes(0x2000, &mut got[..2]).unwrap();
    assert_eq!(&got[..2], b"AB");
}

/// `O_CLOEXEC` is per descriptor: the child's exec closes its cloexec pipe ends without freeing the
/// descriptions the parent still holds, while a descriptor without the flag survives the child's exec.
#[test]
fn forked_child_exec_closes_only_its_own_cloexec_descriptors() {
    use super::syscalls::{EBADF, EPIPE, Outcome, Process, SYS_CLOSE, SYS_OPENAT, SYS_PIPE2, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const AT_FDCWD: u64 = -100i64 as u64;
    const O_CLOEXEC: u64 = 0o2000000;
    let mut parent = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    ignore_sigpipe(&mut parent, &mut mem);
    let mut out = Capture::default();
    assert_eq!(
        parent.dispatch(SYS_PIPE2, [0x1000, O_CLOEXEC, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd = u64::from(mem.read_u32(0x1000).unwrap());
    let wfd = u64::from(mem.read_u32(0x1004).unwrap());
    mem.write_bytes(0x1000, b"/tmp/ofdcloexec\0").unwrap();
    let Outcome::Return(ffd) = parent.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o102, 0, 0, 0], &mut mem, &mut out)
    else {
        panic!("openat failed");
    };
    let ffd = u64::try_from(ffd).unwrap();

    let mut child = parent.forked(2);
    child.exec_reset(0x10_0000, "/prog", &[], Vec::new());
    mem.write_bytes(0x1100, b"ok").unwrap();
    assert_eq!(
        child.dispatch(SYS_WRITE, [wfd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    // the parent's pipe description is untouched by the child's exec close
    assert_eq!(
        parent.dispatch(SYS_WRITE, [wfd, 0x1100, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    assert_eq!(
        parent.dispatch(SYS_READ, [rfd, 0x2000, 2, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(2)
    );
    // and the non-cloexec file still works in the child, at the shared offset
    assert_eq!(
        child.dispatch(SYS_WRITE, [ffd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(1)
    );
    assert_eq!(
        parent.dispatch(SYS_READ, [ffd, 0x2000, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_CLOSE, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        parent.dispatch(SYS_WRITE, [wfd, 0x1100, 1, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EPIPE)
    );
}

/// A child's exec replaces only its own `/proc/self/exe`: the parent keeps the image it started
/// with, and the child reads its new one.
#[test]
fn a_child_exec_does_not_replace_the_parents_proc_self_exe_image() {
    use super::syscalls::{Outcome, Process, SYS_OPENAT, SYS_READ};
    use crate::mmu::{Memory, Permission};

    const AT_FDCWD: u64 = -100i64 as u64;
    let mut parent = Process::new(0x10_0000);
    parent.set_exe("/parent");
    parent.set_exe_image(b"parent-image");
    let mut child = parent.forked(2);
    child.exec_reset(0x10_0000, "/child", b"child-image", Vec::new());
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/proc/self/exe\0").unwrap();
    let mut out = Capture::default();
    let read_exe = |proc: &mut Process, mem: &mut Memory, out: &mut Capture| -> Vec<u8> {
        let Outcome::Return(fd) = proc.dispatch(SYS_OPENAT, [AT_FDCWD, 0x1000, 0, 0, 0, 0], mem, out) else {
            panic!("openat failed");
        };
        assert!(fd >= 0, "openat returned {fd}");
        let Outcome::Return(n) = proc.dispatch(SYS_READ, [fd as u64, 0x1100, 32, 0, 0, 0], mem, out) else {
            panic!("read failed");
        };
        let mut bytes = vec![0u8; n as usize];
        mem.read_bytes(0x1100, &mut bytes).unwrap();
        bytes
    };
    assert_eq!(read_exe(&mut child, &mut mem, &mut out), b"child-image");
    assert_eq!(read_exe(&mut parent, &mut mem, &mut out), b"parent-image");
}

#[test]
fn fadvise64_validates_fd_pipe_and_advice() {
    use super::syscalls::{EBADF, EINVAL, ESPIPE, Outcome, Process, SYS_CLOSE, SYS_FADVISE64, SYS_PIPE2};
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // Open fd (stdin = 0) with POSIX_FADV_SEQUENTIAL (2) -> 0
    assert_eq!(
        proc.dispatch(SYS_FADVISE64, [0, 0, 0, 2, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Closed fd -> EBADF
    assert_eq!(
        proc.dispatch(SYS_FADVISE64, [99, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EBADF)
    );
    // Negative length or bad advice (> 5) -> EINVAL
    assert_eq!(
        proc.dispatch(SYS_FADVISE64, [0, 0, (-1i64) as u64, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    assert_eq!(
        proc.dispatch(SYS_FADVISE64, [0, 0, 0, 6, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // Pipe fd -> ESPIPE
    assert_eq!(
        proc.dispatch(SYS_PIPE2, [0x1000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let rfd = mem.read_u32(0x1000).unwrap() as u64;
    let wfd = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(
        proc.dispatch(SYS_FADVISE64, [rfd, 0, 0, 2, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESPIPE)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [rfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    assert_eq!(
        proc.dispatch(SYS_CLOSE, [wfd, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
}

#[test]
fn mincore_reports_mapped_and_unmapped_ranges() {
    use super::syscalls::{EFAULT, EINVAL, ENOMEM, Outcome, Process, SYS_MINCORE};
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1_0000, 0x3000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // Mapped 2.5 pages -> rounds up to 3 pages of 1s
    assert_eq!(
        proc.dispatch(SYS_MINCORE, [0x1_0000, 0x2500, 0x1_2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut vec = [0u8; 3];
    mem.read_bytes(0x1_2000, &mut vec).unwrap();
    assert_eq!(vec, [1, 1, 1]);

    // Zero length -> 0
    assert_eq!(
        proc.dispatch(SYS_MINCORE, [0x1_0000, 0, 0x9_0000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    // Unaligned addr -> EINVAL
    assert_eq!(
        proc.dispatch(SYS_MINCORE, [0x1_0001, 0x1000, 0x1_2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EINVAL)
    );
    // Range crossing into unmapped page -> ENOMEM
    assert_eq!(
        proc.dispatch(SYS_MINCORE, [0x1_0000, 0x4000, 0x1_2000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ENOMEM)
    );
    // Unwritable vec -> EFAULT
    assert_eq!(
        proc.dispatch(SYS_MINCORE, [0x1_0000, 0x1000, 0x9_0000, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
}

#[test]
fn sysinfo_and_getpgid_report_process_and_memory_info() {
    use super::syscalls::{EFAULT, ESRCH, Outcome, PID, Process, SYS_GETPGID, SYS_SYSINFO};
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();

    assert_eq!(
        proc.dispatch(SYS_GETPGID, [0, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(PID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETPGID, [PID, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(PID as i64)
    );
    assert_eq!(
        proc.dispatch(SYS_GETPGID, [999, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-ESRCH)
    );

    let info_ptr = 0x2_0000u64;
    mem.map_range(info_ptr, 0x1000, Permission::READ_WRITE);
    assert_eq!(
        proc.dispatch(SYS_SYSINFO, [info_ptr, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(0)
    );
    let mut buf = [0u8; 112];
    mem.read_bytes(info_ptr, &mut buf).unwrap();
    let totalram = u64::from_le_bytes(buf[32..40].try_into().unwrap());
    let freeram = u64::from_le_bytes(buf[40..48].try_into().unwrap());
    let procs = u16::from_le_bytes(buf[80..82].try_into().unwrap());
    let mem_unit = u32::from_le_bytes(buf[104..108].try_into().unwrap());
    assert_eq!(totalram, 1 << 30);
    assert!(freeram <= totalram);
    assert_eq!(procs, 1);
    assert_eq!(mem_unit, 1);

    assert_eq!(
        proc.dispatch(SYS_SYSINFO, [0x9_0000, 0, 0, 0, 0, 0], &mut mem, &mut out),
        Outcome::Return(-EFAULT)
    );
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn ubuntu_glibc_dynamic_binary_runs_under_root() {
    let Ok(bytes) = std::fs::read("/bin/echo") else {
        return;
    };
    if !std::path::Path::new("/lib/ld-linux-aarch64.so.1").exists() {
        return;
    }
    for tier in TIERS {
        let mut cap = Capture::default();
        let opts = Options {
            tier,
            root: Some(std::path::PathBuf::from("/")),
            ..Options::default()
        };
        let r = run(
            &bytes,
            &["echo".into(), "hello".into(), "glibc".into()],
            &opts,
            &mut cap,
            &mut |_| {},
        );
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(String::from_utf8_lossy(&cap.out), "hello glibc\n", "{tier:?}");
    }
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn ubuntu_glibc_dynamic_coreutils_run_under_root() {
    if !std::path::Path::new("/lib/ld-linux-aarch64.so.1").exists() {
        return;
    }
    let cases: &[(&str, &[&str], &[u8], &str, bool)] = &[
        ("/bin/cat", &["cat"], b"hello from cat\n", "hello from cat\n", true),
        (
            "/usr/bin/tr",
            &["tr", "a-z", "A-Z"],
            b"ounce-core\n",
            "OUNCE-CORE\n",
            true,
        ),
        ("/usr/bin/wc", &["wc", "-c"], b"1234567890", "10", false),
        (
            "/usr/bin/base64",
            &["base64"],
            b"ounce-core",
            "b3VuY2UtY29yZQ==\n",
            true,
        ),
        (
            "/usr/bin/sha256sum",
            &["sha256sum"],
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            false,
        ),
    ];
    for &(path, args, stdin, expected, exact) in cases {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let argv: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                root: Some(std::path::PathBuf::from("/")),
                ..Options::default()
            };
            let r = super::runner::run_with_stdin(&bytes, &argv, &opts, stdin, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(0), "{path} on {tier:?}: {r:?}");
            let got = String::from_utf8_lossy(&cap.out);
            if exact {
                assert_eq!(got, expected, "{path} on {tier:?}");
            } else {
                assert!(got.trim().starts_with(expected), "{path} on {tier:?}: got {got:?}");
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
#[test]
fn ubuntu_glibc_dynamic_cli_tools_run_under_root() {
    if !std::path::Path::new("/lib/ld-linux-aarch64.so.1").exists() {
        return;
    }
    let cases: &[(&[&str], &[&str], &[u8], &[u8])] = &[
        (
            &["/bin/grep", "/usr/bin/grep"],
            &["grep", "bar"],
            b"foo\nbar\nbaz\n",
            b"bar\n",
        ),
        (
            &["/bin/sed", "/usr/bin/sed"],
            &["sed", "s/foo/BAR/g"],
            b"foo 1 foo\n",
            b"BAR 1 BAR\n",
        ),
        (&["/usr/bin/sort", "/bin/sort"], &["sort"], b"c\na\nb\n", b"a\nb\nc\n"),
        (
            &["/usr/bin/awk"],
            &["awk", "{print $2, $1}"],
            b"hello world\n",
            b"world hello\n",
        ),
        (&["/bin/gzip", "/usr/bin/gzip"], &["gzip", "-c"], b"hello gzip\n", b""),
        (
            &["/usr/bin/python3"],
            &["python3", "-S", "-c", "print(6*7)"],
            b"",
            b"42\n",
        ),
        (
            &["/usr/bin/python3"],
            &[
                "python3",
                "-S",
                "-c",
                "import json, hashlib, math; print(json.dumps({\"h\": hashlib.sha256(b\"ounce\").hexdigest()[:8], \"s\": int(math.sqrt(1764))}, sort_keys=True))",
            ],
            b"",
            b"{\"h\": \"35b749ee\", \"s\": 42}\n",
        ),
        (
            &["/usr/bin/diff", "/bin/diff"],
            &["diff", "/etc/hostname", "/etc/hostname"],
            b"",
            b"",
        ),
        (&["/bin/tar", "/usr/bin/tar"], &["tar", "--version"], b"", b""),
        (&["/usr/bin/git"], &["git", "--version"], b"", b""),
        (&["/usr/bin/file"], &["file", "/bin/echo"], b"", b""),
        (&["/usr/bin/jq"], &["jq", "-n", "6*7"], b"", b"42\n"),
        (
            &["/usr/bin/sqlite3"],
            &["sqlite3", ":memory:", "select 6*7;"],
            b"",
            b"42\n",
        ),
    ];
    let mut failures = Vec::new();
    for &(paths, args, stdin, expected) in cases {
        let Some((path, bytes)) = paths.iter().find_map(|p| std::fs::read(p).ok().map(|b| (*p, b))) else {
            continue;
        };
        let argv: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        for tier in TIERS {
            let mut cap = Capture::default();
            let opts = Options {
                tier,
                max_instructions: 500_000_000,
                root: Some(std::path::PathBuf::from("/")),
                ..Options::default()
            };
            let r = super::runner::run_with_stdin(&bytes, &argv, &opts, stdin, &mut cap, &mut |_| {});
            if r.stop != Stop::Exited(0) {
                failures.push(format!(
                    "{path} on {tier:?}: {:?}; stderr={}",
                    r.stop,
                    String::from_utf8_lossy(&cap.err)
                ));
                break;
            }
            if args[0] == "gzip" {
                if !(cap.out.starts_with(&[0x1f, 0x8b]) && cap.out.len() > 10) {
                    failures.push(format!(
                        "{path} on {tier:?}: unexpected gzip output len={}",
                        cap.out.len()
                    ));
                    break;
                }
            } else if args[0] == "tar" {
                if !cap.out.starts_with(b"tar (") {
                    failures.push(format!(
                        "{path} on {tier:?}: unexpected tar output={:?}",
                        String::from_utf8_lossy(&cap.out)
                    ));
                    break;
                }
            } else if args[0] == "git" {
                if !cap.out.starts_with(b"git version ") {
                    failures.push(format!(
                        "{path} on {tier:?}: unexpected git output={:?}",
                        String::from_utf8_lossy(&cap.out)
                    ));
                    break;
                }
            } else if args[0] == "file" {
                if !String::from_utf8_lossy(&cap.out).contains("ELF") {
                    failures.push(format!(
                        "{path} on {tier:?}: unexpected file output={:?}",
                        String::from_utf8_lossy(&cap.out)
                    ));
                    break;
                }
            } else if cap.out.as_slice() != expected {
                failures.push(format!(
                    "{path} on {tier:?}: stdout={:?} expected={:?}",
                    String::from_utf8_lossy(&cap.out),
                    String::from_utf8_lossy(expected)
                ));
                break;
            }
        }
    }
    assert!(failures.is_empty(), "CLI tool failures:\n{}", failures.join("\n"));
}

#[test]
fn environment_and_working_directory_reach_the_program() {
    for t in TIERS {
        // default: empty environment, working directory "/"
        let (r, out) = go(ENVCWD, &["envcwd"], t);
        assert_eq!(r.stop, Stop::Exited(0), "{r:?}");
        assert_eq!(out, "cwd: /\n");
        let root = std::env::temp_dir().join(format!("ounce_envcwd_{}_{t:?}", std::process::id()));
        std::fs::create_dir_all(root.join("work/sub")).unwrap();
        let mut opts = Options {
            tier: t,
            envp: vec!["A=1".into(), "TMPDIR=/tmp".into()],
            root: Some(root.clone()),
            cwd: Some("/work/./sub/".into()),
            ..Options::default()
        };
        let mut cap = Capture::default();
        let r = run(ENVCWD, &["envcwd".into()], &opts, &mut cap, &mut |_| {});
        assert_eq!(r.stop, Stop::Exited(0), "{r:?}");
        assert_eq!(
            String::from_utf8_lossy(&cap.out),
            "env: A=1\nenv: TMPDIR=/tmp\ncwd: /work/sub\n"
        );
        // a directory the guest cannot see stops the run before the program starts
        for missing in ["/work/nope", "/tmp/nope"] {
            opts.cwd = Some(missing.into());
            let r = run(ENVCWD, &["envcwd".into()], &opts, &mut Capture::default(), &mut |_| {});
            let Stop::Failed { diagnosis, .. } = &r.stop else {
                panic!("{missing}: {r:?}")
            };
            assert!(diagnosis.contains("--host-cwd"), "{diagnosis}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// What `--inherit-env` hands the guest, checked with a made-up environment: a test must never print or compare
/// the real one, which holds keys.
#[test]
fn inherit_env_copies_variables_and_forces_tmpdir() {
    let vars = [("A", "1"), ("TMPDIR", "/var/folders/x"), ("B", "x=y")];
    let env = super::runner::inherited_env(vars.iter().map(|(k, v)| (k.into(), v.into())));
    assert_eq!(env, ["A=1", "B=x=y", "TMPDIR=/tmp"]);
}

#[test]
fn run_elf_cli_inherit_env_and_host_cwd() {
    use super::runner::cli;
    // `cli` writes guest output straight to the real stdout, past the test harness's capture. The guest here must
    // not print its environment or working directory: with `--inherit-env` those are the host's, keys included.
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/hello.elf").to_string();
    let run_cli = |flags: &[&str]| {
        let mut a: Vec<String> = flags.iter().map(|s| s.to_string()).collect();
        a.extend(["--".into(), fixture.clone()]);
        cli(&a)
    };
    assert_eq!(run_cli(&["--inherit-env"]), 0);
    // --host-cwd needs a --root that contains the working directory (the test runs in the package folder)
    assert_eq!(run_cli(&["--host-cwd"]), 2);
    // The guest's /tmp and /var/tmp are its own scratch area, so with --root=/ it cannot enter a working directory
    // under either (status 72), as when the checkout is there.
    let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
    let in_root = cwd
        .strip_prefix(std::path::Path::new("/").canonicalize().unwrap())
        .unwrap();
    let hidden = in_root.starts_with("tmp") || in_root.starts_with("var/tmp");
    assert_eq!(run_cli(&["--host-cwd", "--root=/"]), if hidden { 72 } else { 0 });
    assert_eq!(run_cli(&["--host-cwd", "--root=."]), 0);
    // a real folder that does not contain the working directory: a child of the working directory never does,
    // whatever the host puts in TMPDIR. `std::env::temp_dir()` was used here, so a TMPDIR above the checkout made
    // this assertion host-dependent (a checkout under TMPDIR exits 0 because the root then does contain the cwd).
    let outside_dir = std::env::current_dir().unwrap().join("src");
    assert!(outside_dir.is_dir(), "{}", outside_dir.display());
    let outside = format!("--root={}", outside_dir.canonicalize().unwrap().display());
    assert_eq!(run_cli(&["--host-cwd", &outside]), 2);
    // the native engine has neither
    for flag in ["--inherit-env", "--host-cwd"] {
        assert_eq!(run_cli(&["--cpu=native", flag]), 2);
    }
}

/// `--stdin` holds 64 MiB. A longer input used to be cut at the limit without a word, and the guest reported
/// success on part of its data (found with `zstd` compressing the 200 MB Silesia corpus).
#[test]
fn run_elf_cli_refuses_stdin_over_the_limit() {
    use super::runner::cli;
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux-elf/bin/hello.elf").to_string();
    let path = std::env::temp_dir().join(format!("ounce-stdin-limit-{}", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    let run = |bytes: u64| {
        file.set_len(bytes).unwrap();
        cli(&[format!("--stdin={}", path.display()), "--".into(), fixture.clone()])
    };
    let at_limit = run(64 << 20);
    let over_limit = run((64 << 20) + 1);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(at_limit, 0);
    assert_eq!(over_limit, 2);
}

/// An epoll instance watched by another is refused, with one note: answering for it badly would change what an
/// event loop does.
#[test]
fn epoll_refuses_nested_watches_with_one_note() {
    use super::syscalls::{EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT: u64 = 0x2000;
    let mut mem = Memory::new();
    mem.map_range(AT, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut proc = Process::new(0x1000);
    mem.write_u64(AT, 1).unwrap(); // EPOLLIN
    let mut call = |nr, a| proc.dispatch(nr, a, &mut mem, &mut out);
    assert_eq!(call(20, [0; 6]), Outcome::Return(3)); // epoll_create1
    assert_eq!(call(20, [0; 6]), Outcome::Return(4));
    assert_eq!(call(19, [0; 6]), Outcome::Return(5)); // eventfd2
    assert_eq!(call(21, [3, 1, 4, AT, 0, 0]), Outcome::Return(-EINVAL));
    assert_eq!(call(21, [3, 1, 4, AT, 0, 0]), Outcome::Return(-EINVAL));
    assert_eq!(call(21, [3, 1, 5, AT, 0, 0]), Outcome::Return(0));
    assert_eq!(
        String::from_utf8_lossy(&out.err),
        "[run-elf] guest asked epoll to watch another epoll instance, which is not supported; epoll_ctl returned EINVAL\n"
    );
}

/// Standard input is all there from the start, so an edge-triggered watch of it reports again after each read that
/// took something: a program then comes back for the end, as it would when a pipe's writer closed.
#[test]
fn edge_triggered_standard_input_comes_back_for_its_end() {
    use super::syscalls::{Outcome, Process};
    use crate::mmu::{Memory, Permission};
    const AT: u64 = 0x2000;
    const BUF: u64 = 0x2100;
    let mut mem = Memory::new();
    mem.map_range(AT, 0x1000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut proc = Process::new(0x1000);
    proc.set_stdin(b"ab".to_vec());
    mem.write_u64(AT, 1 | 1 << 31).unwrap(); // EPOLLIN | EPOLLET
    let mut call = |nr, a| proc.dispatch(nr, a, &mut mem, &mut out);
    let wait = [3, BUF, 1, 0, 0, 8];
    let read = [0, BUF, 16, 0, 0, 0];
    assert_eq!(call(20, [0; 6]), Outcome::Return(3)); // epoll_create1
    assert_eq!(call(21, [3, 1, 0, AT, 0, 0]), Outcome::Return(0)); // add standard input
    assert_eq!(call(22, wait), Outcome::Return(1));
    assert_eq!(call(63, read), Outcome::Return(2));
    assert_eq!(call(22, wait), Outcome::Return(1));
    assert_eq!(call(63, read), Outcome::Return(0));
    assert_eq!(call(22, wait), Outcome::Return(0));
}

/// `epoll` as a program sees it, on every engine: each line is what real arm64 Linux printed
/// (`tests/linux-elf/libc/epoll.c`).
#[test]
fn epoll_answers_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/epoll.elf");
    let expected = include_str!("../../tests/linux-elf/epoll.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["epoll".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}"
            );
        }
    }
}

/// `O_ASYNC` and `SIGIO` on every engine: each line is what real Linux 6.18 printed
/// (`tests/linux-elf/libc/sigio.c`).
#[test]
fn async_sockets_and_pipes_signal_their_owner_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/sigio.elf");
    let expected = include_str!("../../tests/linux-elf/sigio.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["sigio".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}: {r:?}"
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
        }
    }
}

/// `PR_SET_PDEATHSIG` on every engine: each line is what real Linux 6.18 printed
/// (`tests/linux-elf/libc/pdeathsig.c`).
#[test]
fn the_parent_death_signal_answers_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/pdeathsig.elf");
    let expected = include_str!("../../tests/linux-elf/pdeathsig.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["pdeathsig".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}: {r:?}"
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
        }
    }
}

/// System V shared memory on every engine: each line is what real Linux 6.18 printed
/// (`tests/linux-elf/libc/sysvshm.c`).
#[test]
fn system_v_shared_memory_answers_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/sysvshm.elf");
    let expected = include_str!("../../tests/linux-elf/sysvshm.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["sysvshm".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}: {r:?}"
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
        }
    }
}

/// Edge-triggered watches on every engine: each line is what real Linux 6.18 printed
/// (`tests/linux-elf/libc/epollet.c`).
#[test]
fn edge_triggered_epoll_answers_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/epollet.elf");
    let expected = include_str!("../../tests/linux-elf/epollet.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["epollet".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}: {r:?}"
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
        }
    }
}

/// Stream sockets between programs, on every engine: each line is what real Linux printed
/// (`tests/linux-elf/libc/sockets.c`).
#[test]
fn loopback_and_unix_sockets_answer_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/sockets.elf");
    let expected = include_str!("../../tests/linux-elf/sockets.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["sockets".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}: {r:?}"
            );
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
        }
    }
}

/// No socket of a guest reaches the host: a TCP listener on the host's loopback and a socket file under `--root` both
/// refuse the guest's connect, neither sees a connection, and `--root` takes no new socket file.
#[cfg(unix)]
#[test]
fn a_guest_socket_never_reaches_the_host() {
    let elf = include_bytes!("../../tests/linux-elf/bin/sockets.elf");
    // short: a host socket path holds little more than 100 bytes
    let dir = std::env::temp_dir().join(format!("ounce_sock_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let unix = std::os::unix::net::UnixListener::bind(dir.join("host.sock")).unwrap();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    unix.set_nonblocking(true).unwrap();
    tcp.set_nonblocking(true).unwrap();
    let port = tcp.local_addr().unwrap().port().to_string();
    let args: Vec<String> = ["sockets", "probe", &port, "/host.sock"].map(String::from).to_vec();
    let opts = Options {
        root: Some(dir.clone()),
        strict_syscalls: true,
        ..Options::default()
    };
    let mut cap = Capture::default();
    let r = run(elf, &args, &opts, &mut cap, &mut |_| {});
    let made = dir.join("new.sock").exists();
    let unix_heard = unix.accept().map(|_| ()).map_err(|e| e.kind());
    let tcp_heard = tcp.accept().map(|_| ()).map_err(|e| e.kind());
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&cap.out),
        "host port: ECONNREFUSED\nhost socket file: ECONNREFUSED\nbind on a host path: EADDRINUSE\n\
         new file outside /tmp: EROFS\n",
        "{r:?}"
    );
    assert_eq!(unix_heard, Err(std::io::ErrorKind::WouldBlock));
    assert_eq!(tcp_heard, Err(std::io::ErrorKind::WouldBlock));
    assert!(!made);
}

/// `membarrier(2)`: guest threads run one at a time on one host thread, so a supported barrier has nothing to do.
/// The command checks follow the kernel's: `PRIVATE_EXPEDITED` needs a prior registration (`EPERM`), and musl's
/// `dlopen` depends on that answer. `QUERY` lists only what is accepted.
#[test]
fn membarrier_follows_the_registration_rules() {
    use super::syscalls::{EINVAL, EPERM, Outcome, Process};
    use crate::mmu::Memory;
    const MEMBARRIER: u64 = 283;
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut proc = Process::new(0x1000);
    let mut call = |cmd: u64, flags: u64| proc.dispatch(MEMBARRIER, [cmd, flags, 0, 0, 0, 0], &mut mem, &mut out);
    assert_eq!(call(0, 0), Outcome::Return(0x1f), "QUERY");
    assert_eq!(call(8, 0), Outcome::Return(-EPERM), "PRIVATE_EXPEDITED unregistered");
    for cmd in [1, 2, 4, 16, 8] {
        assert_eq!(call(cmd, 0), Outcome::Return(0), "command {cmd}");
    }
    for (cmd, flags) in [(32, 0), (64, 0), (3, 0), (0, 1), (8, 1), (0xffff_ffff, 0)] {
        assert_eq!(
            call(cmd, flags),
            Outcome::Return(-EINVAL),
            "command {cmd} flags {flags}"
        );
    }
}

/// A real zig-built musl program with one mutated byte (`str x8, [x19, #0x98]` became
/// `str x8, [x3, #0xf8]`), which stores into its own R+X segment. Linux on an Apple M3 kills it with
/// SIGSEGV; mapping text writable let the store land and the run died later with SIGILL. An unhandled
/// `SIGSEGV` is `memory_fault`, status 71, in the v1 contract.
/// The fixture is that file with `strip --strip-debug -R .comment` (it embedded local build paths);
/// program headers, entry point and `PT_LOAD` bytes are unchanged.
#[test]
fn store_into_the_text_segment_is_a_memory_fault() {
    let elf = include_bytes!("../../tests/linux-elf/bin/text-store-segv.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["primes", "1000"], tier);
        assert!(matches!(r.stop, Stop::Failed { status: 71, .. }), "{tier:?}: {r:?}");
        assert_eq!(r.detail.stop_kind, "memory_fault", "{tier:?}: {r:?}");
        assert_eq!(r.detail.pc, Some(0x101_251c), "{tier:?}: the store itself");
        assert_eq!(
            r.detail.fault_addr,
            Some(0x101_2338),
            "{tier:?}: the word it would overwrite"
        );
        assert!(out.is_empty(), "{tier:?}: {out}");
    }
}

/// Each `PT_LOAD` page gets its segment's `p_flags`, as the Linux loader maps it.
#[test]
fn loaded_segments_keep_their_permissions() {
    let layout = Layout::emulated();
    let mut mmu = Memory::new();
    elf::load(
        include_bytes!("../../tests/linux-elf/bin/text-store-segv.elf"),
        &mut mmu,
        &layout,
    )
    .unwrap();
    assert_eq!(
        mmu.regions(),
        vec![
            (0x100_0000, 0x100_3000, Permission::READ_ONLY),
            (0x101_2000, 0x101_8000, Permission::READ_EXECUTE),
            (0x102_7000, 0x102_8000, Permission::READ_WRITE),
            (0x103_7000, 0x104_0000, Permission::READ_WRITE),
        ]
    );
}

/// Two `PT_LOAD` headers sharing a page: the later one sets its permissions, as with Linux's
/// per-segment `MAP_FIXED` mappings (checked in both orders on arm64 Linux).
#[test]
fn a_shared_page_takes_the_later_headers_permissions() {
    let layout = Layout::emulated();
    for (first, second, want) in [(6u32, 4u32, Permission::READ_ONLY), (4, 6, Permission::READ_WRITE)] {
        // `tiny_elf` with its program header table moved to the end, where there is room for three.
        let mut e = tiny_elf(&[0xd503_201f]);
        let code_header = e[64..120].to_vec();
        let phoff = e.len() as u64;
        e[32..40].copy_from_slice(&phoff.to_le_bytes());
        e[56..58].copy_from_slice(&3u16.to_le_bytes());
        e.extend_from_slice(&code_header);
        for (flags, vaddr) in [(first, 0x41_0000u64), (second, 0x41_0800)] {
            e.extend_from_slice(&1u32.to_le_bytes());
            e.extend_from_slice(&flags.to_le_bytes());
            // p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align
            for v in [0, vaddr, vaddr, 0, 0x100, 0x1000] {
                e.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut mmu = Memory::new();
        elf::load(&e, &mut mmu, &layout).unwrap();
        assert_eq!(
            mmu.regions().last(),
            Some(&(0x41_0000, 0x41_1000, want)),
            "flags {first} then {second}"
        );
    }
}

/// Expected values are those of Linux 6.x on an Apple M3 under Docker (`linux/arm64`).
#[test]
fn socketpair_is_a_two_way_stream_like_linux() {
    use super::syscalls::{
        EAGAIN, EINVAL, EPIPE, ESPIPE, Outcome, Process, SYS_CLOSE, SYS_FSTAT, SYS_LSEEK, SYS_PPOLL, SYS_READ,
        SYS_WRITE,
    };
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    ignore_sigpipe(&mut proc, &mut mem);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    // AF_INET (cannot pair), unknown protocol, SOCK_SEQPACKET (not implemented), unknown flag bit, bad pointer
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [2, 1, 0, 0x1000, 0, 0]), -95);
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 7, 0x1000, 0, 0]), -93);
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 5, 0, 0x1000, 0, 0]), -94);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 0x11, 0, 0x1000, 0, 0]),
        -EINVAL
    );
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x9000, 0, 0]), -14);
    assert!(
        !proc.is_fd_open(3) && !proc.is_fd_open(4),
        "a failed call leaves no descriptor"
    );

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 1, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!((a, b), (3, 4));
    assert_eq!(call(&mut proc, &mut mem, SYS_FSTAT, [a, 0x2000, 0, 0, 0, 0]), 0);
    assert_eq!(mem.read_u32(0x2010).unwrap(), 0o140777);
    assert_eq!(call(&mut proc, &mut mem, SYS_LSEEK, [a, 0, 0, 0, 0, 0]), -ESPIPE);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [a, 0x2000, 8, 0, 0, 0]), -EAGAIN);

    // poll(POLLIN | POLLOUT) on `fd`: the returned events
    let poll = |proc: &mut Process, mem: &mut Memory, fd: u64| {
        mem.write_bytes(0x3000, &(fd as u32).to_le_bytes()).unwrap();
        mem.write_bytes(0x3004, &[5, 0, 0, 0]).unwrap();
        proc.dispatch(SYS_PPOLL, [0x3000, 1, 0, 0, 0, 0], mem, &mut Capture::default());
        let mut r = [0u8; 2];
        mem.read_bytes(0x3006, &mut r).unwrap();
        u16::from_le_bytes(r)
    };
    assert_eq!(poll(&mut proc, &mut mem, a), 0x4);

    // Both directions carry bytes, and an end never reads its own writes
    mem.write_bytes(0x1100, b"pingpong").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [b, 0x1100, 4, 0, 0, 0]), 4);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1104, 4, 0, 0, 0]), 4);
    assert_eq!(poll(&mut proc, &mut mem, a), 0x5);
    for (fd, want) in [(a, b"ping"), (b, b"pong")] {
        assert_eq!(call(&mut proc, &mut mem, SYS_READ, [fd, 0x2000, 8, 0, 0, 0]), 4);
        let mut got = [0u8; 4];
        mem.read_bytes(0x2000, &mut got).unwrap();
        assert_eq!(&got, want);
    }

    // Peer closed with nothing unread: end of file, EPIPE even for an empty write, POLLHUP
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [b, 0, 0, 0, 0, 0]), 0);
    assert_eq!(poll(&mut proc, &mut mem, a), 0x15);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [a, 0x2000, 8, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 1, 0, 0, 0]), -EPIPE);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 0, 0, 0, 0]), -EPIPE);
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [a, 0, 0, 0, 0, 0]), 0);

    // Peer closed with unread data: POLLERR, then ECONNRESET once, then end of file
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [3, 0x1100, 2, 0, 0, 0]), 2);
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [4, 0, 0, 0, 0, 0]), 0);
    assert_eq!(poll(&mut proc, &mut mem, 3), 0x1d);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [3, 0x2000, 8, 0, 0, 0]), -104);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [3, 0x2000, 8, 0, 0, 0]), 0);
}

#[test]
fn socketpair_setsockopt_handles_node_options_and_rejects_unsupported() {
    use super::syscalls::{EBADF, EFAULT, EINVAL, EOPNOTSUPP, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SETSOCKOPT: u64 = 208;
    const SOL_SOCKET: u64 = 1;
    const IPPROTO_TCP: u64 = 6;
    const IPPROTO_IPV6: u64 = 41;
    const ENOTSOCK: i64 = 88;
    const ENOPROTOOPT: i64 = 92;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;

    // Bad fd and non-socket fd
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [99, SOL_SOCKET, 2, 0x1100, 4, 0]),
        -EBADF
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [1, SOL_SOCKET, 2, 0x1100, 4, 0]),
        -ENOTSOCK
    );

    // Common SOL_SOCKET int options used by Node/libuv
    mem.write_bytes(0x1100, &1i32.to_le_bytes()).unwrap();
    for opt in [2u64, 7, 8, 9, 16, 18, 32, 33] {
        assert_eq!(
            call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, opt, 0x1100, 4, 0]),
            0,
            "SOL_SOCKET opt {opt}"
        );
    }
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 15, 0x1100, 4, 0]),
        -EOPNOTSUPP,
        "SO_REUSEPORT on AF_UNIX"
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 19, 0x1100, 4, 0]),
        -ENOPROTOOPT,
        "SO_SNDLOWAT on Linux"
    );

    // SO_RCVTIMEO / SO_SNDTIMEO (16-byte timeval) and SO_LINGER (8-byte linger)
    mem.write_bytes(0x1200, &[0u8; 16]).unwrap();
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 20, 0x1200, 16, 0]),
        0
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 21, 0x1200, 16, 0]),
        0
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 13, 0x1200, 8, 0]),
        0
    );

    // Validation: short optlen, negative optlen, bad optval pointer
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 2, 0x1100, 2, 0]),
        -EINVAL
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_SETSOCKOPT,
            [a, SOL_SOCKET, 2, 0x1100, (-1i32) as u32 as u64, 0]
        ),
        -EINVAL
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 2, 0x9000, 4, 0]),
        -EFAULT
    );

    // Unsupported SOL_SOCKET opt -> ENOPROTOOPT; non-SOL_SOCKET level on AF_UNIX -> EOPNOTSUPP
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, SOL_SOCKET, 9999, 0x1100, 4, 0]),
        -ENOPROTOOPT
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, IPPROTO_TCP, 1, 0x1100, 4, 0]),
        -EOPNOTSUPP
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SETSOCKOPT, [a, IPPROTO_IPV6, 26, 0x1100, 4, 0]),
        -EOPNOTSUPP
    );
}

#[test]
fn socketpair_shutdown_enforces_eof_and_epipe() {
    use super::syscalls::{EAGAIN, EBADF, EINVAL, EPIPE, Outcome, Process, SYS_PPOLL, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SHUTDOWN: u64 = 210;
    const ENOTSOCK: i64 = 88;
    const SHUT_RD: u64 = 0;
    const SHUT_WR: u64 = 1;
    const SHUT_RDWR: u64 = 2;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    ignore_sigpipe(&mut proc, &mut mem);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;

    assert_eq!(
        call(&mut proc, &mut mem, SYS_SHUTDOWN, [99, SHUT_RD, 0, 0, 0, 0]),
        -EBADF
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SHUTDOWN, [1, SHUT_RD, 0, 0, 0, 0]),
        -ENOTSOCK
    );
    assert_eq!(call(&mut proc, &mut mem, SYS_SHUTDOWN, [a, 3, 0, 0, 0, 0]), -EINVAL);

    // b writes "hello", then shuts down its write side: a reads "hello", then gets EOF; a can still write to b
    mem.write_bytes(0x1100, b"hello").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [b, 0x1100, 5, 0, 0, 0]), 5);
    assert_eq!(call(&mut proc, &mut mem, SYS_SHUTDOWN, [b, SHUT_WR, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [b, 0x1100, 1, 0, 0, 0]), -EPIPE);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [b, 0x1100, 0, 0, 0, 0]), -EPIPE);

    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [a, 0x2000, 8, 0, 0, 0]), 5);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [a, 0x2000, 8, 0, 0, 0]), 0);

    mem.write_bytes(0x1100, b"world").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 5, 0, 0, 0]), 5);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [b, 0x2000, 8, 0, 0, 0]), 5);
    let mut got = [0u8; 5];
    mem.read_bytes(0x2000, &mut got).unwrap();
    assert_eq!(&got, b"world");
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [b, 0x2000, 8, 0, 0, 0]), -EAGAIN);

    // SHUT_RDWR on a shuts down both directions and triggers POLLHUP (0x10)
    assert_eq!(call(&mut proc, &mut mem, SYS_SHUTDOWN, [a, SHUT_RDWR, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [b, 0x2000, 8, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 1, 0, 0, 0]), -EPIPE);

    mem.write_bytes(0x3000, &(a as u32).to_le_bytes()).unwrap();
    mem.write_bytes(0x3004, &[5, 0, 0, 0]).unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_PPOLL, [0x3000, 1, 0, 0, 0, 0]), 1);
    let mut revents = [0u8; 2];
    mem.read_bytes(0x3006, &mut revents).unwrap();
    assert_ne!(u16::from_le_bytes(revents) & 0x10, 0, "POLLHUP after SHUT_RDWR");
}

#[test]
fn socketpair_sendmsg_and_recvmsg_deliver_iovecs_and_scm_rights() {
    use super::syscalls::{EAGAIN, EBADF, EPIPE, Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;
    const SYS_RECVMSG: u64 = 212;
    const ENOTSOCK: i64 = 88;
    const MSG_PEEK: u64 = 0x2;
    const MSG_NOSIGNAL: u64 = 0x4000;
    const MSG_CMSG_CLOEXEC: u64 = 0x4000_0000;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x6000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;

    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [99, 0x2000, 0, 0, 0, 0]), -EBADF);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_RECVMSG, [1, 0x2000, 0, 0, 0, 0]),
        -ENOTSOCK
    );

    let write_msghdr =
        |mem: &mut Memory, ptr: u64, name: u64, namelen: u32, iov: u64, iovlen: u64, control: u64, controllen: u64| {
            let mut hdr = [0u8; 56];
            hdr[0..8].copy_from_slice(&name.to_le_bytes());
            hdr[8..12].copy_from_slice(&namelen.to_le_bytes());
            hdr[16..24].copy_from_slice(&iov.to_le_bytes());
            hdr[24..32].copy_from_slice(&iovlen.to_le_bytes());
            hdr[32..40].copy_from_slice(&control.to_le_bytes());
            hdr[40..48].copy_from_slice(&controllen.to_le_bytes());
            mem.write_bytes(ptr, &hdr).unwrap();
        };

    // Scatter/gather sendmsg ("hel" + "lo!") -> recvmsg into (4-byte buf + 8-byte buf)
    mem.write_bytes(0x1100, b"hel").unwrap();
    mem.write_bytes(0x1110, b"lo!").unwrap();
    let mut send_iov = [0u8; 32];
    send_iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    send_iov[8..16].copy_from_slice(&3u64.to_le_bytes());
    send_iov[16..24].copy_from_slice(&0x1110u64.to_le_bytes());
    send_iov[24..32].copy_from_slice(&3u64.to_le_bytes());
    mem.write_bytes(0x1200, &send_iov).unwrap();
    write_msghdr(&mut mem, 0x2000, 0, 0, 0x1200, 2, 0, 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 6);

    let mut recv_iov = [0u8; 32];
    recv_iov[0..8].copy_from_slice(&0x3000u64.to_le_bytes());
    recv_iov[8..16].copy_from_slice(&4u64.to_le_bytes());
    recv_iov[16..24].copy_from_slice(&0x3100u64.to_le_bytes());
    recv_iov[24..32].copy_from_slice(&8u64.to_le_bytes());
    mem.write_bytes(0x1300, &recv_iov).unwrap();

    // MSG_PEEK first, then real recvmsg with control buffer (which should be cleared to controllen=0)
    write_msghdr(&mut mem, 0x2100, 0x3200, 16, 0x1300, 2, 0x3300, 64);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, MSG_PEEK, 0, 0, 0]),
        6
    );
    write_msghdr(&mut mem, 0x2100, 0x3200, 16, 0x1300, 2, 0x3300, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 6);

    let mut p1 = [0u8; 4];
    let mut p2 = [0u8; 2];
    mem.read_bytes(0x3000, &mut p1).unwrap();
    mem.read_bytes(0x3100, &mut p2).unwrap();
    assert_eq!(&p1, b"hell");
    assert_eq!(&p2, b"o!");
    assert_eq!(mem.read_u32(0x2108).unwrap(), 0, "msg_namelen cleared");
    assert_eq!(mem.read_u64(0x2128).unwrap(), 0, "msg_controllen cleared");
    assert_eq!(mem.read_u32(0x2130).unwrap(), 0, "msg_flags cleared");
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), -EAGAIN);

    // SCM_RIGHTS fd passing over socketpair
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x4000, 0, 0, 0, 0, 0]), 0);
    let pipe_r = mem.read_u32(0x4000).unwrap();
    let pipe_w = mem.read_u32(0x4004).unwrap();
    mem.write_bytes(0x4100, b"X").unwrap();
    let mut cmsg = [0u8; 24];
    cmsg[0..8].copy_from_slice(&20u64.to_le_bytes()); // cmsg_len = 16 + 4
    cmsg[8..12].copy_from_slice(&1i32.to_le_bytes()); // SOL_SOCKET
    cmsg[12..16].copy_from_slice(&1i32.to_le_bytes()); // SCM_RIGHTS
    cmsg[16..20].copy_from_slice(&(pipe_w as i32).to_le_bytes());
    mem.write_bytes(0x4200, &cmsg).unwrap();
    send_iov[0..8].copy_from_slice(&0x4100u64.to_le_bytes());
    send_iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1200, &send_iov[..16]).unwrap();
    write_msghdr(&mut mem, 0x2000, 0, 0, 0x1200, 1, 0x4200, 24);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 1);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(pipe_w), 0, 0, 0, 0, 0]),
        0
    );

    write_msghdr(&mut mem, 0x2100, 0, 0, 0x1300, 1, 0x4300, 64);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, MSG_CMSG_CLOEXEC, 0, 0, 0]),
        1
    );
    assert!(mem.read_u64(0x2128).unwrap() >= 20, "received cmsg");
    let new_w = mem.read_u32(0x4310).unwrap() as u64;
    mem.write_bytes(0x4400, b"passed").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [new_w, 0x4400, 6, 0, 0, 0]), 6);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(pipe_r), 0x4500, 6, 0, 0, 0]),
        6
    );
    let mut pgot = [0u8; 6];
    mem.read_bytes(0x4500, &mut pgot).unwrap();
    assert_eq!(&pgot, b"passed");

    // MSG_NOSIGNAL on closed peer returns -EPIPE without crashing on SIGPIPE
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [b, 0, 0, 0, 0, 0]), 0);
    write_msghdr(&mut mem, 0x2000, 0, 0, 0x1200, 1, 0, 0);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, MSG_NOSIGNAL, 0, 0, 0]),
        -EPIPE
    );
}

fn write_msghdr_test(mem: &mut crate::mmu::Memory, ptr: u64, iov: u64, iovlen: u64, control: u64, controllen: u64) {
    let mut hdr = [0u8; 56];
    hdr[16..24].copy_from_slice(&iov.to_le_bytes());
    hdr[24..32].copy_from_slice(&iovlen.to_le_bytes());
    hdr[32..40].copy_from_slice(&control.to_le_bytes());
    hdr[40..48].copy_from_slice(&controllen.to_le_bytes());
    mem.write_bytes(ptr, &hdr).unwrap();
}

#[test]
fn socketpair_sendmsg_rejects_bad_cmsg_len_without_panic() {
    use super::syscalls::{EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;

    mem.write_bytes(0x1100, b"x").unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    // msg_controllen = 32: first cmsg_len = 16, second cmsg_len = (u64)-8
    let mut ctrl = [0u8; 32];
    ctrl[0..8].copy_from_slice(&16u64.to_le_bytes());
    ctrl[8..12].copy_from_slice(&1i32.to_le_bytes());
    ctrl[12..16].copy_from_slice(&1i32.to_le_bytes());
    ctrl[16..24].copy_from_slice(&u64::MAX.wrapping_sub(7).to_le_bytes());
    ctrl[24..28].copy_from_slice(&1i32.to_le_bytes());
    ctrl[28..32].copy_from_slice(&1i32.to_le_bytes());
    mem.write_bytes(0x1300, &ctrl).unwrap();

    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 32);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), -EINVAL);
}

#[test]
fn socketpair_sendmsg_caps_fds_per_message_and_in_flight() {
    use super::syscalls::{EINVAL, Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;
    const ETOOMANYREFS: i64 = 109;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x8000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1010, 0, 0, 0, 0, 0]), 0);
    let pipe_r = mem.read_u32(0x1010).unwrap();
    let pipe_w = mem.read_u32(0x1014).unwrap();

    mem.write_bytes(0x1100, b"x").unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    // 254 fds in one message -> -EINVAL
    let cmsg_len_254 = 16 + 254 * 4;
    let mut ctrl = vec![0u8; cmsg_len_254];
    ctrl[0..8].copy_from_slice(&(cmsg_len_254 as u64).to_le_bytes());
    ctrl[8..12].copy_from_slice(&1i32.to_le_bytes());
    ctrl[12..16].copy_from_slice(&1i32.to_le_bytes());
    for i in 0..254 {
        ctrl[16 + i * 4..20 + i * 4].copy_from_slice(&(pipe_w as i32).to_le_bytes());
    }
    mem.write_bytes(0x3000, &ctrl).unwrap();
    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x3000, cmsg_len_254 as u64);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), -EINVAL);

    // 253 fds per message: sending 5 times exceeds in-flight cap -> -ETOOMANYREFS
    let cmsg_len_253 = 16 + 253 * 4;
    ctrl[0..8].copy_from_slice(&(cmsg_len_253 as u64).to_le_bytes());
    mem.write_bytes(0x3000, &ctrl[..cmsg_len_253]).unwrap();
    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x3000, cmsg_len_253 as u64);
    let mut hit_cap = false;
    for _ in 0..20 {
        let rc = call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]);
        if rc == -ETOOMANYREFS {
            hit_cap = true;
            break;
        }
        assert_eq!(rc, 1);
    }
    assert!(hit_cap, "expected ETOOMANYREFS on in-flight fd cap");

    // Draining all queued segments with read() drops the queued fds so more can be sent and pipe reaches EOF
    while call(&mut proc, &mut mem, SYS_READ, [b, 0x4000, 64, 0, 0, 0]) > 0 {}
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 1);
    while call(&mut proc, &mut mem, SYS_READ, [b, 0x4000, 64, 0, 0, 0]) > 0 {}
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(pipe_w), 0, 0, 0, 0, 0]),
        0
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(pipe_r), 0x4000, 1, 0, 0, 0]),
        0
    );
}

#[test]
fn socketpair_partial_sendmsg_queues_fds_first_chunk_and_does_not_leak_write_done() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;
    const SYS_RECVMSG: u64 = 212;
    const MSG_DONTWAIT: u64 = 0x40;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x3_0000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1010, 0, 0, 0, 0, 0]), 0);
    let pipe_r = mem.read_u32(0x1010).unwrap();
    let pipe_w = mem.read_u32(0x1014).unwrap();

    // 70 KiB > 64 KiB socket buffer, with MSG_DONTWAIT and an SCM_RIGHTS fd
    let payload = vec![b'A'; 70_000];
    mem.write_bytes(0x10000, &payload).unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x10000u64.to_le_bytes());
    iov[8..16].copy_from_slice(&70_000u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    let mut cmsg = [0u8; 24];
    cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
    cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
    cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
    cmsg[16..20].copy_from_slice(&(pipe_w as i32).to_le_bytes());
    mem.write_bytes(0x1300, &cmsg).unwrap();

    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 24);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, MSG_DONTWAIT, 0, 0, 0]),
        65_536
    );
    assert!(
        proc.write_done.is_empty(),
        "partial MSG_DONTWAIT must not leave write_done"
    );

    // Receive the 65536 bytes + passed fd
    iov[0..8].copy_from_slice(&0x10000u64.to_le_bytes());
    iov[8..16].copy_from_slice(&65_536u64.to_le_bytes());
    mem.write_bytes(0x1400, &iov).unwrap();
    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x1500, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 65_536);
    assert!(mem.read_u64(0x2128).unwrap() >= 20, "fd arrived with first chunk");
    let new_w = mem.read_u32(0x1510).unwrap() as u64;
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(pipe_w), 0, 0, 0, 0, 0]),
        0
    );
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [new_w, 0, 0, 0, 0, 0]), 0);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(pipe_r), 0x1600, 1, 0, 0, 0]),
        0
    );

    // Subsequent write of "ok" must not lose bytes
    mem.write_bytes(0x1700, b"ok").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1700, 2, 0, 0, 0]), 2);
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [b, 0x1800, 2, 0, 0, 0]), 2);
    let mut got = [0u8; 2];
    mem.read_bytes(0x1800, &mut got).unwrap();
    assert_eq!(&got, b"ok");
}

#[test]
fn socketpair_recvmsg_peek_does_not_leak_fd_refcount() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;
    const SYS_RECVMSG: u64 = 212;
    const MSG_PEEK: u64 = 0x2;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x5000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1010, 0, 0, 0, 0, 0]), 0);
    let pipe_r = mem.read_u32(0x1010).unwrap();
    let pipe_w = mem.read_u32(0x1014).unwrap();

    mem.write_bytes(0x1100, b"Z").unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    let mut cmsg = [0u8; 24];
    cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
    cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
    cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
    cmsg[16..20].copy_from_slice(&(pipe_w as i32).to_le_bytes());
    mem.write_bytes(0x1300, &cmsg).unwrap();

    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 24);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 1);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(pipe_w), 0, 0, 0, 0, 0]),
        0
    );

    iov[0..8].copy_from_slice(&0x3000u64.to_le_bytes());
    iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1400, &iov).unwrap();

    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x3100, 64);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, MSG_PEEK, 0, 0, 0]),
        1
    );
    let peek_fd = mem.read_u32(0x3110).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [peek_fd, 0, 0, 0, 0, 0]), 0);

    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x3200, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 1);
    let real_fd = mem.read_u32(0x3210).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [real_fd, 0, 0, 0, 0, 0]), 0);

    // Pipe must now be at EOF
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(pipe_r), 0x3300, 1, 0, 0, 0]),
        0
    );
}

#[test]
fn socketpair_stream_and_dgram_tie_fds_to_bytes_and_drop_on_read() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_PIPE2, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_RECVFROM: u64 = 207;
    const SYS_SENDMSG: u64 = 211;
    const SYS_RECVMSG: u64 = 212;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x6000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    // 1. Stream: "aa" (no fd), "bb" (pipe1_w), "cc" (pipe2_w)
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1010, 0, 0, 0, 0, 0]), 0);
    let p1_r = mem.read_u32(0x1010).unwrap();
    let p1_w = mem.read_u32(0x1014).unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1020, 0, 0, 0, 0, 0]), 0);
    let p2_r = mem.read_u32(0x1020).unwrap();
    let p2_w = mem.read_u32(0x1024).unwrap();

    mem.write_bytes(0x1100, b"aa").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 2, 0, 0, 0]), 2);

    let send_with_fd = |proc: &mut Process, mem: &mut Memory, sock: u64, bytes: &[u8], fd_to_pass: u32| {
        mem.write_bytes(0x1110, bytes).unwrap();
        let mut iov = [0u8; 16];
        iov[0..8].copy_from_slice(&0x1110u64.to_le_bytes());
        iov[8..16].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        mem.write_bytes(0x1200, &iov).unwrap();
        let mut cmsg = [0u8; 24];
        cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
        cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
        cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
        cmsg[16..20].copy_from_slice(&(fd_to_pass as i32).to_le_bytes());
        mem.write_bytes(0x1300, &cmsg).unwrap();
        write_msghdr_test(mem, 0x2000, 0x1200, 1, 0x1300, 24);
        match proc.dispatch(SYS_SENDMSG, [sock, 0x2000, 0, 0, 0, 0], mem, &mut Capture::default()) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(send_with_fd(&mut proc, &mut mem, a, b"bb", p1_w), 2);
    assert_eq!(send_with_fd(&mut proc, &mut mem, a, b"cc", p2_w), 2);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(p1_w), 0, 0, 0, 0, 0]),
        0
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(p2_w), 0, 0, 0, 0, 0]),
        0
    );

    let mut riov = [0u8; 16];
    riov[0..8].copy_from_slice(&0x3000u64.to_le_bytes());
    riov[8..16].copy_from_slice(&64u64.to_le_bytes());
    mem.write_bytes(0x1400, &riov).unwrap();

    // First recvmsg, too short to reach "bb", gets "aa" with no fds (a longer one reads on into "bb", as on Linux)
    let mut short = riov;
    short[8..16].copy_from_slice(&2u64.to_le_bytes());
    mem.write_bytes(0x1420, &short).unwrap();
    write_msghdr_test(&mut mem, 0x2100, 0x1420, 1, 0x3100, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 2);
    assert_eq!(mem.read_u64(0x2128).unwrap(), 0);

    // read() of "bb" drops p1_w, leaving "cc" + p2_w intact
    assert_eq!(call(&mut proc, &mut mem, SYS_READ, [b, 0x3200, 64, 0, 0, 0]), 2);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(p1_r), 0x3200, 1, 0, 0, 0]),
        0
    );

    // Third recvmsg gets "cc" + p2_w
    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x3100, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 2);
    assert!(mem.read_u64(0x2128).unwrap() >= 20);
    let got_p2 = mem.read_u32(0x3110).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_CLOSE, [got_p2, 0, 0, 0, 0, 0]), 0);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(p2_r), 0x3200, 1, 0, 0, 0]),
        0
    );

    // 2. Datagram: "dd" (no fd), "ee" (pipe3_w), recvfrom drops pipe3_w
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 2, 0, 0x1000, 0, 0]), 0);
    let da = mem.read_u32(0x1000).unwrap() as u64;
    let db = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1030, 0, 0, 0, 0, 0]), 0);
    let p3_r = mem.read_u32(0x1030).unwrap();
    let p3_w = mem.read_u32(0x1034).unwrap();
    mem.write_bytes(0x1100, b"dd").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [da, 0x1100, 2, 0, 0, 0]), 2);
    assert_eq!(send_with_fd(&mut proc, &mut mem, da, b"ee", p3_w), 2);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(p3_w), 0, 0, 0, 0, 0]),
        0
    );

    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x3100, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [db, 0x2100, 0, 0, 0, 0]), 2);
    assert_eq!(mem.read_u64(0x2128).unwrap(), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVFROM, [db, 0x3200, 64, 0, 0, 0]), 2);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(p3_r), 0x3200, 1, 0, 0, 0]),
        0
    );
}

#[test]
fn socketpair_getsockopt_so_type() {
    use super::syscalls::{EBADF, EFAULT, EINVAL, EOPNOTSUPP, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_GETSOCKOPT: u64 = 209;
    const SOL_SOCKET: u64 = 1;
    const SO_TYPE: u64 = 3;
    const ENOTSOCK: i64 = 88;
    const ENOPROTOOPT: i64 = 92;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let stream_fd = mem.read_u32(0x1000).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 2, 0, 0x1008, 0, 0]), 0);
    let dgram_fd = mem.read_u32(0x1008).unwrap() as u64;

    mem.write_u32(0x1104, 4).unwrap();
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [stream_fd, SOL_SOCKET, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        0
    );
    assert_eq!(mem.read_u32(0x1100).unwrap(), 1);
    assert_eq!(mem.read_u32(0x1104).unwrap(), 4);

    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [dgram_fd, SOL_SOCKET, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        0
    );
    assert_eq!(mem.read_u32(0x1100).unwrap(), 2);
    assert_eq!(mem.read_u32(0x1104).unwrap(), 4);

    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [99, SOL_SOCKET, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        -EBADF
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [1, SOL_SOCKET, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        -ENOTSOCK
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [stream_fd, 6, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        -EOPNOTSUPP
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [stream_fd, SOL_SOCKET, 9999, 0x1100, 0x1104, 0]
        ),
        -ENOPROTOOPT
    );
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [stream_fd, SOL_SOCKET, SO_TYPE, 0x1100, 0x9000, 0]
        ),
        -EFAULT
    );
    mem.write_u32(0x1104, (-1i32) as u32).unwrap();
    assert_eq!(
        call(
            &mut proc,
            &mut mem,
            SYS_GETSOCKOPT,
            [stream_fd, SOL_SOCKET, SO_TYPE, 0x1100, 0x1104, 0]
        ),
        -EINVAL
    );
}

#[test]
fn socketpair_recvmsg_bad_control_or_full_fds_returns_data_with_msg_ctrunc() {
    use super::syscalls::{MAX_OPEN_FDS, Outcome, Process, SYS_CLOSE, SYS_DUP, SYS_PIPE2, SYS_READ};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;
    const SYS_RECVMSG: u64 = 212;
    const MSG_CTRUNC: u32 = 0x8;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x5000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_PIPE2, [0x1010, 0, 0, 0, 0, 0]), 0);
    let pipe_r = mem.read_u32(0x1010).unwrap();
    let pipe_w = mem.read_u32(0x1014).unwrap();

    mem.write_bytes(0x1100, b"hi").unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    iov[8..16].copy_from_slice(&2u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    let mut cmsg = [0u8; 24];
    cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
    cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
    cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
    cmsg[16..20].copy_from_slice(&(pipe_w as i32).to_le_bytes());
    mem.write_bytes(0x1300, &cmsg).unwrap();

    // 1. Bad msg_control pointer (unmapped 0x9000) -> returns 2 with MSG_CTRUNC
    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 24);
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 2);

    iov[0..8].copy_from_slice(&0x3000u64.to_le_bytes());
    iov[8..16].copy_from_slice(&8u64.to_le_bytes());
    mem.write_bytes(0x1400, &iov).unwrap();
    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x9000, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 2);
    assert_ne!(mem.read_u32(0x2130).unwrap() & MSG_CTRUNC, 0);
    assert_eq!(mem.read_u64(0x2128).unwrap(), 0);

    // 2. Full fd table -> returns 2 with MSG_CTRUNC
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDMSG, [a, 0x2000, 0, 0, 0, 0]), 2);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(pipe_w), 0, 0, 0, 0, 0]),
        0
    );
    let mut dups = Vec::new();
    while dups.len() < MAX_OPEN_FDS {
        let fd = call(&mut proc, &mut mem, SYS_DUP, [1, 0, 0, 0, 0, 0]);
        if fd < 0 {
            break;
        }
        dups.push(fd as u64);
    }
    write_msghdr_test(&mut mem, 0x2100, 0x1400, 1, 0x3100, 64);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2100, 0, 0, 0, 0]), 2);
    assert_ne!(mem.read_u32(0x2130).unwrap() & MSG_CTRUNC, 0);
    for fd in dups {
        let _ = call(&mut proc, &mut mem, SYS_CLOSE, [fd, 0, 0, 0, 0, 0]);
    }
    assert_eq!(
        call(&mut proc, &mut mem, SYS_READ, [u64::from(pipe_r), 0x3200, 1, 0, 0, 0]),
        0
    );
}

#[test]
fn socketpair_recvmsg_truncated_datagram_sets_msg_trunc() {
    use super::syscalls::{Outcome, Process, SYS_WRITE};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_RECVMSG: u64 = 212;
    const MSG_TRUNC: u32 = 0x20;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 2, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    let b = mem.read_u32(0x1004).unwrap() as u64;

    mem.write_bytes(0x1100, b"0123456789").unwrap();
    assert_eq!(call(&mut proc, &mut mem, SYS_WRITE, [a, 0x1100, 10, 0, 0, 0]), 10);

    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x3000u64.to_le_bytes());
    iov[8..16].copy_from_slice(&4u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();
    write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0, 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_RECVMSG, [b, 0x2000, 0, 0, 0, 0]), 4);
    assert_ne!(mem.read_u32(0x2030).unwrap() & MSG_TRUNC, 0, "MSG_TRUNC must be set");
}

#[test]
fn socketpair_dgram_epipe_does_not_raise_sigpipe() {
    use super::syscalls::{EPIPE, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDTO: u64 = 206;
    const SYS_SHUTDOWN: u64 = 210;
    const SHUT_WR: u64 = 1;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 2, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap() as u64;
    assert_eq!(call(&mut proc, &mut mem, SYS_SHUTDOWN, [a, SHUT_WR, 0, 0, 0, 0]), 0);

    mem.write_bytes(0x1100, b"x").unwrap();
    // Without ignore_sigpipe, dispatch would return Outcome::Raise(13) if SIGPIPE were raised
    assert_eq!(call(&mut proc, &mut mem, SYS_SENDTO, [a, 0x1100, 1, 0, 0, 0]), -EPIPE);
}

#[test]
fn socketpair_sendmsg_refuses_self_or_peer_fd() {
    use super::syscalls::{EINVAL, Outcome, Process};
    use crate::mmu::{Memory, Permission};

    const SYS_SOCKETPAIR: u64 = 199;
    const SYS_SENDMSG: u64 = 211;

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call =
        |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc.dispatch(nr, a, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };

    assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
    let a = mem.read_u32(0x1000).unwrap();
    let b = mem.read_u32(0x1004).unwrap();

    mem.write_bytes(0x1100, b"x").unwrap();
    let mut iov = [0u8; 16];
    iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
    iov[8..16].copy_from_slice(&1u64.to_le_bytes());
    mem.write_bytes(0x1200, &iov).unwrap();

    for bad_fd in [a, b] {
        let mut cmsg = [0u8; 24];
        cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
        cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
        cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
        cmsg[16..20].copy_from_slice(&(bad_fd as i32).to_le_bytes());
        mem.write_bytes(0x1300, &cmsg).unwrap();
        write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 24);
        assert_eq!(
            call(&mut proc, &mut mem, SYS_SENDMSG, [u64::from(a), 0x2000, 0, 0, 0, 0]),
            -EINVAL
        );
    }
}

#[test]
fn socketpair_long_chain_drop_does_not_overflow_stack() {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            use super::syscalls::{Outcome, Process, SYS_CLOSE};
            use crate::mmu::{Memory, Permission};

            const SYS_SOCKETPAIR: u64 = 199;
            const SYS_SENDMSG: u64 = 211;

            let mut proc = Process::new(0x10_0000);
            let mut mem = Memory::new();
            mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
            let mut out = Capture::default();
            let mut call = |proc: &mut Process, mem: &mut Memory, nr: u64, a: [u64; 6]| match proc
                .dispatch(nr, a, mem, &mut out)
            {
                Outcome::Return(v) => v,
                other => panic!("{other:?}"),
            };

            mem.write_bytes(0x1100, b"x").unwrap();
            let mut iov = [0u8; 16];
            iov[0..8].copy_from_slice(&0x1100u64.to_le_bytes());
            iov[8..16].copy_from_slice(&1u64.to_le_bytes());
            mem.write_bytes(0x1200, &iov).unwrap();

            assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
            let mut tail_read = mem.read_u32(0x1004).unwrap();
            let head_write = mem.read_u32(0x1000).unwrap();
            assert_eq!(
                call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(head_write), 0, 0, 0, 0, 0]),
                0
            );

            // Build a chain of 1000 socketpairs where each queues the previous read end
            for _ in 0..1000 {
                assert_eq!(call(&mut proc, &mut mem, SYS_SOCKETPAIR, [1, 1, 0, 0x1000, 0, 0]), 0);
                let next_a = mem.read_u32(0x1000).unwrap();
                let next_b = mem.read_u32(0x1004).unwrap();
                let mut cmsg = [0u8; 24];
                cmsg[0..8].copy_from_slice(&20u64.to_le_bytes());
                cmsg[8..12].copy_from_slice(&1i32.to_le_bytes());
                cmsg[12..16].copy_from_slice(&1i32.to_le_bytes());
                cmsg[16..20].copy_from_slice(&(tail_read as i32).to_le_bytes());
                mem.write_bytes(0x1300, &cmsg).unwrap();
                write_msghdr_test(&mut mem, 0x2000, 0x1200, 1, 0x1300, 24);
                assert_eq!(
                    call(
                        &mut proc,
                        &mut mem,
                        SYS_SENDMSG,
                        [u64::from(next_a), 0x2000, 0, 0, 0, 0]
                    ),
                    1
                );
                assert_eq!(
                    call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(tail_read), 0, 0, 0, 0, 0]),
                    0
                );
                assert_eq!(
                    call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(next_a), 0, 0, 0, 0, 0]),
                    0
                );
                tail_read = next_b;
            }
            assert_eq!(
                call(&mut proc, &mut mem, SYS_CLOSE, [u64::from(tail_read), 0, 0, 0, 0, 0]),
                0
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn socketpair_blocking_recvmsg_waits_for_runner_io() {
    // socketpair(1, 1, 0, sp); recvmsg(sp[0], &msg, 0) on an empty socketpair must block (Stop::Blocked),
    // not return -EAGAIN to the guest.
    // sp = 0x400f00 (from movz/movk x3, #0x400f00 -> 0xd281e003, 0xf2a00803)
    // msg = 0x400f20 (zeroed msghdr -> 0 bytes, 0 iovs, 0 control -> recv_stream_iov returns -EAGAIN)
    let code = [
        // socketpair(1, 1, 0, 0x400f00)
        0xd2800020, // mov x0, #1
        0xd2800021, // mov x1, #1
        0xd2800002, // mov x2, #0
        0xd281e003, // mov x3, #0xf00
        0xf2a00803, // movk x3, #0x40, lsl #16
        0xd28018e8, // mov x8, #199 (SYS_SOCKETPAIR)
        0xd4000001, // svc #0
        // recvmsg(sp[0], 0x400f20, 0)
        0xd281e003, // mov x3, #0xf00
        0xf2a00803, // movk x3, #0x40, lsl #16
        0xb9400060, // ldr w0, [x3]
        0x91008061, // add x1, x3, #0x20 (0x400f20)
        0xd2800002, // mov x2, #0
        0xd2801a88, // mov x8, #212 (SYS_RECVMSG)
        0xd4000001, // svc #0
        // exit(x0) -> if it did not block, exits with -EAGAIN (245) instead of Stop::Blocked
        0xd2800ba8, // mov x8, #93 (SYS_EXIT)
        0xd4000001, // svc #0
    ];
    let elf = tiny_elf(&code);
    let (r, _out) = go(&elf, &["recvmsg_block"], TIERS[0]);
    assert!(
        matches!(&r.stop, Stop::Failed { status: super::runner::EXIT_BUDGET, diagnosis } if diagnosis.contains("deadlock")),
        "blocking recvmsg must block, and nothing can wake it: {:?}",
        r.stop
    );
}

/// Where the socket tests keep message headers and control data, and large data buffers.
const MSGS: u64 = 0x20_0000;
const DATA: u64 = 0x30_0000;

/// Socket calls on [`Svc`].
impl Svc {
    /// A process with room for messages at [`MSGS`] and 256 KiB of data at [`DATA`], the first half of it `b`s.
    fn for_sockets() -> Self {
        let mut s = Svc::new();
        s.mmu.map_range(MSGS, 0x4000, crate::mmu::Permission::READ_WRITE);
        s.mmu.map_range(DATA, 0x4_0000, crate::mmu::Permission::READ_WRITE);
        s.mmu.write_bytes(DATA, &[b'b'; 0x2_0000]).unwrap();
        s
    }

    /// An `AF_UNIX` pair: 1 for a stream one, 2 for a datagram one.
    fn pair(&mut self, kind: u64) -> (u64, u64) {
        assert_eq!(self.ret(199, [1, kind, 0, 0x1000, 0, 0]), 0);
        let a = self.mmu.read_u32(0x1000).unwrap();
        let b = self.mmu.read_u32(0x1004).unwrap();
        (u64::from(a), u64::from(b))
    }

    /// The arguments of a `sendmsg` of the `len` bytes at `data`, with `SCM_RIGHTS` carrying `fds` if there are any.
    fn msg(&mut self, fd: u64, data: u64, len: u64, fds: &[u64], flags: u64) -> [u64; 6] {
        self.mmu.write_u64(MSGS + 0x40, data).unwrap();
        self.mmu.write_u64(MSGS + 0x48, len).unwrap();
        let mut ctrl = Vec::new();
        if !fds.is_empty() {
            ctrl.extend((16 + 4 * fds.len() as u64).to_le_bytes());
            ctrl.extend([1, 0, 0, 0, 1, 0, 0, 0]); // SOL_SOCKET, SCM_RIGHTS
            ctrl.extend(fds.iter().flat_map(|&f| (f as u32).to_le_bytes()));
        }
        self.mmu.write_bytes(MSGS + 0x1000, &ctrl).unwrap();
        let controllen = (ctrl.len() as u64).next_multiple_of(8);
        write_msghdr_test(&mut self.mmu, MSGS, MSGS + 0x40, 1, MSGS + 0x1000, controllen);
        [fd, MSGS, flags, 0, 0, 0]
    }

    /// The arguments of a `recvmsg` into the `len` bytes at `data`, with room for 253 descriptors.
    fn rmsg(&mut self, fd: u64, data: u64, len: u64, flags: u64) -> [u64; 6] {
        self.mmu.write_u64(MSGS + 0x140, data).unwrap();
        self.mmu.write_u64(MSGS + 0x148, len).unwrap();
        write_msghdr_test(
            &mut self.mmu,
            MSGS + 0x100,
            MSGS + 0x140,
            1,
            MSGS + 0x2000,
            16 + 253 * 4,
        );
        [fd, MSGS + 0x100, flags, 0, 0, 0]
    }

    /// The descriptors the last `recvmsg` of [`Svc::rmsg`] delivered.
    fn passed(&mut self) -> Vec<u64> {
        if self.mmu.read_u64(MSGS + 0x128).unwrap() == 0 {
            return Vec::new();
        }
        let n = (self.mmu.read_u64(MSGS + 0x2000).unwrap() - 16) / 4;
        (0..n)
            .map(|i| u64::from(self.mmu.read_u32(MSGS + 0x2010 + 4 * i).unwrap()))
            .collect()
    }

    /// `recvmsg` of up to `len` bytes: the count, and how many descriptors came, which are closed again.
    fn recv_count(&mut self, fd: u64, len: u64, flags: u64) -> (i64, usize) {
        let args = self.rmsg(fd, DATA + 0x2_0000, len, flags);
        let got = self.ret(212, args);
        let fds = if got < 0 { Vec::new() } else { self.passed() };
        for &f in &fds {
            assert_eq!(self.ret(57, [f, 0, 0, 0, 0, 0]), 0);
        }
        (got, fds.len())
    }

    /// Everything queued for `fd`, taken without waiting.
    fn drain(&mut self, fd: u64) -> Vec<u8> {
        let mut all = Vec::new();
        loop {
            let got = self.ret(207, [fd, DATA + 0x2_0000, 0x2_0000, 0x40, 0, 0]);
            if got <= 0 {
                return all;
            }
            let start = all.len();
            all.resize(start + got as usize, 0);
            self.mmu.read_bytes(DATA + 0x2_0000, &mut all[start..]).unwrap();
        }
    }

    /// Blocks the current thread in `nr`, and returns once another thread runs.
    fn blocks(&mut self, nr: u64, args: [u64; 6]) {
        let caller = self.threads.current_tid();
        assert!(matches!(self.call(nr, args), super::runner::SvcAction::Continue));
        assert_ne!(
            self.threads.current_tid(),
            caller,
            "{nr} waits, rather than answering {}",
            self.cpu.regs.read_x(0) as i64
        );
    }

    /// The answer of a call that the current thread does not wait in.
    fn answers(&mut self, nr: u64, args: [u64; 6]) -> i64 {
        let caller = self.threads.current_tid();
        let ret = self.ret(nr, args);
        assert_eq!(self.threads.current_tid(), caller, "{nr} waits");
        ret
    }

    /// `sched_yield` to `tid`.
    fn run(&mut self, tid: u32) {
        self.ret(124, [0; 6]);
        assert_eq!(self.threads.current_tid(), tid);
    }
}

/// A blocking `sendmsg` with no room, and a blocking `recvmsg` with nothing to read, wait for another thread.
#[test]
fn a_blocking_sendmsg_or_recvmsg_lets_another_thread_run() {
    for nr in [211, 212] {
        let mut s = Svc::for_sockets();
        let (a, b) = s.pair(1);
        if nr == 211 {
            assert_eq!(s.ret(64, [a, DATA, 0x1_0000, 0, 0, 0]), 0x1_0000, "the buffer is full");
        }
        let other = s.spawn();
        let caller = s.threads.current_tid();
        let args = if nr == 211 {
            s.msg(a, DATA, 1, &[], 0)
        } else {
            s.rmsg(b, DATA + 0x2_0000, 8, 0)
        };
        s.blocks(nr, args);
        if nr == 211 {
            assert_eq!(s.drain(b).len(), 0x1_0000);
        } else {
            assert_eq!(s.ret(64, [a, DATA, 1, 0, 0, 0]), 1);
        }
        assert_eq!(s.threads.current_tid(), other);
        s.run(caller);
        assert_eq!(s.answers(nr, args), 1, "{nr}");
    }
}

/// A blocked `sendmsg` sent its descriptors with its first bytes. When it runs again it neither looks them up (another
/// thread may have closed them) nor counts them against the in-flight cap a second time, and it sends the rest.
#[test]
fn a_blocked_sendmsg_runs_again_without_its_descriptors() {
    for at_the_cap in [false, true] {
        let mut s = Svc::for_sockets();
        let (a, b) = s.pair(1);
        assert_eq!(s.ret(59, [0x1000, 0, 0, 0, 0, 0]), 0);
        let (pr, pw) = (
            u64::from(s.mmu.read_u32(0x1000).unwrap()),
            u64::from(s.mmu.read_u32(0x1004).unwrap()),
        );
        let fds = if at_the_cap {
            // 759 descriptors in flight elsewhere, so that 253 fit once and not twice
            let (c, _d) = s.pair(1);
            for _ in 0..3 {
                let args = s.msg(c, DATA, 1, &[pr; 253], 0);
                assert_eq!(s.ret(211, args), 1);
            }
            vec![pw; 253]
        } else {
            vec![pw]
        };
        let other = s.spawn();
        let sender = s.threads.current_tid();
        let args = s.msg(a, DATA, 100_000, &fds, 0);
        s.blocks(211, args);
        // any call of this thread lets the sender try again: closing the descriptor it passes, or none that matters
        if at_the_cap {
            s.ret(172, [0; 6]); // getpid
        } else {
            assert_eq!(s.ret(57, [pw, 0, 0, 0, 0, 0]), 0);
        }
        // it runs again with no room yet, and goes on waiting
        s.run(sender);
        s.blocks(211, args);
        assert_eq!(s.threads.current_tid(), other);
        let (first, passed) = s.recv_count(b, 0x2_0000, 0);
        assert!(first > 0, "at_the_cap={at_the_cap}");
        assert_eq!(passed, fds.len(), "at_the_cap={at_the_cap}");
        let mut total = first as usize + s.drain(b).len();
        s.run(sender);
        assert_eq!(s.answers(211, args), 100_000, "at_the_cap={at_the_cap}");
        s.mmu.write_bytes(DATA + 0x3_0000, b"hello\n").unwrap();
        assert_eq!(s.ret(64, [a, DATA + 0x3_0000, 6, 0, 0, 0]), 6);
        let rest = s.drain(b);
        total += rest.len();
        assert_eq!(total, 100_006, "every byte of the next write arrives");
        assert!(rest.ends_with(b"hello\n"));
    }
}

/// What can stop a blocked write when it runs again (its descriptor closed, or given to another file, by another
/// thread) ends it with the count already sent. None of that count is taken from the thread's next write, and nothing
/// goes to the other file.
#[test]
fn a_blocked_write_that_cannot_go_on_answers_what_it_sent() {
    // the sends on a socket, and `write`, `writev` and `pwritev2` on a socket or a pipe
    for (nr, socket) in [
        (64, true),
        (66, true),
        (206, true),
        (211, true),
        (287, true),
        (64, false),
        (66, false),
        (287, false),
    ] {
        for reused in [false, true] {
            let mut s = Svc::for_sockets();
            let (one, two) = s.channel(socket, 0);
            // either end of a pair, or a pipe's writing end
            let a = if socket { one } else { two };
            assert_eq!(s.ret(59, [0x1000, 0o4000, 0, 0, 0, 0]), 0); // O_NONBLOCK
            let (pr, pw) = (
                u64::from(s.mmu.read_u32(0x1000).unwrap()),
                u64::from(s.mmu.read_u32(0x1004).unwrap()),
            );
            s.spawn();
            let sender = s.threads.current_tid();
            let args = match nr {
                64 => [a, DATA, 100_000, 0, 0, 0],
                66 | 287 => {
                    s.mmu.write_u64(MSGS + 0x200, DATA).unwrap();
                    s.mmu.write_u64(MSGS + 0x208, 100_000).unwrap();
                    // `pwritev2` also takes an offset: -1 writes where `writev` would
                    let offset = if nr == 287 { u64::MAX } else { 0 };
                    [a, MSGS + 0x200, 1, offset, 0, 0]
                }
                206 => [a, DATA, 100_000, 0, 0, 0],
                _ => s.msg(a, DATA, 100_000, &[], 0),
            };
            s.blocks(nr, args);
            if reused {
                assert_eq!(s.ret(24, [pw, a, 0, 0, 0, 0]), a as i64);
            } else {
                assert_eq!(s.ret(57, [a, 0, 0, 0, 0, 0]), 0);
            }
            s.run(sender);
            assert_eq!(s.answers(nr, args), 0x1_0000, "nr={nr} socket={socket} reused={reused}");
            s.mmu.write_bytes(DATA + 0x3_0000, b"hello\n").unwrap();
            assert_eq!(s.ret(64, [pw, DATA + 0x3_0000, 6, 0, 0, 0]), 6);
            assert_eq!(
                s.ret(63, [pr, DATA + 0x3_0100, 0x100, 0, 0, 0]),
                6,
                "nr={nr} socket={socket} reused={reused}"
            );
            let mut got = [0u8; 6];
            s.mmu.read_bytes(DATA + 0x3_0100, &mut got).unwrap();
            assert_eq!(&got, b"hello\n", "nr={nr} socket={socket} reused={reused}");
        }
    }
}

/// A stream receive reads on through the message that carries descriptors and stops after it, as Linux does.
#[test]
fn a_stream_receive_stops_after_the_message_that_carries_descriptors() {
    const PEEK: u64 = 0x2;
    const DONTWAIT: u64 = 0x40;
    let mut s = Svc::for_sockets();
    let (a, b) = s.pair(1);
    let send = |s: &mut Svc, len: u64, with_fd: bool| {
        // standard output: the pair's own ends cannot be passed over it
        let fds: &[u64] = if with_fd { &[1] } else { &[] };
        let args = s.msg(a, DATA, len, fds, 0);
        assert_eq!(s.ret(211, args), len as i64);
    };

    // "abc", "d" with a descriptor, "efg", "hij": 4 bytes with it, then 6
    for (len, with_fd) in [(3, false), (1, true), (3, false), (3, false)] {
        send(&mut s, len, with_fd);
    }
    assert_eq!(s.recv_count(b, 100, PEEK), (4, 1));
    assert_eq!(s.recv_count(b, 100, 0), (4, 1));
    assert_eq!(s.recv_count(b, 100, 0), (6, 0));
    assert_eq!(s.recv_count(b, 100, DONTWAIT), (-11, 0));

    // the same for `read`
    for (len, with_fd) in [(3, false), (1, true), (3, false), (3, false)] {
        send(&mut s, len, with_fd);
    }
    assert_eq!(s.ret(63, [b, DATA + 0x2_0000, 100, 0, 0, 0]), 4);
    assert_eq!(s.ret(63, [b, DATA + 0x2_0000, 100, 0, 0, 0]), 6);

    // a short receive that does not reach the message gets nothing; one that takes a byte of it gets the descriptors,
    // and what is left of it joins what follows
    send(&mut s, 3, false);
    send(&mut s, 4, true);
    send(&mut s, 3, false);
    assert_eq!(s.recv_count(b, 2, 0), (2, 0));
    assert_eq!(s.recv_count(b, 2, 0), (2, 1));
    assert_eq!(s.recv_count(b, 100, 0), (6, 0));

    // two such messages in a row are received one at a time
    send(&mut s, 2, true);
    send(&mut s, 2, true);
    send(&mut s, 2, false);
    for want in [(2, 1), (2, 1), (2, 0)] {
        assert_eq!(s.recv_count(b, 100, 0), want);
    }

    // a long message is taken whole (Linux stops after its first 36,544 bytes; see docs/LIMITS.md)
    send(&mut s, 3, false);
    send(&mut s, 50_000, true);
    send(&mut s, 4, false);
    assert_eq!(s.recv_count(b, 0x2_0000, 0), (50_003, 1));
    assert_eq!(s.recv_count(b, 0x2_0000, 0), (4, 0));
}

/// One `readv` of a stream socket is one receive: it stops after a message with descriptors, and the next message
/// keeps its own.
#[test]
fn a_readv_of_a_stream_socket_is_one_receive() {
    for nr in [65, 286] {
        let mut s = Svc::for_sockets();
        let (a, b) = s.pair(1);
        assert_eq!(s.ret(59, [0x1000, 0o4000, 0, 0, 0, 0]), 0); // O_NONBLOCK
        let (pr, pw) = (
            u64::from(s.mmu.read_u32(0x1000).unwrap()),
            u64::from(s.mmu.read_u32(0x1004).unwrap()),
        );
        for len in [1, 2] {
            let args = s.msg(a, DATA, len, &[pw], 0);
            assert_eq!(s.ret(211, args), len as i64);
        }
        assert_eq!(s.ret(57, [pw, 0, 0, 0, 0, 0]), 0);
        for (i, (base, len)) in [(DATA + 0x2_0000, 1), (DATA + 0x2_0100, 8)].into_iter().enumerate() {
            s.mmu.write_u64(MSGS + 0x200 + 16 * i as u64, base).unwrap();
            s.mmu.write_u64(MSGS + 0x208 + 16 * i as u64, len).unwrap();
        }
        let offset = if nr == 286 { u64::MAX } else { 0 };
        assert_eq!(s.ret(nr, [b, MSGS + 0x200, 2, offset, 0, 0]), 1, "nr={nr}");
        let read_pipe = [pr, DATA + 0x3_0000, 1, 0, 0, 0];
        assert_eq!(s.ret(63, read_pipe), -11, "the second descriptor is still in flight");
        assert_eq!(s.ret(63, [b, DATA + 0x2_0000, 9, 0, 0, 0]), 2);
        assert_eq!(s.ret(63, read_pipe), 0, "and is gone with its bytes");
    }
}

/// `shutdown` of a datagram socket is its own: a receive that would wait answers 0, one that must not wait still
/// answers `EAGAIN`, the peer's sends get `EPIPE`, and only the socket shut down reports it in `ppoll`.
#[test]
fn shutdown_of_a_datagram_socket_matches_linux() {
    const DONTWAIT: u64 = 0x40;
    for how in [0, 1, 2] {
        let mut s = Svc::for_sockets();
        let (a, b) = s.pair(2);
        let dispatch = |s: &mut Svc, nr: u64, args: [u64; 6]| match s.proc.dispatch(nr, args, &mut s.mmu, &mut s.out) {
            super::syscalls::Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };
        let poll = |s: &mut Svc, fd: u64| {
            s.mmu.write_u32(MSGS + 0x300, fd as u32).unwrap();
            s.mmu.write_u32(MSGS + 0x304, 0x2005).unwrap(); // POLLIN | POLLOUT | POLLRDHUP
            s.mmu.write_bytes(MSGS + 0x310, &[0; 16]).unwrap(); // a zero timeout
            dispatch(s, 73, [MSGS + 0x300, 1, MSGS + 0x310, 0, 8, 0]);
            s.mmu.read_u32(MSGS + 0x304).unwrap() >> 16
        };
        let recv = [a, DATA + 0x2_0000, 10, 0, 0, 0];
        let recv_dontwait = [a, DATA + 0x2_0000, 10, DONTWAIT, 0, 0];
        let shut_for_reading = how != 1;

        // a datagram queued before the shutdown is still received
        assert_eq!(dispatch(&mut s, 64, [b, DATA, 3, 0, 0, 0]), 3);
        assert_eq!(dispatch(&mut s, 210, [a, how, 0, 0, 0, 0]), 0);
        assert_eq!(dispatch(&mut s, 207, recv), 3, "how={how}");

        let want = [0x2005, 0x4, 0x2015][how as usize];
        assert_eq!(poll(&mut s, a), want, "how={how}");
        assert_eq!(poll(&mut s, b), 0x4, "how={how}: the peer");

        let empty = if shut_for_reading { 0 } else { -11 };
        assert_eq!(dispatch(&mut s, 207, recv), empty, "how={how}: recvfrom");
        assert_eq!(
            dispatch(&mut s, 63, [a, DATA + 0x2_0000, 10, 0, 0, 0]),
            empty,
            "how={how}: read"
        );
        s.mmu.write_u64(MSGS + 0x200, DATA + 0x2_0000).unwrap();
        s.mmu.write_u64(MSGS + 0x208, 10).unwrap();
        assert_eq!(
            dispatch(&mut s, 65, [a, MSGS + 0x200, 1, 0, 0, 0]),
            empty,
            "how={how}: readv"
        );
        let args = s.rmsg(a, DATA + 0x2_0000, 10, 0);
        assert_eq!(dispatch(&mut s, 212, args), empty, "how={how}: recvmsg");

        assert_eq!(dispatch(&mut s, 207, recv_dontwait), -11, "how={how}: MSG_DONTWAIT");
        assert_eq!(
            dispatch(&mut s, 286, [a, MSGS + 0x200, 1, u64::MAX, 0, 8]), // RWF_NOWAIT
            -11,
            "how={how}: RWF_NOWAIT"
        );

        // the peer's own receive is not ended by this shutdown
        assert_eq!(
            dispatch(&mut s, 207, [b, DATA + 0x2_0000, 10, 0, 0, 0]),
            -11,
            "how={how}"
        );
        let sent = if shut_for_reading { -32 } else { 1 };
        assert_eq!(
            dispatch(&mut s, 206, [b, DATA, 1, 0, 0, 0]),
            sent,
            "how={how}: peer send"
        );
        let sent = if how == 0 { 1 } else { -32 };
        assert_eq!(
            dispatch(&mut s, 206, [a, DATA, 1, 0, 0, 0]),
            sent,
            "how={how}: own send"
        );

        assert_eq!(dispatch(&mut s, 25, [a, 4, 0o4000, 0, 0, 0]), 0); // F_SETFL, O_NONBLOCK
        if how == 1 {
            assert_eq!(dispatch(&mut s, 207, recv), 1, "the peer's datagram");
        }
        assert_eq!(dispatch(&mut s, 207, recv), -11, "how={how}: O_NONBLOCK");
    }
}

/// A thread waiting to receive a datagram wakes when another shuts the socket down, and gets 0.
#[test]
fn shutdown_wakes_a_blocked_datagram_receive() {
    for (nr, how) in [(63, 0), (65, 2), (207, 0), (212, 2)] {
        let mut s = Svc::for_sockets();
        let (a, _b) = s.pair(2);
        s.spawn();
        let reader = s.threads.current_tid();
        let args = match nr {
            63 | 207 => [a, DATA + 0x2_0000, 10, 0, 0, 0],
            65 => {
                s.mmu.write_u64(MSGS + 0x200, DATA + 0x2_0000).unwrap();
                s.mmu.write_u64(MSGS + 0x208, 10).unwrap();
                [a, MSGS + 0x200, 1, 0, 0, 0]
            }
            _ => s.rmsg(a, DATA + 0x2_0000, 10, 0),
        };
        s.blocks(nr, args);
        assert_eq!(s.ret(210, [a, how, 0, 0, 0, 0]), 0);
        s.run(reader);
        assert_eq!(s.answers(nr, args), 0, "nr={nr}");
    }
}

/// `sendmsg` to an address on a datagram pair stops the run, as `sendto` to one does: Linux sends to the address,
/// not to the peer.
#[test]
fn sendmsg_to_an_address_is_unimplemented() {
    let mut s = Svc::for_sockets();
    let (a, b) = s.pair(2);
    let args = s.msg(a, DATA, 1, &[], 0);
    s.mmu.write_u64(MSGS, DATA + 0x100).unwrap(); // msg_name
    s.mmu.write_u32(MSGS + 8, 16).unwrap(); // msg_namelen
    let outcome = s.proc.dispatch(211, args, &mut s.mmu, &mut s.out);
    assert_eq!(
        outcome,
        super::syscalls::Outcome::Unimplemented("sendmsg with a destination address".to_string())
    );
    assert_eq!(
        s.ret(207, [b, DATA + 0x2_0000, 10, 0x40, 0, 0]),
        -11,
        "the peer gets nothing"
    );
}

/// As Linux, `sendmsg` ignores control data past the last header that is too short to hold another one.
#[test]
fn sendmsg_ignores_trailing_control_bytes() {
    let mut s = Svc::for_sockets();
    let (a, b) = s.pair(1);
    // one descriptor, in a buffer sized for three (`CMSG_SPACE(12)`), and the longest tail that holds no header
    for controllen in [32, 39] {
        let args = s.msg(a, DATA, 1, &[1], 0);
        s.mmu.write_bytes(MSGS + 0x1018, &[0; 16]).unwrap();
        s.mmu.write_u64(MSGS + 40, controllen).unwrap();
        assert_eq!(s.ret(211, args), 1, "controllen={controllen}");
        assert_eq!(s.recv_count(b, 10, 0), (1, 1));
    }
    // too short for any header
    for controllen in [1, 8, 15] {
        let args = s.msg(a, DATA, 1, &[1], 0);
        s.mmu.write_u64(MSGS + 40, controllen).unwrap();
        assert_eq!(s.ret(211, args), 1, "controllen={controllen}");
        assert_eq!(s.recv_count(b, 10, 0), (1, 0));
    }
    // room for a second header, which is all zeros
    let args = s.msg(a, DATA, 1, &[1], 0);
    s.mmu.write_u64(MSGS + 40, 40).unwrap();
    assert_eq!(s.ret(211, args), -22);
}

#[test]
fn dev_urandom_reads_deterministic_bytes_and_proc_self_exe_names_the_program() {
    use super::syscalls::{
        EINVAL, ENOENT, ENOTDIR, Outcome, Process, SYS_FSTAT, SYS_OPENAT, SYS_READ, SYS_READLINKAT, SYS_WRITE,
    };
    use crate::mmu::{Memory, Permission};

    const AT_FDCWD: u64 = -100i64 as u64;
    let run = || {
        let mut proc = Process::new_deterministic(0x10_0000);
        proc.set_exe("dir/./prog");
        let mut mem = Memory::new();
        mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
        mem.write_bytes(0x1000, b"/dev/urandom\0").unwrap();
        mem.write_bytes(0x1100, b"/proc/self/exe\0").unwrap();
        let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut Capture::default())
        {
            Outcome::Return(v) => v,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            call(SYS_OPENAT, [AT_FDCWD, 0x1000, 0o40000, 0, 0, 0], &mut mem),
            -ENOTDIR
        );
        let fd = call(SYS_OPENAT, [AT_FDCWD, 0x1000, 2, 0, 0, 0], &mut mem);
        assert_eq!(fd, 3);
        assert_eq!(call(SYS_READ, [3, 0x2000, 1000, 0, 0, 0], &mut mem), 1000);
        let mut bytes = vec![0u8; 1000];
        mem.read_bytes(0x2000, &mut bytes).unwrap();
        assert!(bytes[..16] != [0; 16] && bytes[..16] != bytes[16..32]);
        assert_eq!(call(SYS_WRITE, [3, 0x2000, 3, 0, 0, 0], &mut mem), 3);
        assert_eq!(call(SYS_FSTAT, [3, 0x3000, 0, 0, 0, 0], &mut mem), 0);
        assert_eq!(mem.read_u32(0x3010).unwrap(), 0o20666);
        assert_eq!(mem.read_u32(0x3020).unwrap(), 0x0109); // character device 1:9

        // "/dir/prog": the program path, absolute and normalized, cut to bufsiz, no NUL
        assert_eq!(call(SYS_READLINKAT, [AT_FDCWD, 0x1100, 0x2000, 64, 0, 0], &mut mem), 9);
        let mut link = [0u8; 9];
        mem.read_bytes(0x2000, &mut link).unwrap();
        assert_eq!(&link, b"/dir/prog");
        assert_eq!(call(SYS_READLINKAT, [AT_FDCWD, 0x1100, 0x2000, 1, 0, 0], &mut mem), 1);
        assert_eq!(
            call(SYS_READLINKAT, [AT_FDCWD, 0x1000, 0x2000, 64, 0, 0], &mut mem),
            -EINVAL
        );
        bytes
    };
    assert_eq!(run(), run(), "same bytes on every run");

    // With no program path set there is no link
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/proc/self/exe\0").unwrap();
    assert_eq!(
        proc.dispatch(
            SYS_READLINKAT,
            [AT_FDCWD, 0x1000, 0x1800, 64, 0, 0],
            &mut mem,
            &mut Capture::default()
        ),
        Outcome::Return(-ENOENT)
    );
}

/// `/dev/random` (character device 1:8). Since Linux 5.18 it reads like `/dev/urandom` once the pool is ready, so here
/// it is the same seeded stream. A `--root` tree with its own `dev/random` is used instead.
#[test]
fn dev_random_reads_the_urandom_stream_and_is_character_device_1_8() {
    use super::syscalls::{Outcome, Process, SYS_FSTAT, SYS_NEWFSTATAT, SYS_OPENAT, SYS_READ};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    // the first 32 bytes of `path`, then (mode, rdev), which must agree by descriptor and by path
    let read_from = |path: &[u8], root: Option<&std::path::Path>| {
        let mut proc = Process::new_deterministic(0x10_0000);
        if let Some(root) = root {
            proc.set_host_root(root).unwrap();
        }
        let mut mem = Memory::new();
        mem.map_range(0x1000, 0x4000, Permission::READ_WRITE);
        mem.write_bytes(0x1000, path).unwrap();
        let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut Capture::default())
        {
            Outcome::Return(v) => v,
            other => panic!("{nr}: {other:?}"),
        };
        assert_eq!(call(SYS_OPENAT, [AT_FDCWD, 0x1000, 0, 0, 0, 0], &mut mem), 3);
        let n = call(SYS_READ, [3, 0x2000, 32, 0, 0, 0], &mut mem) as usize;
        let mut bytes = vec![0u8; n];
        mem.read_bytes(0x2000, &mut bytes).unwrap();
        assert_eq!(call(SYS_FSTAT, [3, 0x3000, 0, 0, 0, 0], &mut mem), 0);
        let stat = (mem.read_u32(0x3010).unwrap(), mem.read_u32(0x3020).unwrap());
        assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, 0x1000, 0x3000, 0, 0, 0], &mut mem), 0);
        assert_eq!((mem.read_u32(0x3010).unwrap(), mem.read_u32(0x3020).unwrap()), stat);
        (bytes, stat)
    };

    let (random, stat) = read_from(b"/dev/random\0", None);
    assert_eq!(stat, (0o20666, 0x0108), "character device 1:8");
    assert_eq!(random.len(), 32);
    assert_eq!(random, read_from(b"/dev/urandom\0", None).0, "the same seeded stream");

    let dir = std::env::temp_dir().join(format!("ounce-random-root-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("dev")).unwrap();
    std::fs::write(dir.join("dev/random"), [7u8; 32]).unwrap();
    let (bytes, _) = read_from(b"/dev/random\0", Some(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(bytes, [7u8; 32], "the --root tree's own file");
}

/// A `--root` tree without its own `dev/urandom` still gets the built-in one.
#[test]
fn dev_urandom_is_built_in_under_a_root_that_has_none() {
    use super::syscalls::{Outcome, Process, SYS_OPENAT};
    use crate::mmu::{Memory, Permission};

    let dir = std::env::temp_dir().join(format!("ounce-urandom-root-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut proc = Process::new(0x10_0000);
    proc.set_host_root(&dir).unwrap();
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/dev/urandom\0").unwrap();
    let ret = proc.dispatch(
        SYS_OPENAT,
        [-100i64 as u64, 0x1000, 0, 0, 0, 0],
        &mut mem,
        &mut Capture::default(),
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(ret, Outcome::Return(3));
}

/// Drives `handle_svc` the way the engines do (`pc` already past the `svc`), for the blocking-read tests.
struct Svc {
    proc: super::syscalls::Process,
    mmu: crate::mmu::Memory,
    cpu: crate::cpu::Cpu,
    threads: super::threads::Threads,
    out: Capture,
    syscalls: u64,
}

impl Svc {
    const PC: u64 = 0x40_0000;

    fn new() -> Self {
        let mut mmu = crate::mmu::Memory::new();
        mmu.map_range(0x1000, 0x4000, crate::mmu::Permission::READ_WRITE);
        let mut cpu = crate::cpu::Cpu::new();
        cpu.regs.sp = 0x5000;
        Svc {
            proc: super::syscalls::Process::new(0x10_0000),
            mmu,
            cpu,
            threads: super::threads::Threads::new(1),
            out: Capture::default(),
            syscalls: 0,
        }
    }

    fn call(&mut self, nr: u64, args: [u64; 6]) -> super::runner::SvcAction {
        self.cpu.regs.pc = Self::PC + 4;
        self.cpu.regs.write_x(8, nr);
        for (i, a) in args.iter().enumerate() {
            self.cpu.regs.write_x(i as u8, *a);
        }
        super::runner::handle_svc(
            0,
            &mut self.cpu,
            &mut self.mmu,
            &mut self.proc,
            &mut self.threads,
            &mut self.out,
            &mut self.syscalls,
            None,
        )
    }

    fn ret(&mut self, nr: u64, args: [u64; 6]) -> i64 {
        assert!(matches!(self.call(nr, args), super::runner::SvcAction::Continue));
        self.cpu.regs.read_x(0) as i64
    }

    /// A pipe (`pipe2`) or an `AF_UNIX` stream pair: (reading end, writing end).
    fn channel(&mut self, socket: bool, flags: u64) -> (u64, u64) {
        let made = if socket {
            self.ret(199, [1, 1 | flags, 0, 0x1000, 0, 0])
        } else {
            self.ret(59, [0x1000, flags, 0, 0, 0, 0])
        };
        assert_eq!(made, 0);
        let a = self.mmu.read_u32(0x1000).unwrap();
        let b = self.mmu.read_u32(0x1004).unwrap();
        (u64::from(a), u64::from(b))
    }

    /// `clone` with `pthread_create`'s flags; the caller keeps running.
    fn spawn(&mut self) -> u32 {
        self.ret(220, [0x3d0f00, 0x3000, 0x2000, 0x2100, 0x2200, 0]) as u32
    }
}

#[test]
fn blocking_read_on_an_empty_pipe_or_socket_lets_another_thread_write() {
    for (socket, nr) in [(false, 63), (false, 65), (true, 63), (true, 65)] {
        let mut s = Svc::new();
        let (r, w) = s.channel(socket, 0);
        let writer = s.spawn();
        let reader = s.threads.current_tid();
        s.mmu.write_u64(0x1100, 0x1200).unwrap(); // iovec for readv
        s.mmu.write_u64(0x1108, 8).unwrap();
        let args = if nr == 63 {
            [r, 0x1200, 8, 0, 0, 0]
        } else {
            [r, 0x1100, 1, 0, 0, 0]
        };
        let before = s.syscalls;
        assert!(matches!(s.call(nr, args), super::runner::SvcAction::Continue));
        assert_eq!(s.threads.current_tid(), writer, "socket={socket} nr={nr}");
        assert_eq!(s.syscalls, before, "a blocked read is counted only when it completes");
        s.mmu.write_bytes(0x1300, b"hello").unwrap();
        assert_eq!(s.ret(64, [w, 0x1300, 5, 0, 0, 0]), 5);
        s.ret(124, [0; 6]); // sched_yield back to the reader
        assert_eq!(s.threads.current_tid(), reader);
        // the reader resumes on the svc itself, with the descriptor still in x0
        assert_eq!(s.cpu.regs.pc, Svc::PC);
        assert_eq!(s.cpu.regs.read_x(0), r);
        assert_eq!(s.ret(nr, args), 5);
        let mut got = [0u8; 5];
        s.mmu.read_bytes(0x1200, &mut got).unwrap();
        assert_eq!(&got, b"hello");
    }
}

#[test]
fn nonblocking_descriptors_still_get_eagain_and_a_closed_writer_gives_eof() {
    for socket in [false, true] {
        let mut s = Svc::new();
        let (r, _) = s.channel(socket, 0o4000);
        assert_eq!(s.ret(63, [r, 0x1200, 8, 0, 0, 0]), -11);

        // O_NONBLOCK set and cleared later with fcntl(F_SETFL)
        let (r, w) = s.channel(socket, 0);
        let flags = s.ret(25, [r, 3, 0, 0, 0, 0]) as u64;
        assert_eq!(s.ret(25, [r, 4, flags | 0o4000, 0, 0, 0]), 0);
        assert_eq!(s.ret(25, [r, 3, 0, 0, 0, 0]) as u64, flags | 0o4000);
        assert_eq!(s.ret(63, [r, 0x1200, 8, 0, 0, 0]), -11);
        assert_eq!(s.ret(25, [r, 4, flags, 0, 0, 0]), 0);
        assert_eq!(s.ret(25, [r, 3, 0, 0, 0, 0]) as u64, flags);

        assert_eq!(s.ret(57, [w, 0, 0, 0, 0, 0]), 0);
        assert_eq!(s.ret(63, [r, 0x1200, 8, 0, 0, 0]), 0);
    }
}

#[test]
fn a_blocking_read_nothing_can_satisfy_is_a_diagnosed_deadlock() {
    use super::runner::SvcAction;
    for socket in [false, true] {
        let mut s = Svc::new();
        let (r, _) = s.channel(socket, 0);
        let SvcAction::Blocked { why, .. } = s.call(63, [r, 0x1200, 8, 0, 0, 0]) else {
            panic!("a lone blocking read must report that nothing can run")
        };
        assert!(why.contains("deadlock") && why.contains("read"), "{why}");

        // two threads, both blocked reading the same empty channel
        let mut s = Svc::new();
        let (r, _) = s.channel(socket, 0);
        s.spawn();
        assert!(matches!(s.call(63, [r, 0x1200, 8, 0, 0, 0]), SvcAction::Continue));
        let second = s.call(63, [r, 0x1200, 8, 0, 0, 0]);
        assert!(matches!(second, SvcAction::Blocked { .. }));
    }
}

/// A process, 64 KiB of guest memory at 0x1000, and a call that returns the syscall's value.
fn parity_guest() -> (super::syscalls::Process, crate::mmu::Memory) {
    let mut mem = crate::mmu::Memory::new();
    mem.map_range(0x1000, 0x10000, crate::mmu::Permission::READ_WRITE);
    (super::syscalls::Process::new(0x10_0000), mem)
}

fn parity_call(proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, nr: u64, a: &[i64]) -> i64 {
    let mut args = [0u64; 6];
    for (slot, v) in args.iter_mut().zip(a) {
        *slot = *v as u64;
    }
    match proc.dispatch(nr, args, mem, &mut Capture::default()) {
        super::syscalls::Outcome::Return(v) => v,
        other => panic!("{other:?}"),
    }
}

/// `kill` at the only process (the guest itself) keeps the Linux errnos and the `SI_USER`
/// siginfo. A positive pid that is not the caller's is another guest process: the syscall layer
/// cannot see other tasks, so it answers [`Outcome::Kill`] and the runner resolves the pid
/// (`kill_pid_resolution_answers_the_runner` below covers -ESRCH, 0 and the signalled death).
#[test]
fn kill_targets_the_only_process_with_linux_errnos_and_si_user() {
    use super::syscalls::Outcome;
    let (mut proc, mut mem) = parity_guest();
    let mut cpu = crate::cpu::Cpu::new();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    assert_eq!(sys!(129, 1, 0), 0);
    assert_eq!(sys!(129, 0, 0), 0);
    assert_eq!(sys!(129, 1, 65), -22);
    assert_eq!(sys!(129, 1, -1), -22);
    // another guest process: the runner resolves it, with the caller's SI_USER siginfo synthesised
    let call = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, pid: u64, sig: u64| {
        proc.dispatch(129, [pid, sig, 0, 0, 0, 0], mem, &mut Capture::default())
    };
    assert!(
        matches!(
            call(&mut proc, &mut mem, 999_999, 0),
            Outcome::Kill {
                pid: 999_999,
                sig: 0,
                ..
            }
        ),
        "sig 0 is an existence check for the runner"
    );
    let kill_info = call(&mut proc, &mut mem, 999_999, 15);
    let Outcome::Kill { pid, sig, info } = kill_info else {
        panic!("expected Outcome::Kill, got {kill_info:?}")
    };
    assert_eq!((pid, sig), (999_999, 15));
    let info = info.expect("a kill synthesises its SI_USER siginfo");
    assert_eq!(u32::from_le_bytes(info[0..4].try_into().unwrap()), 15, "si_signo");
    assert_eq!(
        u32::from_le_bytes(info[8..12].try_into().unwrap()),
        0,
        "si_code SI_USER"
    );
    assert_eq!(
        u32::from_le_bytes(info[16..20].try_into().unwrap()),
        1,
        "si_pid is the caller"
    );
    assert_eq!(u32::from_le_bytes(info[20..24].try_into().unwrap()), 1000, "si_uid");
    // -1 is every process but the caller, and any other negative pid is a group with nobody in it
    assert_eq!(sys!(129, -1, 0), -3);
    assert_eq!(sys!(129, -999, 0), -3);

    // SIGUSR1 with a handler, blocked, sent twice: one delivery, si_code SI_USER, sender pid 1
    mem.write_u64(0x2000, 0x5000).unwrap(); // sa_handler
    mem.write_u64(0x2008, 4).unwrap(); // SA_SIGINFO
    assert_eq!(sys!(134, 10, 0x2000, 0, 8), 0);
    mem.write_u64(0x2100, 1 << 9).unwrap();
    assert_eq!(sys!(135, 0, 0x2100, 0, 8), 0);
    assert_eq!(sys!(129, 1, 10), 0);
    assert_eq!(sys!(129, 0, 10), 0);
    assert_eq!(sys!(135, 1, 0x2100, 0, 8), 0);
    let deliver = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, cpu: &mut crate::cpu::Cpu| {
        cpu.regs.sp = 0x10000;
        assert_eq!(proc.deliver_raised(cpu, mem), None);
        let info = cpu.regs.read_x(1);
        (
            cpu.regs.pc,
            mem.read_u32(info + 8).unwrap() as i32,
            mem.read_u32(info + 16).unwrap(),
        )
    };
    assert_eq!(deliver(&mut proc, &mut mem, &mut cpu), (0x5000, 0, 1));
    // the handler's mask holds SIGUSR1 until sigreturn: lift it, as the return would
    assert_eq!(sys!(135, 1, 0x2100, 0, 8), 0);
    cpu.regs.pc = 0;
    assert_eq!(proc.deliver_raised(&mut cpu, &mut mem), None);
    assert_eq!(
        cpu.regs.pc, 0,
        "a standard signal sent twice while blocked is delivered once"
    );
    // tkill keeps SI_TKILL after a kill of the same signal
    assert_eq!(sys!(130, 1, 10), 0);
    assert_eq!(deliver(&mut proc, &mut mem, &mut cpu).1, -6);

    // a default action that terminates: the signal layer names the signal, the runner the status
    assert_eq!(
        proc.dispatch(129, [1, 15, 0, 0, 0, 0], &mut mem, &mut Capture::default()),
        Outcome::Signalled(15)
    );
}

/// `/proc/self/stat` (FINDINGS: the learner fuzzer saw `stat` and `access` fail with `ENOENT` where the Apple M3
/// answers 0): it stats and accesses as a read-only proc file, opens read-only, reads one line of the 52 fields
/// Linux prints (name cut to 15 bytes), and refuses writes.
#[test]
fn proc_self_stat_exists_and_reads_one_linux_shaped_line() {
    let (mut proc, mut mem) = parity_guest();
    proc.set_exe("/a/very-long-program-name");
    mem.write_bytes(0x1000, b"/proc/self/stat\0").unwrap();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    const CWD: i64 = -100;
    assert_eq!(sys!(79, CWD, 0x1000, 0x3000, 0), 0); // newfstatat
    assert_eq!(mem.read_u32(0x3010).unwrap(), 0o100444);
    assert_eq!(mem.read_u64(0x3030).unwrap(), 0); // proc files report size 0
    assert_eq!(sys!(48, CWD, 0x1000, 4, 0), 0); // faccessat R_OK
    assert_eq!(sys!(56, CWD, 0x1000, 0o40000, 0), -20); // O_DIRECTORY: ENOTDIR
    let fd = sys!(56, CWD, 0x1000, 0, 0);
    assert!(fd >= 3);
    let n = sys!(63, fd, 0x4000, 4096);
    assert!(n > 0);
    let mut raw = vec![0u8; n as usize];
    mem.read_bytes(0x4000, &mut raw).unwrap();
    let line = String::from_utf8(raw).unwrap();
    assert!(line.ends_with('\n'));
    // "<pid> (<comm>) <state> <49 more numbers>": 52 fields, comm cut to 15 bytes
    assert!(line.starts_with("1 (very-long-progr) R 0 1 1 0 -1 "), "{line}");
    let after = line.trim_end().rsplit_once(") ").unwrap().1;
    assert_eq!(after.split(' ').count(), 50, "{line}"); // state + 49 numbers = fields 3..=52
    assert_eq!(sys!(63, fd, 0x4000, 4096), 0); // a second read is the end
    assert_eq!(sys!(62, fd, 0, 2), -22); // SEEK_END: EINVAL, as on a seq_file
    assert_eq!(sys!(62, fd, 0, 0), 0);
    assert_eq!(sys!(63, fd, 0x4000, 4096), n); // rewound: the same line again
    assert_eq!(sys!(64, fd, 0x4000, 1), -9); // not open for writing
    // the guest is root, so O_WRONLY opens (as on the Apple M3), and the write then fails with EINVAL
    let wfd = sys!(56, CWD, 0x1000, 1, 0);
    assert!(wfd >= 3);
    assert_eq!(sys!(64, wfd, 0x4000, 1), -22);
    assert_eq!(sys!(35, CWD, 0x1000, 0), -1); // unlinkat: EPERM, as for /proc/self/auxv
}

#[test]
fn proc_self_exe_opens_and_stats_the_program_like_linux() {
    let (mut proc, mut mem) = parity_guest();
    proc.set_exe("/prog");
    let image = b"\x7fELF-the-program-image";
    proc.set_exe_image(image);
    mem.write_bytes(0x1000, b"/proc/self/exe\0").unwrap();
    mem.write_bytes(0x1100, b"/proc/1/exe\0").unwrap();
    mem.write_bytes(0x1200, b"/proc/self/exe/x\0").unwrap();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    const CWD: i64 = -100;
    for path in [0x1000, 0x1100] {
        // stat follows to a regular executable file with the image's size
        assert_eq!(sys!(79, CWD, path, 0x3000, 0), 0);
        assert_eq!(mem.read_u32(0x3010).unwrap(), 0o100755);
        assert_eq!(mem.read_u64(0x3030).unwrap(), image.len() as u64);
        let ino = mem.read_u64(0x3008).unwrap();
        // lstat sees the link itself, which has size 0
        assert_eq!(sys!(79, CWD, path, 0x3000, 0x100), 0);
        assert_eq!(mem.read_u32(0x3010).unwrap(), 0o120777);
        assert_eq!(mem.read_u64(0x3030).unwrap(), 0);

        let fd = sys!(56, CWD, path, 0, 0);
        assert_eq!(fd, 3);
        assert_eq!(sys!(63, fd, 0x4000, 4), 4);
        assert_eq!(mem.read_u32(0x4000).unwrap(), 0x464c_457f);
        assert_eq!(sys!(80, fd, 0x3000), 0);
        assert_eq!(mem.read_u64(0x3008).unwrap(), ino);
        assert_eq!(sys!(64, fd, 0x4000, 1), -9);
        assert_eq!(sys!(57, fd), 0);
    }
    assert_eq!(sys!(56, CWD, 0x1000, 0o100000, 0), -40); // O_NOFOLLOW: ELOOP
    assert_eq!(sys!(56, CWD, 0x1000, 1, 0), -26); // O_WRONLY: ETXTBSY
    assert_eq!(sys!(56, CWD, 0x1000, 2, 0), -26);
    assert_eq!(sys!(56, CWD, 0x1000, 0o1000, 0), -26); // O_TRUNC
    assert_eq!(sys!(56, CWD, 0x1000, 0o300, 0), -17); // O_CREAT | O_EXCL
    assert_eq!(sys!(56, CWD, 0x1000, 0o40000, 0), -20); // O_DIRECTORY
    assert_eq!(sys!(79, CWD, 0x1200, 0x3000, 0), -20);
    assert_eq!(sys!(48, CWD, 0x1000, 4), 0); // faccessat R_OK
    assert_eq!(sys!(48, CWD, 0x1100, 1), 0); // faccessat X_OK
    assert_eq!(sys!(78, CWD, 0x1100, 0x4000, 64), 5); // readlinkat /proc/1/exe -> "/prog"
}

#[test]
fn unix_datagram_socketpair_keeps_message_boundaries() {
    let (mut proc, mut mem) = parity_guest();
    mem.write_bytes(0x2000, b"abcdefgh").unwrap();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    // AF_INET has no socketpair: EOPNOTSUPP; an unknown family stays EAFNOSUPPORT
    assert_eq!(sys!(199, 2, 1, 0, 0x1000), -95);
    assert_eq!(sys!(199, 2, 1, 9999, 0x1000), -22);
    assert_eq!(sys!(199, 99, 1, 0, 0x1000), -97);
    // SOCK_DGRAM | SOCK_NONBLOCK | SOCK_CLOEXEC
    assert_eq!(sys!(199, 1, 2 | 0o4000 | 0o2000000, 0, 0x1000), 0);
    assert_eq!(sys!(25, 3, 3), 0o4002);
    assert_eq!(sys!(25, 3, 1), 1);
    assert_eq!(sys!(63, 3, 0x3000, 64), -11);

    assert_eq!(sys!(64, 4, 0x2000, 3), 3); // write "abc"
    assert_eq!(sys!(206, 4, 0x2003, 5, 0, 0, 0), 5); // send "defgh"
    assert_eq!(sys!(64, 4, 0x2000, 0), 0); // an empty datagram
    assert_eq!(sys!(207, 3, 0x3000, 64, 2, 0, 0), 3); // MSG_PEEK
    assert_eq!(sys!(63, 3, 0x3000, 2), 2); // the rest of "abc" is dropped
    assert_eq!(sys!(207, 3, 0x3000, 64, 0, 0, 0), 5);
    mem.write_u64(0x1100, 1 << 32 | 3).unwrap(); // pollfd {fd 3, POLLIN}
    mem.write_u64(0x1110, 0).unwrap();
    mem.write_u64(0x1118, 0).unwrap();
    assert_eq!(sys!(73, 0x1100, 1, 0x1110, 0, 8), 1, "an empty datagram is readable");
    assert_eq!(sys!(63, 3, 0x3000, 64), 0);
    assert_eq!(sys!(63, 3, 0x3000, 64), -11);

    // MSG_TRUNC reports the datagram's full length
    assert_eq!(sys!(64, 4, 0x2000, 6), 6);
    assert_eq!(sys!(207, 3, 0x3000, 2, 0x20, 0, 0), 6);
    // readv takes one datagram across its buffers
    assert_eq!(sys!(64, 4, 0x2000, 5), 5);
    assert_eq!(sys!(64, 4, 0x2000, 3), 3);
    for (i, v) in [0x3000u64, 2, 0x3100, 16].into_iter().enumerate() {
        mem.write_u64(0x1200 + i as u64 * 8, v).unwrap();
    }
    assert_eq!(sys!(65, 3, 0x1200, 2), 5);
    let mut tail = [0u8; 3];
    mem.read_bytes(0x3100, &mut tail).unwrap();
    assert_eq!(&tail, b"cde");
    assert_eq!(sys!(63, 3, 0x3000, 64), 3);
    // too big for one datagram
    mem.map_range(0x10_0000, 0x4_0000, crate::mmu::Permission::READ_WRITE);
    assert_eq!(sys!(64, 4, 0x10_0000, 212_961), -90);
    assert_eq!(sys!(64, 4, 0x10_0000, 212_960), 212_960);
    assert_eq!(sys!(63, 3, 0x10_0000, 0x4_0000), 212_960);

    // the peer closes: queued data stays readable, then EAGAIN (no EOF); ECONNREFUSED, then ENOTCONN
    assert_eq!(sys!(64, 4, 0x2000, 3), 3);
    assert_eq!(sys!(57, 4), 0);
    assert_eq!(sys!(63, 3, 0x3000, 64), 3);
    assert_eq!(sys!(63, 3, 0x3000, 64), -11);
    assert_eq!(
        sys!(73, 0x1100, 1, 0x1110, 0, 8),
        0,
        "no POLLHUP or POLLIN on a datagram socket"
    );
    assert_eq!(sys!(64, 3, 0x2000, 1), -111);
    assert_eq!(sys!(64, 3, 0x2000, 1), -107);

    // a stream pair through send and recv; a non-socket is ENOTSOCK
    assert_eq!(sys!(199, 1, 1, 0, 0x1000), 0);
    let (a, b) = (
        i64::from(mem.read_u32(0x1000).unwrap()),
        i64::from(mem.read_u32(0x1004).unwrap()),
    );
    assert_eq!(sys!(206, a, 0x2000, 5, 0x4000, 0, 0), 5);
    assert_eq!(sys!(207, b, 0x3000, 3, 2, 0, 0), 3);
    assert_eq!(sys!(207, b, 0x3000, 64, 0x40, 0, 0), 5);
    assert_eq!(sys!(207, b, 0x3000, 0, 0x40, 0, 0), -11);
    assert_eq!(sys!(206, 1, 0x2000, 1, 0, 0, 0), -88);
    assert_eq!(sys!(207, 99, 0x3000, 1, 0, 0, 0), -9);
}

/// `nx.c`: instruction fetch needs `PROT_EXEC`, also for code that already ran. The expected text is the
/// fixture's output on Linux AArch64 (arm64 Docker on an Apple M3); code 2 is `SEGV_ACCERR`.
#[test]
fn calling_into_a_page_without_prot_exec_faults_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/nx.elf");
    for tier in TIERS {
        let (r, out) = go(elf, &["nx"], tier);
        assert_eq!(
            out,
            "rwx v=127 code=0 at_pc=0 off=0\n\
             r v=99 code=2 at_pc=1 off=0\n\
             rx v=127 code=0 at_pc=0 off=0\n\
             none v=99 code=2 at_pc=1 off=0\n\
             rw v=99 code=2 at_pc=1 off=0\n\
             x v=127 code=0 at_pc=0 off=0\n\
             cross-rwx v=127 code=0 at_pc=0 off=0\n\
             cross-rw v=99 code=2 at_pc=1 off=4\n\
             stack v=99 code=2 at_pc=1 off=0\n",
            "{tier:?}: {r:?}"
        );
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

/// `xonly.c`: an execute-only page runs, but loads, stores and syscall copy-in from it fault. The expected text is
/// the fixture's output on Linux AArch64 (arm64 Docker on an Apple M3); code 2 is `SEGV_ACCERR`.
#[test]
fn reading_an_execute_only_page_faults_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/xonly.elf");
    let expected = "rw-read v=192 code=0 off=0\n\
        x-call v=127 code=0 off=0\n\
        x-ldrb v=0 code=2 off=4\n\
        x-ldr64 v=0 code=2 off=8\n\
        x-hot v=0 code=2 off=3\n\
        x-store v=0 code=2 off=16\n\
        x-write-syscall v=14 code=0 off=0\n\
        w-read v=192 code=0 off=0\n\
        wx-read v=192 code=0 off=0\n\
        rx-read v=192 code=0 off=0\n\
        mmap-x-read v=0 code=2 off=0\n\
        mremap-x v=0 code=0 off=0\n\
        self-load v=0 code=2 off=0\n\
        misaligned-store-wnr v=1 code=1 off=1\n\
        own-text v=0 code=0 off=0\n";
    // The same program with its code segment linked execute-only (`p_flags` PF_X, not PF_R | PF_X).
    let mut xo_segment = elf.to_vec();
    let phoff = u64::from_le_bytes(elf[32..40].try_into().unwrap()) as usize;
    let phnum = usize::from(u16::from_le_bytes(elf[56..58].try_into().unwrap()));
    let text = (0..phnum)
        .map(|i| phoff + i * 56)
        .find(|&o| elf[o..o + 8] == [1, 0, 0, 0, 5, 0, 0, 0])
        .expect("an R+X PT_LOAD");
    xo_segment[text + 4] = 1;
    let xo_expected = expected.replace("own-text v=0 code=0", "own-text v=0 code=2");
    for tier in TIERS {
        for (elf, expected) in [(&elf[..], expected), (&xo_segment[..], &xo_expected)] {
            let (r, out) = go(elf, &["xonly"], tier);
            assert_eq!(out, expected, "{tier:?}: {r:?}");
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        }
    }
}

/// `eventfd2`; every result was recorded on Linux AArch64 (arm64 Docker on an Apple M3).
#[test]
fn eventfd_counts_like_linux() {
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    assert_eq!(sys!(19, 0, 2), -22, "unknown flag");
    assert_eq!(sys!(19, 0, 0o4000 | 0o2000000), 3);
    assert_eq!(sys!(25, 3, 3), 0o4002);
    assert_eq!(sys!(25, 3, 1), 1);
    assert_eq!(sys!(63, 3, 0x3000, 8), -11);
    assert_eq!(sys!(63, 3, 0x3000, 4), -22);
    assert_eq!(sys!(64, 3, 0x2000, 4), -22);
    mem.write_u64(0x2000, u64::MAX).unwrap();
    assert_eq!(sys!(64, 3, 0x2000, 8), -22);
    // ppoll {fd 3, POLLIN|POLLOUT}
    mem.write_u64(0x1100, 5 << 32 | 3).unwrap();
    mem.write_u64(0x1110, 0).unwrap();
    mem.write_u64(0x1118, 0).unwrap();
    assert_eq!(sys!(73, 0x1100, 1, 0x1110, 0, 8), 1);
    assert_eq!(mem.read_u16(0x1106).unwrap(), 4, "empty: POLLOUT only");
    mem.write_u64(0x2000, u64::MAX - 1).unwrap();
    assert_eq!(sys!(64, 3, 0x2000, 8), 8);
    assert_eq!(sys!(64, 3, 0x2000, 8), -11, "the counter would overflow");
    assert_eq!(sys!(73, 0x1100, 1, 0x1110, 0, 8), 1);
    assert_eq!(mem.read_u16(0x1106).unwrap(), 1, "full: POLLIN only");
    assert_eq!(sys!(63, 3, 0x3000, 8), 8);
    assert_eq!(mem.read_u64(0x3000).unwrap(), u64::MAX - 1);
    assert_eq!(sys!(63, 3, 0x3000, 8), -11);
    assert_eq!(sys!(62, 3, 0, 0), 0, "lseek");
    assert_eq!(sys!(67, 3, 0x3000, 8, 0), -29, "pread");
    assert_eq!(sys!(80, 3, 0x1200), 0);
    assert_eq!(mem.read_u32(0x1210).unwrap(), 0o600, "st_mode");
    assert!(!proc.is_blocking_stream(3), "EFD_NONBLOCK");

    // EFD_SEMAPHORE takes one at a time; readv reads the counter once
    assert_eq!(sys!(19, 3, 1 | 0o4000), 4);
    assert_eq!(sys!(63, 4, 0x3000, 16), 8);
    assert_eq!(mem.read_u64(0x3000).unwrap(), 1);
    for (i, v) in [0x3000u64, 8, 0x3100, 8].into_iter().enumerate() {
        mem.write_u64(0x1200 + i as u64 * 8, v).unwrap();
    }
    assert_eq!(sys!(65, 4, 0x1200, 2), 8);
    assert_eq!(sys!(63, 4, 0x3000, 8), 8);
    assert_eq!(sys!(63, 4, 0x3000, 8), -11);
    // without EFD_NONBLOCK an empty read waits
    assert_eq!(sys!(19, 0, 0), 5);
    assert!(proc.is_blocking_stream(5));
    assert_eq!(sys!(57, 5), 0);
}

/// `preadv`/`pwritev`; every result was recorded on Linux AArch64 (arm64 Docker on an Apple M3).
#[test]
fn preadv_and_pwritev_use_the_given_offset_and_leave_the_file_offset() {
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    mem.write_bytes(0x2000, b"ABCDWXYZ").unwrap();
    for (i, v) in [0x2000u64, 4, 0x2004, 4, 0x3000, 4, 0x3100, 4].into_iter().enumerate() {
        mem.write_u64(0x1200 + i as u64 * 8, v).unwrap();
    }
    let (w, r) = (0x1200i64, 0x1220i64);
    mem.write_bytes(0x1000, b"/tmp/v\0").unwrap();
    assert_eq!(sys!(56, -100, 0x1000, 0o102, 0o600), 3);
    assert_eq!(sys!(70, 3, w, 2, 2), 8);
    assert_eq!(sys!(62, 3, 0, 1), 0, "the file offset did not move");
    assert_eq!(sys!(69, 3, r, 2, 2), 8);
    let mut got = [0u8; 4];
    mem.read_bytes(0x3000, &mut got).unwrap();
    assert_eq!(&got, b"ABCD");
    mem.read_bytes(0x3100, &mut got).unwrap();
    assert_eq!(&got, b"WXYZ");
    assert_eq!(sys!(69, 3, r, 2, 8), 2, "short read at the end");
    assert_eq!(sys!(69, 3, r, 2, -1), -22);
    assert_eq!(sys!(70, 3, w, 2, -1), -22);
    assert_eq!(sys!(69, 3, r, 0, 0), 0);
    assert_eq!(sys!(69, 3, r, 2000, 0), -22);
    assert_eq!(sys!(69, 99, r, 2, 0), -9);
    assert_eq!(sys!(59, 0x1300, 0), 0);
    assert_eq!(sys!(69, 4, r, 2, 0), -29);
    assert_eq!(sys!(70, 5, w, 2, 0), -29);
    assert_eq!(sys!(19, 0, 0o4000), 6);
    assert_eq!(sys!(69, 6, r, 2, 0), -29);
    // with O_APPEND, Linux appends whatever offset pwritev was given
    assert_eq!(sys!(25, 3, 4, 0o2000), 0);
    assert_eq!(sys!(70, 3, w, 2, 0), 8);
    assert_eq!(sys!(62, 3, 0, 2), 18);
}

/// `preadv2`/`pwritev2`; every expected value was recorded on Linux 7.0 AArch64 (arm64 Docker on an Apple M3).
#[test]
fn preadv2_and_pwritev2_follow_the_offset_and_rwf_flags() {
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    mem.write_bytes(0x2000, b"abcd").unwrap();
    for (i, v) in [0x2000u64, 2, 0x2002, 2, 0x3000, 3, 0x3003, 3].into_iter().enumerate() {
        mem.write_u64(0x1200 + i as u64 * 8, v).unwrap();
    }
    let (w, r) = (0x1200i64, 0x1220i64);
    mem.write_bytes(0x1000, b"/tmp/v2\0").unwrap();
    mem.write_bytes(0x1100, b"0123456789").unwrap();
    assert_eq!(sys!(56, -100, 0x1000, 0o102, 0o600), 3);
    // each case starts from "0123456789" with the file offset at 2
    macro_rules! case {
        ($nr:expr, $fd:expr, $off:expr, $flags:expr, $ret:expr, $file:expr, $pos:expr) => {{
            sys!(46, 3, 0);
            sys!(68, 3, 0x1100, 10, 0);
            sys!(62, 3, 2, 0);
            let iov = if $nr == 286 { r } else { w };
            let what = format!("{} offset {} flags {:#x}", $nr, $off as i64, $flags as u64);
            assert_eq!(sys!($nr, $fd, iov, 2, $off, 0, $flags), $ret, "{what}");
            let n = sys!(67, 3, 0x4000, 64, 0) as usize;
            let mut file = vec![0u8; n];
            mem.read_bytes(0x4000, &mut file).unwrap();
            assert_eq!(String::from_utf8_lossy(&file), $file, "{what}");
            assert_eq!(sys!(62, 3, 0, 1), $pos, "{what}");
        }};
    }
    let same = "0123456789";
    // a given offset leaves the file offset alone; -1 uses and moves it
    case!(286, 3, 4, 0, 6, same, 2);
    case!(286, 3, -1, 0, 6, same, 8);
    case!(287, 3, 4, 0, 4, "0123abcd89", 2);
    case!(287, 3, -1, 0, 4, "01abcd6789", 6);
    // HIPRI, DSYNC, SYNC, NOSIGNAL and bits above 32 change nothing here
    for f in [1i64, 2, 4, 0x100, 1 << 32] {
        case!(287, 3, 4, f, 4, "0123abcd89", 2);
    }
    // RWF_APPEND
    case!(287, 3, 4, 0x10, 4, "0123456789abcd", 2);
    case!(287, 3, -1, 0x10, 4, "0123456789abcd", 14);
    // refused: NOWAIT on a file, unknown bits, APPEND with NOAPPEND, offset below -1
    for f in [8i64, 0x40, 0x80, 0x200] {
        case!(286, 3, 4, f, -95, same, 2);
        case!(287, 3, -1, f, -95, same, 2);
    }
    case!(286, 3, 4, 0x30, -22, same, 2);
    case!(287, 3, 4, 0x30, -22, same, 2);
    case!(286, 3, -2, 0, -22, same, 2);
    case!(287, 3, -2, 0x200, -22, same, 2);
    case!(286, 99, 0, 0x200, -9, same, 2);
    // no bytes to move: the flags are not looked at
    assert_eq!(sys!(286, 3, r, 0, 4, 0, 0x200), 0);
    assert_eq!(sys!(287, 3, w, 0, -1, 0, 0x200), 0);
    // O_APPEND wins over the offset unless RWF_NOAPPEND
    assert_eq!(sys!(56, -100, 0x1000, 0o2002, 0), 4);
    case!(287, 4, 0, 0, 4, "0123456789abcd", 2);
    case!(287, 4, 0, 0x20, 4, "abcd456789", 2);
    assert_ne!(sys!(25, 4, 3, 0) & 0o2000, 0, "O_APPEND is still set afterwards");
    // a pipe has no offset; NOWAIT stops an empty one from blocking
    assert_eq!(sys!(59, 0x1300, 0), 0);
    assert_eq!(sys!(286, 5, r, 2, 0, 0, 0), -29);
    assert_eq!(sys!(287, 6, w, 2, 0, 0, 0), -29);
    assert_eq!(sys!(286, 5, r, 2, -1, 0, 8), -11);
    assert_eq!(sys!(287, 6, w, 2, -1, 0, 8), 4);
    assert_eq!(sys!(286, 5, r, 2, -1, 0, 8), 4);
    // an eventfd takes no flag but HIPRI on a write
    assert_eq!(sys!(19, 0, 0o4000), 7);
    mem.write_u64(0x2100, 1).unwrap();
    mem.write_u64(0x1240, 0x2100).unwrap();
    mem.write_u64(0x1248, 8).unwrap();
    assert_eq!(sys!(287, 7, 0x1240, 1, -1, 0, 1), 8);
    assert_eq!(sys!(287, 7, 0x1240, 1, -1, 0, 2), -95);
    assert_eq!(sys!(287, 7, 0x1240, 1, -1, 0, 0x30), -95);
    assert_eq!(sys!(286, 7, 0x1240, 1, -1, 0, 0x30), -22);
}

/// `truncate`, `fallocate`, `sync`, `syncfs` and `close_range`; every expected value was recorded on
/// real Linux AArch64 (arm64 Docker on an Apple M3, `/tmp` on tmpfs).
#[test]
fn truncate_fallocate_sync_and_close_range_answer_like_linux() {
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    mem.write_bytes(0x1000, b"/tmp/f\0").unwrap();
    mem.write_bytes(0x1010, b"/tmp/none\0").unwrap();
    mem.write_bytes(0x1020, b"/tmp\0").unwrap();
    mem.write_bytes(0x1030, b"/dev/null\0").unwrap();
    mem.write_bytes(0x1100, b"abcdefghij").unwrap();
    assert_eq!(sys!(56, -100, 0x1000, 0o102, 0o600), 3); // read and write
    assert_eq!(sys!(56, -100, 0x1000, 0, 0), 4); // read only
    assert_eq!(sys!(68, 3, 0x1100, 10, 0), 10);
    macro_rules! file {
        () => {{
            let n = sys!(67, 3, 0x4000, 64, 0) as usize;
            let mut b = vec![0u8; n];
            mem.read_bytes(0x4000, &mut b).unwrap();
            b
        }};
    }
    // truncate: shrink, then grow with zeros
    assert_eq!(sys!(45, 0x1000, 4), 0);
    assert_eq!(file!(), b"abcd");
    assert_eq!(sys!(45, 0x1000, 6), 0);
    assert_eq!(file!(), b"abcd\0\0");
    for (path, len, err) in [
        (0x1000, -1, -22),
        (0x1010, 1, -2),
        (0x1020, 1, -21),
        (0x1030, 0, -22),
        (8, 0, -14),
    ] {
        assert_eq!(sys!(45, path, len), err, "truncate {path:#x} {len}");
    }
    // fallocate: mode 0 extends, KEEP_SIZE does not, PUNCH_HOLE zeroes
    assert_eq!(sys!(68, 3, 0x1100, 10, 0), 10);
    assert_eq!(sys!(47, 3, 0, 8, 4), 0);
    assert_eq!(file!(), b"abcdefghij\0\0");
    assert_eq!(sys!(47, 3, 1, 0, 100), 0);
    assert_eq!(sys!(47, 3, 3, 2, 3), 0);
    assert_eq!(file!(), b"ab\0\0\0fghij\0\0");
    assert_eq!(sys!(47, 3, 3, 18, 100), 0);
    assert_eq!(file!().len(), 12);
    assert_eq!(sys!(59, 0x1300, 0), 0); // pipe: fds 5 and 6
    for (fd, mode, off, len, err) in [
        (3, 2, 0, 1, -95),
        (3, 0x80, 0, 5, -95),
        (3, 0, 0, 0, -22),
        (3, 0, -1, 5, -22),
        (99, 0, 0, 5, -9),
        (4, 0, 0, 50, -9),
        (6, 0, 0, 5, -29),
    ] {
        assert_eq!(
            sys!(47, fd, mode, off, len),
            err,
            "fallocate fd {fd} mode {mode} {off}+{len}"
        );
    }
    assert_eq!(sys!(81, 0), 0);
    assert_eq!(sys!(267, 3), 0);
    assert_eq!(sys!(267, 4), 0);
    assert_eq!(sys!(267, 99), -9);
    // close_range: F_DUPFD copies at 100, 101 and 200
    for fd in [100, 101, 200] {
        assert_eq!(sys!(25, 3, 0, fd), fd);
    }
    assert_eq!(sys!(436, 100, 101, 1), -22);
    assert_eq!(sys!(436, 101, 100, 0), -22);
    assert_eq!(sys!(436, 100, 101, 4), 0); // CLOEXEC
    assert_eq!(
        [sys!(25, 100, 1, 0), sys!(25, 101, 1, 0), sys!(25, 200, 1, 0)],
        [1, 1, 0]
    );
    assert_eq!(sys!(436, 100, 150, 0), 0);
    assert_eq!(
        [sys!(25, 100, 1, 0), sys!(25, 101, 1, 0), sys!(25, 200, 1, 0)],
        [-9, -9, 0]
    );
    assert_eq!(sys!(436, 150, u32::MAX as i64, 2), 0);
    assert_eq!(sys!(25, 200, 1, 0), -9);
    assert_eq!(sys!(25, 3, 1, 0), 0);
    assert_eq!(sys!(436, 500, 600, 0), 0);
}

/// Without this, a `-z execstack` program (GCC nested-function trampolines) would fault on its own stack.
#[test]
fn only_pt_gnu_stack_with_pf_x_asks_for_an_executable_stack() {
    let mut e = vec![0u8; 64 + 56];
    e[32] = 64; // e_phoff
    e[54] = 56; // e_phentsize
    e[56] = 1; // e_phnum
    e[64..68].copy_from_slice(&0x6474_e551u32.to_le_bytes());
    e[68] = 6; // RW
    assert!(!elf::executable_stack(&e));
    e[68] = 7; // RWX
    assert!(elf::executable_stack(&e));
    assert!(!elf::executable_stack(&e[..40]));
}

/// A `siginfo_t` as `sigqueue` builds it, at `at`: caller's pid, uid and value. `si_signo` is deliberately wrong.
fn write_siginfo(mem: &mut crate::mmu::Memory, at: u64, code: i32, value: u64) {
    mem.write_bytes(at, &[0; 128]).unwrap();
    mem.write_u32(at, 77).unwrap();
    mem.write_u32(at + 8, code as u32).unwrap();
    mem.write_u32(at + 16, 4242).unwrap();
    mem.write_u32(at + 20, 99).unwrap();
    mem.write_u64(at + 24, value).unwrap();
}

/// Runs the next pending handler and returns `(signo, si_code, si_pid, si_uid, si_value)`.
fn take_queued(proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory) -> Option<(u32, i32, u32, u32, u64)> {
    let mut cpu = crate::cpu::Cpu::new();
    cpu.regs.sp = 0x10000;
    assert_eq!(proc.deliver_raised(&mut cpu, mem), None);
    if cpu.regs.pc == 0 {
        return None;
    }
    let info = cpu.regs.read_x(1);
    Some((
        mem.read_u32(info).unwrap(),
        mem.read_u32(info + 8).unwrap() as i32,
        mem.read_u32(info + 16).unwrap(),
        mem.read_u32(info + 20).unwrap(),
        mem.read_u64(info + 24).unwrap(),
    ))
}

/// `rt_sigqueueinfo`; every expected value here was observed on Linux AArch64 hardware (Apple M3).
#[test]
fn rt_sigqueueinfo_delivers_the_callers_siginfo_and_queues_realtime_signals() {
    use super::syscalls::Outcome;
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    mem.write_u64(0x2000, 0x5000).unwrap(); // sa_handler
    mem.write_u64(0x2008, 4).unwrap(); // SA_SIGINFO
    assert_eq!(sys!(134, 36, 0x2000, 0, 8), 0);
    assert_eq!(sys!(134, 10, 0x2000, 0, 8), 0);

    // unblocked: delivered at once, with the caller's siginfo and the syscall's signal number
    write_siginfo(&mut mem, 0x3000, -1, 123_456);
    assert_eq!(sys!(138, 1, 36, 0x3000), 0);
    assert_eq!(take_queued(&mut proc, &mut mem), Some((36, -1, 4242, 99, 123_456)));
    proc.signal_mask = 0; // as the handler's sigreturn would

    // errors, in the kernel's order
    assert_eq!(sys!(138, 1, 65, 0x3000), -22);
    assert_eq!(sys!(138, 1, -1, 0x3000), -22);
    assert_eq!(sys!(138, 1, 0, 0x3000), 0);
    assert_eq!(sys!(138, 1, 36, 0), -14);
    // a positive pid that is not the caller's is another guest process: the runner resolves it
    // (a missing one is ESRCH, as the hardware showed; the resolution itself is covered by
    // `kill_resolution_answers_esrch_and_existence_checks`)
    let sigqueue = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, pid: u64, sig: u64| {
        proc.dispatch(138, [pid, sig, 0x3000, 0, 0, 0], mem, &mut Capture::default())
    };
    assert!(matches!(
        sigqueue(&mut proc, &mut mem, 999_999, 36),
        Outcome::Kill {
            pid: 999_999,
            sig: 36,
            ..
        }
    ));
    assert!(
        matches!(
            sigqueue(&mut proc, &mut mem, 999_999, 65),
            Outcome::Kill {
                pid: 999_999,
                sig: 65,
                ..
            }
        ),
        "the pid resolves before the signal number, as the hardware showed"
    );
    // 0 is not the caller's process group here, and a negative pid names nobody
    assert_eq!(sys!(138, 0, 36, 0x3000), -3);
    assert_eq!(sys!(138, -1, 36, 0x3000), -3);
    for code in [0, -6] {
        write_siginfo(&mut mem, 0x3000, code, 1);
        assert_eq!(sys!(138, 999_999, 36, 0x3000), -1, "si_code {code} to another process");
    }
    write_siginfo(&mut mem, 0x3000, -100, 1);
    mem.write_u64(0x3030, 0x55).unwrap();
    assert_eq!(sys!(138, 1, 36, 0x3000), -7, "unknown layout with a non-zero tail");
    assert_eq!(proc.pending_set(), 0);

    // blocked: pending, then every instance of a real-time signal in order, one of a standard signal (the first)
    mem.write_u64(0x2100, 1 << 35 | 1 << 9).unwrap();
    assert_eq!(sys!(135, 0, 0x2100, 0, 8), 0);
    for k in 1..=3 {
        write_siginfo(&mut mem, 0x3000, -1, 100 + k);
        assert_eq!(sys!(138, 1, 36, 0x3000), 0);
        write_siginfo(&mut mem, 0x3000, -1, 200 + k);
        assert_eq!(sys!(138, 1, 10, 0x3000), 0);
    }
    assert_eq!(take_queued(&mut proc, &mut mem), None);
    assert_eq!(sys!(136, 0x4000, 8), 0);
    assert_eq!(mem.read_u64(0x4000).unwrap(), 1 << 35 | 1 << 9);
    for (mask, value) in [(1 << 9, 101), (1 << 9, 102), (1 << 9, 103), (1 << 35, 201)] {
        proc.signal_mask = mask;
        let got = take_queued(&mut proc, &mut mem).unwrap();
        assert_eq!(got.4, value);
    }
    proc.signal_mask = 0;
    assert_eq!(take_queued(&mut proc, &mut mem), None);

    // ignoring the signal discards what is queued
    assert_eq!(sys!(135, 0, 0x2100, 0, 8), 0);
    write_siginfo(&mut mem, 0x3000, -1, 7);
    assert_eq!(sys!(138, 1, 36, 0x3000), 0);
    mem.write_u64(0x2200, 1).unwrap(); // SIG_IGN
    assert_eq!(sys!(134, 36, 0x2200, 0, 8), 0);
    assert_eq!(sys!(135, 1, 0x2100, 0, 8), 0);
    assert_eq!(proc.pending_set(), 0);
    assert_eq!(sys!(134, 36, 0x2000, 0, 8), 0);
    assert_eq!(sys!(130, 1, 36), 0);
    assert_eq!(take_queued(&mut proc, &mut mem).map(|g| g.1), Some(-6));
    proc.signal_mask = 0;

    // the queue is bounded: EAGAIN, as past RLIMIT_SIGPENDING
    assert_eq!(sys!(135, 0, 0x2100, 0, 8), 0);
    for _ in 0..1024 {
        assert_eq!(sys!(138, 1, 36, 0x3000), 0);
    }
    assert_eq!(sys!(138, 1, 36, 0x3000), -11);
    assert_eq!(sys!(138, 1, 10, 0x3000), 0);

    // a positive si_code with data past the common 48 bytes is not modelled: a stop, not a guessed errno
    write_siginfo(&mut mem, 0x3000, 1, 1);
    mem.write_u64(0x3030, 0x55).unwrap();
    assert!(matches!(
        proc.dispatch(138, [1, 36, 0x3000, 0, 0, 0], &mut mem, &mut Capture::default()),
        Outcome::Unimplemented(_)
    ));

    // delivery now works with more than one thread registered
    proc.signal_mask = 0;
    proc.register_thread(2);
    let mut cpu = crate::cpu::Cpu::new();
    cpu.regs.sp = 0x10000;
    assert_eq!(proc.deliver_raised(&mut cpu, &mut mem), None);
    assert_eq!(cpu.regs.pc, 0x5000);
}

/// `rt_sigaction` that leaves a signal ignored (`SIG_IGN`, or `SIG_DFL` where the default action is ignore) drops what
/// is already pending for it, as `do_sigaction` does (`kernel/signal.c`). Each value was observed on Linux AArch64
/// hardware (Apple M3), with `skeptic/2026-12-09/sig_ign_pending` in `ounce-artifacts` as the standalone check.
#[test]
fn rt_sigaction_ignoring_a_blocked_pending_signal_discards_it() {
    use super::syscalls::Outcome;
    const SIGUSR2: i64 = 12;
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    // sigaction structs: 0x2000 = handler, 0x2100 = SIG_IGN, 0x2200 = SIG_DFL (zero)
    mem.write_u64(0x2000, 0x5000).unwrap();
    mem.write_u64(0x2100, 1).unwrap();
    let pending = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory| {
        assert_eq!(parity_call(proc, mem, 136, &[0x4000, 8]), 0);
        mem.read_u64(0x4000).unwrap()
    };

    // SIG_IGN on a blocked, pending SIGUSR2: gone from sigpending at once
    assert_eq!(sys!(134, SIGUSR2, 0x2000, 0, 8), 0);
    mem.write_u64(0x2400, 1 << (SIGUSR2 - 1)).unwrap();
    assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
    assert_eq!(sys!(131, 1, 1, SIGUSR2), 0);
    assert_eq!(pending(&mut proc, &mut mem), 1 << (SIGUSR2 - 1));
    assert_eq!(sys!(134, SIGUSR2, 0x2100, 0, 8), 0);
    assert_eq!(pending(&mut proc, &mut mem), 0, "SIG_IGN must drop the pending signal");

    // restoring the handler (or SIG_DFL) and unblocking delivers nothing: no handler frame, no death
    assert_eq!(sys!(134, SIGUSR2, 0x2000, 0, 8), 0);
    assert_eq!(
        proc.dispatch(135, [1, 0x2400, 0, 8, 0, 0], &mut mem, &mut Capture::default()),
        Outcome::Return(0)
    );
    assert_eq!(take_queued(&mut proc, &mut mem), None);
    assert_eq!(sys!(134, SIGUSR2, 0x2200, 0, 8), 0);
    assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
    assert_eq!(sys!(131, 1, 1, SIGUSR2), 0);
    assert_eq!(sys!(134, SIGUSR2, 0x2100, 0, 8), 0);
    assert_eq!(sys!(134, SIGUSR2, 0x2200, 0, 8), 0);
    assert_eq!(
        proc.dispatch(135, [1, 0x2400, 0, 8, 0, 0], &mut mem, &mut Capture::default()),
        Outcome::Return(0),
        "the dropped SIGUSR2 must not kill the process once SIG_DFL is back"
    );

    // controls: SIG_DFL on a signal that terminates, or a new handler, keeps what is pending
    assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
    assert_eq!(sys!(131, 1, 1, SIGUSR2), 0);
    assert_eq!(sys!(134, SIGUSR2, 0x2200, 0, 8), 0);
    assert_eq!(pending(&mut proc, &mut mem), 1 << (SIGUSR2 - 1));
    assert_eq!(sys!(134, SIGUSR2, 0x2000, 0, 8), 0);
    assert_eq!(pending(&mut proc, &mut mem), 1 << (SIGUSR2 - 1));
    // so does a query that installs nothing
    assert_eq!(sys!(134, SIGUSR2, 0, 0x4100, 8), 0);
    assert_eq!(pending(&mut proc, &mut mem), 1 << (SIGUSR2 - 1));
}

/// A signal whose default action is ignore (`SIGCHLD`, `SIGURG`, `SIGWINCH`; `SIGCONT` too) is dropped when
/// `rt_sigaction` sets `SIG_DFL`, even though the action is not changing.
#[test]
fn rt_sigaction_sig_dfl_discards_a_pending_signal_that_is_ignored_by_default() {
    for sig in [17i64, 18, 23, 28] {
        let (mut proc, mut mem) = parity_guest();
        macro_rules! sys {
            ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
        }
        mem.write_u64(0x2000, 0x5000).unwrap(); // handler
        mem.write_u64(0x2400, 1 << (sig - 1)).unwrap();
        assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
        assert_eq!(sys!(131, 1, 1, sig), 0);
        // a query alone, with the default in force, leaves a blocked signal pending (the kernel never ignores one)
        assert_eq!(sys!(134, sig, 0, 0x4100, 8), 0);
        assert_eq!(sys!(136, 0x4000, 8), 0);
        assert_eq!(
            mem.read_u64(0x4000).unwrap(),
            1 << (sig - 1),
            "signal {sig}: query only"
        );
        assert_eq!(sys!(134, sig, 0x2200, 0, 8), 0); // 0x2200 is zero: SIG_DFL
        assert_eq!(sys!(136, 0x4000, 8), 0);
        assert_eq!(
            mem.read_u64(0x4000).unwrap(),
            0,
            "signal {sig}: SIG_DFL, default is ignore"
        );
        assert_eq!(sys!(134, sig, 0x2000, 0, 8), 0);
        assert_eq!(sys!(135, 1, 0x2400, 0, 8), 0);
        assert_eq!(
            take_queued(&mut proc, &mut mem),
            None,
            "signal {sig} must not reach the handler"
        );
    }
}

/// Queued real-time signals go with it: every `rt_sigqueueinfo` instance is dropped by `SIG_IGN`.
#[test]
fn rt_sigaction_sig_ign_discards_queued_realtime_signals() {
    let (mut proc, mut mem) = parity_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    mem.write_u64(0x2000, 0x5000).unwrap(); // handler
    mem.write_u64(0x2008, 4).unwrap(); // SA_SIGINFO
    mem.write_u64(0x2100, 1).unwrap(); // SIG_IGN
    mem.write_u64(0x2400, 1 << 35).unwrap();
    assert_eq!(sys!(134, 36, 0x2000, 0, 8), 0);
    assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
    for k in 1..=3 {
        write_siginfo(&mut mem, 0x3000, -1, 100 + k);
        assert_eq!(sys!(138, 1, 36, 0x3000), 0);
    }
    assert_eq!(sys!(134, 36, 0x2100, 0, 8), 0);
    assert_eq!(sys!(136, 0x4000, 8), 0);
    assert_eq!(mem.read_u64(0x4000).unwrap(), 0);
    assert!(proc.signals.is_empty(), "queued siginfo must go with the signal");
    assert_eq!(sys!(134, 36, 0x2000, 0, 8), 0);
    assert_eq!(sys!(135, 1, 0x2400, 0, 8), 0);
    assert_eq!(take_queued(&mut proc, &mut mem), None);
    // other signals' queued siginfo stays
    mem.write_u64(0x2400, 1 << 35 | 1 << 36).unwrap();
    assert_eq!(sys!(135, 0, 0x2400, 0, 8), 0);
    assert_eq!(sys!(134, 37, 0x2000, 0, 8), 0);
    write_siginfo(&mut mem, 0x3000, -1, 7);
    assert_eq!(sys!(138, 1, 37, 0x3000), 0);
    write_siginfo(&mut mem, 0x3000, -1, 8);
    assert_eq!(sys!(138, 1, 36, 0x3000), 0);
    assert_eq!(sys!(134, 36, 0x2100, 0, 8), 0);
    assert_eq!(proc.signals.len(), 1);
    assert_eq!(sys!(136, 0x4000, 8), 0);
    assert_eq!(mem.read_u64(0x4000).unwrap(), 1 << 36);
}

/// `SIGKILL` and `SIGSTOP` cannot be given an action, so `SIG_IGN` is `EINVAL` and changes nothing.
#[test]
fn rt_sigaction_sig_ign_on_sigkill_and_sigstop_is_einval() {
    let (mut proc, mut mem) = parity_guest();
    mem.write_u64(0x2100, 1).unwrap(); // SIG_IGN
    for sig in [9i64, 19] {
        assert_eq!(
            parity_call(&mut proc, &mut mem, 134, &[sig, 0x2100, 0, 8]),
            -22,
            "signal {sig}"
        );
        assert_eq!(
            proc.sigactions[sig as usize][0..8],
            [0; 8],
            "signal {sig}: action unchanged"
        );
    }
}

#[test]
fn openat_with_an_unreadable_path_pointer_is_efault_not_enoent() {
    use super::syscalls::{EFAULT, ENOENT, Outcome, Process, SYS_OPENAT};
    use crate::mmu::{Memory, Permission};
    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    // a readable page holds a path that does not exist; the others cannot be read by a system call
    mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x1000, b"/nonexistent/file\0").unwrap();
    mem.map_range(0x2000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x2000, b"/tmp/x\0").unwrap();
    mem.protect_range(0x2000, 0x1000, Permission::NONE);
    mem.map_range(0x3000, 0x1000, Permission::READ_WRITE);
    mem.write_bytes(0x3000, b"/tmp/x\0").unwrap();
    mem.protect_range(
        0x3000,
        0x1000,
        Permission {
            read: false,
            write: false,
            execute: true,
        },
    );
    let mut open = |path: u64| proc.dispatch(SYS_OPENAT, [-100i64 as u64, path, 0, 0, 0, 0], &mut mem, &mut out);

    // a path that cannot be read is EFAULT: NULL, unmapped, PROT_NONE and execute-only
    assert_eq!(open(0), Outcome::Return(-EFAULT), "NULL");
    assert_eq!(open(0x9000), Outcome::Return(-EFAULT), "unmapped");
    assert_eq!(open(0x2000), Outcome::Return(-EFAULT), "PROT_NONE");
    assert_eq!(open(0x3000), Outcome::Return(-EFAULT), "PROT_EXEC only");
    // a readable pointer to a missing file is still ENOENT
    assert_eq!(open(0x1000), Outcome::Return(-ENOENT), "readable, missing file");
}

/// `lseek` `SEEK_DATA` (3) and `SEEK_HOLE` (4) on a non-sparse regular file. Reference: Linux 6.x arm64 in Docker
/// on Apple M3 (`ENXIO` for every offset at or past the end, negative ones included; an empty file is all `ENXIO`;
/// a successful call moves the file offset, a failed one leaves it).
#[test]
fn lseek_seek_data_and_seek_hole_on_regular_files_match_linux() {
    use super::syscalls::{EBADF, EINVAL, Outcome, Process, SYS_LSEEK, SYS_OPENAT, SYS_WRITE};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    const ENXIO: i64 = 6;
    const DATA: u64 = 3;
    const HOLE: u64 = 4;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    mem.write_bytes(0x10000, b"/tmp/seek.bin\0").unwrap();
    mem.write_bytes(0x10800, &[b'x'; 5000]).unwrap();
    let fd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, 0o102, 0o644, 0, 0], &mut mem) as u64;

    // 0-byte file: ENXIO for every offset, the file offset stays put
    for off in [0i64, 1, -1] {
        for whence in [DATA, HOLE] {
            assert_eq!(
                call(SYS_LSEEK, [fd, off as u64, whence, 0, 0, 0], &mut mem),
                -ENXIO,
                "empty {off} {whence}"
            );
        }
    }
    assert_eq!(call(SYS_LSEEK, [fd, 0, 1, 0, 0, 0], &mut mem), 0);

    // 18-byte file, offset parked at the end by the write
    assert_eq!(call(SYS_WRITE, [fd, 0x10800, 18, 0, 0, 0], &mut mem), 18);
    let cur = |call: &mut dyn FnMut(u64, [u64; 6], &mut Memory) -> i64, mem: &mut Memory| {
        call(SYS_LSEEK, [fd, 0, 1, 0, 0, 0], mem)
    };
    for (off, data, hole) in [(0i64, 0, 18), (9, 9, 18), (17, 17, 18)] {
        assert_eq!(
            call(SYS_LSEEK, [fd, off as u64, DATA, 0, 0, 0], &mut mem),
            data,
            "DATA({off})"
        );
        assert_eq!(cur(&mut call, &mut mem), data, "offset after DATA({off})");
        assert_eq!(
            call(SYS_LSEEK, [fd, off as u64, HOLE, 0, 0, 0], &mut mem),
            hole,
            "HOLE({off})"
        );
        assert_eq!(cur(&mut call, &mut mem), hole, "offset after HOLE({off})");
    }
    // at the end, past it and negative: ENXIO, offset unchanged
    assert_eq!(call(SYS_LSEEK, [fd, 5, 0, 0, 0, 0], &mut mem), 5);
    for off in [18i64, 19, 1 << 40, -1] {
        for whence in [DATA, HOLE] {
            assert_eq!(
                call(SYS_LSEEK, [fd, off as u64, whence, 0, 0, 0], &mut mem),
                -ENXIO,
                "{off} {whence}"
            );
            assert_eq!(cur(&mut call, &mut mem), 5, "offset kept after a failed {off} {whence}");
        }
    }
    // an unknown whence is still EINVAL, a bad descriptor EBADF
    assert_eq!(call(SYS_LSEEK, [fd, 0, 5, 0, 0, 0], &mut mem), -EINVAL);
    assert_eq!(call(SYS_LSEEK, [99, 0, DATA, 0, 0, 0], &mut mem), -EBADF);
}

/// Pipes are `ESPIPE`; `/dev/null` and `/dev/urandom` answer 0 and keep offset 0; a directory is `EINVAL`.
#[test]
fn lseek_seek_data_and_seek_hole_on_non_regular_files_match_linux() {
    use super::syscalls::{EINVAL, ESPIPE, Outcome, Process, SYS_LSEEK, SYS_OPENAT, SYS_PIPE2};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    assert_eq!(call(SYS_PIPE2, [0x10100, 0, 0, 0, 0, 0], &mut mem), 0);
    let rfd = mem.read_u32(0x10100).unwrap() as u64;
    let wfd = mem.read_u32(0x10104).unwrap() as u64;
    for fd in [rfd, wfd] {
        for whence in [3u64, 4] {
            assert_eq!(
                call(SYS_LSEEK, [fd, 0, whence, 0, 0, 0], &mut mem),
                -ESPIPE,
                "pipe {fd} {whence}"
            );
        }
    }
    for path in [&b"/dev/urandom\0"[..], b"/dev/null\0"] {
        mem.write_bytes(0x10000, path).unwrap();
        let fd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, 2, 0, 0, 0], &mut mem) as u64;
        for off in [0u64, 5] {
            for whence in [3u64, 4] {
                assert_eq!(
                    call(SYS_LSEEK, [fd, off, whence, 0, 0, 0], &mut mem),
                    0,
                    "{path:?} {off} {whence}"
                );
                assert_eq!(
                    call(SYS_LSEEK, [fd, 0, 1, 0, 0, 0], &mut mem),
                    0,
                    "{path:?} offset stays 0"
                );
            }
        }
    }
    mem.write_bytes(0x10000, b"/tmp\0").unwrap();
    let dfd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, 0o40000, 0, 0, 0], &mut mem) as u64;
    for whence in [3u64, 4] {
        assert_eq!(
            call(SYS_LSEEK, [dfd, 0, whence, 0, 0, 0], &mut mem),
            -EINVAL,
            "directory {whence}"
        );
    }
}

/// `/dev` is a directory that lists the virtual device nodes, and those entries open. Reference: Linux 6.x arm64
/// in Docker on Apple M3 (`stat("/dev")` is a `drwxr-xr-x` directory, `readdir` shows `.`, `..`, `null`, `random`, `urandom`, `zero`;
/// the real `/dev` has more entries, in a different order, so only the presence of these is compared).
#[test]
fn dev_is_a_virtual_directory_listing_its_device_nodes() {
    use super::syscalls::{EISDIR, Outcome, Process, SYS_FSTAT, SYS_GETDENTS64, SYS_NEWFSTATAT, SYS_OPENAT, SYS_READ};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };
    mem.write_bytes(0x10000, b"/dev\0").unwrap();
    // stat and fstat: a directory with mode 0755
    assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, 0x10000, 0x11000, 0, 0, 0], &mut mem), 0);
    assert_eq!(mem.read_u32(0x11010).unwrap(), 0o40755, "stat(/dev) mode");
    assert_eq!(
        call(SYS_OPENAT, [AT_FDCWD, 0x10000, 2, 0, 0, 0], &mut mem),
        -EISDIR,
        "O_RDWR on a directory"
    );
    let dfd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, 0o40000, 0, 0, 0], &mut mem);
    assert!(dfd >= 3, "opendir(/dev) = {dfd}");
    let dfd = dfd as u64;
    assert_eq!(call(SYS_FSTAT, [dfd, 0x11000, 0, 0, 0, 0], &mut mem), 0);
    assert_eq!(mem.read_u32(0x11010).unwrap(), 0o40755, "fstat(/dev) mode");

    let n = call(SYS_GETDENTS64, [dfd, 0x10800, 1024, 0, 0, 0], &mut mem);
    assert!(n > 0, "getdents64(/dev) = {n}");
    let mut names = Vec::new();
    let mut off = 0;
    while off < n as u64 {
        let reclen = mem.read_u16(0x10800 + off + 16).unwrap() as u64;
        let d_type = mem.read_u8(0x10800 + off + 18).unwrap();
        let mut name = vec![0u8; (reclen - 19) as usize];
        mem.read_bytes(0x10800 + off + 19, &mut name).unwrap();
        let name = String::from_utf8(name.split(|&b| b == 0).next().unwrap().to_vec()).unwrap();
        names.push((name, d_type));
        off += reclen;
    }
    names.sort();
    // d_type: DT_DIR 4 for the dots. The device nodes are DT_REG 8 on the reference: Docker's `/dev` is a tmpfs with
    // the devices bind-mounted over placeholder files, so `readdir` sees files while `stat` sees character devices.
    // /dev/shm is now a writable scratch directory under /dev (sorted alphabetically)
    let want: Vec<(String, u8)> = [
        (".", 4),
        ("..", 4),
        ("null", 8),
        ("random", 8),
        ("shm", 4),
        ("urandom", 8),
        ("zero", 8),
    ]
    .iter()
    .map(|&(n, t)| (n.to_string(), t))
    .collect();
    assert_eq!(names, want);
    assert_eq!(
        call(SYS_GETDENTS64, [dfd, 0x10800, 1024, 0, 0, 0], &mut mem),
        0,
        "end of directory"
    );

    // the listed entries open from their absolute path
    for path in [&b"/dev/urandom\0"[..], b"/dev/random\0", b"/dev/null\0", b"/dev/zero\0"] {
        mem.write_bytes(0x10000, path).unwrap();
        let fd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, 0, 0, 0, 0], &mut mem);
        assert!(fd >= 3, "{path:?}");
        assert!(call(SYS_READ, [fd as u64, 0x12000 - 16, 8, 0, 0, 0], &mut mem) >= 0);
    }
}

/// `sigaltstack` against Linux's `do_sigaltstack` (`kernel/signal.c`), with the Apple M3 under Linux as the reference
/// (`skeptic/2026-12-09/sigaltstack_parity_break`).
mod sigaltstack {
    use super::*;
    use crate::cpu::Cpu;
    use crate::linux::signals::SyncFault;
    use crate::linux::syscalls::{EFAULT, EINVAL, ENOMEM, EPERM, Outcome, Process};
    use crate::mmu::Memory;

    const SS: u64 = 0x1000;
    const OSS: u64 = 0x1100;
    const BASE: u64 = 0x10_0000;
    const SIZE: u64 = 0x10000;
    const ONSTACK: u32 = 1;
    const DISABLE: u32 = 2;
    const AUTODISARM: u32 = 1 << 31;
    const SENTINEL: [u64; 3] = [0x5A5A_5A5A_5A5A_5A5A; 3];

    struct Guest {
        proc: Process,
        mem: Memory,
        out: Capture,
    }

    impl Guest {
        fn new() -> Self {
            let mut mem = Memory::new();
            mem.map_range(0x1000, 0x1000, Permission::READ_WRITE);
            mem.map_range(0x4000, 0x1000, Permission::NONE);
            mem.map_range(BASE, SIZE as usize, Permission::READ_WRITE);
            mem.map_range(0x30_0000, SIZE as usize, Permission::READ_WRITE);
            Guest {
                proc: Process::new(0x10_0000),
                mem,
                out: Capture::default(),
            }
        }

        fn call(&mut self, ss: u64, oss: u64) -> i64 {
            match self
                .proc
                .dispatch(132, [ss, oss, 0, 0, 0, 0], &mut self.mem, &mut self.out)
            {
                Outcome::Return(v) => v,
                other => panic!("sigaltstack stopped the run: {other:?}"),
            }
        }

        fn put_ss(&mut self, sp: u64, flags: u32, size: u64) {
            self.mem.write_u64(SS, sp).unwrap();
            self.mem.write_u64(SS + 8, flags as u64).unwrap();
            self.mem.write_u64(SS + 16, size).unwrap();
        }

        /// `sigaltstack(&ss, NULL)`.
        fn set(&mut self, sp: u64, flags: u32, size: u64) -> i64 {
            self.put_ss(sp, flags, size);
            self.call(SS, 0)
        }

        /// `sigaltstack(&ss, &oss)` with `oss` pre-filled; returns the result and what `oss` holds afterwards.
        fn set_and_read(&mut self, sp: u64, flags: u32, size: u64) -> (i64, [u64; 3]) {
            self.put_ss(sp, flags, size);
            for (i, w) in SENTINEL.iter().enumerate() {
                self.mem.write_u64(OSS + i as u64 * 8, *w).unwrap();
            }
            let r = self.call(SS, OSS);
            (
                r,
                std::array::from_fn(|i| self.mem.read_u64(OSS + i as u64 * 8).unwrap()),
            )
        }

        /// `sigaltstack(NULL, &oss)` as `[ss_sp, ss_flags, ss_size]`.
        fn query(&mut self) -> [u64; 3] {
            for (i, w) in SENTINEL.iter().enumerate() {
                self.mem.write_u64(OSS + i as u64 * 8, *w).unwrap();
            }
            assert_eq!(self.call(0, OSS), 0);
            std::array::from_fn(|i| self.mem.read_u64(OSS + i as u64 * 8).unwrap())
        }

        fn flags(&mut self) -> u32 {
            self.query()[1] as u32
        }
    }

    #[test]
    fn onstack_flag_enables_the_stack_like_zero() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, ONSTACK, SIZE), 0);
        assert_eq!(g.query(), [BASE, 0, SIZE]);
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        assert_eq!(g.query(), [BASE, 0, SIZE]);
    }

    #[test]
    fn modes_other_than_zero_onstack_disable_are_einval_with_or_without_autodisarm() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        for flags in [3, 4, 8, 0x100, 0x4000, AUTODISARM | 3, AUTODISARM | 4] {
            assert_eq!(g.set(BASE, flags, SIZE), -EINVAL, "flags {flags:#x}");
        }
        assert_eq!(g.query(), [BASE, 0, SIZE], "a rejected call changes nothing");
        for flags in [AUTODISARM, AUTODISARM | ONSTACK] {
            assert_eq!(g.set(BASE, flags, SIZE), 0, "flags {flags:#x}");
            assert_eq!(g.flags(), AUTODISARM, "SS_AUTODISARM is kept and reported");
        }
        assert_eq!(g.set(0, AUTODISARM | DISABLE, 0), 0);
        assert_eq!(g.query(), [0, (AUTODISARM | DISABLE) as u64, 0]);
    }

    #[test]
    fn small_stack_is_enomem_below_minsigstksz_unless_disabled() {
        let mut g = Guest::new();
        for size in [0, 1, 2047, 2048, 4096, 5119] {
            assert_eq!(g.set(BASE, 0, size), -ENOMEM, "size {size}");
        }
        assert_eq!(g.set(BASE, ONSTACK, 16), -ENOMEM);
        assert_eq!(g.set(BASE, 0, 5120), 0, "MINSIGSTKSZ on arm64 is 5120");
        assert_eq!(g.set(BASE, DISABLE, 16), 0);
        assert_eq!(g.query(), [0, DISABLE as u64, 0], "disabling clears sp and size");
        assert_eq!(g.set(BASE, 0, 8192), 0);
        assert_eq!(g.set(BASE, DISABLE, 12345), 0);
        assert_eq!(g.query(), [0, DISABLE as u64, 0]);
    }

    #[test]
    fn oss_reports_onstack_only_while_sp_is_inside_the_stack() {
        let mut g = Guest::new();
        assert_eq!(g.query(), [0, DISABLE as u64, 0], "initially disabled");
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        // Linux's on_sig_stack: base < sp <= base + size
        for (sp, want) in [
            (BASE - 16, 0),
            (BASE - 1, 0),
            (BASE, 0),
            (BASE + 1, ONSTACK),
            (BASE + SIZE - 16, ONSTACK),
            (BASE + SIZE, ONSTACK),
            (BASE + SIZE + 1, 0),
            (BASE + SIZE + 16, 0),
        ] {
            g.proc.cur_sp = sp;
            assert_eq!(g.flags(), want, "sp {sp:#x}");
        }
    }

    #[test]
    fn an_armed_autodisarm_stack_never_reports_onstack() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, AUTODISARM, SIZE), 0);
        g.proc.cur_sp = BASE + 0x100;
        assert_eq!(g.flags(), AUTODISARM);
        // so it can be changed while the guest is physically on it
        assert_eq!(g.set(0x30_0000, 0, SIZE), 0);
    }

    #[test]
    fn changing_the_stack_while_on_it_is_eperm_and_leaves_oss_alone() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        g.proc.cur_sp = BASE + 0x1000;
        assert_eq!(g.set(0x30_0000, 0, SIZE), -EPERM);
        assert_eq!(g.set(0, DISABLE, 0), -EPERM);
        assert_eq!(g.set(0x30_0000, 3, SIZE), -EPERM, "EPERM comes before EINVAL");
        let (r, oss) = g.set_and_read(0x30_0000, 0, SIZE);
        assert_eq!((r, oss), (-EPERM, SENTINEL), "a failing call does not write oss");
        assert_eq!(g.query(), [BASE, ONSTACK as u64, SIZE]);
        // a query alone is fine, and so is setting the same stack
        g.proc.cur_sp = 0x20_0000;
        assert_eq!(g.set(0x30_0000, 0, SIZE), 0);
    }

    #[test]
    fn failing_calls_leave_oss_untouched_and_a_bad_oss_still_applies_ss() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        assert_eq!(g.set_and_read(BASE, 3, SIZE), (-EINVAL, SENTINEL));
        assert_eq!(g.set_and_read(BASE, 0, 100), (-ENOMEM, SENTINEL));
        // ss is read first: an unreadable ss fails before anything changes or is written
        g.mem.write_u64(OSS, SENTINEL[0]).unwrap();
        assert_eq!(g.call(0x4000, OSS), -EFAULT);
        assert_eq!(g.call(u64::MAX - 7, OSS), -EFAULT);
        assert_eq!(g.mem.read_u64(OSS).unwrap(), SENTINEL[0]);
        assert_eq!(g.query(), [BASE, 0, SIZE]);
        // oss is written last: the new stack is already in place when its pointer turns out to be bad
        g.put_ss(0x30_0000, 0, SIZE);
        for oss in [1, 0x4000, u64::MAX - 7] {
            assert_eq!(g.call(SS, oss), -EFAULT, "oss {oss:#x}");
            assert_eq!(g.query(), [0x30_0000, 0, SIZE]);
            g.put_ss(BASE, 0, SIZE);
            assert_eq!(g.call(SS, 0), 0);
            g.put_ss(0x30_0000, 0, SIZE);
        }
        // the old stack comes back through oss when ss and oss are the same memory
        assert_eq!(g.set(0x30_0000, 0, SIZE), 0);
        g.put_ss(BASE, 0, SIZE);
        assert_eq!(g.call(SS, SS), 0);
        assert_eq!(
            [
                g.mem.read_u64(SS).unwrap(),
                g.mem.read_u64(SS + 8).unwrap(),
                g.mem.read_u64(SS + 16).unwrap()
            ],
            [0x30_0000, 0, SIZE]
        );
    }

    fn deliver(g: &mut Guest, cpu: &mut Cpu, handler_flags: u64) -> u64 {
        let mut entry = [0u8; 32];
        entry[0..8].copy_from_slice(&0x40_8000u64.to_le_bytes());
        entry[8..16].copy_from_slice(&handler_flags.to_le_bytes());
        g.proc.sigactions[11] = entry;
        let r = g
            .proc
            .deliver_classified_fault(11, 1, 0xdead_beef, 0x40_2000, None, cpu, &mut g.mem);
        assert!(matches!(r, SyncFault::Delivered));
        cpu.regs.sp
    }

    const SA_SIGINFO_ONSTACK: u64 = 4 | 0x0800_0000;

    #[test]
    fn frame_uc_stack_holds_the_stored_flags_not_onstack() {
        // M3: a signal taken while already on the alternate stack saves the stored flags (0), not SS_ONSTACK
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        let mut cpu = Cpu::new();
        cpu.regs.sp = BASE + SIZE - 0x100;
        let frame = deliver(&mut g, &mut cpu, SA_SIGINFO_ONSTACK);
        assert!(
            frame < BASE + SIZE - 0x100,
            "delivered below sp on the alt stack, not at its top"
        );
        assert_eq!(g.mem.read_u64(frame + 128 + 16).unwrap(), BASE);
        assert_eq!(g.mem.read_u64(frame + 128 + 24).unwrap(), 0);
        assert_eq!(g.mem.read_u64(frame + 128 + 32).unwrap(), SIZE);
        // SS_ONSTACK given at sigaltstack time is stored as given
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, ONSTACK, SIZE), 0);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x20_0000;
        g.mem.map_range(0x1f_0000, 0x10000, Permission::READ_WRITE);
        let frame = deliver(&mut g, &mut cpu, SA_SIGINFO_ONSTACK);
        assert!((BASE..BASE + SIZE).contains(&frame), "switched to the alt stack");
        assert_eq!(g.mem.read_u64(frame + 128 + 24).unwrap(), ONSTACK as u64);
    }

    #[test]
    fn autodisarm_disarms_on_delivery_and_sigreturn_restores_it() {
        let mut g = Guest::new();
        g.mem.map_range(0x1f_0000, 0x10000, Permission::READ_WRITE);
        assert_eq!(g.set(BASE, AUTODISARM, SIZE), 0);
        let mut cpu = Cpu::new();
        cpu.regs.sp = 0x20_0000;
        let frame = deliver(&mut g, &mut cpu, SA_SIGINFO_ONSTACK);
        assert!(
            (BASE..BASE + SIZE).contains(&frame),
            "the handler runs on the alt stack"
        );
        // the frame keeps the armed stack; the handler sees it disabled
        assert_eq!(g.mem.read_u64(frame + 128 + 16).unwrap(), BASE);
        assert_eq!(g.mem.read_u64(frame + 128 + 24).unwrap(), AUTODISARM as u64);
        assert_eq!(g.mem.read_u64(frame + 128 + 32).unwrap(), SIZE);
        g.proc.cur_sp = frame;
        assert_eq!(g.query(), [0, DISABLE as u64, 0]);
        // the handler may set another stack; sigreturn puts the saved one back
        assert_eq!(g.set(0x30_0000, 0, SIZE), 0);
        g.proc.signal_return(&mut cpu, &g.mem).unwrap();
        g.proc.cur_sp = cpu.regs.sp;
        assert_eq!(g.query(), [BASE, AUTODISARM as u64, SIZE]);
    }

    #[test]
    fn sigreturn_keeps_a_plain_stack_and_ignores_eperm() {
        let mut g = Guest::new();
        assert_eq!(g.set(BASE, 0, SIZE), 0);
        let mut cpu = Cpu::new();
        cpu.regs.sp = BASE + SIZE - 0x100; // interrupted code on the alt stack: restoring would be EPERM
        deliver(&mut g, &mut cpu, SA_SIGINFO_ONSTACK);
        g.proc.signal_return(&mut cpu, &g.mem).unwrap();
        assert_eq!(cpu.regs.sp, BASE + SIZE - 0x100);
        assert_eq!(g.proc.alt_stack, [BASE, 0, SIZE]);
    }
}

/// Guest memory for the `timerfd` tests, with the virtual clock of `--deterministic` (1 tick = 1 ms, advanced by
/// `nanosleep`, `clock_gettime` and a blocking `read`), so no test waits for real time.
fn timerfd_guest() -> (super::syscalls::Process, crate::mmu::Memory) {
    let mut mem = crate::mmu::Memory::new();
    mem.map_range(0x1000, 0x10000, crate::mmu::Permission::READ_WRITE);
    (super::syscalls::Process::new_deterministic(0x10_0000), mem)
}

/// Writes an `itimerspec`: interval seconds and nanoseconds, then value seconds and nanoseconds.
fn put_its(mem: &mut crate::mmu::Memory, addr: u64, v: [i64; 4]) {
    for (i, x) in v.into_iter().enumerate() {
        mem.write_u64(addr + i as u64 * 8, x as u64).unwrap();
    }
}

fn get_its(mem: &crate::mmu::Memory, addr: u64) -> [i64; 4] {
    std::array::from_fn(|i| mem.read_u64(addr + i as u64 * 8).unwrap() as i64)
}

/// `timerfd_create`; every result was recorded on Linux AArch64 (arm64 Docker on an Apple M3, see
/// `skeptic/2026-12-09/timerfd/chip_output.txt` in ounce-artifacts).
#[test]
fn timerfd_create_validates_clock_and_flags_like_linux() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    // CLOCK_REALTIME, MONOTONIC and BOOTTIME only; the alarm clocks need CAP_WAKE_ALARM (EPERM); the clock id is an `int`
    for (clk, want) in [
        (-1, -22),
        (0, 3),
        (1, 3),
        (2, -22),
        (3, -22),
        (4, -22),
        (5, -22),
        (6, -22),
        (7, 3),
        (8, -1),
        (9, -1),
        (10, -22),
        (11, -22),
        (12, -22),
        (99, -22),
        (0x1_0000_0001, 3),
    ] {
        let r = sys!(85, clk, 0);
        assert_eq!(r, want, "clockid {clk:#x}");
        if r >= 0 {
            assert_eq!(sys!(57, r), 0);
        }
    }
    for (flags, want) in [
        (0x1000, -22),
        (1, -22),
        (2, -22),
        (0x80_0000, -22),
        (0x800 | 0x1000, -22),
        (0x800 | 0x80000, 3),
        (0x80000, 3),
        (0x800, 3),
        (0, 3),
    ] {
        let r = sys!(85, 1, flags);
        assert_eq!(r, want, "flags {flags:#x}");
        if r >= 0 {
            assert_eq!(sys!(57, r), 0);
        }
    }
    let (plain, both) = (sys!(85, 1, 0), sys!(85, 1, 0x800 | 0x80000));
    assert_eq!((plain, both), (3, 4));
    assert_eq!((sys!(25, plain, 1), sys!(25, both, 1)), (0, 1), "F_GETFD: FD_CLOEXEC");
    assert_eq!((sys!(25, plain, 3), sys!(25, both, 3)), (0o2, 0o4002), "F_GETFL");
    // descriptors are the lowest free number, and run out like any other (1024 open descriptors)
    let mut last = 0;
    for _ in 0..1100 {
        last = sys!(85, 1, 0);
        if last < 0 {
            break;
        }
    }
    assert_eq!(last, -24, "EMFILE once the descriptor table is full");
    // a closed timerfd gives its slot and its state back: create and close never runs out
    for fd in 5..1024 {
        assert_eq!(sys!(57, fd), 0);
    }
    for _ in 0..500 {
        let fd = sys!(85, 1, 0);
        assert!(fd >= 0, "{fd}");
        assert_eq!(sys!(57, fd), 0);
    }
}

/// Everything about a timerfd that does not depend on the clock; recorded on Linux AArch64 (Apple M3).
#[test]
fn timerfd_read_write_stat_and_argument_errors_like_linux() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let (plain, b) = (sys!(85, 1, 0), sys!(85, 1, 0x800 | 0x80000));
    assert_eq!((plain, b), (3, 4));
    // read: the size is checked before anything else, an unarmed timer is EAGAIN, and a bad buffer is only seen at a read
    assert_eq!(sys!(63, b, 0x3000, 0), -22);
    assert_eq!(sys!(63, b, 0x3000, 7), -22);
    assert_eq!(sys!(63, b, 0x3000, 9), -11);
    assert_eq!(sys!(63, plain, 0x3000, 7), -22, "even where a read would block");
    assert_eq!(sys!(63, b, 1, 8), -11, "nothing to read: no buffer access");
    assert_eq!(sys!(63, b, 1, 7), -22);
    assert_eq!(sys!(64, b, 0x3000, 8), -22, "write");
    assert_eq!(sys!(62, b, 0, 0), 0, "lseek");
    assert_eq!(sys!(67, b, 0x3000, 8, 0), -29, "pread");
    assert_eq!(sys!(68, b, 0x3000, 8, 0), -29, "pwrite");
    assert_eq!(sys!(80, b, 0x4000), 0);
    assert_eq!(mem.read_u32(0x4010).unwrap(), 0o600, "st_mode");
    // gettime of a timer that was never armed is all zero
    put_its(&mut mem, 0x2100, [7, 7, 7, 7]);
    assert_eq!(sys!(87, b, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0; 4]);

    // settime checks, in Linux's order: the new value is read (EFAULT), then flags and values (EINVAL), then the fd
    let ok = [0, 0, 10, 0];
    put_its(&mut mem, 0x2000, ok);
    for flags in [0x100, 4, 8] {
        assert_eq!(sys!(86, b, flags, 0x2000, 0), -22, "flags {flags:#x}");
    }
    let rt = sys!(85, 0, 0);
    for fd in [b, rt] {
        // TFD_TIMER_CANCEL_ON_SET alone or with ABSTIME is accepted on every clock
        assert_eq!((sys!(86, fd, 2, 0x2000, 0), sys!(86, fd, 3, 0x2000, 0)), (0, 0));
    }
    for (i, bad) in [
        [0, 0, 1, 1_000_000_000],
        [0, 0, -1, 0],
        [0, -1, 1, 0],
        [-1, 0, 1, 0],
        [0, 1_000_000_000, 1, 0],
    ]
    .into_iter()
    .enumerate()
    {
        put_its(&mut mem, 0x2200, bad);
        assert_eq!(sys!(86, b, 0, 0x2200, 0), -22, "bad itimerspec {i}");
        assert_eq!(sys!(86, 999, 0, 0x2200, 0), -22, "values are checked before the fd");
        assert_eq!(sys!(86, 999, 0x100, 0x2000, 0), -22, "flags are checked before the fd");
    }
    assert_eq!(sys!(86, b, 0, 0, 0), -14);
    assert_eq!(sys!(86, b, 0, 1, 0), -14);
    assert_eq!(
        sys!(86, 999, 0, 0, 0),
        -14,
        "the new value is read before the fd is looked up"
    );
    assert_eq!(sys!(86, 999, 0, 0x2000, 0), -9);
    assert_eq!(sys!(86, -1, 0, 0x2000, 0), -9);
    assert_eq!(
        sys!(86, 0x1_0000_0000 + b, 0, 0x2000, 0),
        0,
        "the descriptor is an `int`"
    );
    // descriptors that are not a timerfd
    let efd = sys!(19, 0, 0);
    for fd in [efd, 1] {
        assert_eq!(sys!(86, fd, 0, 0x2000, 0), -22);
        assert_eq!(sys!(87, fd, 0x2100), -22);
        assert_eq!(sys!(87, fd, 0), -22, "the descriptor is checked before the pointer");
    }
    assert_eq!(sys!(86, efd, 0x100, 0x2000, 0), -22);
    assert_eq!(sys!(86, efd, 0, 0, 0), -14);
    assert_eq!(
        (sys!(87, 999, 0x2100), sys!(87, -1, 0x2100), sys!(87, 999, 0)),
        (-9, -9, -9)
    );
    assert_eq!(sys!(63, efd, 0x3000, 4), -22);
    // gettime pointers
    assert_eq!((sys!(87, b, 0), sys!(87, b, 1)), (-14, -14));
    // an unwritable `old_value` is EFAULT, but the new value was already applied, as on Linux
    assert_eq!(sys!(86, b, 0, 0x2000, 1), -14);
    assert_eq!(sys!(87, b, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0, 0, 10, 0]);
}

/// Advances the virtual clock by `ms` through `nanosleep`.
fn timerfd_sleep(proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, ms: u64) {
    mem.write_u64(0x1300, ms / 1000).unwrap();
    mem.write_u64(0x1308, ms % 1000 * 1_000_000).unwrap();
    assert_eq!(parity_call(proc, mem, 101, &[0x1300, 0]), 0);
}

/// Arming, `old_value`, disarming and `timerfd_gettime` on the virtual clock; the Linux answers are from Apple M3.
#[test]
fn timerfd_settime_and_gettime_track_the_deterministic_clock() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let t = sys!(85, 1, 0x800);
    assert_eq!(t, 3);
    // a relative timer counts down with the clock; the interval is reported as given
    put_its(&mut mem, 0x2000, [3, 500, 10, 0]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 4);
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [3, 500, 9, 996_000_000]);
    // `old_value` is what gettime would have said, and the new timer replaces the old one
    put_its(&mut mem, 0x2000, [0, 0, 20, 0]);
    put_its(&mut mem, 0x2100, [7, 7, 7, 7]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [3, 500, 9, 996_000_000]);
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0, 0, 20, 0]);
    // an unexpired timer is not readable, and a read of it is EAGAIN
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    // disarming (a zero value) reports the old timer and leaves nothing armed
    put_its(&mut mem, 0x2000, [0; 4]);
    put_its(&mut mem, 0x2100, [7, 7, 7, 7]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0, 0, 20, 0]);
    put_its(&mut mem, 0x2100, [7, 7, 7, 7]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0; 4], "disarming twice");
    // a disarmed timer keeps the interval it was given
    put_its(&mut mem, 0x2000, [5, 0, 0, 0]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [5, 0, 0, 0]);
    assert_eq!(sys!(63, t, 0x3000, 8), -11);

    // TFD_TIMER_ABSTIME: a time in the future counts down, one in the past is expired at once, zero disarms
    // (the monotonic clock starts at 0, and a negative time is EINVAL, so let a few seconds pass first)
    timerfd_sleep(&mut proc, &mut mem, 5000);
    assert_eq!(sys!(113, 1, 0x2300), 0);
    let (now_s, now_ns) = (
        mem.read_u64(0x2300).unwrap() as i64,
        mem.read_u64(0x2308).unwrap() as i64,
    );
    put_its(&mut mem, 0x2000, [0, 0, now_s + 100, now_ns]);
    assert_eq!(sys!(86, t, 1, 0x2000, 0), 0);
    assert_eq!(sys!(87, t, 0x2100), 0);
    let left = get_its(&mem, 0x2100);
    assert!(left[2] == 99 && left[3] > 900_000_000, "{left:?}");
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    put_its(&mut mem, 0x2000, [0, 0, now_s - 1, 0]);
    assert_eq!(sys!(86, t, 1, 0x2000, 0), 0);
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0; 4], "expired one-shot");
    assert_eq!(sys!(63, t, 0x3000, 8), 8);
    assert_eq!(mem.read_u64(0x3000).unwrap(), 1);
    put_its(&mut mem, 0x2000, [0; 4]);
    assert_eq!(sys!(86, t, 1, 0x2000, 0), 0);
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    // CLOCK_REALTIME takes absolute times on its own epoch; CLOCK_BOOTTIME shares the monotonic one
    let r = sys!(85, 0, 0x800);
    assert_eq!(sys!(113, 0, 0x2300), 0);
    let rs = mem.read_u64(0x2300).unwrap() as i64;
    assert!(rs >= 1_700_000_000, "{rs}");
    put_its(&mut mem, 0x2000, [0, 0, rs + 100, 0]);
    assert_eq!(sys!(86, r, 1, 0x2000, 0), 0);
    assert_eq!(sys!(87, r, 0x2100), 0);
    assert!(get_its(&mem, 0x2100)[2] >= 99);
    put_its(&mut mem, 0x2000, [0, 0, rs - 5, 0]);
    assert_eq!(sys!(86, r, 1, 0x2000, 0), 0);
    assert_eq!(sys!(63, r, 0x3000, 8), 8);
    let bt = sys!(85, 7, 0x800);
    put_its(&mut mem, 0x2000, [0, 0, 0, 10_000_000]);
    assert_eq!(sys!(86, bt, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 60);
    assert_eq!(sys!(63, bt, 0x3000, 8), 8);
}

/// `read`, `ppoll` and `readv` of an expiring timerfd on the virtual clock; the Linux answers are from Apple M3.
#[test]
fn timerfd_read_and_ppoll_follow_expirations_like_linux() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let t = sys!(85, 1, 0x800);
    let revents = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory, fd: i64, events: i64| {
        mem.write_u64(0x1100, (events as u64) << 32 | fd as u64).unwrap();
        mem.write_u64(0x1110, 0).unwrap();
        mem.write_u64(0x1118, 0).unwrap();
        let n = parity_call(proc, mem, 73, &[0x1100, 1, 0x1110, 0, 8]);
        (n, mem.read_u16(0x1106).unwrap())
    };
    // one-shot: not readable before it expires, readable after, and a read takes the count and resets it
    put_its(&mut mem, 0x2000, [0, 0, 0, 20_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (0, 0));
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    timerfd_sleep(&mut proc, &mut mem, 80);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (1, 1));
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0; 4]);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (1, 1), "gettime does not consume");
    assert_eq!(sys!(63, t, 0x3000, 8), 8);
    assert_eq!(mem.read_u64(0x3000).unwrap(), 1);
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (0, 0));
    // the events mask: only POLLIN is ever reported, and only when asked for
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    for (events, want) in [
        (4, (0, 0)),
        (0x41, (1, 1)),
        (0, (0, 0)),
        (0x40, (0, 0)),
        (5, (1, 1)),
        (2, (0, 0)),
    ] {
        assert_eq!(revents(&mut proc, &mut mem, t, events), want, "events {events:#x}");
    }
    // readv: the 8 bytes are scattered over the buffers, a total under 8 is EINVAL and takes nothing
    for (i, v) in [0x3000u64, 4, 0x3100, 4, 0x3200, 4].into_iter().enumerate() {
        mem.write_u64(0x1200 + i as u64 * 8, v).unwrap();
    }
    mem.write_u64(0x3000, 0x5555_5555_5555_5555).unwrap();
    mem.write_u64(0x3100, 0x5555_5555_5555_5555).unwrap();
    assert_eq!(sys!(65, t, 0x1220, 1), -22);
    assert_eq!(sys!(65, t, 0x1200, 2), 8);
    assert_eq!((mem.read_u32(0x3000).unwrap(), mem.read_u32(0x3100).unwrap()), (1, 0));
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    assert_eq!(sys!(65, t, 0x1220, 1), -22, "4 bytes");
    assert_eq!(sys!(63, t, 0x3000, 8), 8, "the failed readv took nothing");
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    mem.write_u64(0x1200, 0x3000).unwrap();
    mem.write_u64(0x1208, 16).unwrap();
    assert_eq!(sys!(65, t, 0x1200, 1), 8, "a buffer larger than 8 gets 8");

    // a periodic timer counts the intervals that went by: 10, 20 .. 70 ms of 75 ms is 7, and the next is in 5 ms
    put_its(&mut mem, 0x2000, [0, 10_000_000, 0, 10_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 75);
    assert_eq!(sys!(87, t, 0x2100), 0);
    assert_eq!(get_its(&mem, 0x2100), [0, 10_000_000, 0, 5_000_000]);
    assert_eq!(sys!(63, t, 0x3000, 8), 8);
    assert_eq!(mem.read_u64(0x3000).unwrap(), 7);
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    timerfd_sleep(&mut proc, &mut mem, 35);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (1, 1));
    // disarming throws unread expirations away, and so does re-arming
    put_its(&mut mem, 0x2200, [0; 4]);
    assert_eq!(sys!(86, t, 0, 0x2200, 0), 0);
    assert_eq!(revents(&mut proc, &mut mem, t, 1), (0, 0));
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    put_its(&mut mem, 0x2000, [0, 0, 0, 20_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    put_its(&mut mem, 0x2200, [0, 0, 100, 0]);
    assert_eq!(sys!(86, t, 0, 0x2200, 0), 0);
    assert_eq!(
        revents(&mut proc, &mut mem, t, 1),
        (0, 0),
        "re-armed: the old expiration is gone"
    );
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
}

/// A blocking read waits for the timer: on the virtual clock it moves the clock to the expiry instead of waiting.
#[test]
fn timerfd_blocking_read_advances_the_virtual_clock() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let mono = |proc: &mut super::syscalls::Process, mem: &mut crate::mmu::Memory| {
        assert_eq!(parity_call(proc, mem, 113, &[1, 0x2300]), 0);
        mem.read_u64(0x2300).unwrap() * 1000 + mem.read_u64(0x2308).unwrap() / 1_000_000
    };
    let t = sys!(85, 1, 0);
    put_its(&mut mem, 0x2000, [0, 0, 0, 30_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    let t0 = mono(&mut proc, &mut mem);
    mem.write_bytes(0x3000, &[0x55; 16]).unwrap();
    assert_eq!(sys!(63, t, 0x3000, 16), 8, "a read of 16 bytes still returns 8");
    assert_eq!(mem.read_u64(0x3000).unwrap(), 1);
    assert_eq!(mem.read_u8(0x3008).unwrap(), 0x55);
    let t1 = mono(&mut proc, &mut mem);
    assert!(
        (30..=33).contains(&(t1 - t0)),
        "the clock moved to the expiry: {t0} -> {t1}"
    );
    // a periodic timer: each blocking read waits for the next interval
    put_its(&mut mem, 0x2000, [0, 20_000_000, 0, 20_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    let t2 = mono(&mut proc, &mut mem);
    for _ in 0..2 {
        assert_eq!(sys!(63, t, 0x3000, 8), 8);
        assert_eq!(mem.read_u64(0x3000).unwrap(), 1);
    }
    let t3 = mono(&mut proc, &mut mem);
    assert!((40..=43).contains(&(t3 - t2)), "{t2} -> {t3}");
    // O_NONBLOCK set later turns the wait into EAGAIN
    put_its(&mut mem, 0x2000, [0, 0, 100, 0]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    assert_eq!(sys!(25, t, 4, 0o4000), 0);
    assert_eq!(sys!(63, t, 0x3000, 8), -11);
    // a bad buffer is EFAULT, and Linux has already taken the expirations
    let u = sys!(85, 1, 0x800);
    put_its(&mut mem, 0x2000, [0, 0, 0, 20_000_000]);
    assert_eq!(sys!(86, u, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    assert_eq!(sys!(63, u, 1, 8), -14);
    assert_eq!(sys!(63, u, 0x3000, 8), -11, "the failed read consumed the expiration");
}

/// A timerfd blocking forever (never armed, or disarmed) is a deadlock that the runner reports, not a hang.
#[test]
fn timerfd_blocking_read_of_a_disarmed_timer_blocks_the_thread() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let (blocking, nonblocking) = (sys!(85, 1, 0), sys!(85, 1, 0x800));
    assert_eq!(sys!(63, blocking, 0x3000, 8), -11);
    assert!(
        proc.is_blocking_stream(blocking as u64),
        "the runner parks the thread on this read"
    );
    assert!(!proc.is_blocking_stream(nonblocking as u64));
}

/// `dup` shares the timer; closing the last descriptor frees it.
#[test]
fn timerfd_dup_shares_the_timer_and_close_ends_it() {
    let (mut proc, mut mem) = timerfd_guest();
    macro_rules! sys {
        ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
    }
    let t = sys!(85, 1, 0x800);
    let d = sys!(23, t);
    assert_eq!(d, 4);
    put_its(&mut mem, 0x2000, [0, 0, 0, 20_000_000]);
    assert_eq!(sys!(86, t, 0, 0x2000, 0), 0);
    timerfd_sleep(&mut proc, &mut mem, 80);
    assert_eq!(sys!(63, d, 0x3000, 8), 8);
    assert_eq!(sys!(63, t, 0x3000, 8), -11, "the duplicate took the expiration");
    assert_eq!(sys!(57, t), 0);
    assert_eq!(sys!(87, d, 0x2100), 0, "the duplicate keeps the timer");
    assert_eq!(sys!(57, d), 0);
    assert_eq!(
        (sys!(87, d, 0x2100), sys!(86, d, 0, 0x2000, 0), sys!(63, d, 0x3000, 8)),
        (-9, -9, -9)
    );
}

/// `tkill` fills the thread's queue and `kill` and `rt_sigqueueinfo` the process's; the thread's is emptied first.
/// Every expected list was printed by one C program (musl, static) under Linux on an Apple M3.
#[test]
fn kill_and_tkill_keep_separate_pending_queues() {
    const KILL: u64 = 129;
    const TKILL: u64 = 130;
    const SIGQUEUE: u64 = 138;
    // (name, sends as (call, signal, sigqueue value), deliveries as (signal, si_code, sigqueue value))
    type Send = (u64, i64, u64);
    type Got = (u32, i32, u64);
    let cases: &[(&str, &[Send], &[Got])] = &[
        (
            "kill+tkill",
            &[(KILL, 10, 0), (TKILL, 10, 0)],
            &[(10, -6, 0), (10, 0, 0)],
        ),
        (
            "tkill,kill,kill,tkill",
            &[(TKILL, 10, 0), (KILL, 10, 0), (KILL, 10, 0), (TKILL, 10, 0)],
            &[(10, -6, 0), (10, 0, 0)],
        ),
        (
            "sigqueue+tkill",
            &[(SIGQUEUE, 10, 7), (TKILL, 10, 0)],
            &[(10, -6, 0), (10, -1, 0)],
        ),
        (
            "kill1+tkill2",
            &[(KILL, 10, 0), (TKILL, 12, 0)],
            &[(12, -6, 0), (10, 0, 0)],
        ),
        (
            "rt-kill-twice",
            &[(KILL, 40, 0), (KILL, 40, 0)],
            &[(40, 0, 0), (40, 0, 0)],
        ),
        (
            "rt-tkill-thrice",
            &[(TKILL, 40, 0), (TKILL, 40, 0), (TKILL, 40, 0)],
            &[(40, -6, 0); 3],
        ),
        (
            "rt-mixed",
            &[(SIGQUEUE, 40, 1), (KILL, 40, 0), (TKILL, 40, 0), (SIGQUEUE, 40, 2)],
            &[(40, -6, 0), (40, -1, 1), (40, 0, 0), (40, -1, 2)],
        ),
        (
            "two-queues-order",
            &[(SIGQUEUE, 41, 5), (TKILL, 40, 0), (KILL, 12, 0), (TKILL, 41, 0)],
            &[(40, -6, 0), (41, -6, 0), (12, 0, 0), (41, -1, 5)],
        ),
    ];
    for &(name, sends, expected) in cases {
        let (mut proc, mut mem) = parity_guest();
        macro_rules! sys {
            ($nr:expr, $($a:expr),*) => { parity_call(&mut proc, &mut mem, $nr, &[$($a),*]) };
        }
        mem.write_u64(0x2000, 0x5000).unwrap(); // sa_handler
        mem.write_u64(0x2008, 4).unwrap(); // SA_SIGINFO
        mem.write_u64(0x2018, u64::MAX).unwrap(); // sa_mask: everything, so handlers do not nest
        for sig in [10, 12, 40, 41] {
            assert_eq!(sys!(134, sig, 0x2000, 0, 8), 0);
        }
        mem.write_u64(0x2100, u64::MAX).unwrap();
        assert_eq!(sys!(135, 0, 0x2100, 0, 8), 0);
        for &(call, sig, value) in sends {
            if call == SIGQUEUE {
                write_siginfo(&mut mem, 0x3000, -1, value);
                assert_eq!(sys!(SIGQUEUE, 1, sig, 0x3000), 0, "{name}");
            } else {
                assert_eq!(sys!(call, 1, sig), 0, "{name}");
            }
        }
        let mut got = Vec::new();
        for _ in 0..8 {
            proc.signal_mask = 0;
            match take_queued(&mut proc, &mut mem) {
                // the C program printed si_value for real-time `sigqueue` signals only
                Some((sig, code, _, _, value)) => {
                    got.push((sig, code, if sig >= 32 && code == -1 { value } else { 0 }))
                }
                None => break,
            }
        }
        assert_eq!(got, expected, "{name}");
        assert_eq!(proc.pending_set(), 0, "{name}");
    }
}

/// `alarm`, `setitimer` and `getitimer` print what the same program printed on real arm64 Linux, including `EINTR`
/// from `nanosleep` and `pause`, and a busy loop with no system call still gets its signal.
#[test]
fn interval_timer_answers_like_linux() {
    let elf = include_bytes!("../../tests/linux-elf/bin/itimer.elf");
    let expected = include_str!("../../tests/linux-elf/itimer.expected");
    for tier in TIERS {
        for deterministic in [false, true] {
            let opts = Options {
                tier,
                deterministic,
                strict_syscalls: true,
                ..Options::default()
            };
            let mut cap = Capture::default();
            let r = run(elf, &["itimer".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(0), "{tier:?} {deterministic}: {r:?}");
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                normalize_newlines(expected),
                "{tier:?} deterministic={deterministic}"
            );
            // with no handler, SIGALRM ends the process
            let mut cap = Capture::default();
            let r = run(elf, &["itimer".into(), "die".into()], &opts, &mut cap, &mut |_| {});
            assert_eq!(r.stop, Stop::Exited(142), "{tier:?} {deterministic}: {r:?}");
            assert_eq!(
                normalize_newlines(&String::from_utf8_lossy(&cap.out)),
                "waiting to die\n"
            );
        }
    }
}

/// `select_kat.expected` is what this same ELF printed on real Linux 7.0 on arm64: `pselect6` readiness of pipes,
/// files, sockets, eventfd and timerfd, timeouts, bad arguments, and a second thread that wakes the waiter.
#[test]
fn pselect6_matches_linux_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/select_kat.elf");
    let expected = include_str!("../../tests/linux-elf/select_kat.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["select_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from real Linux"
        );
    }
}

/// `chown.expected` is what this same ELF printed on real arm64 Linux as uid and gid 1000.
#[test]
fn chown_matches_linux_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/chown.elf");
    let expected = include_str!("../../tests/linux-elf/chown.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["chown"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from real Linux"
        );
    }
}

/// `procinfo_kat.expected` is what this same ELF printed on real Linux 7.0 on arm64 as uid 1000: `times`, nice
/// values, the scheduler policy and priority ranges, `getsid` and `getresuid`/`getresgid`, with bad arguments.
#[test]
fn process_and_scheduler_queries_match_linux_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/procinfo_kat.elf");
    let expected = include_str!("../../tests/linux-elf/procinfo_kat.expected");
    for tier in TIERS {
        let (r, out) = go(elf, &["procinfo_kat"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
        assert_eq!(
            normalize_newlines(&out),
            normalize_newlines(expected),
            "{tier:?} results differ from real Linux"
        );
    }
}

/// `procsched.c`: `sched_setscheduler`, `sched_setparam`, `setreuid`, `setregid`, `setfsuid` and `setfsgid` for an
/// unprivileged process,
/// and queries naming the caller by its own pid, thread id or process group, also in a forked child.
/// `procsched.expected` is what this same ELF prints under `qemu-aarch64` 8.2.2 as uid and gid 1000.
#[test]
fn scheduler_and_identity_calls_answer_as_on_linux_on_every_tier() {
    let elf = include_bytes!("../../tests/linux-elf/bin/procsched.elf");
    let want = normalize_newlines(include_str!("../../tests/linux-elf/procsched.expected"));
    for tier in TIERS {
        let (r, out) = go(elf, &["procsched"], tier);
        assert_eq!(out, want, "{tier:?}: {r:?}");
        assert_eq!(r.stop, Stop::Exited(0), "{tier:?}: {r:?}");
    }
}

/// Creates a file in /dev/shm, writes data to it, and reads it back.
/// Verifies that /dev/shm is a writable scratch area (like /tmp).
#[test]
fn dev_shm_read_write_test() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_LSEEK, SYS_OPENAT, SYS_READ, SYS_WRITE};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;

    fn call(proc: &mut Process, mem: &mut Memory, out: &mut Capture, nr: u64, a: [u64; 6]) -> i64 {
        match proc.dispatch(nr, a, mem, out) {
            Outcome::Return(v) => v,
            other => panic!("syscall {nr}: {other:?}"),
        }
    }

    let mut proc = Process::new(0x10000);
    let mut mem = Memory::new();
    mem.map_range(0x1000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();

    // Create /dev/shm/testfile
    mem.write_bytes(0x1000, b"/dev/shm/testfile\0").unwrap();
    let fd = call(
        &mut proc,
        &mut mem,
        &mut out,
        SYS_OPENAT,
        [AT_FDCWD, 0x1000, 2 | 0o100, 0o644, 0, 0],
    );
    assert!(fd >= 3, "open /dev/shm/testfile");

    // Write data from a mapped guest buffer.
    let data = b"hello from /dev/shm";
    mem.write_bytes(0x2000, data).unwrap();
    let write_result = call(
        &mut proc,
        &mut mem,
        &mut out,
        SYS_WRITE,
        [fd as u64, 0x2000, data.len() as u64, 0, 0, 0],
    );
    assert_eq!(write_result, data.len() as i64, "write to /dev/shm/testfile");

    // Rewind, then read it back into another mapped buffer.
    let seek_result = call(&mut proc, &mut mem, &mut out, SYS_LSEEK, [fd as u64, 0, 0, 0, 0, 0]);
    assert_eq!(seek_result, 0, "lseek /dev/shm/testfile");
    let read_result = call(
        &mut proc,
        &mut mem,
        &mut out,
        SYS_READ,
        [fd as u64, 0x1000, 32, 0, 0, 0],
    );
    assert_eq!(read_result, data.len() as i64, "read from /dev/shm/testfile");
    let mut got = [0u8; 32];
    mem.read_bytes(0x1000, &mut got[..data.len()]).unwrap();
    assert_eq!(&got[..data.len()], data);

    // Close the file
    call(&mut proc, &mut mem, &mut out, SYS_CLOSE, [fd as u64, 0, 0, 0, 0, 0]);
}
/// `AT_RANDOM` is fixed only under `--deterministic` (runs replay); otherwise it varies per run.
#[test]
fn at_random_is_fixed_only_under_deterministic() {
    assert_eq!(super::elf::at_random_bytes(true), [0x5a; 16]);
    assert_ne!(super::elf::at_random_bytes(false), super::elf::at_random_bytes(false));
}

/// Process groups and sessions as data (#1092): the first process leads its own session and group; a forked
/// child joins its parent's, so `setsid` and `setpgid(0, 0)` work in it (what `subprocess` with
/// `start_new_session` or `process_group=0` calls) and a program that already leads a group is refused.
#[test]
fn setsid_and_setpgid_move_the_caller_between_sessions_and_groups() {
    use super::syscalls::{EINVAL, EPERM, ESRCH, Outcome, Process, SYS_GETPGID, SYS_SETPGID, SYS_SETSID};
    use crate::mmu::Memory;

    const SYS_GETSID: u64 = 156;
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut call = |p: &mut Process, nr: u64, a: [u64; 6]| match p.dispatch(nr, a, &mut mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("syscall {nr}: {other:?}"),
    };

    // the first process (pid 1) leads its own group and session, so it may not start another
    let mut parent = Process::new(0x10000);
    assert_eq!(call(&mut parent, SYS_GETPGID, [0; 6]), 1);
    assert_eq!(call(&mut parent, SYS_GETSID, [0; 6]), 1);
    assert_eq!(
        call(&mut parent, SYS_SETSID, [0; 6]),
        -EPERM,
        "a group leader cannot setsid"
    );
    assert_eq!(
        call(&mut parent, SYS_SETPGID, [0, 0, 0, 0, 0, 0]),
        -EPERM,
        "a session leader cannot setpgid"
    );

    // a forked child starts in its parent's group and session
    let mut child = parent.forked(2);
    assert_eq!(
        call(&mut child, SYS_GETPGID, [0; 6]),
        1,
        "the child is in the parent's group"
    );
    assert_eq!(
        call(&mut child, SYS_GETSID, [0; 6]),
        1,
        "the child is in the parent's session"
    );
    assert_eq!(
        call(&mut child, SYS_GETPGID, [2, 0, 0, 0, 0, 0]),
        1,
        "by its own pid too"
    );
    assert_eq!(call(&mut child, SYS_GETPGID, [7, 0, 0, 0, 0, 0]), -ESRCH);

    // setpgid(0, 0) in the child: a group of its own, same session; argument errors first
    let mut group = parent.forked(3);
    assert_eq!(
        call(&mut group, SYS_SETPGID, [0, u64::MAX, 0, 0, 0, 0]),
        -EINVAL,
        "negative pgid"
    );
    assert_eq!(
        call(&mut group, SYS_SETPGID, [9, 0, 0, 0, 0, 0]),
        -ESRCH,
        "not itself nor a child"
    );
    assert_eq!(call(&mut group, SYS_SETPGID, [0, 0, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut group, SYS_GETPGID, [0; 6]), 3);
    assert_eq!(call(&mut group, SYS_GETSID, [0; 6]), 1, "setpgid keeps the session");
    assert_eq!(call(&mut group, SYS_SETSID, [0; 6]), -EPERM, "it now leads a group");
    assert_eq!(
        call(&mut group, SYS_SETPGID, [3, 3, 0, 0, 0, 0]),
        0,
        "naming its own pid and group is fine"
    );
    assert_eq!(
        call(&mut parent, SYS_GETPGID, [0; 6]),
        1,
        "the parent's group did not move"
    );

    // setsid in a child that is not a group leader: new session and group, named by its pid
    let mut leader = parent.forked(4);
    assert_eq!(call(&mut leader, SYS_SETSID, [0; 6]), 4);
    assert_eq!(call(&mut leader, SYS_GETSID, [0; 6]), 4);
    assert_eq!(call(&mut leader, SYS_GETSID, [4, 0, 0, 0, 0, 0]), 4);
    assert_eq!(call(&mut leader, SYS_GETPGID, [0; 6]), 4);
    assert_eq!(
        call(&mut leader, SYS_SETSID, [0; 6]),
        -EPERM,
        "a second setsid is refused"
    );
    // and a child of the new session leader inherits both
    let mut grandchild = leader.forked(5);
    assert_eq!(call(&mut grandchild, SYS_GETSID, [0; 6]), 4);
    assert_eq!(call(&mut grandchild, SYS_GETPGID, [0; 6]), 4);
}

/// `setpgid` aimed at a child, or into another group, needs the task table: it stops the run as
/// unimplemented and says so, rather than answering success it did not do.
#[test]
fn setpgid_of_a_child_or_into_another_group_stops_unimplemented() {
    use super::syscalls::{Outcome, Process, SYS_SETPGID};
    use crate::mmu::Memory;

    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut parent = Process::new(0x10000);
    parent.add_child(2, 17);
    let mut child = parent.forked(2);
    let Outcome::Unimplemented(why) = parent.dispatch(SYS_SETPGID, [2, 2, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("setpgid of a child must stop unimplemented");
    };
    assert!(why.contains("child process (pid 2)"), "{why}");
    let Outcome::Unimplemented(why) = child.dispatch(SYS_SETPGID, [0, 77, 0, 0, 0, 0], &mut mem, &mut out) else {
        panic!("joining another group must stop unimplemented");
    };
    assert!(why.contains("process group 77"), "{why}");
}

#[test]
fn mlock_family_validates_flags_and_ranges() {
    use super::syscalls::{
        EINVAL, ENOMEM, Outcome, Process, SYS_MLOCK, SYS_MLOCK2, SYS_MLOCKALL, SYS_MUNLOCK, SYS_MUNLOCKALL,
    };
    use crate::mmu::{Memory, Permission};

    let mut proc = Process::new(0x10_0000);
    let mut mem = Memory::new();
    mem.map_range(0x1_0000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |proc: &mut Process, mem: &mut Memory, nr: u64, args: [u64; 6]| -> i64 {
        match proc.dispatch(nr, args, mem, &mut out) {
            Outcome::Return(v) => v,
            other => panic!("unexpected outcome for syscall {nr}: {other:?}"),
        }
    };

    // Mapped aligned and unaligned ranges succeed for mlock/munlock.
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK, [0x1_0000, 0x2000, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK, [0x1_0011, 0x10, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_MUNLOCK, [0x1_0011, 0x10, 0, 0, 0, 0]), 0);

    // Zero length succeeds even on an unmapped address when flags are valid.
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK, [0x1_0000, 0, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK, [0x9_0000, 0, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_MUNLOCK, [0x9_0000, 0, 0, 0, 0, 0]), 0);

    // Unmapped, partially mapped, and overflowing ranges.
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK, [0x9_0000, 0x1000, 0, 0, 0, 0]),
        -ENOMEM
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MUNLOCK, [0x9_0000, 0x1000, 0, 0, 0, 0]),
        -ENOMEM
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK, [0x1_1000, 0x2000, 0, 0, 0, 0]),
        -ENOMEM
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK, [u64::MAX - 0xfff, 0x2000, 0, 0, 0, 0]),
        -EINVAL
    );

    // mlock2 flags (0 and MLOCK_ONFAULT=1 valid; unknown flag rejected even for len == 0).
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK2, [0x1_0000, 0x1000, 0, 0, 0, 0]), 0);
    assert_eq!(call(&mut proc, &mut mem, SYS_MLOCK2, [0x1_0000, 0x1000, 1, 0, 0, 0]), 0);
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK2, [0x1_0000, 0x1000, 2, 0, 0, 0]),
        -EINVAL
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK2, [0x9_0000, 0, 2, 0, 0, 0]),
        -EINVAL
    );
    assert_eq!(
        call(&mut proc, &mut mem, SYS_MLOCK2, [0x9_0000, 0x1000, 1, 0, 0, 0]),
        -ENOMEM
    );

    // mlockall valid combinations (1,2,3,5,6,7) and rejected flags (0, 4 alone, 8).
    for ok_flags in [1u64, 2, 3, 5, 6, 7] {
        assert_eq!(
            call(&mut proc, &mut mem, SYS_MLOCKALL, [ok_flags, 0, 0, 0, 0, 0]),
            0,
            "mlockall({ok_flags})"
        );
    }
    for bad_flags in [0u64, 4, 8] {
        assert_eq!(
            call(&mut proc, &mut mem, SYS_MLOCKALL, [bad_flags, 0, 0, 0, 0, 0]),
            -EINVAL,
            "mlockall({bad_flags})"
        );
    }
    assert_eq!(call(&mut proc, &mut mem, SYS_MUNLOCKALL, [0; 6]), 0);
}

#[test]
fn mlock_family_runs_on_every_tier() {
    let code = [
        // mlock(0x400000, 0x1000) == 0
        0xD2A0_0800,
        0xD282_0001,
        0xD280_1C88,
        0xD400_0001,
        0xB500_0360,
        // mlock2(0x400000, 0x1000, MLOCK_ONFAULT=1) == 0
        0xD2A0_0800,
        0xD282_0001,
        0xD280_0022,
        0xD280_2388,
        0xD400_0001,
        0xB500_0300,
        // munlock(0x400000, 0x1000) == 0
        0xD2A0_0800,
        0xD282_0001,
        0xD280_1CA8,
        0xD400_0001,
        0xB500_02C0,
        // mlockall(MCL_CURRENT=1) == 0
        0xD280_0020,
        0xD280_1CC8,
        0xD400_0001,
        0xB500_02A0,
        // munlockall() == 0
        0xD280_1CE8,
        0xD400_0001,
        0xB500_02A0,
        // mlockall(0) == -EINVAL (-22)
        0xD280_0000,
        0xD280_1CC8,
        0xD400_0001,
        0xB100_581F,
        0x5400_0261,
        // exit(0)
        0xD280_0000,
        0xD280_0BA8,
        0xD400_0001,
        // fail1..fail6 -> exit(1..6)
        0xD280_0020,
        0xD280_0BA8,
        0xD400_0001,
        0xD280_0040,
        0xD280_0BA8,
        0xD400_0001,
        0xD280_0060,
        0xD280_0BA8,
        0xD400_0001,
        0xD280_0080,
        0xD280_0BA8,
        0xD400_0001,
        0xD280_00A0,
        0xD280_0BA8,
        0xD400_0001,
        0xD280_00C0,
        0xD280_0BA8,
        0xD400_0001,
    ];
    let elf = tiny_elf(&code);
    for tier in TIERS {
        let (r, _) = go(&elf, &["mlock"], tier);
        assert_eq!(r.stop, Stop::Exited(0), "mlock on {tier:?}: {r:?}");
    }
}

/// Freed addresses are used again: once nothing is left above the last mapping, `mmap` and a moving
/// `mremap` take a freed span lower in the window instead of failing.
#[test]
fn mmap_reuses_freed_addresses_once_the_window_is_used_up() {
    use super::layout::Layout;
    use super::syscalls::{Outcome, Process};
    use crate::mmu::Memory;
    const SYS_MUNMAP: u64 = 215;
    const SYS_MREMAP: u64 = 216;
    const SYS_MMAP: u64 = 222;
    const BIG: u64 = 1 << 45; // PROT_NONE reservations hold no memory
    const MAP: u64 = 0x22; // MAP_PRIVATE | MAP_ANONYMOUS
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    let mut out = Capture::default();
    let mut call = |nr: u64, args: [u64; 6]| match proc.dispatch(nr, args, &mut mem, &mut out) {
        Outcome::Return(v) => v,
        _ => panic!("syscall {nr} did not return"),
    };
    let limit = Layout::emulated().mmap_limit;
    let low = call(SYS_MMAP, [0, BIG, 0, MAP, u64::MAX, 0]) as u64;
    let page = call(SYS_MMAP, [0, 0x1000, 3, MAP, u64::MAX, 0]) as u64;
    assert_eq!(page, low + BIG);
    let rest = limit - (page + 0x1000);
    assert_eq!(call(SYS_MMAP, [0, rest, 0, MAP, u64::MAX, 0]) as u64, page + 0x1000);
    assert_eq!(
        call(SYS_MMAP, [0, 0x1000, 3, MAP, u64::MAX, 0]),
        -12,
        "the window is full"
    );
    assert_eq!(call(SYS_MUNMAP, [low, BIG, 0, 0, 0, 0]), 0);
    assert_eq!(call(SYS_MMAP, [0, 0x1000, 3, MAP, u64::MAX, 0]) as u64, low);
    // The page cannot grow where it is, so it moves into what was freed.
    assert_eq!(call(SYS_MREMAP, [page, 0x1000, 0x2000, 1, 0, 0]) as u64, low + 0x1000);
}

/// How the child of a [`turns_guest`] comes by its own code.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ChildCode {
    /// `fork`, then the child overwrites the function in its copy-on-write page once.
    Patched,
    /// `fork`, then the child overwrites the function before every turn.
    PatchedEachTurn,
    /// `fork` and `execve` of the image at `/child`.
    Exec,
    /// `vfork` and `execve` of the image at `/child`.
    VforkExec,
}

const TURNS: u16 = 40;
const CALLS: u16 = 200;

/// Two processes that take turns through a pair of pipes, `TURNS` each. A turn calls a function `CALLS` times and
/// adds up what it returns: 1 in the parent and 2 in the child (3 on every other turn under `PatchedEachTurn`), from
/// the same address. The run exits with 0 only if both sums are right (1: the parent's is not, 2: the child's is not).
/// The image has the same layout for every `value` and `child`, so an exec'd one also has it at that address. All its
/// buffers are on the stack: a store next to the code would drop the compiled code for a reason of its own.
fn turns_guest(value: u16, child: ChildCode) -> Vec<u8> {
    const F: u32 = 1; // word 0 branches over the function
    let movz_x0 = |v: u16| 0xD280_0000 | u32::from(v) << 5;
    let mut g = GuestAsm::new();
    let path = g.text("/child");
    let arg = g.text("c");
    g.word(0x1400_0003); // b start
    g.word(movz_x0(value));
    g.word(0xD65F_03C0); // ret
    g.word(0xD104_03F8); // start: sub x24, sp, #256
    // for each turn: `before`, CALLS calls, `after`
    let turns = |g: &mut GuestAsm, before: &dyn Fn(&mut GuestAsm), after: &dyn Fn(&mut GuestAsm)| {
        g.movz(19, TURNS);
        g.movz(21, 0);
        let turn = g.code.len();
        before(g);
        g.movz(20, CALLS);
        let call = g.code.len();
        let back = (F as usize).wrapping_sub(call) as u32 & 0x03FF_FFFF;
        g.word(0x9400_0000 | back); // bl f
        g.word(0x8B00_02B5); // add x21, x21, x0
        g.word(0xD100_0694); // sub x20, x20, #1
        g.word(0xB500_0000 | (0x7FFFF - 2) << 5 | 20); // cbnz x20, call
        after(g);
        g.word(0xD100_0673); // sub x19, x19, #1
        let back = turn.wrapping_sub(g.code.len()) as u32 & 0x7FFFF;
        g.word(0xB500_0000 | back << 5 | 19); // cbnz x19, turn
    };
    // read or write one byte on `fd`
    let byte = |g: &mut GuestAsm, nr: u16, fd: u16| {
        g.movz(0, fd);
        g.mov(1, 24);
        g.movz(2, 1);
        g.syscall(nr);
    };
    // x21 must be `want`, else exit(code)
    let expect_sum = |g: &mut GuestAsm, want: u16, code: u16| {
        g.movz(9, want);
        g.word(0xCB09_02A9); // sub x9, x21, x9
        g.expect_zero(9, code);
    };
    g.word(0xF940_03E9); // ldr x9, [sp] (argc)
    g.word(0xD100_0529); // sub x9, x9, #1
    let to_first = g.branch_if_zero(9);
    g.zero(9);
    let to_child_run = g.branch_if_zero(9);
    let here = g.code.len();
    g.patch_branch(to_first, here);
    // the pipes are fds 3, 4 and 5, 6
    for _ in 0..2 {
        g.mov(0, 24);
        g.movz(1, 0);
        g.syscall(59); // pipe2
    }
    g.movz(0, if child == ChildCode::VforkExec { 0x4111 } else { 0x11 });
    for reg in 1..=4 {
        g.zero(reg);
    }
    g.syscall(220); // clone
    let to_child = g.branch_if_zero(0);
    g.mov(23, 0);
    turns(&mut g, &|g| byte(g, 64, 4), &|g| byte(g, 63, 5));
    g.mov(0, 23);
    g.mov(1, 24);
    g.zero(2);
    g.zero(3);
    g.syscall(260); // wait4
    g.ldr_w(9, 24);
    g.expect_zero(9, 2);
    expect_sum(&mut g, TURNS * CALLS, 1);
    g.movz(0, 0);
    g.syscall(93); // exit
    let here = g.code.len();
    g.patch_branch(to_child, here);
    let execs = matches!(child, ChildCode::Exec | ChildCode::VforkExec);
    g.movz(9, u16::from(execs));
    let to_patch = g.branch_if_zero(9);
    g.addr(0, path);
    g.addr(2, arg);
    g.word(0xF900_0300); // str x0, [x24]
    g.word(0xF900_0702); // str x2, [x24, #8]
    g.word(0xF900_0B1F); // str xzr, [x24, #16]
    g.mov(1, 24);
    g.zero(2);
    g.syscall(221); // execve
    g.movz(0, 9);
    g.syscall(93); // exit
    let here = g.code.len();
    g.patch_branch(to_patch, here);
    // x25 = the child's `movz x0`, x26 = what changes in it each turn, x27 = its address
    g.code.extend(load_imm(25, u64::from(movz_x0(2))));
    let each_turn = child == ChildCode::PatchedEachTurn;
    g.movz(26, if each_turn { 1 << 5 } else { 0 });
    let at = (F as usize).wrapping_sub(g.code.len()) as u32 & 0x7FFFF;
    g.word(0x1000_0000 | at << 5 | 27); // adr x27, f
    g.str_w(25, 27);
    let here = g.code.len();
    g.patch_branch(to_child_run, here);
    turns(
        &mut g,
        &|g| {
            byte(g, 63, 3);
            if each_turn {
                g.eor_w(25, 26);
                g.str_w(25, 27);
            }
        },
        &|g| byte(g, 64, 6),
    );
    let sum = if each_turn {
        TURNS / 2 * CALLS * 5
    } else {
        TURNS * CALLS * 2
    };
    expect_sum(&mut g, sum, 1);
    g.movz(0, 0);
    g.syscall(93); // exit
    g.elf()
}

/// Runs [`turns_guest`] and checks that each process ran its own code.
fn take_turns(test: &str, child: ChildCode, tier: CpuTier) -> Report {
    let name = format!("ounce_turns_{test}_{child:?}_{tier:?}_{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    write_exec(&dir, "child", &turns_guest(2, child));
    let opts = Options {
        tier,
        deterministic: true,
        root: Some(dir.clone()),
        ..Options::default()
    };
    let argv = ["turns".to_string()];
    let r = run(
        &turns_guest(1, child),
        &argv,
        &opts,
        &mut Capture::default(),
        &mut |_| {},
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(r.stop, Stop::Exited(0), "{child:?} on {tier:?}: {r:?}");
    r
}

/// Two processes with different code at one address keep to their own through 40 switches each way, whether the
/// child patched its copy-on-write page or replaced its image, with the same counts on every engine.
#[test]
fn processes_that_take_turns_run_their_own_code_on_every_tier() {
    for child in [
        ChildCode::Patched,
        ChildCode::PatchedEachTurn,
        ChildCode::Exec,
        ChildCode::VforkExec,
    ] {
        let counts = TIERS.map(|tier| {
            let r = take_turns("own", child, tier);
            (r.instructions, r.syscalls)
        });
        assert!(counts.iter().all(|c| *c == counts[0]), "{child:?}: {counts:?}");
    }
}

/// What Tier-4 compiled for a process is still there when the process gets the CPU back. Each turn is too short to
/// compile the loop again and still run most of it natively.
#[cfg(feature = "native-jit")]
#[test]
fn compiled_code_survives_a_switch_to_another_process() {
    for child in [ChildCode::Patched, ChildCode::Exec, ChildCode::VforkExec] {
        let r = take_turns("kept", child, CpuTier::Tier4);
        let (native, fallback) = (r.insns_native.unwrap(), r.insns_fallback.unwrap());
        assert!(
            native > 9 * fallback,
            "{child:?}: {native} native and {fallback} interpreted instructions"
        );
    }
}

/// Guest scratch directories `/tmp`, `/var/tmp`, and `/dev/shm` must carry the sticky bit (`0o1777`,
/// `S_IFDIR | 0o1777 == 0o41777`) across `newfstatat`, `statx`, and `fstat` so runtimes such as Ruby
/// `Tempfile` accept them as sticky world-writable directories.
#[test]
fn guest_scratch_dirs_have_sticky_mode_1777() {
    use super::syscalls::{Outcome, Process, SYS_CLOSE, SYS_FSTAT, SYS_NEWFSTATAT, SYS_OPENAT, SYS_STATX};
    use crate::mmu::{Memory, Permission};
    const AT_FDCWD: u64 = -100i64 as u64;
    const O_DIRECTORY: u64 = 0o40000;
    let mut proc = Process::new(0x1000);
    let mut mem = Memory::new();
    mem.map_range(0x10000, 0x2000, Permission::READ_WRITE);
    let mut out = Capture::default();
    let mut call = |nr: u64, a: [u64; 6], mem: &mut Memory| match proc.dispatch(nr, a, mem, &mut out) {
        Outcome::Return(v) => v,
        other => panic!("{nr}: {other:?}"),
    };

    for path in ["/tmp", "/var/tmp", "/dev/shm"] {
        let mut bytes = path.as_bytes().to_vec();
        bytes.push(0);
        mem.write_bytes(0x10000, &bytes).unwrap();

        assert_eq!(call(SYS_NEWFSTATAT, [AT_FDCWD, 0x10000, 0x11000, 0, 0, 0], &mut mem), 0);
        assert_eq!(mem.read_u32(0x11010).unwrap(), 0o41777, "newfstatat({path}) mode");

        assert_eq!(call(SYS_STATX, [AT_FDCWD, 0x10000, 0, 0x07ff, 0x11200, 0], &mut mem), 0);
        assert_eq!(u32::from(mem.read_u16(0x1121c).unwrap()), 0o41777, "statx({path}) mode");

        let dfd = call(SYS_OPENAT, [AT_FDCWD, 0x10000, O_DIRECTORY, 0, 0, 0], &mut mem);
        assert!(dfd >= 3, "openat({path}, O_DIRECTORY) = {dfd}");
        assert_eq!(call(SYS_FSTAT, [dfd as u64, 0x11400, 0, 0, 0, 0], &mut mem), 0);
        assert_eq!(mem.read_u32(0x11410).unwrap(), 0o41777, "fstat({path}) mode");
        assert_eq!(call(SYS_CLOSE, [dfd as u64, 0, 0, 0, 0, 0], &mut mem), 0);
    }
}
