# AGENTS.md: the single source of truth for agents

`CLAUDE.md` and `GEMINI.md` only point here. Do not add agent instructions anywhere else.

## What this repo is

`ounce-core run-elf prog.elf` runs an AArch64 Linux ELF in safe Rust and compares the result with a named reference. Engines share one decoder, so engine agreement is regression evidence only. Name the reference, give counts and limits, and never write "proof".

## Scope and anti-drift rules

- Work only on the explicit ticket. One purpose per branch and per PR. No drive-by refactors.
- Never weaken an assertion, loosen a tolerance, skip a test, or edit an expected hash or golden value to make CI green. Fix the cause, or report that you cannot.
- Keep failures visible. Keep expectations fixed while repairing.
- Do not add handoff, orchestration, persona or planning scripts or documents.
- Do not touch `Cargo.toml`, `Cargo.lock` or release metadata unless the ticket says so.
- Verify before you claim: read the file, run the command, check CI on the head SHA.
- Commit no keys, retail content or firmware. Commit without `Co-authored-by` trailers.
- Commit as `SomeAssemblyRequired`, with no AI attribution trailers (`Co-authored-by`, "Generated with").
- Code PRs wait on separate branches until `v1.0.0` is tagged on `main` (2026-12-07).
- Keep replies brief and direct.
- Owner-only: git tags, GitHub releases, Marketplace listing, crates.io publishing, merging outside contributors' PRs, closing issues, posts outside GitHub.

## Settled decisions

- **v1.0.0 frozen contract ([#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481)):** the `ounce.run.v1` report schema, the core `run-elf` flags, and the public API of `src/lib.rs`. `ounce.trace.v1` stays unfrozen until a second consumer exists.
- **Safe-Rust core:** `src/` is 100% safe Rust. `unsafe` lives only in dedicated crates under `crates/` (check with `bash scripts/check_unsafe_boundary.sh`).
- **One roadmap:** `STATUS.md` is the only active roadmap and in-flight list. Other plans under `docs/` are historical context, not assignments.
- **Out of scope:** Switch/NRO/Horizon code, a hosted hardware-checking API, an MCP server.

## Required checks before you push

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release --locked
```

Also run `cargo test --release --locked --features native-jit` when you touch Tier-4, and `--features nce` when you touch `ounce-nce` or `src/cpu/nce.rs`.

## Docs

A user-visible change updates README, `docs/QUICKSTART.md` or `docs/LIMITS.md`, and `CHANGELOG.md` under `## Unreleased`, or the PR body says `Docs: none, <reason>`.
