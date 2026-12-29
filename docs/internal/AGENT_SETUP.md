# Agent setup and known traps

One rule source: root [AGENTS.md](../../AGENTS.md). In flight: [STATUS.md](STATUS.md). Doc map:
[README.md](../README.md). Everything under `docs/history/` (including past handoffs) is
historical record only: do not take tasks or rules from it.

## Environment
`scripts/setup_env.sh` (Linux: checks for Rust and Python, runs `cargo build --locked`). Python 3.9+ for tools; Rust edition 2024 (cargo >= 1.89; the `msrv` CI job checks it).
The [shared dev container](../DEVCONTAINER.md) is the preferred common environment for agents.

## Known traps (each one has cost real time)
1. **Pinned notice hashes.** Editing `Cargo.toml` (even a comment), `Cargo.lock` or
   `THIRD_PARTY_NOTICES.txt` makes the "Release notice packaging" CI job fail with
   `Notice review identity is stale`. `scripts/gate.sh` now catches it locally. If the change is
   intended, look at the `Cargo.lock` diff for new licences, then run
   `python3 scripts/refresh_notice_review.py` and commit the updated `docs/RELEASE_NOTICE_REVIEW.json`.
   For comment-only edits, revert instead.
2. **Pushing again cancels CI.** Each branch keeps only its newest CI run. Failures on an older
   commit after a new push (including a red `Test (...)`
   gate whose jobs all say `cancelled`) are not real. Read the check list for the head commit.
3. **Where the CLI lives.** `src/main.rs` is only `main()`; the command dispatch is in `src/lib.rs`. Help and
   usage text is in `src/cli/usage.rs`; `run-elf` is in `src/linux/`, `diverge`, `census`, `lab` and the trace
   tools have their own modules in `src/`. Add new commands in their own module, not in `main.rs` or the
   dispatch, so parallel PRs do not collide. Each module starts with `use crate::*;`.
4. **Reading CI.** `scripts/gate.sh` is the fast local equivalent. A hosted job that needs
   artifacts from another job fails as a cascade when that job fails; fix the first red job.
   A run that fails only because hosted jobs were cancelled is re-run automatically
   (`ci-rerun-infra.yml`: once, and a second time if those jobs never reached a runner). If it is
   still red, re-run the cancelled job or use "Re-run failed jobs". Re-running only a `Test (...)`
   summary re-reads the stored `cancelled` result and fails again.
5. **Version and link drift is checked in CI.** `python3 scripts/check_pins.py` (Cargo.toml, CITATION.cff, CHANGELOG
   and `docs/releases/` must agree) and `python3 scripts/check_links.py` (no broken relative Markdown links) run as
   tests. When you cut a release or move a doc, run them first.
6. **Warnings and formatting fail CI.** The `lint` job runs `cargo fmt --all --check` (config in `rustfmt.toml`) and
   clippy with `-D warnings` on default and `native-jit,nce` features, on a pinned toolchain (see
   `.github/workflows/ci.yml`); `scripts/gate.sh --check runtime` runs the default-feature clippy pass locally. Run
   `cargo fmt --all` before committing. The one-off reformat of the whole tree is listed in `.git-blame-ignore-revs`; run
   `git config blame.ignoreRevsFile .git-blame-ignore-revs` once so `git blame` skips it. A branch started before that
   commit conflicts on every reformatted line: merge `main`, then run `cargo fmt --all` and commit the result.
7. **Every action is pinned to a commit SHA.** `python3 scripts/check_action_pins.py` (also a test) fails on a
   `uses: owner/repo@v4`. Write `uses: owner/repo@<40-hex sha> # v4`; the SHA is the commit the tag points to, which a
   CI log shows as `Download action repository 'owner/repo@v4' (SHA:...)`. `dtolnay/rust-toolchain` needs an explicit
   `with: toolchain:` once pinned, because it otherwise reads the toolchain from the ref name. Dependabot's
   `github-actions` updates keep the pins current.
8. **Guest exits 0 with wrong output.** Trace syscalls with `run-elf --trace-syscalls` before suspecting the CPU.
   Syscalls that handle file descriptors must use the same descriptor lookup as `read`/`write`, not compare literal fd
   numbers like `1`/`2` (musl `fwrite` flushes via `writev`, which previously returned `EBADF` on scratch files, #673).
9. **Differential harness flags across hosts.** Harness `cflags` in `docs/verify/differential.json` must build on every
   workflow host architecture (`linux-arm`, `macos-arm`, x86-64 — e.g. `zig cc` on AArch64 hosts rejects `-march=armv8-a+crypto`
   as a CPU name, #674). A harness failure before any engine runs is a build failure: report it as "not run", never as
   an engine pass or divergence.
