# Docs index

Ounce-Core runs 64-bit ARM Linux programs and lets you check the answer. This page sorts every document in `docs/` by what you want to do. New here? Read the [project README](../README.md) first; it stands alone.

## I want to...

| I want to... | Read |
|---|---|
| Try it in a minute | [README quick start](../README.md#quick-start), then [Quick Start](QUICKSTART.md) for checksums, `--report-json` and `cargo test` |
| See the science results | [science/ front door](../science/README.md), the [README table](../README.md#science-you-can-check); the receipts are in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts) ([site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md)) |
| Understand how results are verified | [verify/README.md](verify/README.md), the [paper checks](verify/paper-checks/README.md), the [hardware fuzzer](verify/insn-fuzzer/README.md), and [what each headline number is compared with](DETAILS.md#where-each-headline-number-comes-from) |
| Know what does not work | [LIMITS.md](LIMITS.md) |
| Rerun a published result | [REPRODUCE.md](REPRODUCE.md) |
| See one real bug story | [Lua `sin(1)`: our own bug, caught by testing](community/LUA_FP_BUG_WALKTHROUGH.md) |
| Use it in CI | [ACTION.md](ACTION.md) |
| Contribute | [CONTRIBUTING.md](../CONTRIBUTING.md), [fork it and try it](FORK_IT.md), [START_HERE](community/START_HERE.md) |
| Read the long "what runs today" list | [WHAT_WORKS_TODAY.md](WHAT_WORKS_TODAY.md) |

Everything below is the fuller map. **Live** files describe how the project works today. **History** files record what was true on a past date; they are not tasks and not rules. [STATUS.md](../STATUS.md) is the **internal work list** for maintainers and agents (daily-changing work lives only there); it is not a guide for visitors.

Before starting any work run `scripts/done.sh <issue number or keyword>` (searches merged history, changelog and release notes) so shipped work is not redone. For every user-visible change, follow the [public documentation contract](PUBLIC_DOCS_CONTRACT.md): update the affected public docs in the same PR; the [docs impact check](../scripts/check_public_docs.py) will ask for an explanation if none change.

## For maintainers and agents

| Need | File |
|---|---|
| What is in flight, and decisions waiting on the owner (internal work list) | [../STATUS.md](../STATUS.md) |
| Working rules for agents | [../AGENTS.md](../AGENTS.md). Setup and traps: [AGENT_SETUP.md](AGENT_SETUP.md); shared dev container: [DEVCONTAINER.md](DEVCONTAINER.md) |
| Run a program | [Quick Start](QUICKSTART.md), then [Add a Program](ADD_A_PROGRAM.md) for your own test |
| What results do and do not prove | [LIMITS.md](LIMITS.md). Legal and clean-room scope: [CAPABILITY_SCOPE.md](CAPABILITY_SCOPE.md) |
| Evidence, architecture, commands, roadmap | [DETAILS.md](DETAILS.md) |
| GitHub Action for CI | [ACTION.md](ACTION.md) |
| Real Rust crates' test suites under `run-elf` | [REAL_CRATES.md](REAL_CRATES.md) |
| Reproduce a published result | [REPRODUCE.md](REPRODUCE.md), then [open a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) |
| Why verification matters (no install) | [Lua wrong-answer case study](community/LUA_FP_BUG_WALKTHROUGH.md) |
| Which Ounce project to use | [FAMILY.md](FAMILY.md) |
| What shipped | [Latest published release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest); [../CHANGELOG.md](../CHANGELOG.md); dated notes under [releases/](releases/) |

## Using and verifying

- CLI: [`diverge`](DIVERGE.md), [run report schema](OUNCE_RUN_V1_SCHEMA.md), [trace schema](OUNCE_TRACE_V1_SCHEMA.md), [instruction diagnosis](INSTRUCTION_DIAGNOSIS.md), [CI instruction budgets](INSN_BUDGETS.md), v1.0 compatibility contract (Stages 1 & 2 frozen; Stage 3 prepared) [CONTRACT_V1.md](CONTRACT_V1.md)
- Apps: [workbench, lab and playground](WORKBENCH_UI.md)
- Evidence and method: [verify/README.md](verify/README.md). Dated results stay under `verify/`
- Legal and provenance: [PROVENANCE.md](PROVENANCE.md), [CLEAN_ROOM.md](CLEAN_ROOM.md), [LICENSE_DISPOSITION.md](LICENSE_DISPOSITION.md), [DEPENDENCY_LICENSE_AUDIT.md](DEPENDENCY_LICENSE_AUDIT.md)
- Community: [START_HERE.md](community/START_HERE.md), [glossary](community/GLOSSARY.md), [verification guide](COMMUNITY_VERIFICATION_GUIDE.md), [report template](community/EXTERNAL_TEST_REPORT.md), [ways to try it](community/TRY_THIS_WEEK.md)
- Design: [architecture/layers.json](architecture/layers.json), [VISION.md](VISION.md). Shipped notes: [design/m4-native-jit.md](design/m4-native-jit.md), [design/m4-native-linking.md](design/m4-native-linking.md)
- Code layout: `src/main.rs` (dispatch) → `src/lib.rs` and `src/cli/` → `src/cpu`, `mmu`, `linux`; isolated unsafe-capable crates are in `crates/`. See [AGENT_SETUP.md](AGENT_SETUP.md#known-traps-each-one-has-cost-real-time).


## History (never take work or rules from here)

- [PLAN.md](PLAN.md): closed November 2026 Core backlog (finished-task evidence: [history/PLAN-COMPLETED.md](history/PLAN-COMPLETED.md)). Not today's to-do list.
- [history/IMPROVEMENT_IDEAS.md](history/IMPROVEMENT_IDEAS.md): dated ideas hunt, not a backlog
- [community/OUTSIDE_REPRODUCTION_2026.md](community/OUTSIDE_REPRODUCTION_2026.md): dated snapshot
- [history/](history/): provenance memos and records, the completed-plan log, the commit-ID map
- Dated research and audits: [research/OUNCE_CORE_AARCH64_VERIFICATION_2026.md](research/OUNCE_CORE_AARCH64_VERIFICATION_2026.md) (preprint: self-published, not peer reviewed; it describes a Switch homebrew runtime removed on 29 Nov 2026), [audits/](audits/)

## Keep live documentation clear and current

Use this checklist when changing the README, website, quick starts, status pages, releases or contributor guides. Historic releases and dated experiment records remain unchanged unless you are correcting a factual error in their stated historical context.

1. **Name the actor and use a verb.** Write "Ounce-Core runs supported ARM64 programs and compares their outputs" instead of "ARM64 multi-engine differential execution verification". Say what a developer can do next.
2. **Lead with the outcome.** Give readers a short task or reason to care before introducing terms such as `FPCR` or `Tier-4`. Link the [glossary](community/GLOSSARY.md) when a term matters.
3. **Keep claims bounded.** State the tested input, engine, hardware or CI job. "Passed on these 51 workloads" is evidence; "runs any ARM64 application" is not. A green CI badge does not mean an outside developer reproduced a result.
4. **Separate shipped from planned.** Check live tags, merged PRs, CI and [the latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) before saying "unreleased", "not yet merged" or "coming soon". Keep genuinely draft contracts clearly marked draft.
5. **One place per fact.** [STATUS.md](../STATUS.md) is the only page that should carry daily-changing work. Do not copy run counts or in-flight tasks into the README or the vision. Numbers belong in the [evidence table](DETAILS.md#where-each-headline-number-comes-from) or a dated report under `docs/verify/`; maturity labels belong in [LIMITS.md](LIMITS.md).
6. **Update the source, not just the rendered copy.** The roadmap table in [DETAILS.md](DETAILS.md) is generated from [roadmap/milestones.json](roadmap/milestones.json). Change both consistently through `scripts/render_roadmap.py` or its source; do not hand-edit a generated claim alone.
7. **Preserve evidence and limitations.** Simplify sentences, not test results. Keep legal notices, licence attribution, source links, dates, unsupported features and failure reports intact.
8. **Release notes must use absolute links.** Files under `docs/releases/` are published as GitHub Release bodies by `release.yml`, where relative links resolve to 404s. Always use full `https://github.com/hffgzktbcc-blip/ounce-core/blob/vX.Y.Z/...` URLs.

Before proposing a documentation-only PR, run `python3 scripts/check_links.py`, `python3 scripts/check_pins.py`, and inspect the diff for outdated counts or commands that no longer match their scripts. These checks catch link and version mistakes, not every inaccurate claim.
