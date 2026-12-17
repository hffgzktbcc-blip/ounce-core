<div align="center">

# Ounce-Core

**Run 64-bit ARM Linux programs on your laptop - then check the answer.**
Three engines execute the same program, and the result is compared against a named outside reference - real ARM silicon first, QEMU second. Written in safe Rust, one download, no Docker or VM. Not a QEMU replacement.

[![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml)
[![Differential](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml)
[![Release](https://img.shields.io/github/v/release/hffgzktbcc-blip/ounce-core?style=flat-square&color=84b89e)](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest) [![Downloads](https://img.shields.io/github/downloads/hffgzktbcc-blip/ounce-core/total)](https://github.com/hffgzktbcc-blip/ounce-core/releases)
[![MIT](https://img.shields.io/badge/License-MIT-84b89e?style=flat-square)](LICENSE)
[![Safety scans](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/trust-scan.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/trust-scan.yml)
[![CodeQL and cargo-deny](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/rust-security.yml/badge.svg)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/rust-security.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/hffgzktbcc-blip/ounce-core/badge)](https://scorecard.dev/viewer/?uri=github.com/hffgzktbcc-blip/ounce-core)

**[Try it in your browser](https://hffgzktbcc-blip.github.io/ounce-core/playground/)** · **[Latest release](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest)** · **[Website](https://hffgzktbcc-blip.github.io/ounce-core/)**

</div>

## Why it is different

Ounce-Core is not a faster QEMU. It is a *correctness* emulator: you run an ARM64 Linux program, and you can check the answer across all emulated engines and real silicon hardware targets.

| In ten seconds | What it means |
|---|---|
| **Checked against real chips** | The same instruction words run on an Apple M3, an Arm server chip and the emulator, and every difference is reported - integer scalar, atomics and branches so far. It found real bugs; they are fixed and recorded. |
| **Checked against published science** | Satellite orbits from 407 real TLEs, a clinical trial's printed numbers, exoplanet ephemerides, an orbit table that *did not* reproduce, analogue Hawking runs - each with a receipt in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts), misses included. |
| **Checked against itself** | Deterministic runs with exact instruction counts, a system-call trace, a JSON report and a browser playground. Engines agreeing is a regression check, never the correctness claim. |
| **One download** | Release archives for Windows, macOS and Linux; no Docker, no VM. QEMU's user mode runs only on Linux and BSD hosts. |

## Quick start

Zero install: **[open the playground](https://hffgzktbcc-blip.github.io/ounce-core/playground/)**.

On your machine, with the v1.1.1 release archive (Linux x86-64 and arm64, macOS Apple Silicon, Windows x86-64; no Intel Mac archive). This Linux/macOS example is the Apple Silicon one; pick your platform's archive from [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest):

```bash
curl -LO https://github.com/hffgzktbcc-blip/ounce-core/releases/download/v1.1.1/ounce-core-macos-arm64.tar.gz
tar xzf ounce-core-macos-arm64.tar.gz                 # gives ./ounce-core
curl -LO https://raw.githubusercontent.com/hffgzktbcc-blip/ounce-core/main/tests/linux-elf/bin/hello.elf
./ounce-core run-elf hello.elf --trace-syscalls --report-json=report.json
```

It prints `hello from aarch64 linux`, a `[run-elf] engine=Tier-3 instructions=17 syscalls=2` line, the system calls it made, and writes the JSON report. For Linux use `ounce-core-linux-x86_64.tar.gz` or `ounce-core-linux-arm64.tar.gz`; for Windows use `ounce-core-windows-x86_64.zip`. Each release ships `.sha256` files, `SHA256SUMS`, SBOMs and build attestations ([verify your download](docs/QUICKSTART.md#verify-your-download)). Also available: `cargo install ounce-core` and a [container](docs/QUICKSTART.md#install-from-cratesio-container-or-source).

## Is this safe to run? Check it yourself

You should not have to take our word for it. This section says what Ounce-Core touches on your machine, what is scanned on every push, and how you can run the same checks, or run the tool with no network at all.

### What it touches

| When you run | What it does on your machine |
|---|---|
| `ounce-core run-elf prog` | Runs the ARM64 program inside the emulator. The guest cannot open network sockets (it gets `EAFNOSUPPORT`). Its `/tmp`, `/var/tmp` and `/dev/shm` are in memory and vanish when it exits. Without `--root`, nothing the guest does reaches your file system. |
| `ounce-core run-elf --root=DIR prog` | Same, and the guest can read (never write) files under `DIR`. Paths cannot climb out of `DIR`. |
| `ounce-core diverge` on a Linux ARM64 host | Also runs the program **natively, outside the sandbox**, to compare results. Only point it at programs you would run anyway. On other hosts nothing runs natively. |
| `ounce-core ui` | Starts a local web page on `127.0.0.1` only, protected by a random token, and opens your browser. Saved checks go to `~/.ounce-core/checks` (Linux), `~/Library/Application Support/Ounce Core/Checks` (macOS), `%LOCALAPPDATA%\Ounce Core\Checks` (Windows), or `OUNCE_LAB_DIR`. |
| `--cpu=native` | Off unless built with the optional `nce` feature. Runs guest code on a real ARM CPU. Not in the release archives. |
| `cargo test` | Writes to a temp directory, binds `127.0.0.1` for the workbench tests, and may call `node`, and `cc` on ARM64 hosts. |

The main crate is built with `#![forbid(unsafe_code)]`. The only `unsafe` code is in two optional crates, `crates/ounce-nce` and `crates/ounce-recompiler`, which the release archives do not include. The Linux x86-64 release binary (v1.1.1, checked 17 Dec 2026) does not import the calls needed to connect out (`connect`, `sendto`); the only addresses inside it are GitHub links and `127.0.0.1`.

### What is checked automatically

| Check | Looks for | When | Workflow |
|---|---|---|---|
| gitleaks, full history | Passwords, keys and tokens committed by mistake | Every push, pull request and weekly | [`trust-scan.yml`](.github/workflows/trust-scan.yml) |
| ClamAV | Known malware signatures in every file | Every push, pull request and weekly | [`trust-scan.yml`](.github/workflows/trust-scan.yml) |
| cargo-deny | Known security advisories, yanked or untrusted crates, licences | Rust or Cargo changes, and weekly | [`rust-security.yml`](.github/workflows/rust-security.yml) |
| CodeQL | Unsafe patterns in the Rust code | Rust or Cargo changes, and weekly | [`rust-security.yml`](.github/workflows/rust-security.yml) |
| Dependency review | New dependencies with known problems, on pull requests | Dependency or workflow changes | [`dependency-review.yml`](.github/workflows/dependency-review.yml) |
| OpenSSF Scorecard | Repository practices: pinned actions, branch protection, signed releases | Every push to main and weekly | [`scorecard.yml`](.github/workflows/scorecard.yml) |

A green badge means these tools found nothing on the last commit they checked. It does not mean the code has no bugs, and no scan can promise that. It means anyone can rerun the same checks and get the same answer.

### Run the same checks yourself

```bash
git clone https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core

# Secrets in the whole history (a few published test vectors are listed in .gitleaks.toml)
gitleaks git -v .

# Known malware signatures
freshclam && clamscan -r --infected .

# Security advisories, yanked crates, licences and sources
cargo install cargo-deny --locked && cargo deny --all-features --locked check
cargo install cargo-audit --locked && cargo audit
```

The test programs under `tests/` are small ARM64 binaries. Every one has its source next to it except `text-store-segv.elf`, a deliberately broken copy of a test program used to check crash handling.

### Run it with no network

```bash
# Build and test inside Docker with networking switched off.
# Step 1 downloads the pinned crates (the only step that needs the network).
docker run --rm -v "$PWD":/src -w /src -e CARGO_HOME=/src/.docker-cargo rust:1.99 cargo fetch --locked
# Step 2 builds and tests with no network at all.
docker run --rm --network none -v "$PWD":/src -w /src -e CARGO_HOME=/src/.docker-cargo \
  rust:1.99 cargo test --release --locked --offline

# Or run a release binary with no network and only the current folder visible, read-only.
docker run --rm --network none --read-only -v "$PWD":/work:ro -w /work debian:trixie-slim \
  ./ounce-core run-elf ./your-program
```

A virtual machine with networking turned off works just as well.

### Check a download is the one we published

Every release ships `SHA256SUMS`, a `.sha256` per archive, an SPDX software bill of materials, and a GitHub build attestation that ties the archive to the workflow run that built it.

```bash
sha256sum --ignore-missing -c SHA256SUMS
gh attestation verify ounce-core-*.tar.gz --repo hffgzktbcc-blip/ounce-core
```

More detail is in [Verify your download](docs/QUICKSTART.md#verify-your-download). To report a security problem privately, see [SECURITY.md](SECURITY.md).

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
| **108 published known-answer checks** | Small ARM64 programs check specification/reference vectors and paper numeric results against published expected values, and are compared with a native build. | **Not 108 paper reproductions.** The [check README](docs/verify/paper-checks/README.md) separates specification/reference vectors from paper-result evidence and names the three own-C machine checks. | [Folder](docs/verify/paper-checks/README.md) |
| **Analogue Hawking radiation** | A classical computer simulation of a fluid-flow analogue of a black-hole horizon. No quantum hardware, not real black holes. | Its built-in self-test passed (matches Bogoliubov theory in the uniform case). A small configuration run under ounce-core matched native Python on an Apple M3 on all three engines (5,153,264,108 instructions, 16,907 system calls). The large 2,000-trajectory run was done natively on x86-64, outside the emulator. No script here builds the ARM64 Python folder it needs, so you cannot rerun this from the repo yet. | [Archive](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/analogue-hawking) · [how it was run](tools/analogue-hawking/OUNCE_RUN.md) |

**Check one yourself:** [three copy-paste checks with the release download](docs/REPRODUCE.md#three-checks-with-the-release-download-no-rust-build), then tell us with the [I reproduced this (or tried to)](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=reproduced.yml) form.

All the science in one place: [science/](science/README.md). More dated receipts: [ounce-artifacts site map](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/SITEMAP.md). No outside developer has independently reproduced these results yet ([how to rerun one](docs/REPRODUCE.md); [paste your receipt in #896](https://github.com/hffgzktbcc-blip/ounce-core/issues/896)).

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

> Ounce-Core runs bounded ARM64 Linux programs (one guest process at a time). Pick something else when you need:
>
> - **ARM containers or whole applications**: use QEMU, Docker with `binfmt`, or a native ARM machine.
> - **CI on a public repository**: GitHub's `ubuntu-24.04-arm` runners are free and native.
> - **Networking or real parallel threads**: not supported (threads and forked processes run one at a time).
> - **Speed**: on the one program measured, Tier-4 ran about 70 times slower than the chip ([measurement](docs/verify/long-run-speed/README.md)).
> - **x86 programs on an ARM machine, or a whole operating system**: use QEMU full-system or Rosetta.

## Start here

- **[Try it](#quick-start)**: the playground, or one download.
- **[Science results](#science-you-can-check)**: every receipt, with its limits.
- **[How it is verified](docs/verify/README.md)**: method, references, how to rerun a result ([REPRODUCE](docs/REPRODUCE.md)).
- **[Limits](docs/LIMITS.md)**: what runs, what does not, and what a pass does not prove.
- **[Docs index](docs/README.md)**: every other document, sorted by need.
- **[Contributing](CONTRIBUTING.md)**: outside pull requests are welcome; start with [good first issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) or [fork it and try it](docs/FORK_IT.md).

## In CI

```yaml
      - uses: hffgzktbcc-blip/ounce-core@v1.1.1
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

More detail: [what runs today](docs/WHAT_WORKS_TODAY.md) · [evidence table](docs/DETAILS.md) · [terms](docs/community/GLOSSARY.md) · [vision](docs/VISION.md). Ounce-Core runs open-source and synthetic programs you provide; it is not designed to load commercial software, firmware or keys. Source and packaged downloads are published only through this repository and its [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) page. The [preprint](https://hffgzktbcc-blip.github.io/ounce-core/research.html) is self-published, not peer reviewed, and describes a Switch homebrew runtime removed on 29 Nov 2026. [STATUS.md](docs/internal/STATUS.md) is the internal work list. Licensed under [MIT](LICENSE).
