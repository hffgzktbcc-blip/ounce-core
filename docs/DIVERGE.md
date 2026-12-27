# `ounce-core diverge`: find disagreements across engines

```sh
ounce-core diverge <program.elf> [--budget N] [--engine interpreter,tier3,tier4] [--root DIR] [--stdin PATH] [--root-cause] [--json report.json] [-- program_args...]
```

`diverge` takes a 64-bit AArch64 Linux ELF (`\x7fELF` magic at offset `0`); anything else exits with `2`.

Exit status: `0` no disagreement in what was checked, `1` a disagreement was found, `2` it could not run.

## What it compares

`diverge` drives `ounce-core run-elf` with `--deterministic`
and `--max-insns=<budget>` across `interpreter`, `Tier-3`, and `Tier-4` (plus any `[program_args...]`
passed after the ELF path or after `--`), and compares:

- Process exit codes
- Guest `stdout` and filtered guest `stderr` (with byte-offset diff reporting on mismatch)
- Stop kind and `[run-elf]` diagnosis (`exited`, `budget`, `unhandled-svc`, `unimplemented`, `fault`, `loader`)
- Silent Tier-4 fallback detection via `[run-elf] engine=<name>`

The default budget is 2,000,000,000 instructions, the same as `run-elf`. When two engines both run
out of budget, their stop diagnoses are not compared (the cutoff pc differs by engine). If exit code,
`stdout` and `stderr` also match, the pair is reported as `inconclusive (budget reached)`, not as a
disagreement: `diverge` exits `0`, skips `--root-cause` for that pair, and the JSON counts it in
`inconclusive`. This is not evidence that the complete runs agree.

`diverge` does **not** replay single instructions on the host CPU; it checks end-to-end
deterministic run equivalence across engines. To find the first differing instruction, compare two
`ounce.trace.v1` traces with `trace-diff` (below).

- **On a Linux AArch64 host**: `diverge` also executes the ELF natively as a host reference and
  checks exit code, `stdout`, and `stderr` against the emulated reference run.
- **On macOS or non-AArch64 Linux/other hosts**: macOS cannot directly execute Linux ELF binaries,
  so native host execution is never faked; instead `host (Linux AArch64)` is reported as
  `NOT CHECKED` in both stdout and the JSON `not_checked` array while `interpreter`, `Tier-3`, and
  (when available) `Tier-4` are still compared against one another. Because at least two executions
  are needed to compare for divergence, running with a single `--engine` on a non-Linux-AArch64 host
  exits with `2`.

## What `diverge` does not show

- The JSON report keeps top-level `checked`, `mismatched`, and `mismatches`, and adds `mode`,
  `engines`, `not_checked` and `reference`.
- The default set reports Tier-4 as `NOT CHECKED`, not as a pass, if this build lacks
  `--features native-jit` or the host cannot run it. Passing `--engine tier4` makes that an error
  (exit `2`).
- `--deterministic` fixes guest clocks and `brk`/`mmap`/auxv randomness so engines agree
  deterministically; programs inspecting real wall-clock time may differ from a native Linux host run
  on Linux AArch64.
- One run, one input. It is not a proof that the emulator is correct.

## Related: first-divergence summary between two engines

`ounce-core trace-diff <expected.json> <actual.json> [--window N] [--elf program.elf] [--json out.json]` compares two bounded `ounce.trace.v1` step traces (recorded with `OUNCE_TRACE_SUMMARY=<file>` on `run-elf`) and reports the first differing step. It needs no AArch64 host and does not replay on hardware. See [OUNCE_TRACE_V1_SCHEMA.md](OUNCE_TRACE_V1_SCHEMA.md).

After the one-line headline, `trace-diff` prints a short readout:

- `step`: the instruction index of the first divergence.
- `pc`: the program counter, plus `<symbol+0xoff>` when you pass `--elf program.elf` and it has a `.symtab` (stripped ELFs print the bare address).
- `insn`: the raw opcode and the decoder's instruction in GNU/LLVM-style AArch64 assembly (`movz w0, #0x1`). Unsupported decoder variants retain their `Debug` form so diagnostics never hide a newly added instruction.
- one line per register (`x0`..`x30`, `sp`, `v0`..`v31`, `nzcv`, `fpsr`, `fpcr`) whose recorded change differs, expected and actual side by side. `(unchanged)` means that side did not write the register in this step.
- a `split` line under `nzcv`, `fpsr` or `fpcr` that decodes the flags (`nZCv`; `IOC|IXC`; `RMode=RP DN|FZ`).

Real output (`tests/diverge_smoke.rs`, `trace_diff_readout_names_step_symbol_instruction_and_registers`; the pcs and opcodes are `_start` of `tests/linux-elf/bin/basic_math.elf`, and the second trace is perturbed in step 2):

```text
first divergence at step 2 at pc 0x0000000000210148: register x0: expected 0x0000000000000001 (interpreter), actual 0x0000000000000002 (tier3)
  step     2
  pc       0x0000000000210148 <_start+0xc>
  insn     0x52800020 movz w0, #0x1
  x0       expected 0x0000000000000001 | actual 0x0000000000000002
  nzcv     expected (unchanged) | actual 0x60000000
           split    expected (unchanged) | actual nZCv
  fpcr     expected (unchanged) | actual 0x03400000
           split    expected (unchanged) | actual RMode=RP DN|FZ
```

With `--json`, the existing fields are unchanged. Passing `--elf` adds one `readout` object (`symbol_expected`, `symbol_actual`, `insn_expected`, `insn_actual`, `reg_diffs`); without `--elf` the JSON is byte-for-byte what it was.

Limits: traces record only the registers each instruction changed, so a register that neither side wrote cannot appear. Pass `--elf` with the same ELF the traces were recorded from. `file:line` is not shown: reading `.debug_line` is a follow-up.
