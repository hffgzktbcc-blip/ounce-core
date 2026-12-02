---
name: verify
description: Use when you need to run, dispatch or report a verification suite (differential, Big Tech library, real-crates) for ounce-core.
---

# Verifying ounce-core results

Read first: [docs/agents/lessons.md](../../../docs/agents/lessons.md) (divergences already traced, so you do not rediscover them; add an entry, a regression test and a log line for each new one), then [docs/REPRODUCE.md](../../../docs/REPRODUCE.md), [docs/verify/README.md](../../../docs/verify/README.md), [docs/LIMITS.md](../../../docs/LIMITS.md).

## Run locally

Build with Tier-4, then use a pinned zig (0.17.1, `pip install ziglang==0.17.1`):

```sh
cargo build --release --features native-jit
python3 scripts/verify_linux_elf.py --harness lz4 --work target/repro/lz4 \
  --engines interpreter tier3 tier4 \
  --host-cc 'python3 -m ziglang cc' --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
```

- `--harness` takes a name from `docs/verify/differential.json`. `--work` must be a new directory. `--qemu qemu-aarch64` adds an independent reference. `--engines native` (AArch64 Linux, build with `--features "nce native-jit"`) compares `run-elf --cpu=native` on exit code and stdout only; `skipped-*` verdicts are not passes. `--opt`, `--budget` as in REPRODUCE.md.
- Named suites: `scripts/verify/{blake3,crates,libwebp,s2n-bignum,secp256k1,sgp4,simdjson}.sh`. Each header comment lists its env vars (for example `ZIG`, `OUNCE_CORE`).
- Real crates (memchr, regex-syntax, bytes, smallvec, miniz_oxide): `scripts/verify/crates.sh`; results in [docs/REAL_CRATES.md](../../../docs/REAL_CRATES.md).

## Dispatch on GitHub

`differential.yml` has `workflow_dispatch` inputs `target`, `runners` (`linux-arm`, `macos-arm`, `windows`, `all`), `engines` (`interpreter tier3 tier4 native`; `native` needs `runners=linux-arm`), `opt` (`O1`, `O2`, `O3`, `O3_M1`). Use REST; `gh` porcelain and GraphQL may be blocked in cloud sessions:

```sh
gh api -X POST repos/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/dispatches \
  -f ref=main -f 'inputs[target]=<t>' -f 'inputs[runners]=linux-arm'
```

`target` is `default`, a suite name above, `crates`, `crate-<name>`, or a harness name. Read results with `gh api repos/hffgzktbcc-blip/ounce-core/commits/<sha>/check-runs`.

## Honesty rules

- Name the reference for every number (host build, `qemu-aarch64`, Apple M3, expected values). See the evidence table in [docs/DETAILS.md](../../../docs/DETAILS.md#where-each-headline-number-comes-from).
- A maintainer-side or agent rerun is not an outside reproduction. Never write "independently reproduced" for it.
- Engine agreement is a regression check only: the engines share one decoder.
- Never fabricate results, run ids or counts. Quote the log or run link. A missing tool is a limitation, not a pass.
- Do not rerun a suite that already passed on the same inputs (same commit, target, engines, opt).
