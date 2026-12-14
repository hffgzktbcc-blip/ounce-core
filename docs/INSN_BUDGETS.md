# Instruction budgets

Issue #479. CI catches performance regressions by counting guest instructions, not by timing. Wall time on shared
runners varies too much to fail a build on. The number of guest instructions a fixed program executes does not vary
on the interpreter or Tier-3 (both count every instruction exactly). Tier-4's count **does vary between runs**:
its JIT recompiler compiles blocks natively after a hotness threshold, and block compilation timing depends on JIT
warm-up, so two runs of the same binary can produce different `insns_executed` counts. See docs/LIMITS.md
"Tier-4 instruction counts are not deterministic".

## What is checked

[`tests/insn-budgets.json`](../tests/insn-budgets.json) lists the workloads: three Linux ELF fixtures from
`tests/linux-elf/bin/` (`clock`, `guarded_memory`, `memory`). Each one stops by itself. The 11 Switch homebrew NRO
fixtures that were also measured until 2026-11-29 were removed with the Switch runtime.

[`scripts/insn_budgets.py`](../scripts/insn_budgets.py) runs every workload with `--deterministic --report-json` on
the interpreter and on Tier-3. It reads `insns_executed` from each `ounce.run.v1` report. The check fails when a
workload:

- **goes over its budget.** The budget is the recorded baseline plus 2% (at least one instruction).
- **stops in a different way than recorded**, for example `memory_fault` instead of `clean_exit`. A count from a run
  that stopped early cannot be compared.
- **counts differently on the two tiers.** Every tier must execute, and count, the same guest instructions.
- **has a fixture whose SHA-256 changed.** A rebuilt fixture runs different code, so it needs a new baseline.
- **does not stop within 300 s.**

Wall time is printed in the table for information only. A count below the baseline passes, with a notice.

The Runtime job in `ci.yml` runs the check on Linux, macOS and Windows. Its table goes to the job summary. A
negative control then lowers one budget below its count and requires the check to fail. `scripts/test_insn_budgets.py`
covers every failure path with a fake binary. It also confirms that the committed file still matches the committed
fixtures.

## Why the counts are stable

`--deterministic` runs the guest on a fixed clock in `run-elf`:

- each successful clock read advances guest time by 1 ms, and the CPU-time clocks count one nanosecond per retired
  instruction;
- a sleeping guest skips ahead instead of waiting;
- the date is fixed;
- guest threads switch at fixed instruction counts (every 20,000 instructions, or when one blocks), so the schedule
  is the same on every run.

Before #479 the Switch runtime kept the host clock: its `input.nro` fixture gave 7,602 or 8,207 instructions
depending on host timing, and 7,602 on every run once the clock was fixed.

**Tier-4 caveat:** Tier-4's JIT recompiler does not count deterministically. Blocks are compiled to host code
after a hotness threshold, and when `MAX_TRANSLATIONS` is reached every translation is freed and the hot counters
reset. Block compilation timing varies between runs, so Tier-4's `insns_executed` can differ by thousands of
instructions on the same binary. `scripts/insn_budgets.py` excludes Tier-4 from the exact cross-tier comparison
and checks it against its own `tier4_budget` only.

## Using it

```sh
cargo build --release
python3 scripts/insn_budgets.py                  # check all workloads
python3 scripts/insn_budgets.py --only elf/clock
python3 scripts/insn_budgets.py --update         # record the current counts as baselines
```

Only run `--update` when a count change is intended, and say why in the pull request. The diff of
`tests/insn-budgets.json` shows the change for each workload. `--update` refuses to record when tiers disagree or a
run fails.

## What it catches, and what it does not

These counts move when the emulator changes what the same guest program does. Examples:

- a scheduler change that leaves a thread spinning longer;
- a system call result that sends the C library down a slower path or into a retry.

As a check, the preemption interval was once raised from 20,000 to 100,000 instructions, locally only. The Switch
runtime's `nro/threads` fixture went from 62,912 to 143,388 instructions (+127.9%), and the check failed with that
message. None of the current ELF workloads starts a thread, so a scheduler change is not covered today.

The counts do not measure host speed. A slower interpreter or JIT that executes the same guest instructions passes.
Throughput measurements, which need a quiet machine, are in [verify/perf-hot-paths/](verify/perf-hot-paths/README.md).
The workloads are small programs, so a regression that only shows up in a large program can pass.
