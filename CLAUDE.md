@AGENTS.md

Follow the operating loop at the top of AGENTS.md: start from STATUS.md **Next up**, and update it when you finish work. Task guides live in `.claude/skills/` (architecture, verify, pr-rules, release, triage).

## Agent skills

### Issue tracker

Issues live in this repo's GitHub Issues (`gh`; REST `gh api` in cloud sessions). See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root, created only when needed. See `docs/agents/domain.md`.
