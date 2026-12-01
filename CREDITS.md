# Credits

Licences and legal notices stay in `LICENSE`, `THIRD_PARTY.md` and
`THIRD_PARTY_NOTICES.txt`; this file records who did what. Credit is not a licence grant.

## Project
- **hffgzktbcc-blip** (also committing as SomeAssemblyRequired): owner, direction, review.

## AI coding agents (recorded via `Co-authored-by` trailers in Git history)
- **Codex** (OpenAI): corpus preparation, diagnosis CLI, provenance audit and
  remediation preparation, workflow tooling. See `docs/history/handoffs/CODEX_HANDOFF.md` and
  `docs/PROVENANCE.md` (and archived `docs/history/PROVENANCE_REMEDIATION_REPORT.md`).
- **Claude** (Anthropic): workflow simplification, release work, multi-agent setup.
- **GitHub Copilot** (coding agent and Autofix): assorted fixes and PRs.
- **Dependabot**: security alerts.

## External sources and people
- **ITotalJustice**: reported libnx issue #685 and authored `audout-channel-test`,
  the input for the audio-channel case (`docs/verify/AUDIO_CHANNEL_CASE.md`). No endorsement implied.
- **Beehtrix**: implemented `fsync` and `fdatasync` for `run-elf` (#773, fixing #728).
- **switchbrew** (switch-examples, libnx, nx-hbmenu), **fincs** (hybrid_app),
  **Raufang** (switch-hello-world): corpus programs built unchanged in CI (`docs/PROVENANCE.md`).
- **Mesa NAK** (Collabora, Valve, Mesa contributors), **envytools** contributors,
  **Ryujinx Team**, **seedds** (nxnative): MIT-licensed references; notices in `THIRD_PARTY.md`.
- Authors of the Rust crates in `THIRD_PARTY_NOTICES.txt`.

Missing or wrong credit: open an issue or PR.
