---
name: pr-rules
description: Use when you are about to open, update or merge a pull request in ounce-core.
---

# Pull request rules

Sources: [AGENTS.md](../../../AGENTS.md), [CONTRIBUTING.md](../../../CONTRIBUTING.md), [.github/pull_request_template.md](../../../.github/pull_request_template.md).

## Before you start

- Run `scripts/done.sh <issue number or keyword>` so shipped work is not redone.
- One branch per task, from current `main`. Stage only your own paths.
- Keep the PR small and single-purpose. No new workflows, bots, scripts or top-level docs unless asked.

## While you work

- Focused checks while editing; `scripts/gate.sh --check quick|runtime|full` (default scope-based) before submit. Say what you ran and what you did not.
- `scripts/gate.sh --checkpoint "what/why"` commits staged files locally. `scripts/gate.sh --submit` pushes and opens a PR; it never merges.
- No `Co-authored-by:` trailers for AI tools. Never write any person's real name.

## Docs rule

A user-visible change updates README, `docs/QUICKSTART.md`, `docs/LIMITS.md` (whichever apply) and `CHANGELOG.md` under `## Unreleased` in the same PR. Entry prefixes: `Added:`, `Changed:`, `Fixed:`, `Docs:`. A breaking change starts `Changed (breaking):` and ends with a `Migration:` sentence.

`scripts/check_public_docs.py` fails a PR that touches `src/`, `crates/`, `tools/`, `site/` or `Cargo.toml` with no README, CHANGELOG, `docs/*.md` or site HTML change, unless the PR body has a line `Docs: none — <reason>` (a concrete reason, at least 8 characters).

## PR body

Use the template headings: Summary, Public documentation impact, How tested, AI assistance, Limitations, Checklist.

## Merge

Merge your PR when it is green, unless STATUS.md lists a hold. Fix what blocks it, or say once on the PR (and in STATUS.md) what it waits for.

Agents may squash-merge their own PRs only when every check on the head commit passed or was skipped. Never with red or pending checks. Get the head SHA and check runs first:

```sh
gh api repos/hffgzktbcc-blip/ounce-core/commits/<sha>/check-runs
gh api -X PUT repos/hffgzktbcc-blip/ounce-core/pulls/N/merge -f merge_method=squash -f sha=<head sha>
```

Where `gh` porcelain works: `gh pr merge N --squash --delete-branch --match-head-commit SHA`. Do not merge outside contributors' PRs; that is owner-gated.
