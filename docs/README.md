# Find the right Ounce-Core document

This index points you to instructions, verified results, and the current status. Start here when you do not know which file is current. **Live** files describe how the project works
today. **History** files record what was true on a past date; they are not tasks and not rules.
Before starting any work run `scripts/done.sh <issue number or keyword>` (searches merged history,
changelog and release notes) so shipped work is not redone.

For every user-visible change, follow the [family public documentation contract](PUBLIC_DOCS_CONTRACT.md): update the affected public docs in the same PR; the lightweight [docs impact check](../scripts/check_public_docs.py) will ask for an explanation if none change.

## For agents (live)
| Need | File |
|---|---|
| Working rules (single source) | [../AGENTS.md](../AGENTS.md) (`CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md` point to it and to STATUS.md) |
| Setup, branch names, claims, **known traps** | [AGENT_SETUP.md](AGENT_SETUP.md); phone/hub workflow [AGENT_HUB.md](AGENT_HUB.md) |
| In flight, and decisions waiting on the owner | [../STATUS.md](../STATUS.md) |
| Historical Core backlog | [PLAN.md](PLAN.md) (finished-task evidence: [history/PLAN-COMPLETED.md](history/PLAN-COMPLETED.md)). Not today's to-do list |
| Current priorities | [../STATUS.md](../STATUS.md), then live GitHub issues, PRs and releases. The [family roadmap](roadmap/OUNCE_FAMILY_1_YEAR_ROADMAP.md) and [education roadmap](roadmap/OUNCE_EDUCATION_ROADMAP.md) are historical, not plans |
| What the project does **not** prove | [LIMITS.md](LIMITS.md), [CAPABILITY_SCOPE.md](CAPABILITY_SCOPE.md) |
| What shipped, by release | [Latest published GitHub release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest); [../CHANGELOG.md](../CHANGELOG.md) for releases and unreleased changes; [releases/](releases/) for historical notes |

## For readers: start with a task

- **Choose the right project:** [Ounce-Core or DeckStream, and which siblings are archived](FAMILY.md).

