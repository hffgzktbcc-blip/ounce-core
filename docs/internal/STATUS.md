# Status (live)

Last updated: 10 Dec 2026 (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](../../AGENTS.md). [docs/PLAN.md](../PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](../../CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it.

CI runs `python3 scripts/check_status.py`, which fails when this page lists as waiting something the repository already has. Every item below ends in a hidden `done-if` comment naming what would exist once it is built (forms are described in [the script](../../scripts/check_status.py)); an in-flight row naming a PR fails once that PR is in the history. It reads text, so it cannot catch work built under a different name, items marked `done-if: none`, or work that was never listed.

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Sail-ARM oracle.** Arm's BSD-licensed Sail model as an independent single-instruction reference, run at several vector lengths (the runners are VL=128 only). Unverified: whether the model can be driven one instruction at a time. Check: a prototype comparing 1,000 SVE words, mismatches reported exactly. <!-- done-if: exists tools/sail* -->
2. **Real crates 8 to about 30**, and a seeded thread scheduler (green threads on one host thread today). Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids. <!-- done-if: none crate count and scheduler seeding have no fixed marker yet -->
3. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, a Neoverse-N2 or V3) covers TestFloat, the single-instruction fuzzer (Advanced SIMD, scalar FP, and the `mem`, `int`, `atomic`, `branch` and `sve` families), the SVE permutes and the SVE conversions. Integer scalar words (`--family int`) matched on Neoverse-N2 and Apple M3 (68,929 words each, 0 mismatches); `SMULH`/`UMULH` with `Ra` not 31 run on the M3 and Neoverse-N2 (20,000 words each, 0 refused) and now run in the emulator too, 0 mismatches on all three engines. Atomics (`--family atomic`: `LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) matched on the M3 and Neoverse-N2 after one emulator fix (an atomic crossing a 16-byte block now faults). Conditional branches (`--family branch`: `B.cond`, `CBZ`, `CBNZ`, `TBZ`, `TBNZ`, `B`; taken or not compared) matched with 0 differences on the M3 and Neoverse-N2 (81,288 words each, seed 20261209); `BL` and register branches are not covered (the host's addresses are not the emulator's). Next: exclusives are still skipped, and `SMULH`/`UMULH` with `Ra` not 31 needs a decision. Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out. <!-- done-if: none exclusives and SMULH/UMULH Ra!=31 are still open; a hardware run has to show them -->
4. **Re-run the QEMU-referenced results against hardware.** `docs/DETAILS.md` rows for Csmith, YARPGen, `gcc.c-torture`, CompCert, MicroPython and Shewchuk say "scripts not committed" (the FMA NaN-priority row is done: the committed `fma-nan-kat` harness ran against a native Apple M3 host build on 12 Dec and on the Neoverse-V3 arm runner, run 48942031088; interpreter, Tier-3 and Tier-4 byte-identical, 40,704 cases). Commit the scripts (or pinned harness entries in `differential.json`) so they can run on the arm runner with a native reference, then run them. Check: the DETAILS row names a hardware run id. <!-- done-if: lacks docs/DETAILS.md Csmith.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md gcc\.c-torture.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md MicroPython.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md Shewchuk.*scripts not committed -->
5. **SVE and SVE2 ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648)).** PRs 1 to 8 are merged; [docs/LIMITS.md](../LIMITS.md) lists what runs. PRs 1 to 5 are spec-derived, and apart from the contiguous `LD1`/`ST1` pairs that PR 8 added to `docs/verify/sve-kat/sve_kat.c`, that test does not cover them: extend it as was done for the permutes and conversions. `AT_HWCAP` does not advertise SVE yet. Check: `sve-kat` run on the arm runner, every engine byte-identical to the native output. <!-- done-if: has docs/verify/sve-kat/sve_kat.c whilel[ot] --> <!-- done-if: has src/linux/elf.rs HWCAP_SVE -->
6. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. <!-- done-if: none open-ended -->

## In flight

None.

## Decisions waiting on the owner

- **Leftover branch.** Delete `tmp-cargotest-hw` (a push-triggered scratch branch for the cargo-test hardware run, no PR); the agent proxy refuses ref deletes. <!-- done-if: none branches on GitHub are not visible to the check -->
