# Status (live)

Last updated: 6 Dec 2026, 14:40 SAST (Africa/Johannesburg).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Shipped work is recorded by merged PRs, the [CHANGELOG](CHANGELOG.md) and releases; run `scripts/done.sh <keyword>` before starting anything so you do not redo it. Agents work through **Next up** with the operating loop in [AGENTS.md](AGENTS.md).

## Next up

Take the user's task, or else the top item. Remove it when its PR merges. Items marked **owner** wait for the owner, so skip them. Each item below names its check: finish it by running that check and quoting the result.

1. **Vector FP on x86 hosts.** The 2-lane vector FP paths in `src/cpu/simd.rs` may rely on the host being AArch64 for the default NaN (unverified; x86 CI passes today). Check: run the two-quiet-NaN cases on `ubuntu-latest` and on the arm runner and quote both; any difference is a bug to fix.
2. **Instruction-count gating.** The count is architectural and the same on every host; add a gate (fail when a test's count grows past a stored budget) to `cargo-test` and the Action. Check: the same program gives the same count on x86 and arm hosts, and a regression fails the run.
3. **Sail-ARM oracle.** Arm's BSD-licensed Sail model as an independent single-instruction reference, run at several vector lengths (the runners are VL=128 only). Unverified: whether the model can be driven one instruction at a time. Check: a prototype comparing 1,000 SVE words, mismatches reported exactly.
4. **Real crates 8 to about 30**, and a seeded thread scheduler (green threads on one host thread today). Check: `docs/REAL_CRATES.md` lists the crates with native-reference run ids.
5. **More of the emulator against real hardware.** The comparison against real hardware (the `ubuntu-24.04-arm` runner, Neoverse-N2) covers TestFloat, the single-instruction fuzzer (Advanced SIMD and scalar FP), the SVE permutes and the SVE conversions. Next: widen the fuzzer past Advanced SIMD and scalar FP (loads and stores, branches, atomics, integer scalar; about 11% of fuzzed words still hit unimplemented classes). Check: a dispatched hardware run whose log you quote; any mismatch is reported exactly, never filtered out.
6. **Re-run the QEMU-referenced results against hardware.** `docs/DETAILS.md` rows for Csmith, YARPGen, `gcc.c-torture`, CompCert, MicroPython, Shewchuk and the FMA NaN cases say "scripts not committed". Commit the scripts (or pinned harness entries in `differential.json`) so they can run on the arm runner with a native reference, then run them. Check: the DETAILS row names a hardware run id.
7. **SVE and SVE2 ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648)).** PRs 1 to 5 are spec-derived, not hardware-compared: extend `docs/verify/sve-kat/sve_kat.c` to cover them as was done for the permutes and conversions. `AT_HWCAP` does not advertise SVE yet. Check: `sve-kat` run on the arm runner, every engine byte-identical to the native output.
8. Cleanup sweep, in small PRs: stale code, dead docs, flaky tests. `docs/verify/linux-elf/PROGRAMS.md` still says 18 programs; that is good-first issue [#689](https://github.com/hffgzktbcc-blip/ounce-core/issues/689), left for outside contributors.

## In flight

| Work | Owner | State (6 Dec 2026) |
|---|---|---|
| [#862](https://github.com/hffgzktbcc-blip/ounce-core/pull/862) SVE permutes and the `sve-kat` hardware test | agent | CI green; held for the v1.0.0 tag |
| [#863](https://github.com/hffgzktbcc-blip/ounce-core/pull/863) MMU last-page cache | agent | CI green; held for the v1.0.0 tag |
| [#866](https://github.com/hffgzktbcc-blip/ounce-core/pull/866) SVE conversions, compared with hardware (run 47540521129) | agent | stacked on #862, so no CI until #862 merges; held for the v1.0.0 tag |
| [#868](https://github.com/hffgzktbcc-blip/ounce-core/pull/868) `stepcheck`, whole-program step comparison with hardware | agent | CI green; held for the v1.0.0 tag |
| [#871](https://github.com/hffgzktbcc-blip/ounce-core/pull/871) fuzzer load/store and SVE-predicate coverage | agent | CI green; held for the v1.0.0 tag. TestFloat flush-to-zero runs 47623084922 (arm) and 47623086331 (macos) are in progress |
| [#879](https://github.com/hffgzktbcc-blip/ounce-core/pull/879) `ounce-core cargo-test` and `run-elf --inherit-env`/`--host-cwd` | agent | CI green; held for the v1.0.0 tag. Checked on x86-64 only; macOS and the arm runner not tried |

## Decisions waiting on the owner

- **Leftover branch.** Delete `tmp-cargotest-hw` (a push-triggered scratch branch for the cargo-test hardware run, no PR); the agent proxy refuses ref deletes.
- **`cargo-test` budget.** The wrapper's default is 1e11 instructions (run-elf's own default stays 2e9). Change it only if you want a different number.

- **v1.0.0 tag (planned Mon 7 Dec).** `main` is bumped to 1.0.0. Agents hold code PRs (#862, #863, #866 and any later ones) until you have pushed the tag, so the tag is cut from the tested head. Say "merge now" to release them earlier.
- **PR body footer.** A "Generated by Claude Code" footer is added on the GitHub side to PR bodies the cloud agent creates or edits (#711–#718); the agent cannot remove it. Remove it by hand in the GitHub UI if wanted.
- **[#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)** (progressive v1.0 contract freeze): **Stage 1 is frozen** (4 Dec 2026 — 19-key `ounce.run.v1` with `insns_counted` confirmed and 7 dead Switch keys removed, `--report-json`, reachable `stop_kind` -> `exit_code`, `diverge`/`trace-diff` `0`/`1`/`2`) and **Stage 2 is frozen** (5 Dec 2026 — core `run-elf` CLI flags and cleaned-up `src/lib.rs` API; `ounce.trace.v1` remains unfrozen pending a second active consumer). **Stage 3** (`v1.0.0` prepared on `main` in [#860](https://github.com/hffgzktbcc-blip/ounce-core/pull/860)) is ready for the owner to push the `v1.0.0` git tag (scheduled Monday 7 Dec 2026). (#483 provenance/legal closure was closed on 3 Dec 2026 with owner approval; only the GitHub Support ticket for `refs/pull/1/head` remains external. #357 community growth scoreboard was retired, 5 extra topics were added to reach 20, stale remote branches were pruned, and macOS `--cpu=native` was added on 3 Dec 2026.)

