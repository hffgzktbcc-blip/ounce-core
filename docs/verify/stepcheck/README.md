# stepcheck: step-by-step comparison with a real AArch64 CPU

`stepcheck` runs a static AArch64 Linux program on the host CPU one instruction at a time under `ptrace` and writes the result as [`ounce.trace.v1`](../../OUNCE_TRACE_V1_SCHEMA.md). `ounce-core trace-diff` then compares it with the trace `run-elf --cpu=interpreter` writes for the same program and reports the first step where they differ. Run it on an AArch64 Linux machine with `scripts/verify/stepcheck.sh`, or on the GitHub `ubuntu-24.04-arm` runner: `gh workflow run differential.yml -f target=stepcheck -f runners=linux-arm`.

## Latest result

Run [47620841908](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/47620841908) (6 Dec 2026, branch `stepcheck-hardware`, commit `80bdb2a`, runner kernel 7.0.0-1020-azure, CPU implementer `0x41` part `0xd49` = Arm Neoverse N2). The native side is the runner CPU; the emulator side is `run-elf --cpu=interpreter` from the same commit.

| Program | Instructions retired | Steps compared | Result |
| :--- | ---: | ---: | :--- |
| `basic_math.elf` | 69 | 69 (all) | identical |
| `crypto_kat.elf` (AES, SHA1, SHA2, SHA512) | 7,774,851 | 131,072 (8 windows of 16,384: the first, the last and six evenly spaced) | identical; full register state also equal by hash at each window start |
| `lse_kat.elf` | 57,936 | 0 | refused: it executes `LDXP`/`STXP` (first at step 22), and single-stepping breaks the exclusive monitor |
| `basic_math.elf` with one `add` patched to `sub` (negative control) | | | reported as a divergence at step 7, pc `0x210158`, opcode `0x91048021` vs `0xd1048021`: the check can fail |

The `lse_kat` refusal is listed in the script as expected. An earlier run of the same branch on a different runner CPU (part `0xd84`) found the native tool counting 3 extra steps on `basic_math`: arm64 reports a stepped `svc` twice, and the tool now skips the second stop. That was a bug in the tool, not in the emulator; the run above is the first complete one.

## What this proves

`stepcheck` ran each program under `ptrace` single-step on the CPU named above and compared it with `ounce-core run-elf --cpu=interpreter` at the named commit. Over the steps listed, the pc, the opcode and every register write (`x0`-`x30`, `sp`, `NZCV`, `FPSR`, `FPCR`, `v0`-`v31`) were equal after every compared step, with stack addresses rebased. At each window start the whole register state was also equal (FNV-1a hash of pc and the 784-byte state, the same as `OUNCE_TRACE_STATE_FILE`), which covers the steps between windows only as far as their end state agrees. The program's standard output, exit status and instruction count were equal too.

## What it does not prove

- **Memory is not compared.** A wrong store is seen only if a later step loads it into a register, or through the standard output.
- **System calls are not injected.** The result of a syscall is not part of its step (the schema records the registers before the host handles the call), so a wrong result shows only when a later instruction uses it. Only `write`, `exit` and `exit_group` are accepted; the tool refuses any other syscall (`brk`, `mmap`, clocks, `getrandom`, threads).
- Steps outside the windows. `crypto_kat` is checked on 131,072 of its 7,774,851 instructions.
- Other inputs, unexecuted paths, other CPUs, threads, signals, Tier-3, Tier-4 and `--cpu=native`.
- System registers. A program that reads any system register other than `NZCV`, `FPCR`, `FPSR` or `TPIDR_EL0` (counters, `MIDR`, `ID_*`, `CTR`, `DCZID`) is refused, because those differ between a CPU and the emulator by design.
- Load/store exclusives (`LDXR`, `STXR`, the pair forms). A stepped pair never succeeds on hardware, so a program that executes one is refused.
- The tool's own correctness beyond what it showed: the self-test below shows that it catches an opcode change, and `tests/stepcheck_core.rs` shows that it catches a flag or stack-pointer difference in the trace format, but no register-value difference between real hardware and the emulator has been injected on the hardware side.

## Normalisation (what is not compared raw)

- **Stack addresses.** The kernel's stack differs from the emulator's. Any `x0`-`x30` or `sp` value inside the native stack window `[sp0 - 8 MiB, sp0 + 64 KiB)` is shifted by the difference between the emulator's initial `sp` and the native one. The emulator's initial `sp` is computed by `emu_initial_sp` in `scripts/verify/stepcheck.py` from the argument strings and checked against the emulator by `tests/stepcheck_core.rs` and `scripts/test_stepcheck.py`. A value that points at the argv or auxv strings above `sp0`, or any other value that happens to fall in the window, is not distinguishable from a stack address; the programs checked never read the strings.
- **PSTATE.** Only `NZCV` is compared. The emulator's state also holds only those bits; the kernel's `pstate` carries the single-step and mode bits, which are dropped.
- **ASLR and environment.** The child runs with `ADDR_NO_RANDOMIZE` and an empty environment, and with the same `argv[0]` string as `run-elf`. The static, non-PIE images are not randomised in any case.
- **Syscall steps.** The step for an `svc` records the registers as they were before the kernel acted, as the emulator does. The tool also skips the second stop arm64 reports after a stepped `svc` (it retires nothing).
- **Start state.** The kernel starts the program with all registers zero; the emulator does too. Both were confirmed equal by the step-0 state hash.
- No register or step is excluded from the comparison.

## Windows

A run of at most 65,536 instructions (the trace limit) is compared in full. A longer one is compared in 8 windows of 16,384 steps: the first, the last and six evenly spaced. The native tool steps the whole run once, so it can count instructions, and the emulator runs once per window with `OUNCE_TRACE_SKIP`.

## Not covered yet

- Memory comparison (the emulator would record stores; the tool would read the same addresses): follow-up F2.
- Syscall result injection and an emulator-written initial `sp` and per-syscall state hash (F1, F3): programs with `brk`, `mmap`, clocks or `getrandom`, and the musl harnesses.
- Stepping over `LDXR`...`STXR` sequences (F4), which `lse_kat` and musl programs need.
- Memory hashes of writable segments at syscalls and at exit (F5).
- Tier-3 as the compared engine, and a schedule (F6).
