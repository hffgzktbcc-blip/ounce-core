# Status (live)

Last updated: 9 Dec 2026 (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it.

CI runs `python3 scripts/check_status.py`, which fails when this page lists as waiting something the repository already has. Every item below ends in a hidden `done-if` comment naming what would exist once it is built (forms are described in [the script](scripts/check_status.py)); an in-flight row naming a PR fails once that PR is in the history. It reads text, so it cannot catch work built under a different name, items marked `done-if: none`, or work that was never listed.

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Vector FP on x86 hosts.** The 2-lane vector FP paths in `src/cpu/simd.rs` may rely on the host being AArch64 for the default NaN (unverified; x86 CI passes today). Check: run the two-quiet-NaN cases on `ubuntu-latest` and on the arm runner and quote both; any difference is a bug to fix. <!-- done-if: none only a run on both runners can show it -->
2. **Instruction-count gating for users.** CI already fails when this repository's own workloads go over their stored budgets ([docs/INSN_BUDGETS.md](docs/INSN_BUDGETS.md)); `cargo-test` and the Action have no such gate. Check: the same program gives the same count on x86 and arm hosts, and a regression fails the run. <!-- done-if: has action.yml insn.budgets --> <!-- done-if: has src/cargo_test.rs insn.budgets -->
3. **Sail-ARM oracle.** Arm's BSD-licensed Sail model as an independent single-instruction reference, run at several vector lengths (the runners are VL=128 only). Unverified: whether the model can be driven one instruction at a time. Check: a prototype comparing 1,000 SVE words, mismatches reported exactly. <!-- done-if: exists tools/sail* -->
4. **Real crates 8 to about 30**, and a seeded thread scheduler (green threads on one host thread today). Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids. <!-- done-if: none crate count and scheduler seeding have no fixed marker yet -->
5. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, Neoverse-N2) covers TestFloat, the single-instruction fuzzer (Advanced SIMD, scalar FP, and the `mem`, `int` and `sve` families), the SVE permutes and the SVE conversions. Integer scalar words (`--family int`) matched on Neoverse-N2 and Apple M3 (68,929 words each, 0 mismatches); the emulator does not run `SMULH`/`UMULH` with `Ra` not 31, which the M3 does. Atomics (`--family atomic`: `LD<op>`, `ST<op>`, `SWP`, `CAS`, `CASP`) matched on the M3 and Neoverse-N2 after one emulator fix (an atomic crossing a 16-byte block now faults). Next: widen the fuzzer to branches; exclusives are still skipped. Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out. <!-- done-if: none branches are not fuzzed yet; a hardware run has to show it -->
6. **Re-run the QEMU-referenced results against hardware.** `docs/DETAILS.md` rows for Csmith, YARPGen, `gcc.c-torture`, CompCert, MicroPython, Shewchuk and the FMA NaN cases say "scripts not committed". Commit the scripts (or pinned harness entries in `differential.json`) so they can run on the arm runner with a native reference, then run them. Check: the DETAILS row names a hardware run id. <!-- done-if: lacks docs/DETAILS.md Csmith.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md gcc\.c-torture.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md MicroPython.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md Shewchuk.*scripts not committed --> <!-- done-if: lacks docs/DETAILS.md FMA NaN-priority.*scripts not committed -->
7. **SVE and SVE2 ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648)).** PRs 1 to 8 are merged; [docs/LIMITS.md](docs/LIMITS.md) lists what runs. PRs 1 to 5 are spec-derived, and apart from the contiguous `LD1`/`ST1` pairs that PR 8 added to `docs/verify/sve-kat/sve_kat.c`, that test does not cover them: extend it as was done for the permutes and conversions. `AT_HWCAP` does not advertise SVE yet. Check: `sve-kat` run on the arm runner, every engine byte-identical to the native output. <!-- done-if: has docs/verify/sve-kat/sve_kat.c whilel[ot] --> <!-- done-if: has src/linux/elf.rs HWCAP_SVE -->
8. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. <!-- done-if: none open-ended -->

## In flight

None.

## Decisions waiting on the owner

- **Leftover branch.** Delete `tmp-cargotest-hw` (a push-triggered scratch branch for the cargo-test hardware run, no PR); the agent proxy refuses ref deletes. <!-- done-if: none branches on GitHub are not visible to the check -->
- **PR body footer.** A "Generated by Claude Code" footer is added on the GitHub side to PR bodies the cloud agent creates or edits (#711–#718); the agent cannot remove it. Remove it by hand in the GitHub UI if wanted. <!-- done-if: none PR bodies are on GitHub, not in the repository -->
