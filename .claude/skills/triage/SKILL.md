---
name: triage
description: Use when you read, label, comment on or pick up GitHub issues in ounce-core.
---

# Issue triage

Sources: [docs/agents/issue-tracker.md](../../../docs/agents/issue-tracker.md), [docs/agents/triage-labels.md](../../../docs/agents/triage-labels.md), `.github/ISSUE_TEMPLATE/`.

## Labels

- `needs-triage`: a maintainer must evaluate it.
- `needs-info`: waiting on the reporter.
- `ready-for-agent`: fully specified, an agent can take it.
- `ready-for-human`: needs human implementation.
- `wontfix`: will not be actioned.

Other labels in use: `bug`, `differential`, `program` (set by the issue templates) and `good first issue`.

## Use REST, not porcelain

GraphQL is refused in cloud sessions, so `gh issue ...` fails. Use:

```sh
gh api repos/hffgzktbcc-blip/ounce-core/issues/<n>                       # read
gh api repos/hffgzktbcc-blip/ounce-core/issues/<n>/comments -f body=...  # comment
gh api -X PATCH repos/hffgzktbcc-blip/ounce-core/issues/<n> -f 'labels[]=ready-for-agent'
```

`PATCH` with `labels[]` replaces the whole label set, so list every label you want to keep.

## Rules

- Closing issues is owner-gated. Comment with the evidence and leave it open. #211 and #212 are closed `not_planned`; do not reopen them.
- Good-first issues are left for outside contributors. Currently #635, #637 and #657 to #663. Write no agent PRs for them. Verify the list with the `good first issue` label before relying on it.
- Merging an outside contributor's PR is owner-gated. Agents may review and comment.
- Post only as `hffgzktbcc-blip`. Never write any person's real name.
- Before picking work, check live state with `scripts/done.sh <keyword>` and [STATUS.md](../../../STATUS.md).
