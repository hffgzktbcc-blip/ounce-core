# Working on ounce-core

## Operating loop (every agent, every session)

Run this loop without waiting to be asked. Only stop for an owner-gated action (below).

1. Read **Next up** in [STATUS.md](STATUS.md), the open PRs and `git log -20 origin/main`. Large data and saved results live in the separate repository [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts) (its README lists each folder); look there before regenerating anything.
2. Take the user's task, or else the top item in Next up. Run `scripts/done.sh <keyword>` first so you do not redo shipped work. Claims are optional: skip them unless several agents are working at once.
3. Do it on a topic branch in one small PR. Use the guides in [`.claude/skills/`](.claude/skills/): `architecture`, `verify`, `pr-rules`, `release` and `triage`.
4. Merge your own PR when CI is green on its head commit (squash, with the head SHA pinned). Never merge with red or pending checks.
5. Update STATUS.md only if **Next up**, **In flight** or the owner decisions changed (remove the finished item). Do not log merged PRs there: merged PRs, the CHANGELOG and `scripts/done.sh` are the record.
6. Go back to step 1.

When Next up is empty, find work in this order: red CI on `main`, a failing differential target, then stale or wrong docs. Fix the cause in a small PR and add a line to Next up for anything you cannot finish.

## Current direction and decisions (29 Nov 2026)

ounce-core is a safe-Rust ARM64 execution and verification tool. The **v1.0 goal** is a zero-config, deterministic ARM64 test runner for `cargo test` and CI, shipped as a GitHub Action named **Ounce-Core ARM64 Check**. It is not a console-emulator product.