- **See why verification matters (no installation):** read the [Lua wrong-answer case study](community/LUA_FP_BUG_WALKTHROUGH.md). It links the original mismatch, the fix and the exact recorded evidence.
- **Run a supported program:** follow the [Quick Start](QUICKSTART.md), then use [Add a Program](ADD_A_PROGRAM.md) for your own test.
- **Investigate a mismatch:** start with [`diverge`](DIVERGE.md) and the [run report schema](OUNCE_RUN_V1_SCHEMA.md).
- **Check a published result:** use the [reproduction guide](REPRODUCE.md), read the [limits](LIMITS.md), and share outside results through [issue #248](https://github.com/hffgzktbcc-blip/ounce-core/issues/248).
- **Understand what is shipped:** open the [latest published release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) for the current tag and evidence; dated notes such as [v0.10.0](releases/v0.10.0.md) remain historical.

## Using and verifying (live)
- Quick start: [QUICKSTART.md](QUICKSTART.md); reproduce results: [REPRODUCE.md](REPRODUCE.md); add a test program: [ADD_A_PROGRAM.md](ADD_A_PROGRAM.md); full reference: [DETAILS.md](DETAILS.md)
- GitHub Action for CI: [ACTION.md](ACTION.md)
- CLI: [INSTRUCTION_DIAGNOSIS.md](INSTRUCTION_DIAGNOSIS.md), [DIVERGE.md](DIVERGE.md), run report schema [OUNCE_RUN_V1_SCHEMA.md](OUNCE_RUN_V1_SCHEMA.md), CI instruction budgets [INSN_BUDGETS.md](INSN_BUDGETS.md), step trace and first-divergence schema [OUNCE_TRACE_V1_SCHEMA.md](OUNCE_TRACE_V1_SCHEMA.md), v1.0 compatibility contract (DRAFT, owner decision pending) [CONTRACT_V1.md](CONTRACT_V1.md)
- Apps: [PLAYGROUND.md](PLAYGROUND.md), [INTERACTIVE_LAB.md](INTERACTIVE_LAB.md), [WORKBENCH_UI.md](WORKBENCH_UI.md)
- Evidence and method: [verify/README.md](verify/README.md); dated results stay under `verify/` ([audio case](verify/AUDIO_CHANNEL_CASE.md), [census](verify/CENSUS_2026-11-08.md), [stress](verify/STRESS_2026-11-08.md), [issue shortlist](verify/ISSUE_SHORTLIST.md))
- Research record (a dated preprint, not guidance): [research/OUNCE_CORE_AARCH64_VERIFICATION_2026.md](research/OUNCE_CORE_AARCH64_VERIFICATION_2026.md)
- Repository review (dated coverage, findings and **unverified security/code gaps**): [20 November 2026 audit](audits/2026-11-20-repository-review.md)

## Code layout
`src/main.rs` (dispatch only) -> `src/lib.rs` and `src/cli/` (commands) -> `src/cpu`, `mmu`, `linux` (runtime); `crates/` holds the isolated unsafe-capable crates. See [AGENT_SETUP.md](AGENT_SETUP.md#known-traps-each-one-has-cost-real-time).

## Design notes
Live: [architecture/layers.json](architecture/layers.json), [VISION.md](VISION.md).
Shipped or dropped (banner at the top of each; code is the truth): [design/m4-native-jit.md](design/m4-native-jit.md) and [design/m4-native-linking.md](design/m4-native-linking.md) shipped as `native-jit`. Archived: [history/design/](history/design/).

## Legal and provenance (live)
[PROVENANCE.md](PROVENANCE.md), [CLEAN_ROOM.md](CLEAN_ROOM.md), [LICENSE_DISPOSITION.md](LICENSE_DISPOSITION.md) (the current disposition), [DEPENDENCY_LICENSE_AUDIT.md](DEPENDENCY_LICENSE_AUDIT.md) (dated snapshot). The release notice review is `RELEASE_NOTICE_REVIEW.json`; if CI says its hashes are stale, see trap 1 in [AGENT_SETUP.md](AGENT_SETUP.md). Provenance is audited; do not re-inventory.

## Community (live engineering docs)
[COMMUNITY_VERIFICATION_GUIDE.md](COMMUNITY_VERIFICATION_GUIDE.md), [community/START_HERE.md](community/START_HERE.md), [community/GLOSSARY.md](community/GLOSSARY.md), [community/EXTERNAL_TEST_REPORT.md](community/EXTERNAL_TEST_REPORT.md), [community/TRY_THIS_WEEK.md](community/TRY_THIS_WEEK.md) (time-boxed; check the issues it names are still open), [community/OUTSIDE_REPRODUCTION_2026.md](community/OUTSIDE_REPRODUCTION_2026.md) (dated snapshot; live work is [STATUS.md](../STATUS.md); E1 remains recorded in PLAN.md), [GITHUB_FREE_TOOLING.md](GITHUB_FREE_TOOLING.md), [IMPROVEMENT_IDEAS.md](IMPROVEMENT_IDEAS.md) (ideas list, not a backlog).

## History (never take work or rules from here)
- [history/handoffs/](history/handoffs/): every past agent handoff note
- [roadmap/OUNCE_FAMILY_1_YEAR_ROADMAP.md](roadmap/OUNCE_FAMILY_1_YEAR_ROADMAP.md): the November 2026 family plan; the sibling repositories it names are archived, so it is a record, not a plan
- [history/PLAN-2026-11-07.md](history/PLAN-2026-11-07.md), [history/PLAN-COMPLETED.md](history/PLAN-COMPLETED.md): old plans and finished-task evidence
- [history/E2_DECISION_MEMO.md](history/E2_DECISION_MEMO.md): one-day owner memo; decisions are recorded in LICENSE_DISPOSITION.md
- [history/outreach/](history/outreach/), [history/community/](history/community/): marketing drafts, naming research, recruitment lead lists. These are **owner/marketing material, not agent tasks**.
- [history/OUR_JOURNEY.md](history/OUR_JOURNEY.md): founder narrative; [history/](history/): provenance remediation drafts and reports

## Keep live documentation clear and current

Use this checklist when changing the README, website, quick starts, status pages, releases or contributor guides. Historic releases and dated experiment records remain unchanged unless you are correcting a factual error in their stated historical context.

1. **Name the actor and use a verb.** Write "Ounce-Core runs supported ARM64 programs and compares their outputs" instead of "ARM64 multi-engine differential execution verification". Say what a developer can do next.
2. **Lead with the outcome.** Give readers a short task or reason to care before introducing terms such as `FPCR`, `NRO`, `Tier-4` or `CMIF`. Link the [glossary](community/GLOSSARY.md) when a term matters.
3. **Keep claims bounded.** State the tested input, engine, hardware or CI job. "Passed on these 51 workloads" is evidence; "runs any ARM64 application" is not. A green CI badge does not mean an outside developer reproduced a result.
4. **Separate shipped from planned.** Check live tags, merged PRs, CI and [the latest release notes](releases/v0.10.0.md) before saying "unreleased", "not yet merged" or "coming soon". Keep genuinely draft contracts clearly marked draft.
5. **Update the source, not just the rendered copy.** The roadmap table in [DETAILS.md](DETAILS.md) is generated from [roadmap/milestones.json](roadmap/milestones.json). Change both consistently through `scripts/render_roadmap.py` or its source; do not hand-edit a generated claim alone.
6. **Preserve evidence and limitations.** Simplify sentences, not test results. Keep legal notices, licence attribution, source links, dates, unsupported features and failure reports intact.
7. **Release notes must use absolute links.** Files under `docs/releases/` are published as GitHub Release bodies by `release.yml`, where relative links resolve to 404s. Always use full `https://github.com/hffgzktbcc-blip/ounce-core/blob/vX.Y.Z/...` URLs.

Before proposing a documentation-only PR, run `python3 scripts/check_links.py`, `python3 scripts/check_pins.py`, and inspect the diff for outdated counts or commands that no longer match their scripts. These checks catch link and version mistakes, not every inaccurate claim.
