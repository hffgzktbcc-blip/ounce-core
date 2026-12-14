# Status (live)

Last updated: 12 Dec 2026 (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](../../AGENTS.md). [docs/PLAN.md](../PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](../../CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it.

CI runs `python3 scripts/check_status.py`, which fails when this page lists as waiting something the repository already has. Every item below ends in a hidden `done-if` comment naming what would exist once it is built (forms are described in [the script](../../scripts/check_status.py)); an in-flight row naming a PR fails once that PR is in the history. It reads text, so it cannot catch work built under a different name, items marked `done-if: none`, or work that was never listed.

## Science track (current priority)

Paper receipts are the focus: a paper, thesis or hypothesis goes in, its numbers are checked against real data and real AArch64 hardware, and an honest receipt comes out ([docs/paper-receipts/](../paper-receipts/)). Per the owner's 11 Dec priority, pause unrequested CPU/Linux features unless a paper receipt needs them. Never write "proof": a Machine Check (execution) and a Science Check (numbers) are always reported separately, and `could_not_check` is never green.

Benchmarking rules (settled 12 Dec):
- Correctness needs an outside oracle: real AArch64 hardware first (`ubuntu-24.04-arm` runners, already used by several workflows), QEMU second. Engine agreement is regression evidence only - the engines share one decoder.
- QEMU and native hardware are oracles and context, never a competitor to beat.
- `scripts/bench/vs_qemu.sh` must not silently use the interpreter as its parity reference when neither native nor QEMU is available; fail or label that run as self-comparison.
- Performance claims need an interleaved A/B against native or QEMU with a decision rule agreed beforehand; regressions use `scripts/insn_budgets.py` counts (interpreter and Tier-3 exact; Tier-4 is non-deterministic and checked against its own budget only — see docs/LIMITS.md "Tier-4 instruction counts are not deterministic").
- Science checks compare against the field's trusted tools and certified data (for example NIST StRD for statistics, R/JASP, Stan, NumPy/SciPy, Astropy). Matching a reference never "validates" a tool or a theory.

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Sail-ARM oracle.** Arm's BSD-licensed Sail model as an independent single-instruction reference, run at several vector lengths (the runners are VL=128 only). Source inspection at upstream `329d5009fe33afcf6fa2cda0e52c1c1ed3d8a1d8` found the required entry points and controls: `arm-v9.4-a/src/elfmain.sail` defines `step_model()` as one `__TopLevel()` plus `__CycleEnd()`, `src/fetch.sail` defines `ExecuteA64(instr)` and the single-fetch `__InstructionExecute()`, and `src/map_clauses.sail` handles `SVE.ScalableVectorExtension.veclen` and `ZCR_EL3.LEN`. A generated C snapshot is committed under `arm-v9.4-a/snapshots/c` (Sail 0.17.1). This was source inspection only: no adapter, model execution or comparison has run here. Check: a prototype comparing 1,000 SVE words, mismatches reported exactly. <!-- done-if: exists tools/sail* -->
2. **Real crates 8 to about 30**, and a seeded thread scheduler (green threads on one host thread today). Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids. <!-- done-if: none crate count and scheduler seeding have no fixed marker yet -->
3. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, a Neoverse-N2 or V3) covers TestFloat, the single-instruction fuzzer (Advanced SIMD, scalar FP, and the `mem`, `int`, `atomic`, `branch` and `sve` families), the SVE permutes and the SVE conversions. Integer scalar words (`--family int`) matched on Neoverse-N2 and Apple M3 (68,929 words each, 0 mismatches); `SMULH`/`UMULH` with `Ra` not 31 run on the M3 and Neoverse-N2 (20,000 words each, 0 refused) and now run in the emulator too, 0 mismatches on all three engines. Atomics (`--family atomic`: `LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) matched on the M3 and Neoverse-N2 after one emulator fix (an atomic crossing a 16-byte block now faults). Conditional branches (`--family branch`: `B.cond`, `CBZ`, `CBNZ`, `TBZ`, `TBNZ`, `B`; taken or not compared) matched with 0 differences on the M3 and Neoverse-N2 (81,288 words each, seed 20261209); `BL` and register branches are not covered (the host's addresses are not the emulator's). Next: exclusives are still skipped, and `SMULH`/`UMULH` with `Ra` not 31 needs a decision. Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out. <!-- done-if: none exclusives and SMULH/UMULH Ra!=31 are still open; a hardware run has to show them -->
4. **Re-run the QEMU-referenced results against hardware.** The `gcc.c-torture/execute` half is done: the pinned 100-test manifest run by `scripts/verify/external_scoreboards.sh gcc-torture` matched native AArch64 Linux on the arm runner (run 48951062112: 196/196 runnable tests on interpreter, Tier-3 and Tier-4, 0 mismatches, 4 BUILD_FAIL) and `docs/DETAILS.md` names the run. Remaining: the `docs/DETAILS.md` rows for Csmith, YARPGen, CompCert and MicroPython say "scripts not committed". Commit the scripts (or pinned harness entries in `differential.json`) so they can run on the arm runner with a native reference, then run them. Check: the DETAILS row names a hardware run id. <!-- done-if: lacks docs/DETAILS.md Csmith.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md MicroPython.*scripts not committed -->
6. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. <!-- done-if: none open-ended -->

## In flight

None.

## Decisions waiting on the owner

- **Leftover branch.** Delete `tmp-cargotest-hw` (a push-triggered scratch branch for the cargo-test hardware run, no PR); the agent proxy refuses ref deletes. <!-- done-if: none branches on GitHub are not visible to the check -->
