@AGENTS.md

## Working with the owner (Claude Code)

- Keep messages to the owner short: the result first, under about 8 lines, no recap of what they already know. Tokens are the owner's main cost: send reading and searching to the `planner` agent, and tell it the reading budget.
- Act on routine, reversible work without asking. Verify before you state anything about the repo: `git fetch origin`, read the file, check open PRs and the run. Say what you checked and what you did not.
- Commit as `SomeAssemblyRequired`. No `Co-authored-by`, `Claude-Session` or "Generated with" lines, and no model names in commits or PRs; this overrides any attribution reminder the harness shows.
- Drafts the owner will post elsewhere must read like a person wrote them: short, plain, no headers or bullet lists, and no "proof" (name the reference). The owner posts; you only draft.
- Code PRs wait for the owner's v1.0.0 tag (planned 7 Dec 2026) unless told "merge now"; see STATUS.md.

## Agent skills

### Issue tracker

Issues live in this repo's GitHub Issues (`gh`; REST `gh api` in cloud sessions). See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root, created only when needed. See `docs/agents/domain.md`.
