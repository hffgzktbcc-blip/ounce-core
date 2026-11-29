# Status (live)

Last updated: 29 Nov 2026, 14:53 SAST (Africa/Johannesburg).
`main` at that time: [`6b3df581`](https://github.com/hffgzktbcc-blip/ounce-core/commit/6b3df58120ff59cb078ed8bf5a34592be63cd7c8) (`ci(release): publish a slim GHCR image from the Linux release binaries`, #654).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log.

## In flight

| Work | Owner | State (29 Nov 2026, 14:53 SAST) |
|---|---|---|
| libwebp and secp256k1 bigtech benchmark reruns (same style as the merged s2n-bignum / SGP4 / BLAKE3 scripts, and as #615) | Repro | libwebp reproduced on the M3 on 29 Nov ([docs/verify/libwebp-bigtech/](docs/verify/libwebp-bigtech/)). secp256k1 default O2/Tier-4 run on the M3 finished 29 Nov; the rerun script landed in [#652](https://github.com/hffgzktbcc-blip/ounce-core/pull/652) with result fields still marked TODO (evidence not landed). |
| Marketplace listing for the reusable GitHub Action **Ounce-Core ARM64 Check** | Oakley | The Action itself landed in [#628](https://github.com/hffgzktbcc-blip/ounce-core/pull/628). Publishing and the Marketplace Developer Agreement need the owner's OK. Do not touch `action.yml` in other PRs. |
| v0.13.0 release prep | Release | The owner set the date for **1 Dec 2026**. The docs readiness PR landed in [#634](https://github.com/hffgzktbcc-blip/ounce-core/pull/634). Tagging, publishing the GitHub Release, and Marketplace listing still need the owner's OK on the day. Tagging publishes. |
| Port `ounce-nce` to static Linux ELF (`run-elf`) | Repro | Planned. The crate and the `nce` feature were kept when the Switch runtime was removed (#620). No command constructs the engine until the port lands. |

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

## Decisions waiting on the owner

- **v0.13.0 tagging and publishing**, and the open questions in the draft release notes (whether #575 and #565 are listed as breaking; whether M3 numbers for #591 may be quoted without a committed evidence file; whether the notes should quote 919 default-feature tests, 954 `native-jit` tests, or both). The date is 1 Dec 2026. Tagging and publishing need a separate OK on the day.
- **GitHub Marketplace** name and acceptance of the Marketplace Developer Agreement (needed before the Action can be listed). 2FA is required to publish.
- **Native mode on macOS** for `ounce-nce` once it can run Linux ELF (Linux ARM64-only vs also macOS, which needs a PIE/low-address plan). The native Mac app itself was removed in #625; that decision is closed.
- **Community growth scoreboard** — there is no issue #534 in this repository. The scoreboard lives on [#357](https://github.com/hffgzktbcc-blip/ounce-core/issues/357), which was closed as `not_planned` on 22 Nov 2026. Weeks after 17 Nov were never filled. Decide whether to resume it.
- **[#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)** (v1.0 contract freeze) and **[#483](https://github.com/hffgzktbcc-blip/ounce-core/issues/483)** (provenance and legal closure before v1.0). Closing issues needs the owner's OK. A later Unicorn-replacement library waits on both.
- **`refs/handoff/` cleanup** — snapshot refs may include personal names; do not print those names. Cleanup needs the owner's OK.

## Open issues (for context, not a backlog)

Besides the owner-gated items above: [#248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248) (independent ARM64 rerun of one Lua floating-point case) and [#298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298) (outside contributor: add a small C library test) are open. [#211](https://github.com/hffgzktbcc-blip/ounce-core/issues/211) and [#212](https://github.com/hffgzktbcc-blip/ounce-core/issues/212) are closed (`not_planned`, 17 Nov 2026); do not reopen them unless the owner says so.