- **Switch homebrew / NRO support was removed** (owner decision, 29 Nov 2026). The runtime, corpus/fixtures and public guides are gone ([#620](https://github.com/hffgzktbcc-blip/ounce-core/pull/620), [#621](https://github.com/hffgzktbcc-blip/ounce-core/pull/621), [#622](https://github.com/hffgzktbcc-blip/ounce-core/pull/622)). Do not add NRO or Horizon code back.
- **Keep `ounce-nce` (the native engine).** It is not being removed with Switch support. It now runs static Linux ELF as `run-elf --cpu=native` (AArch64 Linux hosts, `--features nce`). Do not delete the crate, the `nce` feature, or `src/cpu/nce.rs`.
- **Later, not the v1.0 headline:** a safe-Rust Unicorn replacement on crates.io, once [#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481) and [#483](https://github.com/hffgzktbcc-blip/ounce-core/issues/483) close. Native JIT block linking is a later speed improvement.
- **Do not build** a hosted hardware-checking API or an MCP server. Stay on the command-line tool, the Action, and saved conformance traces.

### Owner-gated actions (agents never do these)

- Git tags and GitHub releases (pushing a tag publishes).
- GitHub Marketplace listing, crates.io publishing, and GHCR package visibility.
- Merging outside contributors' PRs. Agents may review them.
- Closing issues.
- Posts outside GitHub.

Prepare these and record them under "Decisions waiting on the owner" in STATUS.md, then carry on with other work. Standing OK: agent PRs and Oakley's own PRs may be squash-merged when CI is green, with `gh pr merge N --squash --delete-branch --match-head-commit SHA`. Where `gh` porcelain is blocked, use `gh api -X PUT repos/hffgzktbcc-blip/ounce-core/pulls/N/merge -f merge_method=squash -f sha=SHA`.

### Hard rules

- **No PR stays open more than an hour** (owner rule, 29 Nov 2026). Within an hour of opening it, merge your own PR when CI is green, or fix what blocks it. If it waits on something you cannot do (an outside contributor's CI waiting for approval, an owner-gated merge, a reviewer), say so once on the PR and in STATUS.md, with what is needed.
- Lean diffs: one purpose per PR, and no new workflows, scripts, top-level docs or trackers unless asked (see Anti-Bloat Rules below).
- Never touch good-first issues (label `good first issue`). They are for outside contributors, so agents do not open PRs for them.
- Post on GitHub only as `hffgzktbcc-blip`. Never write anyone's real name.
- Never fabricate results. Say which reference a result was compared with.

[#211](https://github.com/hffgzktbcc-blip/ounce-core/issues/211) and [#212](https://github.com/hffgzktbcc-blip/ounce-core/issues/212) were closed as `not_planned` on 17 Nov 2026. Do not reopen them or take work from them unless the owner says otherwise.

GitHub posts only as `hffgzktbcc-blip`. Never use or reveal the owner's real name, including in `refs/handoff/` names, commit messages, issue text or docs.

## Shared build environment

Use the [shared dev container](docs/DEVCONTAINER.md) (`.devcontainer/`) so every agent builds and tests with the same pinned Rust, Zig and tools. Do not mount the host home directory into it.

## Source of truth before starting work

`ounce-core` is the only active code repository in this tree. `ounce-hb`, `ounce-runtime` and `Ounce-Spark` are archived on GitHub (verified 2026-11-24); `deckstream` is a separate, independent Steam Deck NAS/WebDAV project. Do not plan work against the archived repositories.

Before selecting work, reconcile **current `main`, merged PRs, open issues/PRs, published releases and CI** (live GitHub state) with [STATUS.md](STATUS.md), which is the live list of in-flight work and decisions waiting on the owner. Mark finished work in STATUS.md before proposing a duplicate. A green CI run or merged PR is not proof of independent testing or product readiness.

[docs/PLAN.md](docs/PLAN.md) is a **historical** Core backlog and evidence record. Almost every task in it is done. Do not treat it as today's to-do list. Everything under `docs/history/` (past handoffs, old plans), handoff journals, archived plans and the [Ounce Family one-year roadmap](docs/roadmap/OUNCE_FAMILY_1_YEAR_ROADMAP.md) is historical context, **never active assignments**; do not re-tag published versions or treat retired criteria as tasks. If sources disagree, prefer verified live GitHub evidence for present state and the current user's instruction for authorized scope; report unresolved ambiguity instead of blindly following stale text.

Build useful end-to-end results. The current request sets scope; STATUS.md and live GitHub issues/PRs describe what is already in flight, not a permission system. Historical notes do not add rules. When editing public documentation, follow [the clarity and freshness checklist](docs/README.md#keep-live-documentation-clear-and-current) and [the family public documentation contract](docs/PUBLIC_DOCS_CONTRACT.md): name the actor, use active verbs, separate shipped from planned work, and link dated test evidence. **A user-visible feature is not finished until the same PR updates its affected README/Quick Start/limits and Unreleased changelog.** If no public docs change is necessary, explain why in the PR (`Docs: none — <reason>`). CI checks for that decision; current release links should point to GitHub `/releases/latest`, not a frozen version number.

- Inspect relevant code and existing work, then act. Use the provided checkout on a topic branch; preserve unrelated changes and stage only your own paths.
- Keep process proportional. Do not impose mandatory brainstorming, a second design approval, extra plan documents, or agent swarms on routine/already-authorized work. Use skills and delegation when they materially help the result, not as ceremony.
- Before starting, run `scripts/done.sh <issue number or keyword>`: it searches merged history, the changelog and release notes so shipped work is not redone. Read the known traps in [docs/AGENT_SETUP.md](docs/AGENT_SETUP.md) once; docs map: [docs/README.md](docs/README.md).
- Use `scripts/next.sh` for an optional local summary. Pick a ready task, or the user's requested task. If blocked, record why and continue other authorized work.
- Save progress with ordinary Git or `scripts/gate.sh --checkpoint "what/why"` after staging files. Checkpoints are local and do not run tests; `--push` is optional.
- During edits, run focused checks. Before integration, run checks relevant to the change and describe results and omissions. `scripts/gate.sh` selects local checks by scope; `--check quick|runtime|full` is available. Do not repeat a passing expensive run without changed inputs or an unresolved failure.
- `scripts/gate.sh --submit` (legacy alias `--ship`) pushes committed work and opens/updates a PR. It never merges, reverts, or marks tasks complete. Ordinary Git/GitHub workflows are equally valid. No issue or design approval is required for already-authorized work. Respect explicit user instructions about merging.
- Close tasks with a reproducible user-visible result appropriate to the task: a command, bug reproduction, artifact, UI scenario, or documented behavior. Compilation and unit tests guard implementation; they do not prove untested claims.
- Keep expectations fixed during repairs, preserve failures, identify tested inputs, and state limitations. Outside validation is needed for an *independent* claim, not every implementation task. Never fabricate compatibility or performance.
- Do not commit keys, retail content, firmware, leaked/private material, or incompatible licensed code. Keep port notices/provenance. Keep `src/` safe Rust and unsafe operations in the existing isolated crate boundaries.
- Do not add `Co-authored-by:` trailers for AI coding tools on commits so the GitHub `Contributors` graph accurately reflects human maintainers and contributors.
- Provenance has been audited; do not re-audit or re-inventory. Only the owner/specialist items in docs/PROVENANCE.md remain.

Usage can run out at any moment: commit and push early, and put what the next agent needs in the PR body. `scripts/handoff.sh` (resume, claim, save, log) is optional. Its `resume` and `next.sh` listings show other agents' old work, some weeks stale; ignore it unless the user points you at a listing.

Proceed autonomously on routine, reversible work. Escalate new scope with material tradeoffs, disputed redistribution, destructive history/data changes, credentials, or spending. A blocker applies to the affected action, not the whole project.

## Cloud sessions (what has cost time before)
- `gh pr` and `gh issue` are refused; use `gh api` REST. The toolchain (aarch64 cross gcc, clang, llvm, qemu-user, `python3 -m ziglang`) is preinstalled by the environment's setup script. The container is x86-64: hardware checks run on the `ubuntu-24.04-arm` runner via `differential.yml` or `nightly-fuzz.yml` dispatch (poll, then download the artifact).
- Required checks (`Test (ubuntu-latest)`, `Test (windows-latest)`) count only from `pull_request` runs, and CI runs only for PRs whose base is `main`. A stacked PR gets no CI until it is retargeted and pushed again; merge `main` into it (a real merge) to start CI.
- GitHub adds a "Generated by Claude Code" footer to PR bodies; the agent cannot remove it (STATUS lists it as an owner decision). If checks do not start, look at githubstatus.com before re-pushing.
- Sub-agents and tool reports are unverified model output: re-check any claim you rely on against the repo or a run before repeating it.

## Anti-Bloat Rules
- Do NOT add new GitHub workflows, bots, scripts, top-level docs, or process trackers unless explicitly asked.
- Keep PRs small and single-purpose; prefer deleting or simplifying over adding wrappers.
- Never add AI `Co-authored-by:` commit trailers.
- Process budget: add a process rule only by removing one. A PR that changes only STATUS.md or other tracking files is allowed only when no script can do it. Once a quarter, delete whatever in AGENTS.md, STATUS.md and the handoff tooling nobody used. Rules about evidence (never fabricate, name the reference, merge only on green CI for the head SHA) are not process and stay.
