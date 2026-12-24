# Contribute and verify

One page for everyone who wants to look, help or check. You can explore the project and propose a documentation fix without installing anything. A hardware reproduction needs more tools and a suitable machine. **No PR required. No console files, firmware or keys.** An independently run mismatch, or a failed setup, is valuable evidence. Read [the limits](LIMITS.md) first: a match only applies to the inputs tested.

## Three checks with the release download (no Rust build)

Each block downloads the v1.2.0 release binary, checks it against its `.sha256`, installs the Zig 0.17.1 compiler into a scratch folder, and ends with one line: **MATCH**, **DIFFERENT** or **COULD NOT RUN**. You need bash, curl, git and Python 3 with `venv`, on Linux (x86-64 or arm64) or an Apple Silicon Mac. On Windows use WSL (not tried by us).

```sh
git clone --depth 1 https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core
```

**1. Paper Check: RECOVERY dexamethasone trial** (a small C program; [receipt](science/paper-receipts/32678530/RECEIPT.md)). Expected output SHA-256 starts `dd769a0d`.

```sh
bash scripts/reproduce.sh paper
```

**2. SGP4 on real satellite data** (407 Space-Track element sets, six runs). Expected output SHA-256 starts `530a725b`.

```sh
bash scripts/reproduce.sh sgp4
```

**3. TinyCC compiles itself** (a real C compiler builds its own source on all three engines; [details](verify/tcc-selfhost/README.md)). Expected object SHA-256 starts `f45e541e`.

```sh
bash scripts/reproduce.sh tcc
```

**What a MATCH means.** Your machine got the same bytes we recorded. The three engines share one decoder, so their agreement alone is not independent proof. Each run prints a `real-chip comparison` line: it says **SKIPPED** unless the machine can run the ARM64 program itself, and then you have only compared with our recorded hash. **QEMU is not a real chip**: an arm64 container or VM emulated on an x86 machine does not count as hardware, even if the script reports an ARM64 host.

Tell us what happened, whatever it was, with the [I reproduced this (or tried to)](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=reproduced.yml) form.

## Post a reproducibility receipt

