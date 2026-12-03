<div align="center">

# Ounce-Core checks how ARM64 programs behave

A Rust ARM64 Linux user-mode emulator that runs a supported program on three CPU engines and compares the output with a named reference.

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

Ounce-Core runs supported ARM64 Linux ELFs with `run-elf` on three engines — an interpreter, a block cache (Tier-3), and a Cranelift JIT (Tier-4) — and compares the results with each other and with a named reference (an Apple M3, `qemu-aarch64`, a native host build, or the suite's expected values; [which is which](docs/DETAILS.md#where-each-headline-number-comes-from)). Engine agreement is a regression check, not independent proof: the engines share one decoder.

It has caught real bugs that way. In one recorded case, Lua's `math.sin(1)` returned the wrong value even though the three engines agreed with each other. A hardware reference showed the mistake. [See the evidence](docs/community/LUA_FP_BUG_WALKTHROUGH.md).

| | qemu-user | Ounce-Core |
| --- | --- | --- |
| Purpose | Run a binary compiled for one architecture ABI on a host with a different ABI, using CPU and syscall emulation ([QEMU README](https://gitlab.com/qemu-project/qemu/-/blob/master/README.rst)) | Run a supported ARM64 Linux ELF and compare results across three engines and a named reference ([evidence table](docs/DETAILS.md#where-each-headline-number-comes-from)) |
| CPU engines | — | Interpreter, Tier-3 block cache, and Tier-4 Cranelift JIT |
| Result comparison | Not specified in the QEMU README | Engines compared with each other and with a named reference. Agreement is a regression check, not independent proof: the engines share one decoder. |
| Documented scope | Linux and BSD userspace interfaces ([QEMU README](https://gitlab.com/qemu-project/qemu/-/blob/master/README.rst)) | Supported musl Linux ARM64 ELFs, with the gaps in [LIMITS](docs/LIMITS.md) |

## Quick start

**In your browser**, no install: [open the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/).

**On your machine**, install from [crates.io](https://crates.io/crates/ounce-core) (`cargo install ounce-core` or `cargo binstall ounce-core`), pull the Linux container, or download a release archive from [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) (Linux x86-64, Linux arm64, macOS arm64, Windows x86-64; no Intel macOS archive).

```bash
# Install from crates.io (or prebuilt binary via cargo-binstall):
cargo install ounce-core
# or: cargo binstall ounce-core

# Linux container (x86_64 and arm64) with the bundled hello program:
git clone --depth 1 https://github.com/hffgzktbcc-blip/ounce-core.git
cd ounce-core
docker run --rm -v "$PWD":/work -w /work \
  ghcr.io/hffgzktbcc-blip/ounce-core:latest \
  run-elf tests/linux-elf/bin/hello.elf
```

### Verify your download

Every tagged release publishes `.sha256` files, a combined `SHA256SUMS` file, SPDX 2.3 SBOMs (`ounce-core-<target>.spdx.json`), and GitHub build-provenance attestations:

```bash
# 1. Check SHA-256 (macOS / Linux / Windows PowerShell):
shasum -a 256 -c ounce-core-macos-arm64.tar.gz.sha256
sha256sum -c ounce-core-linux-arm64.tar.gz.sha256
# Windows: (Get-FileHash -Algorithm SHA256 ounce-core-windows-x86_64.zip).Hash.ToLower()

# 2. Verify cryptographic GitHub build provenance:
gh attestation verify ounce-core-linux-arm64.tar.gz --repo hffgzktbcc-blip/ounce-core
```

See the [Quick Start](docs/QUICKSTART.md) for `SHA256SUMS`, SBOM details, and `cargo test` runner setup.

Or, from a checkout with Rust 1.89 or newer:

```bash
cargo build --release --locked
cargo run --release --locked -- run-elf tests/linux-elf/bin/hello.elf
```

A clean `hello.elf` run prints `hello from aarch64 linux` on stdout, a short `[run-elf] engine=Tier-3 ...` line on stderr, and exits 0.

The default build is the Interpreter and Tier-3. Release binaries and `cargo install ounce-core` include Tier-4; for `--report-json` and `cargo test` runner usage, see the [Quick Start](docs/QUICKSTART.md).

## Use it in your CI

```yaml
      - uses: hffgzktbcc-blip/ounce-core@v0.13.1
        with:
          programs: build/myprog                # an AArch64 Linux ELF
```

The job fails if the engines disagree, a run does not finish, or Tier-4 falls back. The Action is self-tested on Linux x86-64, Linux arm64, macOS arm64 and Windows x86-64. Inputs, outputs and limits: [GitHub Action](docs/ACTION.md).

## What works today

- **Runs:** static, PIE, and dynamically linked musl Linux ARM64 ELFs (`run-elf`, with `--root` for dynamic programs).
- **Engines:** Interpreter, Tier-3 (a decoded-instruction block cache; the name is historical), and Tier-4 (Cranelift JIT, `--features native-jit`). `run-elf --cpu=native` (build with `--features nce`, AArch64 Linux host only) runs a static ELF on the host CPU, including synchronous `SIGILL`, `SIGBUS`, and guarded `SIGSEGV` fault delivery to guest handlers ([limits](docs/LIMITS.md#native-execution---cpunative)).
- **Checked workloads:** real C libraries and VMs (Lua, SQLite, libpng, LZ4, and others) plus paper-check programs. Counts and references live in the [evidence table](docs/DETAILS.md#where-each-headline-number-comes-from). Caveats live in [LIMITS](docs/LIMITS.md).
- **Not yet:** SVE, SME or MTE; true parallel threads; arbitrary Linux applications; automatic root-cause finding. No outside reproduction is recorded yet ([how to rerun a result](docs/REPRODUCE.md)).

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

To rerun the verify suite on your fork: open the fork's **Actions** tab and enable workflows if GitHub says they are not being run ([workflows do not run on a fork until you enable them](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)). Then open **Differential verification** and choose **Run workflow** (`workflow_dispatch`). Leave the target as `default` for the usual Linux ELF and library run, or name a harness (`lz4`, `sqlite`, `lua`, …) or a `scripts/verify/<name>.sh` suite. To run the 102 paper checks, dispatch the **CI** workflow the same way (that also expands the full OS matrix, so it is heavier). [Scheduled workflows stay off on forks by default](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/disable-and-enable-workflows); leave them off unless you want those minutes. See [manually running a workflow](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow).

Starter ideas, all against real files on current `main`:

- Add a syscall: constants and the `LinuxState::dispatch` match in [`src/linux/syscalls.rs`](src/linux/syscalls.rs).
- Add a Linux ELF program or verify target: [Add a Program](docs/ADD_A_PROGRAM.md), [`docs/verify/linux-elf/`](docs/verify/linux-elf/README.md) and [`docs/verify/differential.json`](docs/verify/differential.json).
- Add or tidy a paper check under [`docs/verify/papers/`](docs/verify/papers/README.md).
- Try a local lab session: `cargo run --release --locked -- lab` ([`src/lab.rs`](src/lab.rs), [`site/lab.html`](site/lab.html)).
- Add a small `tests/linux-elf` fixture and wire it through the existing runner tests.

## More

- [Quick start](docs/QUICKSTART.md): build, checksums, `--report-json`, `cargo test`
- [GitHub Action](docs/ACTION.md): check AArch64 Linux ELFs in CI
- [Details](docs/DETAILS.md): evidence table, architecture, roadmap, commands
- [Limits](docs/LIMITS.md): what results do and do not prove
- [Real crates](docs/REAL_CRATES.md): memchr, regex-syntax, bytes, smallvec and miniz_oxide test suites under `run-elf`, compared with native
- [Reproduce a result](docs/REPRODUCE.md) · [Add a program](docs/ADD_A_PROGRAM.md) · [Contributing](CONTRIBUTING.md) (outside pull requests are welcome; start with [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22))
- [Docs map](docs/README.md) · [Vision](docs/VISION.md) · [Research paper](https://hffgzktbcc-blip.github.io/ounce-core/research.html)

Ounce-Core runs open-source and synthetic programs you provide; it is not designed to load commercial software, firmware or keys. Source and packaged downloads are published only through this repository and its [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) page. Licensed under [MIT](LICENSE).
