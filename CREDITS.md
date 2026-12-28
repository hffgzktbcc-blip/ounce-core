# Credits

Licences and legal notices stay in `LICENSE`, `THIRD_PARTY.md` and
`THIRD_PARTY_NOTICES.txt`; this file records who did what. Credit is not a licence grant.

## Project
- **hffgzktbcc-blip** (also committing as SomeAssemblyRequired): owner, direction, review.

## AI coding agents (recorded via `Co-authored-by` trailers in Git history)
- **Codex** (OpenAI): corpus preparation, diagnosis CLI, provenance audit and
  remediation preparation, workflow tooling.
- **Claude** (Anthropic): emulator features and fixes, tests, documentation, release work.
- **GitHub Copilot** (coding agent and Autofix): assorted fixes and PRs.
- **Dependabot**: security alerts.
- **Cursor** and **MiMo**: assorted changes.

## External sources and people
- **ITotalJustice**: reported libnx issue #685 and authored `audout-channel-test`,
  the input for the audio-channel case (`docs/verify/AUDIO_CHANNEL_CASE.md`). No endorsement implied.
- **Beehtrix**: implemented `fsync` and `fdatasync` for `run-elf` (#773, fixing #728).
- **Ibrahim Kazi**: identity and process system calls for `run-elf` (#468); reproduction links (#296).
- **Jay**: `madvise` no longer stops a run (#672).
- **MoussaouiWassime**: fixed an unaligned memory range fault (#20).
- **cyzcz**: outside reproduction reports, and the path-independent digest fix (#193).
- **Abdullah-5603**: the link check also checks `#section` anchors.
- **bugs0000**: the census tool rejects unknown options.
- **Yurii Bakurov**: the public docs check skips Rust test modules.
- **AbhijitK20**: how to post a reproducibility receipt (#1583).
- **siddiqar32**: checked the research page's references (#301).
- **YuuGR1337**: corrected the README's claim about safe Rust (#948).
- **Akshayasri M** (README badges, #1560), **Alima** (contributing guide, #665), **Kratos** (workbench
  wording, #696), **watson wang** (support levels, #667), **Flávio Martil** (changelog, contributing and
  source header fixes).
- **switchbrew** (switch-examples, libnx, nx-hbmenu), **fincs** (hybrid_app),
  **Raufang** (switch-hello-world): corpus programs once built unchanged in CI.
- **Mesa NAK** (Collabora, Valve, Mesa contributors), **envytools** contributors,
  **Ryujinx Team**, **seedds** (nxnative): MIT-licensed references; notices in `THIRD_PARTY.md`.
- Authors of the Rust crates in `THIRD_PARTY_NOTICES.txt`.

Missing or wrong credit: open an issue or PR.
