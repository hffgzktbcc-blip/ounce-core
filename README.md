<div align="center">

# Ounce-Core checks how ARM64 programs behave

Ounce-Core runs supported ARM64 Linux programs through three CPU engines, compares the results with each other and with a reference, and helps you investigate differences.

[![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml)
[![Differential](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml)
[![MIT](https://img.shields.io/badge/License-MIT-84b89e?style=flat-square)](LICENSE)
[![Rust 1.89+](https://img.shields.io/badge/Rust-1.89%2B-84b89e?style=flat-square&logo=rust)](Cargo.toml)
[![Release](https://img.shields.io/github/v/release/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)
[![Contributors](https://img.shields.io/github/contributors/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/graphs/contributors)
[![Good first issues](https://img.shields.io/github/issues/hffgzktbcc-blip/ounce-core/good%20first%20issue?style=flat-square&color=84b89e&label=good%20first%20issues)](https://github.com/hffgzktbcc-blip/ounce-core/labels/good%20first%20issue)
[![Discussions](https://img.shields.io/github/discussions/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/discussions)
[![Reddit](https://img.shields.io/badge/Reddit-ounce--core-FF4500?style=flat-square&logo=reddit&logoColor=white)](https://www.reddit.com/search/?q=ounce-core)

[![Ounce-Core in 90 seconds: one program, three engines, one reference. Click to watch the full video.](docs/media/ounce-core-hero.gif)](docs/media/ounce-core-main.mp4)

<sub>[Watch the full 90-second video](docs/media/ounce-core-main.mp4)</sub>

**[Try it in your browser](https://hffgzktbcc-blip.github.io/ounce-core/playground/)** · **[Latest published release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)**

</div>

## What it is

You ship a library built on x86. Will it give the same answer on ARM64? You may not own an ARM64 machine to find out.

Ounce-Core is an open-source Rust tool (MIT) that runs supported ARM64 Linux ELFs with `run-elf` and compares Interpreter, Tier-3 and Tier-4 results with a named reference (an Apple M3, `qemu-aarch64`, a native host build, or the suite's expected values — [which is which](docs/DETAILS.md#where-each-headline-number-comes-from)). Engine agreement is a regression check, not independent proof: the engines share one decoder. The [vision](docs/VISION.md) explains the aim.

It has caught real bugs. In one recorded case, Lua's `math.sin(1)` returned the wrong value even though the three engines agreed with each other. [See the evidence](docs/community/LUA_FP_BUG_WALKTHROUGH.md).

## Quick start

```bash
cargo install --git https://github.com/hffgzktbcc-blip/ounce-core
ounce-core run-elf path/to/program.elf --report-json=-
```

Or, on Linux, the published container (x86_64 and arm64):

```bash
docker run --rm -v "$PWD":/work -w /work ghcr.io/hffgzktbcc-blip/ounce-core:latest run-elf path/to/program.elf --report-json=-
```

Or, from a checkout: `cargo run --release -- run-elf tests/linux-elf/bin/hello.elf`

That default build is the Interpreter and Tier-3. For the Tier-4 JIT, checksums, `--report-json`, and using Ounce-Core as a `cargo test` runner, see the [Quick Start](docs/QUICKSTART.md).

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

## Use it in your CI

```yaml
      - uses: hffgzktbcc-blip/ounce-core@v0.13.0
        with:
          programs: build/myprog                # an AArch64 Linux ELF
```

The job fails if the engines disagree, a run does not finish, or Tier-4 falls back. Inputs, outputs and limits: [GitHub Action](docs/ACTION.md).

## What works today

- **Runs:** static, PIE, and dynamically linked musl Linux ARM64 ELFs (`run-elf`, with `--root` for dynamic programs).
- **Engines:** Interpreter, Tier-3 (a decoded-instruction block cache; the name is historical), and Tier-4 (Cranelift JIT, `--features native-jit`).
- **Checked workloads:** real C libraries and VMs (Lua, SQLite, libpng, LZ4, and others) plus paper-check programs. Counts and references live in the [evidence table](docs/DETAILS.md#where-each-headline-number-comes-from). Caveats live in [LIMITS](docs/LIMITS.md).
- **Not yet:** SVE, SME or MTE; true parallel threads; arbitrary Linux applications; automatic root-cause finding. One self-reported outside pass recorded ([#191](https://github.com/hffgzktbcc-blip/ounce-core/issues/191)); awaiting an independent rerun ([how to rerun a result](docs/REPRODUCE.md)).

What is in flight lives in [STATUS.md](STATUS.md), not here.

## More

- [Quick start](docs/QUICKSTART.md): build, checksums, `--report-json`, `cargo test`
- [GitHub Action](docs/ACTION.md): check AArch64 Linux ELFs in CI
- [Details](docs/DETAILS.md): evidence table, architecture, roadmap, commands
- [Limits](docs/LIMITS.md): what results do and do not prove
- [Real crates](docs/REAL_CRATES.md): memchr, regex-syntax and bytes test suites under `run-elf`, compared with native
- [Reproduce a result](docs/REPRODUCE.md) · [Add a program](docs/ADD_A_PROGRAM.md) · [Contributing](CONTRIBUTING.md) (outside pull requests are welcome; start with [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22))
- [Docs map](docs/README.md) · [Vision](docs/VISION.md) · [Research paper](https://hffgzktbcc-blip.github.io/ounce-core/research.html)

Ounce-Core runs open-source and synthetic programs you provide; it is not designed to load commercial software, firmware or keys. Source and packaged downloads are published only through this repository and its [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) page. Licensed under [MIT](LICENSE).
