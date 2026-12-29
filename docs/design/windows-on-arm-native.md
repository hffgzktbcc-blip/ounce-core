# Native execution on Windows on Arm (#1097 M4)

Status: approved by the owner, 29 December 2026. Nothing described under "Design" is built; that is M5 of
[#1097](https://github.com/hffgzktbcc-blip/ounce-core/issues/1097).

Goal: `run-elf --cpu=native` on `aarch64-pc-windows-msvc`, byte-identical to the other engines on the repository's native
test programs there.

## Measured

Median of 5 runs of six static AArch64 guests, in ms (`.github/workflows/windows-on-arm.yml`, runs
[52214502643](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52214502643) and
[52214870465](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52214870465)). The two runs drew the two runner
CPUs the opposite way round, so each table compares Linux and Windows on the same CPU, from different runs.

Neoverse-N2:

| guest | Linux, ELF run directly | Linux `--cpu=native` | Tier-3 Linux | Tier-3 Windows | Tier-4 Linux | Tier-4 Windows |
|---|---|---|---|---|---|---|
| cjson | 5.5 | 14.8 | 728 | 747 | 2,545 | 2,700 |
| lua | 5.3 | 14.2 | 1,089 | 1,122 | 1,832 | 1,912 |
| monocypher | 86.1 | 116.7 | 10,952 | 10,790 | 6,409 | 6,642 |
| quickjs | 224.6 | 268.5 | 49,608 | 50,179 | 20,437 | 21,527 |
| sqlite | 5.0 | 25.6 | 867 | 880 | 3,351 | 3,567 |
| zlib | 44.3 | 108.6 | 5,614 | 5,733 | 3,620 | 3,863 |

Neoverse-V3:

| guest | Linux, ELF run directly | Linux `--cpu=native` | Tier-3 Linux | Tier-3 Windows | Tier-4 Linux | Tier-4 Windows |
|---|---|---|---|---|---|---|
| cjson | 4.7 | 13.2 | 704 | 724 | 1,827 | 1,959 |
| lua | 4.2 | 11.0 | 1,069 | 1,102 | 1,359 | 1,424 |
| monocypher | 70.4 | 92.1 | 10,363 | 10,537 | 5,202 | 5,114 |
| quickjs | 176.1 | 227.7 | 49,724 | 50,894 | 15,556 | 15,946 |
| sqlite | 3.8 | 19.8 | 793 | 819 | 2,379 | 2,578 |
| zlib | 41.1 | 93.4 | 5,693 | 5,846 | 2,871 | 3,004 |

- Windows was between 2% faster and 8% slower than Linux on Tier-3 and Tier-4.
- On Linux, `--cpu=native` was 31 to 97 times faster than the faster of Tier-3 and Tier-4. That is the case for M5.

What the host does ([probe.c](../verify/windows-arm/probe.c), runs 52214870465 and
[52217197108](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52217197108)):

- Pages are 4 KiB, reservations are aligned to 64 KiB, and the lowest application address is `0x10000`. `0x400000`,
  with 1 GiB after it, could be reserved in the probe's process. One 4 KiB page inside a reservation could be committed,
  made executable and called.
- `x18` holds the thread environment block, also inside an exception handler.
- A fault taken while `sp` points outside the thread's stack reaches a vectored exception handler, which can continue
  elsewhere. Windows had written 2,224 bytes below `sp`.
- With 256 bytes or less of room below `sp`, the process ended with the exception's code and no handler ran. With 4,096
  bytes it was handled.
- A thread spinning with `sp` outside its stack could be suspended, redirected with `SetThreadContext` and resumed.
- Exception codes: `udf`, `brk #0`, `brk #0x4e43` and a refused `mrs` raise `0xc000001d` (illegal instruction);
  `brk #0xf000` raises `0x80000003` (breakpoint); `brk #0xf003` ends the process (`0xc0000409`) before any handler; an
  `ldxr` across a 16-byte block raises `0x80000002` (misalignment).

## Design

**Unchanged.** The rewriter (`patch.rs`) already turns `svc`, the timers, `TPIDR_EL0`, `TPIDRRO_EL0`, `CTR_EL0` and every
use of `x18` into trampolines, and the stubs reach the context page with `ADRP`, so no host thread register is needed.
Guest code never writes the host's `x18`. Guest address == host address, and the 64 KiB region alignment in
`src/linux/layout.rs` is Windows' own.

**Arena** (`arena.rs`, a Windows module). `VirtualAlloc(MEM_RESERVE)` for the window, `MEM_COMMIT` and `MEM_DECOMMIT` for
guest mappings, `VirtualProtect` for read+write or read+execute, `FlushInstructionCache` after code changes. A fixed guest
`mmap` over committed pages must decommit first, to get zeroes. Commit everything eagerly: demand paging through
exceptions would write below the guest's `sp`.

**Faults** (`exec.rs`). A vectored exception handler, installed first. When the faulting thread is in guest code it saves
the registers into the context and continues at the host return path; otherwise it passes the exception on. Map
`0xc0000005` to `SIGSEGV`, `0x80000002` to `SIGBUS` and `0xc000001d` to `SIGILL`. The rewriter must turn every guest
`brk` into its own exit, because what Windows does with one depends on its immediate.

**Below `sp`.** There is no alternate signal stack: the 2,224 bytes under the guest's `sp` are overwritten by every fault.
A fault either ends the guest or becomes a guest signal, whose Linux frame goes below `sp` too, so this shows only to a
handler on `sigaltstack` or to a guest that keeps data below `sp`.

**Preemption.** The watchdog thread uses `SuspendThread`, `GetThreadContext` and `SetThreadContext` in place of
`SIGUSR2`, and leaves a thread alone when its `pc` is in a stub or in host code.

**Tests.** The existing `nce` tests and native fixtures, on the `windows-11-arm` runner, compared with the other engines.

## Open

- **Guest stack overflow.** On Linux, native mode reports it. On Windows the process would end with no report, because
  there is no room for the handler. The other option was to run the guest in a child process that reports the child's
  exit code. Decided 29 December: document it first.
- Whether `0x400000` is free in the `ounce-core` process itself, not only in the small probe. M5 has to check at run time
  and stop with a message when it is not.
- A guest load or store that Windows refuses but Linux allows has not been looked for.
