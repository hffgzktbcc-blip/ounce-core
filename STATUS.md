# Status (live)

Last updated: 2 Dec 2026, 08:46 SAST (Africa/Johannesburg).
`main` at that time: [`bdb6c97`](https://github.com/hffgzktbcc-blip/ounce-core/commit/bdb6c9760388798ca6eb61f12721da75e09dd08b) (`tools, verify: SGP4 ulp classification and a Wigner analogue-Hawking simulation`, #776).

This is the live list of in-flight work and decisions waiting on the owner. Working rules and product direction are in [AGENTS.md](AGENTS.md). [docs/PLAN.md](docs/PLAN.md) is a historical Core backlog, not today's to-do list. Rewrite this page when you finish or start work; do not treat it as a log. Agents work through **Next up** with the operating loop in [AGENTS.md](AGENTS.md).

## Next up

Take the top unclaimed item. Put your agent name and the time after it when you start. Remove it (and add it to Landed today) when its PR merges. Items marked **owner** wait for the owner, so skip them.

1. Port `ounce-nce` to static Linux ELF (`run-elf`). *Repro, claimed 30 Nov; see In flight.*
2. Cleanup sweep, continuing: stale code, dead docs, flaky tests, in small PRs. Known: some older CHANGELOG bullets say "M3" where the reference is the Apple silicon reference Mac; DETAILS.md:99 "native host output" is inaccurate. `docs/verify/linux-elf/PROGRAMS.md` still says 18 programs; that is good-first issue [#689](https://github.com/hffgzktbcc-blip/ounce-core/issues/689), left for outside contributors.
3. Optional: run the TinyCC, RSBench and XSBench `differential.yml` targets on the v0.13.0 tag commit `1d8c6db` so the v0.13.0 paper can cite them.
4. SVE and SVE2 support ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648)). It is recorded as a limit in LIMITS.md today.
5. Later: `MADV_DONTNEED` zero-fill. On Linux, private anonymous pages read back as zeros after `MADV_DONTNEED`, but `run-elf` keeps their contents (the documented limit from #660/#672). Model it once mappings record whether they are anonymous or file-backed.

After the release, ounce-core feature work pauses; the owner's next project this week is deckstream.

## In flight

| Work | Owner | State (1 Dec 2026) |
|---|---|---|
| Port `ounce-nce` to static Linux ELF (`run-elf`) | Repro | Claimed 30 Nov, 20:00 SAST. Linux AArch64 only; crate and `nce` feature kept. Steps, one small PR each: (1) crate docs describe Linux ELF, not homebrew images; (2) load static ELF `PT_LOAD` segments into the arena at guest == host address; (3) route rewritten `svc` exits to the `run-elf` syscall layer; (4) `run-elf --engine nce` behind the feature, checked against the interpreter on the `linux-arm` runner. |

## Landed today (do not redo)

### 2 Dec 2026 (SAST)

- 06:48 — [#776](https://github.com/hffgzktbcc-blip/ounce-core/pull/776) (owner asked for both parts; no `Next up` item): `scripts/verify/sgp4_ulp.py` and [`ulp-2026-12-02.log`](docs/verify/sgp4-bigtech/ulp-2026-12-02.log) classify the SGP4 guest-versus-macOS-libm differences in ulp and metres (median 2 ulp, max 765,293 ulp on near-zero components; largest absolute differences 3.8 micrometres in position and 4.5e-8 mm/s in velocity; all six engine runs byte-identical; an agent rerun on x86-64, not independent). `tools/analogue-hawking/hawking_tw.py` is a one-file truncated-Wigner analogue Hawking simulation, unrelated to the ARM64 runtime. The SGP4 radar-data comparison was not done: it needs the owner's Space-Track credentials and tests SGP4's accuracy, not the emulator.

### 1 Dec 2026 (SAST)

- 11:10 — **v0.13.0 released** on [`1d8c6db`](https://github.com/hffgzktbcc-blip/ounce-core/commit/1d8c6db1d9017acaddab304e1f039dfbd65b5d9a) ([release](https://github.com/hffgzktbcc-blip/ounce-core/releases/tag/v0.13.0), release run 46612920564 passed: four platform archives, SBOM, `SHA256SUMS`, GHCR `:0.13.0`).
- 12:45 — [#769](https://github.com/hffgzktbcc-blip/ounce-core/pull/769) v0.13.1: `publish = false` removed from `ounce-core`, `ounce-nce` and `ounce-recompiler`; package excludes media and historical docs (5.3 MiB compressed).
- after #769 — **v0.13.1 tagged** on `48b02e9`; [release](https://github.com/hffgzktbcc-blip/ounce-core/releases/tag/v0.13.1) run 46629791549 passed (13 assets).
- after the tag — **On crates.io** (owner OK, 1 Dec): [ounce-core 0.13.1](https://crates.io/crates/ounce-core), ounce-nce 0.1.0, ounce-recompiler 0.1.0.
- Owner listed the Action on the GitHub Marketplace as **Ounce-Core ARM64 Check**.
- 13:05 — [#770](https://github.com/hffgzktbcc-blip/ounce-core/pull/770) sha2 0.11.3 (0.11.2 was yanked on crates.io).
- Earlier today: [#763](https://github.com/hffgzktbcc-blip/ounce-core/pull/763), [#755](https://github.com/hffgzktbcc-blip/ounce-core/pull/755), [#757](https://github.com/hffgzktbcc-blip/ounce-core/pull/757), [#758](https://github.com/hffgzktbcc-blip/ounce-core/pull/758), [#764](https://github.com/hffgzktbcc-blip/ounce-core/pull/764), [#766](https://github.com/hffgzktbcc-blip/ounce-core/pull/766), [#767](https://github.com/hffgzktbcc-blip/ounce-core/pull/767), [#765](https://github.com/hffgzktbcc-blip/ounce-core/pull/765), [#768](https://github.com/hffgzktbcc-blip/ounce-core/pull/768) (all in v0.13.0; see the CHANGELOG).

## Decisions waiting on the owner

- **PR body footer.** A "Generated by Claude Code" footer is added on the GitHub side to PR bodies the cloud agent creates or edits (#711–#718); the agent cannot remove it. Remove it by hand in the GitHub UI if wanted.
- **Host the analogue-Hawking archive** (79 MB, sha256 `352a3ea3…4536`, listed in the docstring of `tools/analogue-hawking/hawking_tw.py`, merged in #776). It was kept out of git. Attach it to a release (for example v0.13.1) or put it in a data repository, then add the URL to that docstring. Releases and posts outside GitHub are owner-gated; the file is in the agent session's scratchpad and is lost when the session ends, so ask for it or rerun the script.
- **Delete merged and superseded branches.** The agent proxy refuses ref deletes, so `cursor/madvise-noop-672-675d` (#697, closed) and the merged `claude/*` branches are still on the remote.
- **Repository topics:** add `emulator`, `cpu-emulator`, `emulation`, `arm`, `armv8`, `linux`, `binary-analysis`, `interpreter`, `rust-lang` and `cross-platform` to the ten existing ones (`gh repo edit hffgzktbcc-blip/ounce-core --add-topic …`). The agent proxy refuses writes to the topics API.
- **Native mode on macOS** for `ounce-nce` once it can run Linux ELF (Linux ARM64-only vs also macOS, which needs a PIE/low-address plan). The native Mac app itself was removed in #625; that decision is closed.
- **Community growth scoreboard** — there is no issue #534 in this repository. The scoreboard lives on [#357](https://github.com/hffgzktbcc-blip/ounce-core/issues/357), which was closed as `not_planned` on 22 Nov 2026. Weeks after 17 Nov were never filled. Decide whether to resume it.
- **[#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)** (v1.0 contract freeze) and **[#483](https://github.com/hffgzktbcc-blip/ounce-core/issues/483)** (provenance and legal closure before v1.0). Closing issues needs the owner's OK. A later Unicorn-replacement library waits on both.
- **`refs/handoff/` cleanup** — snapshot refs may include personal names; do not print those names. Cleanup needs the owner's OK.

## Open issues (for context, not a backlog)

Besides the owner-gated items above: [#298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298) (outside contributor: add a small C library test) is open. [#248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248) (independent rerun tracker) was closed as `not_planned` on 30 Nov 2026 (owner OK); docs now ask for a new issue instead. [#211](https://github.com/hffgzktbcc-blip/ounce-core/issues/211) and [#212](https://github.com/hffgzktbcc-blip/ounce-core/issues/212) are closed (`not_planned`, 17 Nov 2026); do not reopen them unless the owner says so.

