<div align="center">

<img src="assets/ounce-core-banner.svg" alt="ounce-core, part of the Ounce ecosystem with ounce-artifacts and assay" width="100%">

# Ounce-Core

**Run 64-bit ARM Linux programs on your laptop - then check the answer.**
Three engines execute the same program, and the result is compared against a named outside reference - real ARM silicon first, QEMU second. Safe Rust core (the optional JIT tier runs generated code), one download, no Docker or VM. Not a QEMU replacement.

[![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml) [![Differential](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml) [![Conformance scoreboards](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/conformance-scoreboards.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/conformance-scoreboards.yml) [![Benchmark vs QEMU](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/bench-vs-qemu.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/bench-vs-qemu.yml) [![Release](https://img.shields.io/github/v/release/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) [![Downloads](https://img.shields.io/github/downloads/hffgzktbcc-blip/ounce-core/total)](https://github.com/hffgzktbcc-blip/ounce-core/releases) [![MIT](https://img.shields.io/badge/License-MIT-84b89e?style=flat-square)](LICENSE) [![Safety scans](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/trust-scan.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/trust-scan.yml) [![CodeQL and cargo-deny](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/rust-security.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/rust-security.yml) [![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/hffgzktbcc-blip/ounce-core/badge)](https://scorecard.dev/viewer/?uri=github.com/hffgzktbcc-blip/ounce-core)

**[Try it in your browser](https://hffgzktbcc-blip.github.io/ounce-core/playground/)** · **[Latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)** · **[Website](https://hffgzktbcc-blip.github.io/ounce-core/)**

</div>

## Why it is different

Ounce-Core is not a faster QEMU. It is a *correctness* emulator: you run an ARM64 Linux program, and you can check the answer across all emulated engines and real silicon hardware targets.

| In ten seconds | What it means |
|---|---|
| **Checked against real chips** | The same instruction words run on an Apple M3, an Arm server chip and the emulator, and every difference is reported - integer scalar, atomics and branches so far. It found real bugs; they are fixed and recorded. |
| **Real-world workloads, with receipts** | Satellite orbits from 407 real TLEs, a clinical trial's printed numbers, exoplanet ephemerides, an orbit table that *did not* reproduce, analogue Hawking runs - each with a receipt in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts), misses included. Evidence kept with the emulator; the science receipt product is [Assay](https://github.com/hffgzktbcc-blip/assay). |
| **Checked against itself** | Deterministic runs with exact instruction counts, a system-call trace, a JSON report and a browser playground. Engines agreeing is a regression check, never the correctness claim. |
| **Runs real software** | 24 pure-Rust crates' own test suites give the same per-test results as a native run, also on an Arm server ([crates](docs/REAL_CRATES.md)). SQLite, Lua, QuickJS, zlib, zstd and LZ4 are among [71 differential harnesses](docs/verify/differential.json). |
| **One download** | Release archives for Windows, macOS and Linux; no Docker, no VM. QEMU's user mode runs only on Linux and BSD hosts. |

## Quick start

Zero install: **[open the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/)**.

**New on `main`, due in [v1.3.0](docs/releases/v1.3.0.md) (28 December):** GDB debugging (`run-elf --gdb=PORT`); a Tier-4 that compiles vector loads, stores, floating-point and simple atomics, and no longer spends time compiling code that runs only a few times; many fixes found by running everyday programs, so shell pipelines, timers, waits, forked processes and shared memory behave much closer to Linux ([limits](docs/LIMITS.md)); `signalfd` and `sigwait`; more SVE and an experimental 256-bit SVE mode (`run-elf --sve-vl=256`). The archive below is v1.2.0, without these; `cargo install --git https://github.com/hffgzktbcc-blip/ounce-core` builds `main` (add `--features native-jit` for Tier-4).

On your machine, with the v1.2.0 release archive (Linux x86-64 and arm64, macOS Apple Silicon, Windows x86-64; Intel Mac and Windows on Arm archives start with the release after v1.3.0). This Linux/macOS example is the Apple Silicon one; pick your platform's archive from [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest):

```bash
curl -LO https://github.com/hffgzktbcc-blip/ounce-core/releases/download/v1.2.0/ounce-core-macos-arm64.tar.gz
tar xzf ounce-core-macos-arm64.tar.gz                 # gives ./ounce-core
curl -LO https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-core/main/tests/linux-elf/bin/hello.elf
./ounce-core run-elf hello.elf --trace-syscalls --report-json=report.json
```

It prints `hello from aarch64 linux`, a `[run-elf] engine=Tier-3 instructions=17 syscalls=2` line, the system calls it made, and writes the JSON report. For Linux use `ounce-core-linux-x86_64.tar.gz` or `ounce-core-linux-arm64.tar.gz`; for Windows use `ounce-core-windows-x86_64.zip`. From the release after v1.3.0 there are also `ounce-core-macos-x86_64.tar.gz` (Intel Mac) and `ounce-core-windows-arm64.zip` (Windows on Arm). Each release ships `.sha256` files, `SHA256SUMS`, SBOMs and build attestations ([verify your download](docs/QUICKSTART.md#verify-your-download) with `sha256sum -c`, `gh attestation verify`, `scripts/verify-release.sh <archive>`, or by building the same tag from source). Also available: `cargo install ounce-core` and a [container](docs/QUICKSTART.md#install-from-cratesio-container-or-source).

## Is this safe to run? Check it yourself
Guest programs cannot open network sockets, keep `/tmp` in memory, and see your files only through a read-only `--root`; `diverge` on a Linux ARM64 host also runs the program natively, outside the sandbox. Every push to main and every pull request is scanned for committed secrets (gitleaks) and known malware (ClamAV). [SAFETY.md](docs/SAFETY.md) lists what each command touches, the commands to rerun every scan, how to build and run with no network, and how to check a download.

## Reproduce our results in one command
`git clone --depth 1 https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core && bash scripts/reproduce.sh paper`
The last line is the verdict: **MATCH** (same result we recorded), **DIFFERENT** (the numbers came out different) or **COULD NOT RUN** (something stopped it, which is useful to know too). Needs bash, curl, git and Python 3 on Linux or an Apple Silicon Mac. Other checks: `sgp4`, `tcc` ([all three](docs/REPRODUCE.md)).
Tell us how it went: [I reproduced this (or tried to)](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=reproduced.yml). Failed or different attempts are welcome.

## Science you can check

The science receipt product is [Assay](https://github.com/hffgzktbcc-blip/assay), a sibling with its own identity; the checks and receipts here are evidence kept with the emulator.

Each row is a published result rebuilt as a small program. Every receipt says what was and was not checked. A match means the numbers come out of the method; it does not mean the paper's wider claims are right.

| Result | What it is, in plain words | Outcome | Receipt |
|---|---|---|---|
| **SGP4 satellite orbits** | The standard model for predicting satellite positions, run on 407 real [Space-Track](https://www.space-track.org) element sets for 6 satellites (Hubble, ISS, Aqua, NOAA-19, Landsat 8, GOES-16). | All six emulator runs print the same 15,059 propagated points, byte for byte, as the same program running natively on a real ARM server chip (GitHub `ubuntu-24.04-arm` run 46833157538). This checks the emulator, not how accurate SGP4 is. | [RESULTS.md](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/spacetrack-sgp4/2026-12-02/RESULTS.md) |
| **Paper Check: RECOVERY dexamethasone trial** (NEJM 2021) | Do the printed death counts and percentages agree with each other? | 2 of 2 percentages reproduce (482/2104 = 22.9%, 1110/4321 = 25.7%). The age-adjusted headline could not be checked from the abstract. Same output on all three engines and an Apple M3. | [Receipt](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/papers/32678530/2026-12-09) |
| **Paper Check: exoplanet transit ephemerides** (Ivshina & Winn 2022) | Refit 382 planets' transit times and compare with the paper's tables. | 247 of 324 refitted rows pass all marks under at least one reading; the claimed ephemerides match the observations for 218 of 382 rows. No newer observations tested. | [Receipt](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/papers/2202.03401/2026-12-09) |
| **Paper Check: orbit table** (De Leo & Pontani 2022, Table 2) | Rerun the paper's own orbit model and compare with its printed table. | **Does not reproduce** under the receipt's own pre-declared rule: 0 of 4 rows pass. The receipt predates the current "could not check" default verdict and is kept as a legacy example in [Assay](https://github.com/hffgzktbcc-blip/assay). This one ran natively in Python, not under the emulator. | [Receipt](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/papers/s42496/2026-12-08) |
| **110 published known-answer checks** | Small ARM64 programs check specification/reference vectors and paper numeric results against published expected values, and are compared with a native build. | **Not 110 paper reproductions.** The [check README](docs/verify/paper-checks/README.md) separates specification/reference vectors from paper-result evidence and names the three own-C machine checks. | [Folder](docs/verify/paper-checks/README.md) |
| **Quantum calculations** (classical simulations, no quantum hardware) | The hydrogen molecule's ground-state energy from arXiv:0907.3642, and small Rydberg-atom simulations. | The energy comes within 1e-4 Ha of the printed value, and ounce-core and QEMU print the same bytes (the reference there is QEMU, not a chip). The Rydberg runs are compared with Pasqal's free cloud simulator. | [Molecule](docs/science/paper-receipts/0907.3642/RECEIPT.md) · [Atoms](docs/science/paper-receipts/pasqal-rydberg/RECEIPT.md) |
| **Analogue Hawking radiation** | A classical computer simulation of a fluid-flow analogue of a black-hole horizon. No quantum hardware, not real black holes. | Its built-in self-test passed (matches Bogoliubov theory in the uniform case). A small configuration run under ounce-core matched native Python on an Apple M3 on all three engines (5,153,264,108 instructions, 16,907 system calls). The large 2,000-trajectory run was done natively on x86-64, outside the emulator. On 26 December, 480 of 6,000 full-length trajectories also ran under ounce-core, all identical to an Arm chip. The full-length trajectories can be rerun on ARM64 Ubuntu 24.04 ([how](tools/analogue-hawking/OUNCE_RUN.md)); no script here builds the Python folder for the small Apple M3 run. | [Archive](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/analogue-hawking) · [how it was run](tools/analogue-hawking/OUNCE_RUN.md) |

**Check one yourself:** [three copy-paste checks with the release download](docs/REPRODUCE.md#three-checks-with-the-release-download-no-rust-build), then tell us with the [I reproduced this (or tried to)](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=reproduced.yml) form. All the science in one place: [docs/science/](docs/science/README.md). More dated receipts: [ounce-artifacts site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md). No outside developer has independently reproduced these results yet ([how to rerun one](docs/REPRODUCE.md); [paste your receipt in #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896)).

## Tested against real ARM chips

The [instruction fuzzer](docs/verify/insn-fuzzer/README.md) generates random instruction words, runs them on a real chip and in the emulator, and compares registers, flags and memory. Results from the committed logs and PRs:

| Family | Chips | Result |
|---|---|---|
| Integer scalar ([#1014](https://github.com/hffgzktbcc-blip/ounce-core/pull/1014)) | Apple M3 and GitHub's Arm server, 68,929 words each | 0 mismatches. Found one gap: `SMULH`/`UMULH` with `Ra` not 31 did not run here; fixed in [#1018](https://github.com/hffgzktbcc-blip/ounce-core/pull/1018). |
| Atomics ([#1015](https://github.com/hffgzktbcc-blip/ounce-core/pull/1015)) | Apple M3 and GitHub's Arm server | A real bug: an atomic crossing a 16-byte block should fault, and the emulator did not (580 words differed). Fixed; 0 differences afterwards on the M3. |
| Conditional branches | Apple M3 and Neoverse-N2, 81,288 words each | 0 differences. Not covered: `BL` and register branches. |

Not covered yet: system instructions, and a store-exclusive that succeeds (the `excl` family covers load-exclusives and failing store-exclusives). These are random words on two chips, so they check those families only, not the whole instruction set. Also compared with hardware: Berkeley TestFloat, SVE permutes and conversions ([LIMITS](docs/LIMITS.md)).

## Our own bug, caught by testing

In November 2026 Lua's `math.sin(1)` returned 1.1585 instead of about 0.84147 under Ounce-Core. That was our bug: the interpreter used the wrong sign in the fused multiply-subtract instructions `FNMADD` and `FNMSUB`. All three engines agreed with each other, so they could not see it; a separately built reference from real hardware did. The fix and its tests are recorded. [Read the story](docs/community/LUA_FP_BUG_WALKTHROUGH.md).

## Where this is headed

The long version is [VISION.md](docs/VISION.md): understand why programs fail, and show when they work - for working scientists in any field, not only papers. The near-term direction:

- **Outside reproduction.** One developer outside the project reruns a receipt and reports a result - the real test of the whole approach. [How to rerun one](docs/REPRODUCE.md); [paste your receipt in #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896).
- **Paper packages you can rerun** - and a tool a scientist can point at their own results: drop a paper in (anyone can), check its numbers and method, and use the receipt in their own tests and papers. Includes the ones that missed.
- **Numeric-portability CI.** "Does my C library behave identically on ARM64 and x86?" Build it, run it, diff it - no ARM hardware needed to reproduce a report.
- **A conformance suite other emulators can run**, and more of this one checked against real hardware.

## Use QEMU (or GitHub's free native ARM runners) instead if...

> Ounce-Core runs bounded ARM64 Linux programs; guest threads and processes take turns, one at a time. Pick something else when you need:
>
> - **ARM containers or whole applications**: use QEMU, Docker with `binfmt`, or a native ARM machine.
> - **CI on a public repository**: GitHub's `ubuntu-24.04-arm` runners are free and native.
> - **Networking or real parallel threads**: not supported (threads and forked processes run one at a time).
> - **Speed**: on the one long program timed against its chip, Tier-4 ran about 70 times slower ([measured 9 December with v1.0.1](docs/verify/long-run-speed/README.md)).
> - **x86 programs on an ARM machine, or a whole operating system**: use QEMU full-system or Rosetta.

## Start here

[Try it](#quick-start) · [Science results](#science-you-can-check) · [How it is verified](docs/verify/README.md) ([reproduce](docs/REPRODUCE.md)) · [Limits](docs/LIMITS.md) (what a pass does not prove) · [Docs index](docs/README.md) · [Contributing](CONTRIBUTING.md): start with [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) or [fork it and try it](docs/FORK_IT.md).

## In CI

```yaml
      - uses: hffgzktbcc-blip/ounce-core@v1.2.0
        with:
          programs: build/myprog                # an AArch64 Linux ELF
```

The job fails if the engines disagree or a run does not finish. Inputs, outputs and limits: [GitHub Action](docs/ACTION.md), listed on [GitHub Marketplace](https://github.com/marketplace/actions/ounce-core-arm64-check).

## How it works (the jargon, one sentence each)

- **Engine**: a way of executing ARM64 instructions. The emulator has three: the **Interpreter** (decodes and runs one instruction at a time), **Tier-3** (a cache of decoded blocks of instructions; the name is historical) and **Tier-4** (a Cranelift JIT that compiles blocks to host code, built with `--features native-jit`; release binaries include it).
- **`--cpu=native`**: an optional mode that runs the program directly on the host CPU when the host is ARM64.
- **Engines agree is not "correct"**: all three engines share one decoder, so their agreement is a regression check only. Correctness is judged against a named reference (a real chip, a native build, or a published value). Say which reference, give the counts and the limits.
- **`diverge --root-cause`**: finds the first instruction where two engines disagree.
- **Safe Rust**: the emulator in `src/` avoids `unsafe`; the optional Tier-4 and native-execution crates have small, named `unsafe` boundaries ([details](docs/DETAILS.md#safe-rust-by-construction)).

More detail: [what runs today](docs/WHAT_WORKS_TODAY.md) · [evidence table](docs/DETAILS.md) · [terms](docs/community/GLOSSARY.md) · [vision](docs/VISION.md). Ounce-Core runs open-source and synthetic programs you provide; it is not designed to load commercial software, firmware or keys. Source and packaged downloads are published only through this repository and its [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) page. The [preprint](docs/research/OUNCE_CORE_AARCH64_VERIFICATION_2026.md) is self-published, not peer reviewed, and describes a Switch homebrew runtime removed on 29 Nov 2026. [STATUS.md](docs/internal/STATUS.md) is the internal work list. Licensed under [MIT](LICENSE).
