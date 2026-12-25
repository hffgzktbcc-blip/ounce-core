# Linux ELF runner (`ounce-core run-elf`)

Vision step 1: run **AArch64 Linux ELF executables** (static, PIE, and dynamically linked musl programs under `--root`) on the Tier-3 or Tier-4 engine, and when a
program cannot run, say exactly why.

```
ounce-core run-elf <elf> [--cpu=interpreter|tier3|tier4|native] [--max-insns=N] [--trace-syscalls] [--deterministic] [--dump-regs] [--report-json=<path>] [--stdin[=<path>]] [-- guest args...]
ounce-core run-elf -- <elf> [guest args...]      # form used as a cargo test runner
```

Exit status is the guest's `exit_group` code (low 8 bits). Failures use: 70 unimplemented syscall or
non-Linux SVC, 71 instruction/memory fault, 72 ELF rejected, 73 instruction budget exhausted. A
`run-elf: DIAGNOSIS: ...` line on stderr names the syscall number, its Linux name when known, and its arguments, or the instruction word.

Maturity: the runner implements static, PIE and dynamically linked musl AArch64 ELFs, one-at-a-time guest threads, and the supported syscall subset described below and in [LIMITS.md](../../LIMITS.md); it is not a general Linux runner. The **bounded-verified** claim is narrower: the committed static musl AArch64 `ET_EXEC` programs listed below — six tiny freestanding programs (including a deterministic clock fixture), the pinned real programs linked with musl (LZ4, xxHash, cJSON, zlib, wasm3 after #429 / [wasm3-366.md](wasm3-366.md), the programs in [PROGRAMS.md](PROGRAMS.md), the opt-matrix harnesses in [HIGH-STAR-OPT-MATRIX.md](HIGH-STAR-OPT-MATRIX.md), the first-party workloads in [../elf-workloads/README.md](../elf-workloads/README.md), and the Linux ARM64 matrix in `scripts/run_linux_arm64_matrix.py`) — pass differential and cross-engine (`diverge`) checks. PIE and dynamic musl executables are implemented but are not part of that verified set. General sockets, `fork`, general Linux syscalls and glibc compatibility remain out of scope and untested (see [Honest limits](#honest-limits)).

## What runs

- ELF64 little-endian AArch64 `ET_EXEC` and `ET_DYN` (PIE; dynamic with `--root`); `PT_LOAD` mapping; stack with argc, argv, empty envp, auxv
  (PHDR, PHENT, PHNUM, PAGESZ, ENTRY, UID/GID, HWCAP, CLKTCK, SECURE, RANDOM, PLATFORM, EXECFN).
  `AT_HWCAP` advertises the features listed in [LIMITS.md](../../LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute), known-answer tested on the interpreter, Tier-3 and Tier-4.
- Syscalls (via `SVC #0`, number in x8): `write` (fd 1, fd 2 and files opened on the scratch file system), `writev` (every descriptor `write` accepts, including scratch files and a `dup` of fd 1 or 2), `exit`, `exit_group`,
  `brk`, `mmap` (anonymous including sparse reservations and `MAP_FIXED`, plus file-backed `MAP_PRIVATE` and read-only `MAP_SHARED`; writable `MAP_SHARED` file mappings stop as unsupported), `mprotect`, `munmap`, `mremap` (anonymous mappings; shrink in place, grow only with `MREMAP_MAYMOVE`), `umask`, `ioctl` (returns
  ENOTTY), `set_tid_address`, `rt_sigaction`/`rt_sigprocmask`, `rt_sigtimedwait`, `signalfd4`, `sigaltstack`, `rt_sigreturn`, `getpid`/`gettid`,
  `getrlimit`/`setrlimit`/`prlimit64` (`RLIMIT_STACK` is the guest stack, `RLIMIT_NOFILE` 1024, and the other standard resources as listed in LIMITS.md), `ppoll`, `getrandom` (host-entropy stream; fixed under `--deterministic`),
  `read`/`readv`/`pread64`/`pwrite64`/`lseek`/`fstat`/`newfstatat` (also `AT_EMPTY_PATH`)/`statx`/`statfs`/`fstatfs`/`unlinkat`/`ftruncate`/`fcntl`, `pipe2` (in-memory 64 KiB buffer, `O_CLOEXEC`/`O_NONBLOCK`; reading an empty pipe with an open write end returns `EAGAIN`, closing the last write end gives EOF, closing the last read end gives `EPIPE` on write), `fsync`/`fdatasync` (return 0 on an open descriptor; EBADF otherwise),
  `clock_gettime` (realtime, monotonic), `uname`, `openat` on a bounded in-memory scratch file system (`/tmp`, `/var/tmp`, `/dev/null`, `/dev/urandom`, `/proc/self/auxv`, `/proc/self/stat`, `/proc/self/exe`; other paths ENOENT unless `--root` is given), `readlinkat` (text for `/proc/self/exe` and for links under `--root`, `EINVAL` otherwise),
  `sched_getaffinity` (one CPU: an 8-byte mask with CPU 0 set), `sched_setaffinity` and `getcpu` (the same single CPU),
  `clone` with thread flags, `futex`, `gettid`, `set_tid_address`, `prctl(PR_SET_NAME/PR_GET_NAME)`, `nanosleep` and
  `clock_nanosleep` (guest threads scheduled one at a time; see LIMITS.md), `clone` without thread flags and `wait4` (a forked child is a copied task; see LIMITS.md), and `clone3` (ENOSYS, so glibc falls back to `clone`).
- Test programs: `tests/linux-elf/src/*.c`, built by `tests/linux-elf/src/build.sh` (clang plus LLD,
  or rustup's `rust-lld`) into `tests/linux-elf/bin/` (each ELF is about 1-2 KB). Tests run each
  program on `tier3` and `tier4` (without `--features native-jit` a Tier-4 request exits 2 with a message (the engine-comparison tooling then has nothing to check)).
- `tests/linux-elf/bin/text-store-segv.elf` is the exception: a prebuilt, debug-stripped Zig/musl `primes` binary with one mutated store instruction and no source in the repo, so it is not rebuilt by `build.sh` (the test that uses it records the mutation).

## Honest limits

- **Libc-linked programs verified so far** (LZ4, xxHash, cJSON, zlib, wasm3, [PROGRAMS.md](PROGRAMS.md), and [HIGH-STAR-OPT-MATRIX.md](HIGH-STAR-OPT-MATRIX.md)). Other static glibc/musl binaries may stop early:
  they call syscalls that are not implemented. (`set_robust_list` succeeds without walking the list at thread exit, and `rseq`
  returns ENOSYS, as on a kernel without restartable sequences, so libc startup carries on.)
  Each stops with a diagnosis naming the syscall. See [LIMITS.md](../../LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute).
- Dynamic executables run when their program interpreter and shared libraries are under `--root` (musl programs, and Ubuntu 24.04 glibc programs via `/lib/ld-linux-aarch64.so.1` under `--root=/`, which run on the three emulated engines in `ubuntu-24.04-arm` CI; broader glibc workloads remain lightly exercised, see [LIMITS.md](../../LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute)), and a static-PIE loads at a base. `--cpu=native` accepts static executables only. 32-bit and big-endian ELF are rejected. `PT_TLS` is not
  set up (libc startup is expected to do it).
- No host files unless `--root=DIR` is given (then a read-only view of `DIR`; see LIMITS.md); otherwise only the in-memory scratch area above. No `AF_INET`/`AF_INET6` sockets (only connected `AF_UNIX` `socketpair` ends), no `execve` (so a forked child runs the same program), and asynchronous signals are partial; threads and forked processes run one at a time on one host thread. Synchronous memory faults can deliver a guest
  SIGSEGV handler (including an alternate stack and `rt_sigreturn`).
- ELF segment pages are mapped with their `p_flags` (`src/linux/elf.rs`): read-only segments are read-only, so a write to code or read-only data without `mprotect` faults. `mmap` and `mprotect` do apply the requested `PROT_*` bits to pages they map.
- Accessible memory is allocated eagerly: `brk` growth is capped at 512 MiB, one accessible
  `mmap`/`mprotect` at 512 MiB, and backed anonymous pages at 1 GiB. `PROT_NONE` reservations
  use virtual ranges without page buffers; `mprotect` commits bounded portions, and `munmap`
  or fixed anonymous mappings trim/replace them. Environment is empty; `AT_RANDOM` holds host-entropy bytes, or fixed bytes under `--deterministic`.
- Time: `clock_gettime` reads the host clock by default. `--deterministic` supplies a fixed virtual clock (below), not physical time.
- `--cpu=native` (alias `nce`) runs the program's own instructions on the host CPU. It needs a build with `--features nce` on an AArch64 Linux or AArch64 macOS host; anywhere else it stops with exit status 72 and never falls back to another engine. It refuses `--root`, `--deterministic`, `--max-insns`, `--trace-syscalls` and `--dump-regs` (exit 2) and does not count instructions. Its limits and thin evidence are in [LIMITS.md](../../LIMITS.md#native-execution---cpunative). An unknown `--cpu` value is a usage error (exit 2). Missing-instruction failures belong to the decoder/interpreter; this
  runner only reports them (instruction word plus the interpreter's error).
- Instruction budget default is 2 billion (the emulated engines only; `--cpu=native` has none). Speed: no figure is claimed; the one recorded measurement (interpreter about 10 million instructions per second, Tier-3 about 17 million, on an Apple M3 under heavy load) is in [LIMITS.md](../../LIMITS.md).

Arguments after `--` are passed unchanged to the guest, including values that look
like host options (`--cpu=`, `--root=`, `--max-insns=`). Host options belong before
the separator.

Rebuild test ELFs: `tests/linux-elf/src/build.sh`. Run: `cargo test --release --bin ounce-core linux::`.

## LZ4 without a console SDK

The existing `lz4_cases.c` and host `main` run unchanged as a static AArch64 Linux
ELF. A fresh x86-64 Linux host build and both Tier-3 and actual Tier-4 produced
identical 406-byte output (`fails=0`), each exiting 0 after 3,862,822 instructions
and five syscalls. [Recorded report and logs](lz4-2026-11-08/report.json) identify
source files, pinned LZ4 commit, compilers, ELF and runtime hashes. The working
tree was dirty only for the new verification scripts; no runtime source repair
was required. This is an internal rerun, not outside reproduction.

Reproduce with Rust, Python, a host C compiler and Zig (tested: Zig 0.17.1, whose
Python distribution is `ziglang==0.17.1`):

```sh
cargo build --release --locked --features native-jit
python3 scripts/verify_linux_elf.py --work target/linux-lz4 \
  --elf-cc 'zig cc -target aarch64-linux-musl'
```

Alternatively use `--elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'`.
`--harness NAME` runs another harness from `docs/verify/differential.json` (default `lz4`).
The work directory must be new; it retains sources, binaries, compiler identities,
commands, execution output and `report.json`. Source fetch uses the existing
manifest commit. `--upstream-dir` accepts a clean local checkout of that exact
commit. Each subprocess has a deadline (`--seconds`, default 300); the guest also
has an instruction budget. Failure, byte differences and unconfirmed/fallback
engines produce nonzero exits with retained evidence. An existing work directory
is refused rather than overwritten.

The [three-host qualification](three-host-2026-11-08.json) passed on Linux, macOS and Windows: both actual engines match the fresh host build and all five CLI scenarios pass on each host. This covers separately built versions of the same pinned cases, not one transported ELF or arbitrary libc programs. Host stdout uses binary mode on Windows so byte comparisons retain LF rather than CRT CRLF translation.
No LZ4, libc or runtime binary is redistributed with the checked-in evidence.

## xxHash, cJSON and zlib (2026-11-09)

The same script with `--harness xxhash`, `cjson` and `zlib` runs the unchanged
pinned cases as static musl ELFs. Before this change, xxHash and cJSON stopped at startup on
syscall 123 (`sched_getaffinity`, asked by musl with a 128-byte buffer). With
the one-CPU `sched_getaffinity` reply, all three match a fresh x86-64 host build on
actual Tier-3 and Tier-4 and exit 0. zlib needs `--budget 2000000000` (it runs
about 314 million instructions; the script default is 100 million):

| harness | output bytes | Tier-3 instructions | syscalls | report |
|---|---|---|---|---|
| xxHash `2ec67ca` | 3,444 | 247,981 | 11 | [report](xxhash-2026-11-09/report.json) |
| cJSON `c859b25` (`-lm`) | 7,025 | 42,830,459 | 63 | [report](cjson-2026-11-09/report.json) |
| zlib `51b7f2a` | 5,190 | 313,690,936 | 787 | [report](zlib-2026-11-09/report.json) |

LZ4 was rerun as a control with the generalized script and still matched. Linux
x86-64 host only (Zig 0.17.1 musl); macOS and Windows were not rerun for these
three. Monocypher was not tried: its tarball host was not reachable from the test
machine. Internal run, not outside reproduction; no binaries are checked in.

## Deterministic clock mode

`run-elf ... --deterministic` makes `clock_gettime` reproducible. `CLOCK_REALTIME`
starts at Unix second 1700000000; MONOTONIC, MONOTONIC_RAW and BOOTTIME start at
zero. The clocks share a tick counter and advance by one millisecond after each
successful clock read. Invalid clocks and bad output pointers return EINVAL/EFAULT
without consuming a tick. Each process run starts over; instruction counts and
host scheduling do not affect virtual time. This is a test clock, not a model of
hardware time, asynchronous signal delivery or scheduler timing. Default mode keeps host time.

```sh
ounce-core run-elf tests/linux-elf/bin/clock.elf --deterministic --cpu=tier3
ounce-core run-elf tests/linux-elf/bin/clock.elf --deterministic --cpu=tier4
```

Both commands should print:

```text
realtime=1700000000:0
monotonic=0:1000000
raw=0:2000000
boottime=0:3000000
```

The fixture is project-owned freestanding C; rebuild with the fixture build script.
The implementation does not provide full record/replay or guarantee deterministic
behavior for arbitrary Linux applications.


## wasm3 guarded memory (#366)

See [the reproduction and evidence](wasm3-366.md). The unchanged pinned wasm3
sources reserve `(8 GiB + 2*4096) * 128 = 0x10000100000` bytes for guarded
Wasm memories, using `PROT_NONE | MAP_NORESERVE`; this is intentional virtual
address space, not a malloc size corruption. Linux ELF verification runs wasm3
in the Linux CI qemu-user matrix. Its `aarch64` reference policy uses a real ARM64
host directly or requires `--qemu` on other host architectures, preserving the
architecture's default-NaN sign rather than normalizing output.
