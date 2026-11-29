## Summary
<!-- One or two sentences explaining what changed and why. Link any related issue. -->

## Public documentation impact
<!-- Update affected README, Quick Start, limits and Unreleased changelog alongside a user-visible behaviour change. -->
- Docs updated: <!-- name affected files and the user-facing outcome -->
<!-- If not needed instead put one complete line: Docs: none — internal-only change because ... -->

## How tested
<!-- Exact commands run and observed output. Pull request CI runs a Linux smoke slice (ubuntu-latest, plus ubuntu-24.04-arm for Tier-4 and native execution) and the unit-test job on GitHub-hosted Apple Silicon (macos-latest, macOS arm64). Windows is not run on pull requests. If CI cannot cover a machine you need for this change and you have that hardware, please run the check and paste the output. -->

## AI assistance
<!-- Tool/model used and what it did, or "None". -->

## Limitations
<!-- Untested cases, known limitations, or environmental constraints. -->

## Checklist
- [ ] `scripts/gate.sh` passes (or state what could not run)
- [ ] Tests added for new behaviour (or note why none are needed)
- [ ] Commits are signed off (`git commit -s`)
- [ ] No keys, firmware, retail software, dumps, or incompatible licensed code
- [ ] Safe Rust preserved in `src/` (`unsafe` confined to existing boundary crates)
- [ ] No fabricated compatibility or performance claims; limitations plainly stated
