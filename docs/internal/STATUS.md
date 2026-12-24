# Status (live)

Last updated: 24 Dec 2026 (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](../../AGENTS.md). [docs/PLAN.md](../PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](../../CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it.

CI runs `python3 scripts/check_status.py`, which fails when this page lists as waiting something the repository already has. Every item below ends in a hidden `done-if` comment naming what would exist once it is built (forms are described in [the script](../../scripts/check_status.py)); an in-flight row naming a PR fails once that PR is in the history. It reads text, so it cannot catch work built under a different name, items marked `done-if: none`, or work that was never listed.

## Science track

The science track focuses on paper receipts: the science receipt product is Assay (sibling repo, its own identity); a paper, thesis or hypothesis goes in, its numbers are checked against real data (and real AArch64 hardware through this emulator when needed), and an honest receipt comes out ([docs/science/paper-receipts/](../science/paper-receipts/)). The owner's 24 Dec direction is to complete the big items under Next up (this replaces the 11 Dec pause on unrequested CPU/Linux features). Never write "proof": a Machine Check (execution) and a Science Check (numbers) are always reported separately, and `could_not_check` is never green.

Benchmarking rules (settled 12 Dec):
- Correctness needs an outside oracle: real AArch64 hardware first (`ubuntu-24.04-arm` runners, already used by several workflows), QEMU second. Engine agreement is regression evidence only - the engines share one decoder.
- QEMU and native hardware are oracles and context, never a competitor to beat.
- `scripts/bench/vs_qemu.sh` must not silently use the interpreter as its parity reference when neither native nor QEMU is available; fail or label that run as self-comparison.
- Performance claims need an interleaved A/B against native or QEMU with a decision rule agreed beforehand; regressions use `scripts/insn_budgets.py` counts (interpreter and Tier-3 exact; Tier-4 is non-deterministic and checked against its own budget only — see docs/LIMITS.md "Tier-4 instruction counts are not deterministic").
- Science checks compare against the field's trusted tools and certified data (for example NIST StRD for statistics, R/JASP, Stan, NumPy/SciPy, Astropy). Matching a reference never "validates" a tool or a theory.

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Sail-ARM oracle, next steps.** [tools/sail-oracle](../../tools/sail-oracle/README.md) runs Arm's Sail model behind the SVE fuzzer at VL=128. Against real chips (Neoverse-V3 and N2, 5,000 words each, runs 49152438909 and 49152442077) every word both ran was identical; they differ on which words are UNDEFINED (301 the model runs and the chips refuse, 2 the V3 runs and the model refuses). Open: configure the model to match the chip's feature set; work through the SVE words the chip runs and the emulator does not (828 and 844 in 5,000); longer vector lengths, which the emulator does not model yet. Check: a quoted run log naming the reference; any mismatch is reported exactly. <!-- done-if: none follow-ups to the first prototype have no fixed marker -->
2. **Real crates 24 to about 30.** `docs/REAL_CRATES.md` lists twenty-four verified crates today (twelve original, twelve added 24 Dec 2026 on `x86_64` Linux vs native `x86_64` and `qemu-aarch64` 8.2.2; not yet rerun on `ubuntu-24.04-arm`). The seeded thread scheduler first slice shipped (`run-elf --seed=N`, #1545) and the Armv8-A litmus suite shipped (#1588); later slices of #1096 stay open. Follow-up: `once_cell` 1.21.4 `it` test exited 73 with 682 threads waiting in futex. Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids. <!-- done-if: none crate count and scheduler seeding have no fixed marker yet -->
3. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, a Neoverse-N2 or V3) covers TestFloat, the single-instruction fuzzer (Advanced SIMD, scalar FP, and the `mem`, `int`, `atomic`, `branch` and `sve` families), the SVE permutes and the SVE conversions. Integer scalar words (`--family int`) matched on Neoverse-N2 and Apple M3 (68,929 words each, 0 mismatches); `SMULH`/`UMULH` with `Ra` not 31 run on the M3 and Neoverse-N2 (20,000 words each, 0 refused) and now run in the emulator too, 0 mismatches on all three engines. Atomics (`--family atomic`: `LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) matched on the M3 and Neoverse-N2 after one emulator fix (an atomic crossing a 16-byte block now faults). Conditional branches (`--family branch`: `B.cond`, `CBZ`, `CBNZ`, `TBZ`, `TBNZ`, `B`; taken or not compared) matched with 0 differences on the M3 and Neoverse-N2 (81,288 words each, seed 20261209); `BL` and register branches are not covered (the host's addresses are not the emulator's). Load/store-exclusives (`--family excl`: loads, and stores that must fail) matched on the M3 and Neoverse-N2 after one emulator fix (a failing store-exclusive now faults on a page it cannot write). Not covered: a store-exclusive that succeeds, which needs two instructions. Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out. <!-- done-if: none open-ended; a successful store-exclusive is not single-instruction testable -->
4. **Tier-4 coverage, [#1089](https://github.com/hffgzktbcc-blip/ounce-core/issues/1089) M1-M4.** The rest of M1 (`CLZ`, `CLS`, `ADCS`, `SBCS`), vector loads, stores and ALU classes, atomics and exclusives, then rerun the #759 numbers. Check: differential tests on all three engines and the fallback histogram. <!-- done-if: none several instruction classes; no single marker -->
5. **Threads and signals, [#1091](https://github.com/hffgzktbcc-blip/ounce-core/issues/1091) M4-M6.** PI futexes, robust lists, private/shared keys. Also still open: `rt_sigtimedwait`/`sigwaitinfo`, `signalfd`, `SIGSTOP`/`SIGCONT` (the issue's 24 Dec progress comment calls these M4, unlike the issue body's numbering). Check: a C test per feature with output recorded on real arm64 Linux. <!-- done-if: none three features; no single marker -->
6. **Host-parallel threads, [#1096](https://github.com/hffgzktbcc-blip/ounce-core/issues/1096) M2-M5.** Opt-in; the default stays deterministic and any `unsafe` goes in a separate crate. Starts after the futex and atomics work; ask on the issue first. Check: litmus results compared with real Arm hardware. <!-- done-if: none design not settled, no marker yet -->
7. **SVE vector lengths above 128 bits, [#1090](https://github.com/hffgzktbcc-blip/ounce-core/issues/1090) M0-M5.** VL as state first, then VL 256, FFR and first-fault loads, gather/scatter, `prctl` and signal frames. Check: results against a recorded reference. <!-- done-if: none several milestones; no single marker -->
8. **Windows on Arm and Intel Mac, [#1097](https://github.com/hffgzktbcc-blip/ounce-core/issues/1097) M1-M5.** Builds and CI first, then Tier-4 and a release archive; native execution (M4-M5) comes after Tier-4 is measured on Windows on Arm. Check: a green CI job per added host. <!-- done-if: none needs hosts and release work; no single marker -->
9. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. <!-- done-if: none open-ended -->

## In flight

None.

## Decisions waiting on the owner

None.
