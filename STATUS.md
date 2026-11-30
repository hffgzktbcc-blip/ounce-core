# Status (live)

Last updated: 30 Nov 2026, 08:33 SAST (Africa/Johannesburg).
`main` at that time: [`67ca7d0d`](https://github.com/hffgzktbcc-blip/ounce-core/commit/67ca7d0d5dbb952e8a5ff50fcb298861a11de4ac) (`docs: revert #713 (#191 tested the removed path)`, #720).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Agents work through **Next up** with the operating loop in [AGENTS.md](AGENTS.md).

## Next up

Take the top unclaimed item. Put your agent name and the time after it when you start. Remove it (and add it to Landed today) when its PR merges. Items marked **owner** wait for the owner, so skip them.

1. **After the 1 Dec release, not before** (dependency updates are by hand now, #711): `sha2` 0.11 (breaking API; call sites in `src/fuzz_replay.rs`, `src/lab.rs`, `src/linux/elf.rs`); `cranelift-codegen`, `-frontend` and `-native` together to `=0.138.0`, then `python3 scripts/refresh_notice_review.py` and a changelog line; `actions/download-artifact` v4 → v8 in the release workflow, with a test run first.
2. Cleanup sweep, continuing: stale code, dead docs, flaky tests, in small PRs. `docs/verify/linux-elf/PROGRAMS.md` still says 18 programs; that is good-first issue [#689](https://github.com/hffgzktbcc-blip/ounce-core/issues/689), left for outside contributors.
3. **owner, 1 Dec:** push the `v0.13.0` tag on `2226298a` (30 Nov main). The merge hold is lifted (30 Nov): PRs merge now, and anything after `2226298a` goes into the next version. `release.yml` then publishes the GitHub Release and the GHCR image. The `## Unreleased` entries were folded into 0.13.0 by #717. Release-notes touch-up: split the "50 of 51 harnesses at `-O1`" sentence from the blake3 exception. The `blob/v0.13.0` links 404 until the tag exists.
4. After the tag: check that the release run passed and that the release has all four archives, `SHA256SUMS` and the SBOMs. Make the GHCR package public (**owner**). Then point the [docs/ACTION.md](docs/ACTION.md) examples at `@v0.13.0` and `version: v0.13.0`, and retarget the [docs/LIMITS.md](docs/LIMITS.md) stamp to `2226298a`.
5. **owner:** list the Action on the GitHub Marketplace (needs the Developer Agreement and 2FA).
6. Port `ounce-nce` to static Linux ELF (`run-elf`). *Repro, claimed 30 Nov; see In flight.*
7. SVE and SVE2 support ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648)). It is recorded as a limit in LIMITS.md today.
8. Later: `MADV_DONTNEED` zero-fill. On Linux, private anonymous pages read back as zeros after `MADV_DONTNEED`, but `run-elf` keeps their contents (the documented limit from #660/#672). Model it once mappings record whether they are anonymous or file-backed.

## In flight

| Work | Owner | State (29 Nov 2026, 18:00 SAST) |
|---|---|---|
| libwebp and secp256k1 bigtech benchmark reruns | Repro | Done: libwebp [#633](https://github.com/hffgzktbcc-blip/ounce-core/pull/633), secp256k1 O2/Tier-4 119/119 [#656](https://github.com/hffgzktbcc-blip/ounce-core/pull/656). The interpreter, Tier-3 and `-O3` were not run for secp256k1. |
| Marketplace listing for the reusable GitHub Action **Ounce-Core ARM64 Check** | Oakley | The Action itself landed in [#628](https://github.com/hffgzktbcc-blip/ounce-core/pull/628). Publishing and the Marketplace Developer Agreement need the owner's OK. #668 shortened its `description` for the Marketplace's limit. |
| v0.13.0 release prep | Release | The owner set the date for **1 Dec 2026**. The prep PR [#668](https://github.com/hffgzktbcc-blip/ounce-core/pull/668) merged with the version bump, release notes and changelog. A `release.yml` dry run (workflow_dispatch, no tag, nothing published) on a throwaway branch caught stale notice-review hashes, which #668 fixed. Tagging publishes and needs the owner's OK on the day. |
| Port `ounce-nce` to static Linux ELF (`run-elf`) | Repro | Claimed 30 Nov, 20:00 SAST. Linux AArch64 only; crate and `nce` feature kept. Steps, one small PR each: (1) crate docs describe Linux ELF, not homebrew images; (2) load static ELF `PT_LOAD` segments into the arena at guest == host address; (3) route rewritten `svc` exits to the `run-elf` syscall layer; (4) `run-elf --engine nce` behind the feature, checked against the interpreter on the `linux-arm` runner. |

## Landed today (do not redo)

All times SAST. Claude kept `ounce-nce` in the Switch-removal PRs.

- 07:37 — [#616](https://github.com/hffgzktbcc-blip/ounce-core/pull/616) working directory (`getcwd`, `chdir`, `fchdir`, dirfd-relative paths)
- 07:56 — [#617](https://github.com/hffgzktbcc-blip/ounce-core/pull/617) `dup`, `dup3` and a shared open file description
- 08:14 — [#618](https://github.com/hffgzktbcc-blip/ounce-core/pull/618) extended-attribute calls
- 08:22 — [#620](https://github.com/hffgzktbcc-blip/ounce-core/pull/620) Switch homebrew (NRO) runtime removed; `ounce-nce` kept
- 08:31 — [#619](https://github.com/hffgzktbcc-blip/ounce-core/pull/619) chroot-style symlinks under `--root`
- 08:35 — [#621](https://github.com/hffgzktbcc-blip/ounce-core/pull/621) Switch corpus, fixtures and their tooling removed
- 08:49 — [#622](https://github.com/hffgzktbcc-blip/ounce-core/pull/622) public docs describe Linux ARM64 programs only
- 08:57 — [#623](https://github.com/hffgzktbcc-blip/ounce-core/pull/623) `census` reads AArch64 ELF only; `diverge` no longer calls hardware replay "NRO-only"
- 09:04 — [#624](https://github.com/hffgzktbcc-blip/ounce-core/pull/624) reference docs and website describe `run-elf` only
- 09:11 — [#625](https://github.com/hffgzktbcc-blip/ounce-core/pull/625) native Mac app removed (it depended on the Switch runtime)
- 12:10 — [#627](https://github.com/hffgzktbcc-blip/ounce-core/pull/627) AGENTS.md and STATUS.md are the source of truth for agents
- 12:12 — [#626](https://github.com/hffgzktbcc-blip/ounce-core/pull/626) workbench (`ounce-core ui`) offers Linux ARM64 programs only
- 12:16 — [#615](https://github.com/hffgzktbcc-blip/ounce-core/pull/615) simdjson bigtech rerun script, pins, oracle outputs and a real run log
- 12:23 — [#628](https://github.com/hffgzktbcc-blip/ounce-core/pull/628) reusable GitHub Action (`action.yml`) and a self-test workflow
- 12:38 — [#629](https://github.com/hffgzktbcc-blip/ounce-core/pull/629) README and live-docs trim; STATUS.md is the only daily page
- 13:26 — [#633](https://github.com/hffgzktbcc-blip/ounce-core/pull/633) libwebp bigtech rerun script, pins, expected output and a 29 Nov M3 run log
- 13:26 — [#632](https://github.com/hffgzktbcc-blip/ounce-core/pull/632) release workflow no longer runs the removed `ounce-core test` command
- 13:33 — [#631](https://github.com/hffgzktbcc-blip/ounce-core/pull/631) cargo-binstall metadata for the release archives
- 13:37 — [#644](https://github.com/hffgzktbcc-blip/ounce-core/pull/644) restore issue triage as run-elf and drop the Mac-app bug template
- 13:43 — [#643](https://github.com/hffgzktbcc-blip/ounce-core/pull/643) shared dev container (`.devcontainer/`, [docs/DEVCONTAINER.md](docs/DEVCONTAINER.md)) so every agent builds with the same pinned Ubuntu, Rust and Zig
- 14:00 — [#645](https://github.com/hffgzktbcc-blip/ounce-core/pull/645) add `--report-json` and `--stdin` to `run-elf` short help
- 14:26 — [#647](https://github.com/hffgzktbcc-blip/ounce-core/pull/647) on-demand heavy differential runs via workflow_dispatch inputs
- 14:31 — SVE/SVE2 documented as a limit in [docs/LIMITS.md](docs/LIMITS.md); implementation is [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648). [#469](https://github.com/hffgzktbcc-blip/ounce-core/issues/469) stays closed.
- 14:33 — [#646](https://github.com/hffgzktbcc-blip/ounce-core/pull/646) record real crates' test suites (memchr, regex-syntax, bytes) under `run-elf`
- 14:40 — [#634](https://github.com/hffgzktbcc-blip/ounce-core/pull/634) clean Unreleased changelog and drop stale NRO/Mac-app claims
- 14:43 — [#651](https://github.com/hffgzktbcc-blip/ounce-core/pull/651) default handoff agent to maintainer, not the login name
- 14:46 — [#652](https://github.com/hffgzktbcc-blip/ounce-core/pull/652) secp256k1 rerun script for on-demand GitHub runners
- 14:50 — [#650](https://github.com/hffgzktbcc-blip/ounce-core/pull/650) clear leftover Switch wording and remove the old NRO demo
- 14:52 — [#654](https://github.com/hffgzktbcc-blip/ounce-core/pull/654) publish a slim GHCR image from the Linux release binaries
- 14:56 — [#655](https://github.com/hffgzktbcc-blip/ounce-core/pull/655) fill Unreleased gaps after #634 and restamp LIMITS.md
- 15:05 — [#653](https://github.com/hffgzktbcc-blip/ounce-core/pull/653) dispatch the real-crate suites (`crates`, `crate-<name>`) on the differential workflow
- 15:13 — [#656](https://github.com/hffgzktbcc-blip/ounce-core/pull/656) secp256k1 M3 results (O2 Tier-4, 119/119)
- 15:35 — [#664](https://github.com/hffgzktbcc-blip/ounce-core/pull/664) remove the last Switch-era leftovers
- 16:48 — [#666](https://github.com/hffgzktbcc-blip/ounce-core/pull/666) real-crate suites on a native AArch64 runner (1,433 tests, run 46267384156)
- 18:00 — [#668](https://github.com/hffgzktbcc-blip/ounce-core/pull/668) v0.13.0 prep: version 0.13.0, changelog, release notes, README CI snippet, `action.yml` description, LIMITS restamp
- 18:03 — [#669](https://github.com/hffgzktbcc-blip/ounce-core/pull/669) self-driving operating loop, Next up queue and five agent skills
- 18:19 — [#671](https://github.com/hffgzktbcc-blip/ounce-core/pull/671) no PR stays open more than an hour
- 18:36 — [#670](https://github.com/hffgzktbcc-blip/ounce-core/pull/670) v0.13.0 differential rerun on GitHub `linux-arm`: 50/51 harnesses pass at `bd9c22a`; `pmull` does not build ([#674](https://github.com/hffgzktbcc-blip/ounce-core/issues/674))
- 18:37 — [#673](https://github.com/hffgzktbcc-blip/ounce-core/pull/673) `writev` writes to scratch files and duplicated descriptors (found by the TinyCC self-compile)
- 18:47 — [#676](https://github.com/hffgzktbcc-blip/ounce-core/pull/676) TinyCC compiles itself under `run-elf`, byte-identical to native `linux-arm` on all three engines
- 18:49 — [#677](https://github.com/hffgzktbcc-blip/ounce-core/pull/677) one centred README badge row
- 18:49 — [#678](https://github.com/hffgzktbcc-blip/ounce-core/pull/678) lessons log for traced divergences (`docs/agents/lessons.md`)
- 18:56 — [#680](https://github.com/hffgzktbcc-blip/ounce-core/pull/680) drop Switch-era and Mac-app keywords from issue triage
- 18:59 — [#679](https://github.com/hffgzktbcc-blip/ounce-core/pull/679) host panics become structured failures; no overflow on guest pointers
- 19:06 — [#681](https://github.com/hffgzktbcc-blip/ounce-core/pull/681) STATUS refresh after #676–#680; blake3 exception split out
- 19:09 — [#665](https://github.com/hffgzktbcc-blip/ounce-core/pull/665) CONTRIBUTING refresh for first-time contributors (outside PR, #635)
- 19:09 — [#682](https://github.com/hffgzktbcc-blip/ounce-core/pull/682) live guest threads capped at 4,096 (`clone` returns `EAGAIN` beyond it)
- 19:10 — [#667](https://github.com/hffgzktbcc-blip/ounce-core/pull/667) `run-elf` docs separate runner support from the bounded-verified set (outside PR, #637)
- 19:28 — [#683](https://github.com/hffgzktbcc-blip/ounce-core/pull/683) friendlier contributing guide and a first-time welcome workflow
- 19:29 — [#684](https://github.com/hffgzktbcc-blip/ounce-core/pull/684) thank the v0.13.0 contributors
- 19:30 — good-first issues [#685](https://github.com/hffgzktbcc-blip/ounce-core/issues/685)–[#689](https://github.com/hffgzktbcc-blip/ounce-core/issues/689) filed for outside contributors (do not take them in-house)
- 19:34 — [#690](https://github.com/hffgzktbcc-blip/ounce-core/pull/690) PR CI runs the unit-test job on Apple Silicon (`macos-latest`)
- 19:39 — [#691](https://github.com/hffgzktbcc-blip/ounce-core/pull/691) "Fork it and try it" docs; scheduled, Pages, release and GHCR jobs run only in this repository
- TinyCC self-compile repeated 5× on `linux-arm` at `dd70e776` (runs 46288172252, 46288179246, 46288186252, 46288193064, 46288199737): all five byte-identical to native
- 20:01 — [#693](https://github.com/hffgzktbcc-blip/ounce-core/pull/693) real `nanosleep` outside `--deterministic` capped at one hour per run (`budget_exhausted`)
- 21:46 — [#694](https://github.com/hffgzktbcc-blip/ounce-core/pull/694) `--root` host files share a 1 GiB memory budget (`ENOMEM`); interpreter read capped at 256 MiB
- 22:18 — [#695](https://github.com/hffgzktbcc-blip/ounce-core/pull/695) `pmull` builds on AArch64 hosts with zig; `harness-<name>` dispatch (fixes #674)
- 22:36 — [#672](https://github.com/hffgzktbcc-blip/ounce-core/pull/672) `madvise` is a documented no-op (outside PR by jay23606, #660)
- 22:36 — [#698](https://github.com/hffgzktbcc-blip/ounce-core/pull/698) sgp4 on Linux AArch64 compares engines with the same ELF run natively: all 6 engine runs and both native runs identical (#675)
- 22:41 — [#702](https://github.com/hffgzktbcc-blip/ounce-core/pull/702) v0.13.0 notes thank jay23606 (#672)
- 22:41 — [#700](https://github.com/hffgzktbcc-blip/ounce-core/pull/700) TinyCC self-host record: 5 linux-arm repeats at `dd70e776` plus 5 maintainer-reported Apple M3 repeats, same object hash; 100-instruction Mac/linux-arm gap open
- 22:43 — [#701](https://github.com/hffgzktbcc-blip/ounce-core/pull/701) leftover Mac-app and homebrew wording in comments and the Lua walkthrough
- 22:46 — [#699](https://github.com/hffgzktbcc-blip/ounce-core/pull/699) heavyweight workloads (zstd 256 MiB, SQLite 500k rows, 1024² linalg, 32 Mi-key sort) byte-identical to native linux-arm; correctness only

### 30 Nov 2026

- 05:43 — [#696](https://github.com/hffgzktbcc-blip/ounce-core/pull/696) lab page no longer calls `run-elf` static-only with 19 syscalls; `-static` kept in the compile examples (outside PR by wanjinhao1, fixes #686)
- 08:13 — [#711](https://github.com/hffgzktbcc-blip/ounce-core/pull/711) Dependabot version updates off; dependencies are updated by hand (Dependabot PRs #706–#710 closed). Security alerts stay on.
- 08:15 — [#712](https://github.com/hffgzktbcc-blip/ounce-core/pull/712) STATUS records #696 and #711
- 08:16 — [#713](https://github.com/hffgzktbcc-blip/ounce-core/pull/713) README and LIMITS: one self-reported outside pass recorded (#191), awaiting an independent rerun
- 08:16 — [#714](https://github.com/hffgzktbcc-blip/ounce-core/pull/714) `codeql-action` 4.39.5 and `cargo-deny-action` 2.1.4, SHA-pinned (by hand, from #709)
- 08:21 — [#716](https://github.com/hffgzktbcc-blip/ounce-core/pull/716) `.github/dependabot.yml` deleted (the empty `updates` list from #711 failed the schema); version updates stay off, security alerts stay on
- 08:22 — [#717](https://github.com/hffgzktbcc-blip/ounce-core/pull/717) v0.13.0 final docs: Unreleased folded into 0.13.0, Action examples at `@v0.13.0`, macOS PR unit-test job in DETAILS/LIMITS, release-notes bullet for the new `run-elf` limits
- 08:28 — [#718](https://github.com/hffgzktbcc-blip/ounce-core/pull/718) Oakley's speed patches: multiply hash for page/PC maps; no clock reads in every `run_slice`
- 08:28 — dispatched at `2ff26c1f`: [CI run 46366574861](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46366574861), [Differential run 46366577235](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46366577235)
- 08:32 — [#720](https://github.com/hffgzktbcc-blip/ounce-core/pull/720) reverts #713 (owner decision: #191 tested the removed path, so README and LIMITS keep "no outside reproduction"); #713 commented
- Claude stopped at 08:33: the post-release dependency updates (Next up 1) wait for the release.

## Decisions waiting on the owner

- **PR body footer.** A "Generated by Claude Code" footer is added on the GitHub side to PR bodies the cloud agent creates or edits (#711–#718); the agent cannot remove it. Remove it by hand in the GitHub UI if wanted.
- **Delete merged and superseded branches.** The agent proxy refuses ref deletes, so `cursor/madvise-noop-672-675d` (#697, closed) and the merged `claude/*` branches are still on the remote.
- **v0.13.0 tagging and publishing**, and the open questions about the release notes, which [#668](https://github.com/hffgzktbcc-blip/ounce-core/pull/668) left alone (whether #575 and #565 are listed as breaking; whether M3 numbers for #591 may be quoted without a committed evidence file; whether the notes should quote 919 default-feature tests, 954 `native-jit` tests, or both). The date is 1 Dec 2026. Tagging and publishing need a separate OK on the day.
- **Repository topics:** add `emulator`, `cpu-emulator`, `emulation`, `arm`, `armv8`, `linux`, `binary-analysis`, `interpreter`, `rust-lang` and `cross-platform` to the ten existing ones (`gh repo edit hffgzktbcc-blip/ounce-core --add-topic …`). The agent proxy refuses writes to the topics API.
- **GitHub Marketplace** name and acceptance of the Marketplace Developer Agreement (needed before the Action can be listed). 2FA is required to publish.
- **Native mode on macOS** for `ounce-nce` once it can run Linux ELF (Linux ARM64-only vs also macOS, which needs a PIE/low-address plan). The native Mac app itself was removed in #625; that decision is closed.
- **Community growth scoreboard** — there is no issue #534 in this repository. The scoreboard lives on [#357](https://github.com/hffgzktbcc-blip/ounce-core/issues/357), which was closed as `not_planned` on 22 Nov 2026. Weeks after 17 Nov were never filled. Decide whether to resume it.
- **[#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)** (v1.0 contract freeze) and **[#483](https://github.com/hffgzktbcc-blip/ounce-core/issues/483)** (provenance and legal closure before v1.0). Closing issues needs the owner's OK. A later Unicorn-replacement library waits on both.
- **`refs/handoff/` cleanup** — snapshot refs may include personal names; do not print those names. Cleanup needs the owner's OK.

## Open issues (for context, not a backlog)

Besides the owner-gated items above: [#298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298) (outside contributor: add a small C library test) is open. [#248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248) (independent rerun tracker) was closed as `not_planned` on 30 Nov 2026 (owner OK); docs now ask for a new issue instead. [#211](https://github.com/hffgzktbcc-blip/ounce-core/issues/211) and [#212](https://github.com/hffgzktbcc-blip/ounce-core/issues/212) are closed (`not_planned`, 17 Nov 2026); do not reopen them unless the owner says so.

