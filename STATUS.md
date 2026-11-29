# Status (live)

Last updated: 29 Nov 2026, 12:02 SAST (Africa/Johannesburg).
`main` at that time: [`e455b8aa`](https://github.com/hffgzktbcc-blip/ounce-core/commit/e455b8aa437276f53f5a0b19318c3125c5009385) (`Remove the native Mac app`, #625).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log.

## In flight

| Work | Owner | State (29 Nov 2026, 12:02 SAST) |
|---|---|---|
| [#615](https://github.com/hffgzktbcc-blip/ounce-core/pull/615) — simdjson bigtech rerun script, pins, oracle outputs and run log (`repro/bigtech-simdjson`) | Repro / Oakley | Open. Docs and scripts only; no engine change. |
| [#626](https://github.com/hffgzktbcc-blip/ounce-core/pull/626) — workbench (`ounce-core ui`) offers Linux ARM64 programs only (`claude/workbench-elf-only`) | Claude | Open, based on `main` after #625. Claude's cloud session ran out of usage, so this leftover Switch-removal work is paused. |
| Reusable GitHub Action **Ounce-Core ARM64 Check**, then a Marketplace listing | Oakley | Patch is ready; the PR has not been opened yet. Publishing and the Marketplace Developer Agreement need the owner's OK. Do not touch `action.yml` in other PRs. |
| libwebp and secp256k1 bigtech benchmark reruns (same style as the merged s2n-bignum / SGP4 / BLAKE3 scripts, and as #615) | Repro | Not opened yet. |
| v0.13.0 release prep | Release | Checklist drafted; version, date and tag are not decided. Earliest date that fits the published cadence (at most one minor a week, never two releases within 24 hours) is 1 Dec 2026, because v0.12.0 shipped on 24 Nov 2026. Tagging publishes. |
| Port `ounce-nce` to static Linux ELF (`run-elf`) | Repro | Planned. The crate and the `nce` feature were kept when the Switch runtime was removed (#620). No command constructs the engine until the port lands. |

## Landed today (do not redo)

All times SAST. Claude kept `ounce-nce` in the Switch-removal PRs. Claude's cloud session has now run out of usage, so further Switch-removal leftovers are paused at #626.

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

## Decisions waiting on the owner

- **v0.13.0 date**, and the open questions in the draft release notes (whether #575 and #565 are listed as breaking; whether M3 numbers for #591 may be quoted without a committed evidence file). Tagging and publishing also need a separate OK.
- **GitHub Marketplace** name and acceptance of the Marketplace Developer Agreement (needed before the Action can be listed). 2FA is required to publish.
- **[#469](https://github.com/hffgzktbcc-blip/ounce-core/issues/469)** — still open (instruction-coverage gap vs hardware / Unicorn). Decide whether to close it or re-scope it to SVE. FEAT_BF16 and FEAT_I8MM already landed in #591.
- **Native mode on macOS** for `ounce-nce` once it can run Linux ELF (Linux ARM64-only vs also macOS, which needs a PIE/low-address plan). The native Mac app itself was removed in #625; that decision is closed.
- **Community growth scoreboard** — there is no issue #534 in this repository. The scoreboard lives on [#357](https://github.com/hffgzktbcc-blip/ounce-core/issues/357), which was closed as `not_planned` on 22 Nov 2026. Weeks after 17 Nov were never filled. Decide whether to resume it.
- **[#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)** (v1.0 contract freeze) and **[#483](https://github.com/hffgzktbcc-blip/ounce-core/issues/483)** (provenance and legal closure before v1.0). Closing issues needs the owner's OK. A later Unicorn-replacement library waits on both.
- **`refs/handoff/` cleanup** — snapshot refs may include personal names; do not print those names. Cleanup needs the owner's OK.

## Open issues (for context, not a backlog)

Besides the owner-gated items above: [#248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248) (independent ARM64 rerun of one Lua floating-point case) and [#298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298) (outside contributor: add a small C library test) are open. [#211](https://github.com/hffgzktbcc-blip/ounce-core/issues/211) and [#212](https://github.com/hffgzktbcc-blip/ounce-core/issues/212) are closed (`not_planned`, 17 Nov 2026); do not reopen them unless the owner says so.
