# Status (live)

Last updated: 16 Dec 2026 (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](../../AGENTS.md). [docs/PLAN.md](../PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](../../CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it.

CI runs `python3 scripts/check_status.py`, which fails when this page lists as waiting something the repository already has. Every item below ends in a hidden `done-if` comment naming what would exist once it is built (forms are described in [the script](../../scripts/check_status.py)); an in-flight row naming a PR fails once that PR is in the history. It reads text, so it cannot catch work built under a different name, items marked `done-if: none`, or work that was never listed.

## Science track (current priority)

Paper receipts are the focus: the science receipt product is Assay (sibling repo, its own identity); a paper, thesis or hypothesis goes in, its numbers are checked against real data (and real AArch64 hardware through this emulator when needed), and an honest receipt comes out ([docs/paper-receipts/](../paper-receipts/)). Per the owner's 11 Dec priority, pause unrequested CPU/Linux features unless a paper receipt needs them. Never write "proof": a Machine Check (execution) and a Science Check (numbers) are always reported separately, and `could_not_check` is never green.

Benchmarking rules (settled 12 Dec):
- Correctness needs an outside oracle: real AArch64 hardware first (`ubuntu-24.04-arm` runners, already used by several workflows), QEMU second. Engine agreement is regression evidence only - the engines share one decoder.
- QEMU and native hardware are oracles and context, never a competitor to beat.
- `scripts/bench/vs_qemu.sh` must not silently use the interpreter as its parity reference when neither native nor QEMU is available; fail or label that run as self-comparison.
- Performance claims need an interleaved A/B against native or QEMU with a decision rule agreed beforehand; regressions use `scripts/insn_budgets.py` counts (interpreter and Tier-3 exact; Tier-4 is non-deterministic and checked against its own budget only — see docs/LIMITS.md "Tier-4 instruction counts are not deterministic").
- Science checks compare against the field's trusted tools and certified data (for example NIST StRD for statistics, R/JASP, Stan, NumPy/SciPy, Astropy). Matching a reference never "validates" a tool or a theory.

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Sail-ARM oracle, next steps.** [tools/sail-oracle](../../tools/sail-oracle/README.md) runs Arm's Sail model behind the SVE fuzzer at VL=128. Against real chips (Neoverse-V3 and N2, 5,000 words each, runs 49152438909 and 49152442077) every word both ran was identical; they differ on which words are UNDEFINED (301 the model runs and the chips refuse, 2 the V3 runs and the model refuses). Open: configure the model to match the chip's feature set; work through the SVE words the chip runs and the emulator does not (828 and 844 in 5,000); longer vector lengths, which the emulator does not model yet. Check: a quoted run log naming the reference; any mismatch is reported exactly. <!-- done-if: none follow-ups to the first prototype have no fixed marker -->
2. **Real crates 8 to about 30**, and a seeded thread scheduler (green threads on one host thread today). Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids. <!-- done-if: none crate count and scheduler seeding have no fixed marker yet -->
3. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, a Neoverse-N2 or V3) covers TestFloat, the single-instruction fuzzer (Advanced SIMD, scalar FP, and the `mem`, `int`, `atomic`, `branch` and `sve` families), the SVE permutes and the SVE conversions. Integer scalar words (`--family int`) matched on Neoverse-N2 and Apple M3 (68,929 words each, 0 mismatches); `SMULH`/`UMULH` with `Ra` not 31 run on the M3 and Neoverse-N2 (20,000 words each, 0 refused) and now run in the emulator too, 0 mismatches on all three engines. Atomics (`--family atomic`: `LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) matched on the M3 and Neoverse-N2 after one emulator fix (an atomic crossing a 16-byte block now faults). Conditional branches (`--family branch`: `B.cond`, `CBZ`, `CBNZ`, `TBZ`, `TBNZ`, `B`; taken or not compared) matched with 0 differences on the M3 and Neoverse-N2 (81,288 words each, seed 20261209); `BL` and register branches are not covered (the host's addresses are not the emulator's). Load/store-exclusives (`--family excl`: loads, and stores that must fail) matched on the M3 and Neoverse-N2 after one emulator fix (a failing store-exclusive now faults on a page it cannot write). Not covered: a store-exclusive that succeeds, which needs two instructions. Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out. <!-- done-if: none open-ended; a successful store-exclusive is not single-instruction testable -->
4. **Re-run the QEMU-referenced results against hardware.** The `gcc.c-torture/execute` half is done: the pinned 100-test manifest run by `scripts/verify/external_scoreboards.sh gcc-torture` matched native AArch64 Linux on the arm runner (run 48951062112: 196/196 runnable tests on interpreter, Tier-3 and Tier-4, 0 mismatches, 4 BUILD_FAIL) and `docs/DETAILS.md` names the run. CompCert `test/c` (`external_scoreboards.sh compcert-c`, run 49155253494: 72/72 builds matched on each engine) and MicroPython `tests/basics` (run 49227118035: 576/576 on each engine) are done too. Csmith is done too (`external_scoreboards.sh csmith`, run 49804272234: 279/300 compared, 0 mismatches, 21 native timeouts). Remaining: YARPGen, which `docs/DETAILS.md` still marks "scripts not committed". Add a pinned `yarpgen` suite to the same script, run it on the arm runner against the native reference, and name the run in the DETAILS row. Check: the DETAILS row names a hardware run id for YARPGen. <!-- done-if: lacks docs/DETAILS.md YARPGen: no, scripts not committed -->
6. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. <!-- done-if: none open-ended -->

## In flight

- **Feature freeze (owner decision, 16 Dec 2026):** no new features merge until #1092 closes | bug fixes, tests for existing behaviour, docs and CI fixes only. <!-- done-if: none a freeze is a rule, not a file; remove this row when the multi-process issue closes -->

## Decisions waiting on the owner

None.
