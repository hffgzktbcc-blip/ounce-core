# `ounce.run.v1` — Machine-Readable Run Report Contract (Stage 1 Frozen)

> **Stage 1 Frozen (2026-12-04, #481):** The 19 keys, their JSON types, and the reachable `stop_kind` -> `exit_code` mappings below are frozen under the additive-only rule ([CONTRACT_V1.md](CONTRACT_V1.md)). Pre-freeze `v0.9`–`v0.13` reports also included seven Switch-only keys (`sm_service`, `cmif_cmd_id`, `break_result`, `frames_presented`, `framebuffer_hash`, `audio_frames_mixed`, `audio_hash`) that were removed before the Stage 1 freeze.

`ounce.run.v1` is a **data-only** JSON contract emitted by `ounce-core` when invoked with `--report-json=<path>` (or `--report-json <path>`). `OUNCE_REPORT_JSON` sets the same path. The flag landed on `main` on 14 Nov 2026 (`#439`). It ships in ounce-core v0.9.0 and later. The archived `ounce-runtime` repository also emitted the schema historically; its name remains an allowed `engine` value for compatibility with saved reports.

Using an out-of-band report file keeps the guest's own output on `stdout` separate from engine diagnostics.

On ounce-core, `run-elf` writes the file (the Switch homebrew commands `run` and `run-nro` also wrote it until they were removed). `silent_fallback` is `true` when the requested engine could not run (Tier-4 on a host the recompiler does not support; a `--cpu=tier4` request in a build without `native-jit`, like `--cpu=native`, stops instead of falling back); `tier` then names the engine that ran, and stderr carries a one-line warning. Historical reports from archived `ounce-runtime` also contain `frames_presented` and `framebuffer_hash`; the two implementations did not use the same `stop_kind` for every fault.

Every field is a flat scalar or `null`, preserving compatibility with the published schema and saved reports. New fields are additive: consumers must ignore fields they do not know. `src/run_report.rs` tests that the emitted fields equal the table below and that the `exit_code` mapping matches the second table.

---

## Schema Fields

| Field | Type | Description |
| :--- | :--- | :--- |
| `schema` | `string` | Always `"ounce.run.v1"` |
| `engine` | `string` | `"ounce-core"` (saved reports from the archived `ounce-runtime` may carry `"ounce-runtime"`) |
| `engine_version` | `string` | Semver from `CARGO_PKG_VERSION` |
| `tier` | `string` | `"interpreter"` \| `"tier3"` \| `"tier4"` \| `"nce"` |
| `silent_fallback` | `bool` | `true` when the engine that ran is not the engine requested (e.g. Tier-4 on an unsupported host). It does not report per-instruction fallback; see `insns_native`/`insns_fallback`. (`run-elf --cpu=native` never falls back: it runs natively as tier `nce` or stops with `loader_error`.) |
| `stop_kind` | `string` | Canonical stop reason (see table below) |
| `exit_code` | `integer` | Stable schema exit code (`0`, `10`–`17`) |
| `pc` | `u64 \| null` | Faulting or stopping program counter |
| `lr` | `u64 \| null` | Link register (`x30`) when the program stopped: the return address of the innermost call, so the `BL` / `BLR` that made it is at `lr - 4`. Set exactly when `pc` is, `null` otherwise. `0` when nothing has made a call yet (on `run-elf` the three small fixtures `exitcode`, `badsyscall` and `hello` report `0`). Additive field (#475) |
| `sp` | `u64 \| null` | Stack pointer when the program stopped. Set exactly when `pc` is, `null` otherwise. Additive field (#475) |
| `opcode` | `u32 \| null` | Raw instruction word for `unimplemented_insn` |
| `fault_addr` | `u64 \| null` | Virtual address for `memory_fault` |
| `fault_symbol` | `string \| null` | Resolved ELF `.symtab` symbol (`name` or `name+0xoffset`) for `pc` on fault stops (`run-elf` with unstripped `.symtab`); `null` when stripped or on non-fault stops. Additive field (#475) |
| `backtrace` | `string \| null` | Bounded AArch64 `X29`/`LR` frame-pointer chain (up to 16 frames, formatted as `0x<addr> (<sym>) <- ...`) on fault stops; `null` on non-fault stops. Additive field (#475) |
| `svc_id` | `u32 \| null` | Supervisor call number for `unhandled_svc`. `run-elf`: the Linux syscall number (`x8`) of an unimplemented syscall (an unknown number only under `--strict-syscalls`), or the immediate of a non-zero `SVC #imm` |
| `insns_executed` | `u64` | Total guest instructions executed. An instruction that faults did not complete and is not counted, but the ones before it in the same run are: a fault at the fourth instruction reports 3 (before this was fixed, the removed `run` / `run-nro` reported only the instructions of earlier slices, often 0). With `--deterministic` it is the same on every run, host and CPU tier for a single-threaded program; a `run-elf` program with several guest threads switches threads at different instructions on different engines, so its counts differ between engines |
| `insns_counted` | `bool` | `true` when `insns_executed` is a count of executed instructions; `false` for tier `nce` (`run-elf --cpu=native`), which does not count them and reports `insns_executed` `0`. Do not read that `0` as a count. Added after v0.13.1 and frozen in Stage 1 ([CONTRACT_V1](CONTRACT_V1.md)) |
| `insns_native` | `u64 \| null` | Instructions executed natively by Tier-4 compiled code (`null` when the engine that ran is not `tier4`). Additive field |
| `insns_fallback` | `u64 \| null` | Instructions executed via Tier-4's interpreter fallback (`null` when the engine that ran is not `tier4`). Additive field |
| `guest_exit_status` | `i32 \| null` | Status the guest passed to `exit` / `exit_group` (low 8 bits). `null` for any stop other than `clean_exit`. `exit_code` says how the engine stopped (`0` for every clean exit); this field is the program's own pass/fail. Additive field |
| `message` | `string \| null` | Optional human-readable error/halt detail |

---

## Canonical `stop_kind` Mapping

| `stop_kind` | `exit_code` | Meaning |
| :--- | :--- | :--- |
| `clean_exit` | `0` | Guest called `exit` / `exit_group` (the status is in `guest_exit_status`) |
| `window_closed` | `0` | Not emitted: only the removed Switch runtime's window produced it |
| `frame_limit` | `0` | Not emitted: only the removed Switch runtime's `--max-frames` produced it |
| `unimplemented_insn` | `10` | Undecoded / unimplemented AArch64 opcode |
| `memory_fault` | `11` | Unmapped read/write, permission violation, or alignment fault |
| `cpu_error` | `12` | Breakpoint (`BRK`), BTI fault, JIT CPU fault, or (`run-elf`) a guest that dies of an unhandled `SIGILL` (process status 132) |
| `svc_break` | `13` | Not emitted: only the removed Switch runtime's `svcBreak` produced it |
| `unhandled_svc` | `14` | `run-elf` process status 70: an unknown Linux syscall number under `--strict-syscalls` only (by default it returns `-ENOSYS` and the run continues); also, with or without the flag, an unimplemented syscall mode, delivery of a raised signal to a guest handler, or a non-zero `SVC #imm`. The library `run_elf` is always strict |
| `cpu_halted` | `15` | Reserved, not currently emitted: no engine produces it today |
| `budget_exhausted` | `16` | Instruction budget exhausted |
| `loader_error` | `17` | `run-elf` could not load the ELF |

---

## Companion Determinism Flags

When comparing engines or runs, callers pass `--deterministic`: the guest runs on a fixed clock, not the host clock, with a fixed wall-clock date, so `insns_executed` is the same on every run and host for a single-threaded program (#479). Each successful clock read advances guest time by 1 ms and `nanosleep` jumps it; the CPU-time clocks count one nanosecond per retired instruction (see [LIMITS](LIMITS.md)). The `OUNCE_DETERMINISTIC` environment variable was removed with the Switch runtime; `run-elf` reads only the flag.
