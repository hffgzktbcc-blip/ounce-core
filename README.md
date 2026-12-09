<div align="center">

# Ounce-Core checks how ARM64 programs behave

This safe-Rust ARM64 Linux user-mode emulator and differential verifier runs static, PIE, and dynamic (`musl` and Ubuntu `glibc`) ELFs on three emulated engines — Interpreter, Tier-3, and Tier-4 — plus an optional `--cpu=native` host mode. It compares the emulated engines with each other, adds a Linux/AArch64 host reference when the host can run the program, and tries to locate emulated-engine divergences with `diverge --root-cause`.

[![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml)
[![Differential](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml)
[![Release](https://img.shields.io/github/v/release/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)
[![MIT](https://img.shields.io/badge/License-MIT-84b89e?style=flat-square)](LICENSE)
[![Good first issues](https://img.shields.io/github/issues/hffgzktbcc-blip/ounce-core/good%20first%20issue?style=flat-square&color=84b89e&label=good%20first%20issues)](https://github.com/hffgzktbcc-blip/ounce-core/labels/good%20first%20issue)

[![Ounce-Core in 90 seconds: one program, three engines, one reference. Click to watch the full video.](docs/media/ounce-core-hero.gif)](docs/media/ounce-core-main.mp4)

<sub>[Watch the full 90-second video](docs/media/ounce-core-main.mp4)</sub>

**[Try it in your browser](https://hffgzktbcc-blip.github.io/ounce-core/playground/)** · **[Latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)** · **[Website](https://hffgzktbcc-blip.github.io/ounce-core/)**

</div>

## Why ounce-core

You ship a library built on x86. Will it give the same answer on ARM64? You may not own an ARM64 machine to find out, and a program that "runs" can still return the wrong number.

Ounce-Core runs supported ARM64 Linux ELFs with `run-elf` on three emulated engines — Interpreter, Tier-3, and Tier-4 — plus an optional `--cpu=native` host mode, and compares the results with each other and with a named reference (an Apple M3, `qemu-aarch64`, a native host build, or the suite's expected values; [which is which](docs/DETAILS.md#where-each-headline-number-comes-from)). Engine agreement is a regression check, not independent proof: the engines share one decoder.

It has caught real bugs that way. In one recorded case, Lua's `math.sin(1)` returned the wrong value even though the three engines agreed with each other. A hardware reference showed the mistake. [See the evidence](docs/community/LUA_FP_BUG_WALKTHROUGH.md).

| | qemu-user | Ounce-Core |
| --- | --- | --- |
| Purpose | Run a binary compiled for one architecture ABI on a host with a different ABI, using CPU and syscall emulation ([QEMU README](https://gitlab.com/qemu-project/qemu/-/blob/master/README.rst)) | Run a supported ARM64 Linux ELF and compare results across three engines and a named reference ([evidence table](docs/DETAILS.md#where-each-headline-number-comes-from)) |
| CPU engines | — | Interpreter, Tier-3 block cache, and Tier-4 Cranelift JIT |
| Result comparison | Not specified in the QEMU README | Engines compared with each other and with a named reference. Agreement is a regression check, not independent proof: the engines share one decoder. |
| Documented scope | Linux and BSD userspace interfaces ([QEMU README](https://gitlab.com/qemu-project/qemu/-/blob/master/README.rst)) | Supported static, PIE, and dynamic (`musl` & verified Ubuntu 24.04 `glibc`) Linux ARM64 ELFs, with the gaps in [LIMITS](docs/LIMITS.md) |

## Quick start

**In your browser**, no install: [open the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/).

**On your machine**, install from [crates.io](https://crates.io/crates/ounce-core) (`cargo install ounce-core` or `cargo binstall ounce-core`), pull the Linux container, or download a release archive from [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) (Linux x86-64, Linux arm64, macOS arm64, Windows x86-64; no Intel macOS archive).

```bash
# From crates.io, built from source:
cargo install ounce-core                         # Interpreter and Tier-3
cargo install ounce-core --features native-jit   # adds Tier-4 (current stable Rust)
# or the prebuilt release binary, which includes Tier-4:
cargo binstall ounce-core

# Linux container (x86_64 and arm64) with the bundled hello program:
git clone --depth 1 https://github.com/hffgzktbcc-blip/ounce-core.git && cd ounce-core
docker run --rm -v "$PWD":/work -w /work \
  ghcr.io/hffgzktbcc-blip/ounce-core:latest \
  run-elf tests/linux-elf/bin/hello.elf
```

**Verify your download:** every release ships `.sha256` files, `SHA256SUMS`, SPDX 2.3 SBOMs (`ounce-core-<target>.spdx.json`), and GitHub build provenance attestations (`shasum -a 256 -c` / `sha256sum -c` / `Get-FileHash`, plus `gh attestation verify ounce-core-<platform>.tar.gz --repo hffgzktbcc-blip/ounce-core`; [details](docs/QUICKSTART.md#verify-your-download)).

Or, from a checkout with Rust 1.89 or newer:

```bash
cargo build --release --locked
cargo run --release --locked -- run-elf tests/linux-elf/bin/hello.elf
```

A clean `hello.elf` run prints `hello from aarch64 linux` on stdout, a short `[run-elf] engine=Tier-3 ...` line on stderr, and exits 0.

The default build, including a plain `cargo install ounce-core`, is the Interpreter and Tier-3. Release binaries include Tier-4; from crates.io, use `cargo install ounce-core --features native-jit`. For `--report-json` and `cargo test` runner usage, see the [Quick Start](docs/QUICKSTART.md).

## Use it in your CI

```yaml
      - uses: hffgzktbcc-blip/ounce-core@v1.0.1
        with:
          programs: build/myprog                # an AArch64 Linux ELF
```

In the default `diverge` mode the job fails if the engines disagree or a run does not finish; set `require-tier4: 'true'` to also fail when Tier-4 could not be checked. In `run` mode a silent engine fallback fails the job by default (`fail-on-fallback`). The Action is self-tested on Linux x86-64, Linux arm64, macOS arm64 and Windows x86-64. Listed on [GitHub Marketplace](https://github.com/marketplace/actions/ounce-core-arm64-check); inputs, outputs and limits: [GitHub Action](docs/ACTION.md).

## What works today

- **Runs:** static, PIE, and dynamically linked Linux ARM64 ELFs (`run-elf`, with `--root` for dynamic programs — `musl` programs such as Alpine `apk --version`, plus Ubuntu 24.04 `aarch64-linux-gnu` `glibc` `echo`, `cat`, `tr`, `wc`, `base64`, `sha256sum`, `grep`, `sed`, `sort`, `awk`, `gzip`, `diff`, `tar --version`, `git --version`, and `python3 -S` with `json`/`hashlib`/`math`, plus `file`/`jq`/`sqlite3` when installed on the runner).
- **Engines:** Interpreter, Tier-3 (a decoded-instruction block cache; the name is historical), and Tier-4 (Cranelift JIT, `--features native-jit`). The `src/` emulator is safe Rust; the optional Tier-4 crate (`ounce-recompiler`, `exec` module) and native-execution crate (`ounce-nce`, `arena` and `exec` modules) have small, named `unsafe` boundaries ([details](docs/DETAILS.md#safe-rust-by-construction)). `run-elf --cpu=native` (`--features nce`, AArch64 Linux and macOS `-static-pie`) runs on the host CPU with synchronous `SIGILL`/`SIGBUS`/guarded `SIGSEGV` delivery ([limits](docs/LIMITS.md#native-execution---cpunative)).
- **CPU extensions & fault model:** fixed 128-bit VL unpredicated and predicated SVE subsets PRs 1–7 ([#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648): `P0–P15`, `LD1`/`ST1` including widening and narrowing forms, `LDR`/`STR Pt/Zt`, `INDEX`/`SEL`/`COMPACT`, `ZIP`/`UZP`/`TRN`/`EXT`/`TBL`/`REV` permutes, `SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU`/`FCVT` conversions (the permutes and conversions compared with Neoverse N2 hardware at a 128-bit vector length; other SVE instructions are spec-derived, not hardware-compared), `BRKA`/`BRKB`, `CNTP`, integer & `softfp` FP arithmetic/min-max/FMA/horizontal reductions; `AT_HWCAP` still does not advertise SVE yet), `FEAT_FlagM` + `FEAT_FlagM2` (`CFINV`, `SETF8`, `SETF16`, `RMIF`, `AXFLAG`, `XAFLAG`, advertising `HWCAP_FLAGM`/`HWCAP2_FLAGM2`/`ID_AA64ISAR0_EL1.TS=2`), `FEAT_AES`/`SHA1`/`SHA2`/`SHA3`/`SHA512`/`SM3`/`SM4`, `FEAT_BF16`/`I8MM`/`FP16`/`FCMA`, and spec-accurate `SIGILL`/`SIGBUS` signal delivery.
- **Root-cause bisection & performance:** `diverge --root-cause` tries to locate a divergence between emulated engines in their instruction traces and reports the recorded deltas when it finds one. On macOS ARM64, XSBench `-m event -s small -l 5000` Interpreter wall time dropped from 53.628 to 26.156 s (2.05x across three changes, #844, #851 and #853; two trials each).
- **v1.0 release:** `v1.0.1` is live (released `2026-12-07`), with Stages 1 & 2 of [#481](https://github.com/hffgzktbcc-blip/ounce-core/issues/481) frozen (`ounce.run.v1`, core `run-elf` CLI flags, cleaned-up `src/lib.rs` API); `ounce.trace.v1` remains unfrozen pending a second active consumer.
- **Checked workloads:** real C libraries and VMs (`Lua`, `SQLite`, `libpng`, `LZ4`, `xxHash`, `miniz`), `Arm optimized-routines`, Berkeley `SoftFloat-3` / `TestFloat-3e`, 59 Linux ARM64 ELF harnesses in [`differential.yml`](.github/workflows/differential.yml), real `crates.io` test suites (`byteorder` 680/680, `bitflags` 48/48, `cfg-if` 3/3, `memchr`, `regex-syntax`, `bytes`, `smallvec`, `miniz_oxide`), `ubuntu-24.04-arm` hardware fuzzing (1M random words + TestFloat), and numerics conformance checks (`AlphaFold2 FAPE`, `AlphaGenome`, `AlphaGo`, `MuZero`, `GraphCast`, `RDKit`, and more). Counts and references live in the [evidence table](docs/DETAILS.md#where-each-headline-number-comes-from); caveats live in [LIMITS](docs/LIMITS.md).
- **Not yet:** full SVE (beyond the 128-bit VL auto-vectorisation subsets), SVE2, SME, or MTE; true parallel threads; `fork` / networking; arbitrary Linux applications. No external developer has independently reproduced these results yet ([how to rerun a result](docs/REPRODUCE.md); [paste your receipt in #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896)).

What is in flight lives in [STATUS.md](STATUS.md), not here.

## Fork it and try it

A fork is your own copy. You can build, change and rerun checks there without write access to this repository, then open a pull request if something is worth sharing. You do not need to be assigned an issue first.

After you fork (use the Fork button on GitHub), this path is about two minutes plus compile time:

```bash
git clone https://github.com/<your-username>/ounce-core.git
cd ounce-core
cargo build --release --locked
cargo run --release --locked -- run-elf tests/linux-elf/bin/hello.elf
cargo test --release --locked
```

A clean `hello.elf` run prints `hello from aarch64 linux` on stdout, a short `[run-elf] engine=Tier-3 ...` line on stderr, and exits 0.

To rerun the verify suite on your fork: open the fork's **Actions** tab and enable workflows if GitHub says they are not being run ([workflows do not run on a fork until you enable them](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)). Then open **Differential verification** and choose **Run workflow** (`workflow_dispatch`). Leave the target as `default` for the usual Linux ELF and library run, or name a harness (`lz4`, `sqlite`, `lua`, …) or a `scripts/verify/<name>.sh` suite. To run the 108 paper checks, dispatch the **CI** workflow the same way (that also expands the full OS matrix, so it is heavier). [Scheduled workflows stay off on forks by default](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/disable-and-enable-workflows); leave them off unless you want those minutes. See [manually running a workflow](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).

Starter ideas, all against real files on current `main`:

- Add a syscall: constants and the `Process::dispatch` match in [`src/linux/syscalls.rs`](src/linux/syscalls.rs).
- Add a Linux ELF program or verify target: [Add a Program](docs/ADD_A_PROGRAM.md), [`docs/verify/linux-elf/`](docs/verify/linux-elf/README.md) and [`docs/verify/differential.json`](docs/verify/differential.json).
- Add or tidy a paper check under [`docs/verify/papers/`](docs/verify/papers/README.md).
- Try the local workbench: `cargo run --release --locked -- ui` ([`src/lab.rs`](src/lab.rs), [`docs/WORKBENCH_UI.md`](docs/WORKBENCH_UI.md)).
- Add a small `tests/linux-elf` fixture and wire it through the existing runner tests.

## More

- [Quick start](docs/QUICKSTART.md): build, checksums, `--report-json`, `cargo test`
- [GitHub Action](docs/ACTION.md): check AArch64 Linux ELFs in CI
- [Details](docs/DETAILS.md): evidence table, architecture, roadmap, commands
- [Limits](docs/LIMITS.md): what results do and do not prove
- [Evidence and saved results](https://github.com/hffgzktbcc-blip/ounce-artifacts): the ounce-artifacts repository ([site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md) of every dated folder)
- [Real crates](docs/REAL_CRATES.md): `byteorder` (680/680), `bitflags` (48/48), `cfg-if` (3/3), `memchr`, `regex-syntax`, `bytes`, `smallvec` and `miniz_oxide` test suites under `run-elf`, compared with native
- [Reproduce a result](docs/REPRODUCE.md) · [Add a program](docs/ADD_A_PROGRAM.md) · [Contributing](CONTRIBUTING.md) (outside pull requests are welcome; start with [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22))
- [Docs map](docs/README.md) · [Vision](docs/VISION.md) · [Preprint](https://hffgzktbcc-blip.github.io/ounce-core/research.html) (self-published, not peer reviewed; describes a Switch homebrew runtime removed on 29 Nov 2026)

Ounce-Core runs open-source and synthetic programs you provide; it is not designed to load commercial software, firmware or keys. Source and packaged downloads are published only through this repository and its [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) page. Licensed under [MIT](LICENSE).
