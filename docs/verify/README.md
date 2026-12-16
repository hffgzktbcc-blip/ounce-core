# Verification evidence

**This directory holds the checks that still run on current `main`, indexed surface by surface below.** See [STATUS.md](../internal/STATUS.md) for current work; [PLAN.md](../PLAN.md) is a historical Core backlog. [LIMITS.md](../LIMITS.md) explains what a match does not establish.

> The Switch corpus toolkit was removed on 29 November 2026 ([#621](https://github.com/hffgzktbcc-blip/ounce-core/pull/621)); its last commit is [`9078525`](https://github.com/hffgzktbcc-blip/ounce-core/tree/9078525/docs/verify). Do not run its old commands on current `main`.

A pixel oracle or first-frame report checks the scenario it was registered for, not every later runtime change. Engine agreement is a regression check, not independent evidence. No outside developer has independently reproduced the project's published results yet.

## How we know it is right, surface by surface

Each surface is checked against a reference outside ounce-core. Engine-vs-engine agreement alone never counts as independent evidence (see above).

| Surface | Named reference it is checked against | Detail |
|---|---|---|
| Published known-answer checks | Specification/reference vectors and paper numbers | [paper-checks/](paper-checks/README.md), with a manifest of what is and is not checked |
| Linux ELF programs | Native host runs and `qemu-user` | [linux-elf/](linux-elf/README.md), via `scripts/verify_linux_elf.py` |
| Big Tech library reruns | Each library's stated oracle | [23 November 2026 run](bigtech-2026-11-23.md) and follow-ups (#612-#615) |
| Single-step vs a real CPU | A GitHub `ubuntu-24.04-arm` runner under `ptrace` | [stepcheck/](stepcheck/README.md); registers only, memory and syscalls not compared |
| TinyCC self-compile | Native AArch64 Linux build | [tcc-selfhost/](tcc-selfhost/README.md); byte-identical object on all three engines |
| Heavyweight workloads | Native runs on GitHub `ubuntu-24.04-arm` | [heavy/](heavy/README.md); correctness at scale only |
| Limits of the evidence | [LIMITS.md](../LIMITS.md) | What a match does not establish, and what is not covered |

## Published known-answer checks

[`paper-checks/`](paper-checks/README.md) checks specification/reference vectors and paper numeric results with small ARM64 programs run with `run-elf`, with a manifest of what is and is not checked. There are 108 programs, not 108 paper reproductions.

## Linux ELF programs

[`linux-elf/`](linux-elf/README.md) lists the static and (where noted) other AArch64 Linux programs checked with `scripts/verify_linux_elf.py`, including host, `qemu-user`, Tier-3 and Tier-4 comparisons. Start there to add or rerun a program; see also [Add a Program](../ADD_A_PROGRAM.md) and [REPRODUCE.md](../REPRODUCE.md) (the current, Linux-ELF procedure).

The `qemu-user` version behind every `qemu-aarch64` reference is recorded in [qemu-user-versions.txt](qemu-user-versions.txt), one line per runner image, and checked by `scripts/qemu_user_version.py` after each install in CI: the job fails when the running version differs from the record, and the full `qemu-aarch64 --version` line is written to the job summary. The 10 November 2026 run cited 8.2.2 (Ubuntu 24.04); `ubuntu-latest` moved to Ubuntu 26.04, which ships qemu 10.2.1.

## Big Tech library reruns

The dated [23 November 2026 Big Tech run](bigtech-2026-11-23.md) records library results against their stated oracles. Follow-up rerun scripts, pins and logs for BLAKE3, SGP4, s2n-bignum and simdjson landed in #612–#615; later reruns for other libraries may still be in flight (see STATUS.md).

## Step-by-step comparison with a real CPU

[`stepcheck/`](stepcheck/README.md) runs static ARM64 programs on a GitHub `ubuntu-24.04-arm` runner under `ptrace` single-step and compares every retired instruction's registers with `run-elf --cpu=interpreter` (`basic_math` in full, `crypto_kat` in 8 windows of 16,384 steps; 6 Dec 2026). Memory and syscall results are not compared.

## TinyCC self-compile

[`tcc-selfhost/`](tcc-selfhost/README.md) is the first linux-arm run (29 Nov 2026, #676): TinyCC compiles itself under `run-elf`, and the object is byte-identical to a native AArch64 Linux reference on all three engines. The official same-day record, including five GitHub `linux-arm` repeats and five maintainer-reported Apple M3 repeats, is [`tcc-selfhost-2026-11-29.md`](tcc-selfhost-2026-11-29.md).
## Heavyweight workloads

[`heavy/`](heavy/README.md) runs four memory-heavy programs (zstd 256 MiB, SQLite 500k rows, 1024² linear algebra, a 256 MiB sort) under `run-elf` and natively on GitHub `ubuntu-24.04-arm`: every engine's output was byte-identical to the native run (29 Nov 2026). Correctness at scale only.

## Hardware differences

The differential runner compares each remaining harness on the host it runs on. Where two real ARM64 hosts disagree, the harness records the disagreement instead of hiding it: `docs/verify/differential.json` may carry a `host_notes` entry per host id (`apple-silicon`, `linux-arm64`) listing the checks that are expected to differ, with a reason and the CI evidence. On that host the runner reports those checks as `expected-different (documented)` and still prints the differing lines; any undocumented difference fails, and a documented difference that stops occurring prints a warning so the note gets removed.

Known today (run 42501194128, Linux ARM64 runner vs the committed Apple Silicon references):

- `qc-flag`: FPSR bits 31:28 (N, Z, C, V) read back set on the runner (`f800009f`) and clear on Apple Silicon (`0800009f`). tier3/tier4 follow Apple Silicon.
- `vector-fp`: `fadd2d`/`fmul2d` with two quiet-NaN operands pick a different operand (NaN sign case 107, payload case 177). The cause is not established: the host compiler's operand order for commutative intrinsics is the leading suspect.

Which behaviour the Arm Architecture Reference Manual requires is tracked in the issue linked from the PR.