[Issue #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896) collects receipts from `scripts/repro-receipt.sh`. The script runs four bundled AArch64 fixtures (`hello`, `basic_math`, `exitcode`, `memory`) on the engines your binary supports and prints a copy-pasteable Markdown receipt.

1. **Install.** Install [Rust](https://rustup.rs), `git` and a SHA-256 tool (`sha256sum` or `shasum`), then clone the repository:
   ```sh
   git clone https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core
   ```
2. **Run the script.** Let it build the binary:
   ```sh
   bash scripts/repro-receipt.sh --build
   ```
   Add `--jit` to also build Tier-4 (`bash scripts/repro-receipt.sh --build --jit`). To use an existing binary instead, pass `--bin target/release/ounce-core`.
3. **Read the output.** The receipt lists the version, commit and dirty state, host, CPU and `rustc` version, then one table row per fixture and engine with its exit code, stdout SHA-256 and `PASS` or `FAIL`. Each engine is compared with the first engine's result (`interpreter`). `PASS` on every row means the engines agreed; `skipped (needs --features nce)` means the native engine was not built in and is not a failure. `Overall: PASS` means no engine disagreed; `Overall: FAIL` means at least one row differed and the script exits with status 1. The `Receipt SHA-256` line hashes the normalized results table.
4. **Paste it.** Copy the whole fenced Markdown block, including the metadata lines and the `Receipt SHA-256` line, into a comment on [issue #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896). Do not edit the hashes. If a `FAIL` occurred, say which fixture and engine differed. Also mention anything in these steps that was confusing.

## Start here: five browser-only steps
1. **See what Ounce-Core does.** It runs selected ARM64 programs on multiple CPU engines,
   compares their results with recorded references and helps developers investigate differences.
   Read [the latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) and [vision](VISION.md). It does not
   run arbitrary ARM64 or Linux applications.
2. **Inspect one real bug.** Read [why Lua calculated the wrong answer](community/LUA_FP_BUG_WALKTHROUGH.md):
   it shows the initial mismatch, the fix and the recorded hardware-reference check. Or choose
   a harness from [docs/verify](verify/README.md) for more detail. Each recorded result applies
   only to its stated inputs; a roadmap item is a proposal, not a passed test.
3. **See the limits.** [LIMITS.md](LIMITS.md) says, for each claim, what it does not prove,
   and gives the four maturity labels. Unfamiliar word? Try the [glossary](community/GLOSSARY.md).
4. **Choose a first task.** Browse the open
   [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aopen+label%3A%22good+first+issue%22).
   Most are documentation and need only a browser. Comment on an issue to say you are
   taking it, and check first that nobody already has a pull request for it.
   [CONTRIBUTING.md](../CONTRIBUTING.md) explains how to send a change. We aim to
   reply the same day and to review quickly.
5. **Report feedback.** Ask questions in
   [Discussions](https://github.com/hffgzktbcc-blip/ounce-core/discussions). If you ran the
   checks yourself, say what happened with the
   [test report template](community/EXTERNAL_TEST_REPORT.md), including a mismatch or a failed run. The
   [reproduction guide](REPRODUCE.md) explains what counts as an
   outside reproduction.

## Fork it and try it

The five steps above are browser-only. If you want to build and run the
emulator yourself, [fork the repository](https://github.com/hffgzktbcc-blip/ounce-core/fork)
and follow the two-minute path in the [fork guide](FORK_IT.md):
clone your fork, `cargo build --release --locked`, run `tests/linux-elf/bin/hello.elf`,
and `cargo test --release --locked`. The same guide says how to enable
Actions on the fork and dispatch **Differential verification** or **CI**.

## Pick a path

| Time / equipment | Do this | Report |
|---|---|---|
| 2 minutes, browser only | Read the [real Lua wrong-answer case](community/LUA_FP_BUG_WALKTHROUGH.md) or [try the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/); say what was confusing | [Discussions](https://github.com/hffgzktbcc-blip/ounce-core/discussions) |
| Any computer with Rust and Python 3 | Run the Lua comparison (`--harness lua`) from "Rerun a published result" below | [Open a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) |
| Browser/editor, no ARM64 hardware | [Find a currently open beginner issue](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) and improve its documentation or examples | Submit a small PR |
| Rust / systems developer | [Try the open C library harness request #298](https://github.com/hffgzktbcc-blip/ounce-core/issues/298), or [browse currently open help-wanted tasks](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) | Focused PR with tests |

## Rerun a published result
**Use your own machine to check whether a recorded result reproduces.** This guide builds a pinned open-source C library harness twice, once for your host (the reference) and once as a static Linux ARM64 ELF, runs the ELF on Ounce-Core's engines, and compares the outputs byte for byte. You need no ARM64 hardware and no console SDK.

To check your own program instead, see "Check your own library" below. Read [the limits](LIMITS.md) first: a match only applies to the inputs tested.

### What you are reproducing

For each harness listed in `docs/verify/differential.json` (LZ4, xxHash, cJSON, zlib, BLAKE3, Lua, wasm3, Monocypher and others), [`scripts/verify_linux_elf.py`](../scripts/verify_linux_elf.py):

1. fetches the pinned upstream source (a git commit, or a tarball whose SHA-256 is checked);
2. compiles the shared C cases for your host. This is the **reference**;
3. compiles the same cases as a static AArch64 Linux ELF;
4. runs that ELF with `ounce-core run-elf` on each selected engine (`interpreter`, `tier3`, `tier4`);
5. compares each engine's output with the host output **byte for byte**. With `--qemu qemu-aarch64`, the same ELF also runs under `qemu-user` as an independent AArch64 reference.

These are the same commands the `Static Linux ELF` job of [`differential.yml`](../.github/workflows/differential.yml) runs on every pull request that changes `src/`.

### Prerequisites

- Linux, macOS or Windows, on any CPU.
- Rust (stable, via [rustup](https://rustup.rs)), `git` and `python3`.
- A host C compiler and an AArch64 Linux C compiler. The simplest pair is zig, which provides both: `python3 -m pip install ziglang==0.17.1` (the version CI uses).
- Optional: `qemu-aarch64` (`sudo apt-get install qemu-user` on Debian/Ubuntu) for the independent reference.
- Network access (upstream sources are downloaded and hash-checked).

### Steps

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core
git rev-parse HEAD                      # write this down; you will report it

cargo build --release --features native-jit

python3 scripts/verify_linux_elf.py --harness lz4 --work target/repro/lz4 \
  --engines interpreter tier3 tier4 \
  --host-cc 'python3 -m ziglang cc' --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
```

Useful options: `--harness NAME` picks another entry of `docs/verify/differential.json`; `--qemu qemu-aarch64` adds the independent reference; `--opt O2` (or `--opt-matrix O1,O2,O3_M1`) changes the optimization level; `--budget N` raises the instruction budget for large harnesses (CI uses `2000000000` for zlib); `--diverge` also runs `ounce-core diverge` on the built ELF. `--work` must be a new directory, so earlier evidence is never overwritten. Without `--features native-jit`, leave `tier4` out of `--engines`. `--engines native` (`run-elf --cpu=native`) needs an AArch64 Linux host and a `--features nce` build; it is compared on exit code and stdout only, and is recorded as skipped (never as a pass) on another host or for a program the native engine refuses.

### Reading the result

The script prints one JSON line with `failed` and the per-check results, and writes the full record (source and binary hashes, commands, stdout and stderr of every step) to `<work>/report.json`. A byte match with a failing exit status or an engine fallback is not a pass, and neither is a skipped check.

| Check | Meaning if it differs |
|---|---|
| an engine (`interpreter`, `tier3`, `tier4`) | An Ounce-Core engine disagrees with the reference. This is the finding the project exists to produce. |
| `qemu` | `qemu-user` disagrees with your host build. Either the harness is not portable between your host and AArch64 (some harnesses are marked to compare against `qemu` for that reason), or the toolchain differs. |

### Report your result

Open a [new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) using this template.

```
Host: (CPU, OS and version, `uname -m`)
Commit: (git rev-parse HEAD)
Compiler / Rust versions: (`python3 -m ziglang version`, `rustc --version`)
Command: (the exact verify_linux_elf.py command)
Result: failed: false / failed: true
Mismatches: (harness, engine, and the first differing line, if any)
report.json: (attach)
```

- **Reproduction confirmed:** every compared check matches on your host and none was skipped. Say so and attach `report.json`. A confirmed outside rerun is the evidence required to move a claim to *independently reproduced* (see [LIMITS.md](LIMITS.md#maturity-labels-and-where-each-claim-sits)); a maintainer will update the label, not you.
- **Mismatch:** open an issue with the template above and the differing lines from `report.json`. A mismatch is a useful result, not a failed run.
- **Could not run:** report the failing step. A missing prerequisite is documentation we should fix.

## Check your own library
Ounce-Core runs **supported ARM64 Linux ELF programs**, compares results across CPU engines, and records differences. Not every Linux ELF runs. A recorded native-hardware result requires a real ARM64 host or an independently captured reference; engine agreement on one machine is not proof of hardware agreement.

### Quick Start: Verify Your Own AArch64 Library

If you maintain an open-source C or Rust library (such as a parser, codec, rasterizer, or math kernel), start with a small, deterministic test harness. Use an AArch64 host when you need a native-hardware comparison:

#### Step 1: Compile a deterministic test harness
Compile your library + self-test harness as a static AArch64 Linux ELF across multiple compiler optimization flags (e.g. `-O1`, `-O2`, `-O3`, and `-O3 -mcpu=apple_m1`):

```sh
aarch64-linux-gnu-gcc -static -O2 harness.c -lm -o harness_O2.elf
aarch64-linux-gnu-gcc -static -O3 -mcpu=apple_m1 harness.c -lm -o harness_O3_m1.elf
```

#### Step 2: Run Cross-Tier Divergence Checks (`ounce-core diverge`)
Run `ounce-core diverge` on your binary to execute it deterministically across the **Interpreter**, **Tier-3**, and **Tier-4 JIT** engines:

```sh
cargo run --release --features native-jit -- diverge harness_O3_m1.elf --json diverge_report.json
```

`diverge` automatically verifies that:
- Process exit codes match identically across all engines.
- Filtered `stdout` and `stderr` match byte-for-byte.
- Stop reasons (`exited`, `budget`, `fault`, etc.) match with zero silent Tier-4 fallback.
- On Linux AArch64 hosts, `diverge` also runs the ELF natively on host silicon as the ground-truth reference.

*(See [`docs/DIVERGE.md`](DIVERGE.md) for full details and options.)*


### Test a pinned library across optimisation levels

`scripts/verify_linux_elf.py` checks **one named harness** at a time against a host build. It accepts `--harness`, `--work`, `--elf-cc` and a comma-separated value for `--opt-matrix`; these arguments are not optional shortcuts. The work directory must be new for each run.

Build Ounce-Core first, then use a static AArch64 compiler (for example, Zig installed with `pip install ziglang==0.17.1`):

```sh
cargo build --release --locked --features "nce native-jit"
python3 scripts/verify_linux_elf.py \
  --harness yyjson \
  --work /tmp/ounce-yyjson-new-run \
  --elf-cc "python3 -m ziglang cc -target aarch64-linux-musl" \
  --opt-matrix O1,O2,O3_M1 \
  --diverge
```

A run may fail because the program uses an unsupported instruction or system call. Record failures instead of treating matching stdout alone as a pass.

**To check the broader Linux ARM64 matrix**, use `scripts/run_linux_arm64_matrix.py` and [its first-party workload guide](verify/elf-workloads/README.md). The **51-harness matrix passed in CI at the v0.10.0 tag** (the matrix had 58 harnesses on 6 Dec 2026 and has 63 now; [exact job](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/44746386566/job/136322674982)). That count does **not** mean every harness is compatible with every host, optimisation flag, or engine.


### Source and safety boundaries

- **No retail material:** Use open-source and first-party tests. Do not submit firmware, console keys, proprietary SDK code, or retail binaries. Ounce-Core is **not entirely clean-room**: attributed ports from permissively licensed sources are documented in [THIRD_PARTY.md](../THIRD_PARTY.md).
- **Safe-Rust boundary:** `src/` forbids `unsafe` code; the project isolates necessary unsafe operations in separate crates. This does not automatically establish a security sandbox.
- **Recorded evidence:** A `diverge --json` report documents which engines ran, how outputs compared, and whether a native reference was used. A result is only as broad as the programs and inputs checked.

To contribute a new open-source library harness to the gauntlet, see [`docs/ADD_A_PROGRAM.md`](ADD_A_PROGRAM.md).

Maintainer commitment: specific reproduction questions and focused PRs are welcome; no promised response-time SLA. Please do not post passwords or retail keys.
