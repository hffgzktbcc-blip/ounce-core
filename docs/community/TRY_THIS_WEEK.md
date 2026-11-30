# Ways to try Ounce-Core

A standing menu of useful outside tests, not a list that is updated every week. Check that any issue it names is still open before starting work.

**No PR required. No console files, firmware or keys.** An independently run mismatch—or a failed setup—is valuable evidence.

## Pick a path

| Time / equipment | Do this | Report |
|---|---|---|
| 2 minutes, browser only | Read the [real Lua wrong-answer case](LUA_FP_BUG_WALKTHROUGH.md) or [try the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/); say what was confusing | [Discussions](https://github.com/hffgzktbcc-blip/ounce-core/discussions) |
| Any computer with Rust and Python 3 | Run the scoped Lua comparison below | [Open a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) |
| Browser/editor, no ARM64 hardware | [Find a currently open beginner issue](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) and improve its documentation or examples | Submit a small PR |
| Rust / systems developer | [Try the open C library harness request #298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298), or [browse currently open help-wanted tasks](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) | Focused PR with tests |

## A Lua comparison

Use public, authorized test inputs only. This path needs Rust, Git, Python 3, `qemu-aarch64` and an internet connection for pinned open-source sources (see [full setup](../REPRODUCE.md)). It checks **one named harness**, rather than trying every program:

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core.git
cd ounce-core
git rev-parse HEAD  # record the exact code under test

cargo build --release --locked --features native-jit
python3 -m pip install ziglang==0.17.1
python3 scripts/verify_linux_elf.py --harness lua --work target/lua-rerun \
  --engines interpreter tier3 tier4 --qemu qemu-aarch64 --budget 4000000000 \
  --host-cc 'python3 -m ziglang cc' --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
```

Open `target/lua-rerun/report.json` and inspect the individual check results. Skipped or blocked checks are **not** a pass.

Record the commit, CPU, OS, Rust and zig versions, exact command, per-engine results and any error. Review the JSON before sharing; redact identifying paths and credentials. Use the [external report template](EXTERNAL_TEST_REPORT.md) and post it in [a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new). A fresh run on your machine is valuable even when it differs or is blocked. Do not call a run independently reproduced unless the retained evidence supports that narrow claim.

## What this is not

Ounce-Core is an experimental ARM64 execution-and-verification lab, **not** general Linux application compatibility or a retail-game runner. Coverage is partial; a local match is not universal proof. See [limits](../LIMITS.md).

**Maintainer commitment:** specific reproduction questions and focused PRs are welcome; no promised response-time SLA. Please do not post passwords, protected game assets or retail keys.
