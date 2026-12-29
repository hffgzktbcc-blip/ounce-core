# Details

Everything that used to sit on the front page of the README: subsystem status, the evidence method, the test harness, the full command reference, the roadmap, sources and legal notes. Start with the [README](../README.md); come here when you need the detail.

Contents: [Architecture](#architecture) · [Subsystem status](#subsystem-status) · [How the evidence works](#how-the-evidence-works) · [Where each headline number comes from](#where-each-headline-number-comes-from) · [Test harness](#test-harness) · [Safe Rust boundary](#safe-rust-by-construction) · [Commands and setup](#commands-and-setup) · [Roadmap](#the-road-ahead) · [Sources and legal](#sources-and-porting-policy) · [Repository layout](#repository-layout)

---

## Architecture

The runtime loads a Linux ARM64 program, models its memory and system calls, and runs it on one of three emulated engines (interpreter, Tier-3, Tier-4) or, with `--cpu=native`, directly on an AArch64 host CPU. The Switch-era loader, kernel, GPU and audio models that earlier revisions used were removed; they remain in git history.


### The architecture at a glance

<!-- BEGIN GENERATED ARCHITECTURE: scripts/render_roadmap.py -->
Implemented code paths are not universal compatibility proof. Source links identify implementation, not certification.

| Layer | Current implementation | Important boundary | Source |
| :--- | :--- | :--- | :--- |
| **CPU execution** | AArch64 interpreter, cached/decoded/fused block paths (Tier 1–3) and an optional Tier-4 native JIT | Instruction coverage is partial; Tier-4 is separate from the Interpreter/Tier-3 headline oracle count. The native-execution crate (ounce-nce) runs static Linux ELF as `run-elf --cpu=native` on AArch64 Linux or macOS hosts. | [interpreter.rs](../src/cpu/interpreter.rs), [tier3_jit.rs](../src/cpu/tier3_jit.rs) |
| **Memory and Linux process** | 4 KiB paged guest memory with access permissions; run-elf's Linux AArch64 process model: ELF and dynamic loading, syscalls, threads, signals and a read-only --root view | A subset of Linux semantics, not hardware timing or a security sandbox. | [memory.rs](../src/mmu/memory.rs), [runner.rs](../src/linux/runner.rs) |
| **Execution evidence** | Differential runs of pinned Linux libraries against a host reference, the Linux ARM64 ELF matrix and conformance suites | Passing local unit tests or CI does not certify general compatibility, provenance or an independent rerun. | [verify_linux_elf.py](../scripts/verify_linux_elf.py), [run_linux_arm64_matrix.py](../scripts/run_linux_arm64_matrix.py) |

<!-- END GENERATED ARCHITECTURE -->

```mermaid
flowchart LR
    P["Open-source program<br/>(pinned version)"] --> H["Host build<br/>= reference output"]
    P --> A["ARM64 build"]
    A --> I["Interpreter"]
    A --> J["Tier-3 / Tier-4"]
    H --> D{"Byte-for-byte<br/>diff"}
    I --> D
    J --> D
    D --> R["Match: recorded as evidence<br/>Mismatch: first divergence, then a fix and a test"]
    classDef core fill:#172b32,stroke:#73b9ae,color:#ffffff,stroke-width:2px;
    class I,J core;
```

## Subsystem status

Status reflects what the code does and what the tests exercise. "Modelled" means the behaviour is simulated in software, not measured against hardware.

| Subsystem | Status | Notes |
| :--- | :--- | :--- |
| AArch64 CPU | Implemented (subset) | Interpreter, Tier-1 block cache, Tier-2 decoded blocks, Tier-3 fused decoded blocks (a block cache that falls back to the interpreter; it does not emit machine code), and optional Tier-4 (the JIT) native recompilation in `crates/ounce-recompiler` (`native-jit`). Guest writes to translated code stop the active block and invalidate stale translations; code-patch and differential tests cover this path. |
| Memory | Implemented | 4 KB-page MMU with intra-page boundary alignment and per-page permissions. No DRAM timing model. |
| Linux process (`src/linux/`) | Implemented (subset) | Loads static, PIE and dynamically linked musl AArch64 ELFs, plus a bounded set of Ubuntu 24.04 `aarch64-linux-gnu` `glibc` command-line programs (listed in [LIMITS](LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute); broader glibc workloads remain lightly exercised), services the Linux system calls the tested programs use, schedules guest threads one at a time, and gives the guest a bounded scratch file area and an optional read-only `--root`. What is and is not supported: [LIMITS](LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute). |

**Known limitations**

- Timing and MIPS figures are host measurements of small synthetic programs. They are not comparable to hardware and are not pass/fail criteria.
- Behaviour not exercised by a differential harness or a test in this repository is untested.

---

## How the evidence works

Three rules keep a result honest. Each links to the code or CI run that enforces it.

**1. Fix the program and its reference before running it.** Each harness in [`differential.json`](verify/differential.json) names a pinned upstream revision (a git commit, or a tarball with its SHA-256). [`scripts/verify_linux_elf.py`](../scripts/verify_linux_elf.py) builds the same C cases twice: once for the host, which is the reference, and once as a static AArch64 Linux ELF. Optionally `qemu-aarch64` runs the same ELF as an independent AArch64 reference.

**2. Compare byte for byte.** Each engine's output must equal the reference exactly. A fault, an unsupported system call, a timeout, a non-zero exit or an engine fallback fails the check even if the output matches.

**3. Engines agreeing is a regression check, not proof.** The interpreter, Tier-3 (a decoded-instruction block cache that falls back to the interpreter; see [`tier3_jit.rs`](../src/cpu/tier3_jit.rs), the name is historical) and Tier-4 (the JIT) share one instruction decoder, so their agreement with each other is not independent evidence. The independent part is the host or `qemu-aarch64` reference.

| Evidence | Status | Source |
| :--- | :--- | :--- |
| 64-harness Linux ARM64 ELF matrix | Pull requests run 5 programs; pushes to `main` and the weekly run execute all 64 | [`differential.yml`](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/differential.yml) · [`run_linux_arm64_matrix.py`](../scripts/run_linux_arm64_matrix.py) |
| CI on Linux, macOS and Windows | [![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml?query=branch%3Amain) | Pull requests run single-OS smoke slices and skip Rust jobs on docs-only changes. Weekly scheduled runs (Monday 03:00 UTC) and manual `workflow_dispatch` runs force all jobs regardless of changed files across Linux x86-64 (`ubuntu-latest`), Linux ARM64 (`ubuntu-24.04-arm`: `native-jit`, `nce`, `paper-checks`), macOS ARM64 (`macos-latest`) and Windows (`windows-latest`), keeping GitHub job logs and `$GITHUB_STEP_SUMMARY` counts on [the `ci.yml` Actions page](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml) plus a 30-day `paper-checks-logs` artifact |
| Safe Rust in `src` | `#![forbid(unsafe_code)]` | [`src/main.rs`](../src/main.rs), enforced by the compiler on every CI build |

The three-OS CI jobs also run tests written for this repository; they guard the code but are not proof that outside programs work.

---

## Where each headline number comes from

Each number quoted in the README, with what it was compared against, the `ounce-core` commit it was measured on, and whether this repository lets you reproduce it. "Not reproducible from this repo" means the scripts, seeds or sources were not committed, so the number rests on the maintainers' word. Third-party sources are never committed; "reproducible" still means you fetch them yourself. Three terms: **"0 real mismatches"** is quoted from the CHANGELOG ("`0` real mismatches vs `qemu-aarch64`"); no document in the repo defines "real" or lists any excluded case, and the classification is not saved in the repo, so treat it as the run author's count, not a checkable one; a **paper check** is a small program written for this repo from a paper or specification and compared with published test values ([details](verify/paper-checks/README.md)); **bounded-verified** means "matched a named reference on the listed inputs, with the evidence kept" ([labels](LIMITS.md#maturity-labels-and-where-each-claim-sits)).

`a218bc4` (23 Nov 2026) is **before the `#559` atomics fix** (`d2a4620`): in those runs LSE atomics (`-mcpu=apple_m1` builds) executed as plain loads and stores. None of the `a218bc4` suites has been re-run.

| Headline number | Compared against | Measured on | Reproducible from this repo? |
| :--- | :--- | :--- | :--- |
| TestFloat 3e, 5,921,280 vectors, 9 groups, 0 real mismatches | `qemu-aarch64` (6 FMA NaN cases also spot-checked on an Apple M3) | `a218bc4` | Partly. [`tools/testfloat/gen_trace.py`](../tools/testfloat/gen_trace.py) covers f32 and f64 only, against expected values it computes from the Arm rules (not `qemu-aarch64`). The f16 groups and the full run: no, scripts not committed. The only TestFloat result with committed method is a smaller run (method in [`scripts/verify/testfloat.sh`](../scripts/verify/testfloat.sh); 430,640 cases, CI run 43180713127, run SHA `5ba3cd9` / rewritten commit `dbee399`, 2026-11-12, interpreter and Tier-3, NaN-input cases skipped). |
| TestFloat 3e level 1, 149 function/rounding-mode cases, 2,599,152 vectors per runner, 0 Tier-3/Tier-4 mismatches | The host CPU: [Neoverse-N2 (Linux arm runner)](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46924818609) and [Apple M1 VM](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46924826693) | `4085b46` | Yes: `Nightly instruction fuzz` with `testfloat=true` ([method](verify/insn-fuzzer/README.md#testfloat-vectors---vectors)); logs in [ounce-artifacts](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/insn-fuzz/2026-12-02). Not covered: f16, f128, `rem`, the FZ pass; `mulAdd` sampled every 64th vector. TestFloat's own column differed from the CPU only for f32/f64 `mulAdd` NaN selection. |
| TestFloat 3e level 1 with FPCR.FZ set, 149 cases, 2,599,152 vectors per runner (5,198,304 with the default-FPCR pass), 0 Tier-3/Tier-4 mismatches | The host CPU: [Neoverse-N2](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/47623084922) and [Apple M1 VM](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/47623086331) | `343b6fd` | Yes: `Nightly instruction fuzz` with `testfloat=true testfloat_fz=true` |
| FMA NaN-priority: 40,704 cases | A native Apple M3 host build of the same source, and the same ELF run natively by a Neoverse-V3 on the arm runner ([run 48942031088](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48942031088)) | `7efa1a8` | Yes: the [`fma-nan-kat`](verify/fma-nan-kat/fma_nan_kat.c) harness ([`differential.json`](verify/differential.json), `python3 scripts/verify_linux_elf.py --harness fma-nan-kat`) walks every `fmadd`/`fmsub`/`fnmadd`/`fnmsub` (Rn, Rm, Ra) triple over 8 NaNs (4 quiet, 4 signalling) and 6 specials with at least one NaN operand, plus the 16 `inf * 0` invalid triples, in f32 and f64, printing the result and FPSR per case with FPCR.DN clear and set. On 12 Dec 2026 the interpreter, Tier-3 and Tier-4 were byte-identical to the native host build on the M3 (exit 0, 40,707 output lines), and on the Neoverse-V3 runner the chip's own native execution of the ELF matched all four engines (interpreter, Tier-3, Tier-4, native). Not covered: f16 scalar FMA, vector `FMLA`/`FMLS`, FPCR.FZ. This supersedes the unverifiable "656 FMA NaN-priority cases" number (`a218bc4`); its scripts were never committed and its case list is unknown. |
| 144/144 `FZ`/`FZ16`/`DN` cases; 908/908 scalar f16 `FMOV`/`#imm`/fixed-point | Reference not recorded in the repo | `a218bc4` | No, scripts not committed |
| Scalar FP16 `FRECPE`/`FRSQRTE`/`FRECPS`/`FRSQRTS`/`FABD`/compares, 595,472 cases (`#558`) | Apple M3 | `f355785` | No, probe not committed |
| Csmith 2,815 compared; YARPGen 498/500 | `qemu-aarch64` | `a218bc4` | The `a218bc4` run itself: no, its scripts were never committed. A committed Csmith re-run on a newer pin exists: [`scripts/verify/external_scoreboards.sh`](../scripts/verify/external_scoreboards.sh) `csmith` builds Csmith at commit `0cdc710` (no `2.4.0` tag upstream), generates seeds 1 to 100 and compiles each at -O1, -O2 and -O3 with Zig 0.17.1. Run [49804272234](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49804272234) on a Neoverse-N2 arm runner (native reference): 279 of the 300 builds compared and matched on the interpreter, Tier-3 and Tier-4 (0 mismatches); 21 (seeds 15, 30, 39, 47, 79, 80, 86) ran past the 120 s limit natively, so no engine was run on them. YARPGen: the same script, `yarpgen` suite, builds YARPGen (`intel/yarpgen` main at commit `95bbeab`, no release tags upstream) with the host C++ compiler, generates seeds 1 to 100 (`--std=c`) and compiles each at -O1, -O2 and -O3 with Zig 0.17.1. Run [49897454068](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49897454068) on a Neoverse-N2 arm runner (native reference): 222 of the 300 builds compared and matched on the interpreter, Tier-3 and Tier-4 (0 output mismatches); 15 builds (seeds 40, 41, 43, 50, 77) were not run because their static data is 1.0 to 3.2 GB, over the loader's 1 GiB mapping limit (`cannot load ELF`, status 72; the native run exits 0), and 63 builds (21 seeds) did not link (static data over 4 GiB, relocation out of range). This is a new run on a newer generator, not a reproduction of the 498/500 |
| `gcc.c-torture/execute`: 1,586 tests at -O0, 1,602 at -O2 and -O3; CompCert `test/c` 69/72 | `qemu-aarch64` or native (the changelog does not say which, per suite) | `a218bc4` | The `a218bc4` run itself: no, its scripts were never committed. A committed re-run of a pinned subset exists: [`scripts/verify/external_scoreboards.sh`](../scripts/verify/external_scoreboards.sh) `gcc-torture` builds the 100-test manifest [`scripts/verify/gcc_torture_manifest.txt`](../scripts/verify/gcc_torture_manifest.txt) (gcc `releases/gcc-14.2.0` @ `04696df`, zig cc `-target aarch64-linux-musl -static`) at -O0 and -O3 and compares every engine with a native AArch64 Linux run of the same ELF. On the `ubuntu-24.04-arm` runner ([run 48951062112](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48951062112), main `fd99de0`, 12 Dec 2026) the interpreter, Tier-3 and Tier-4 each passed 196/196 runnable tests (the other 4 of 200 builds are BUILD_FAIL) with 0 mismatches against the native reference (2 of each engine's 196, `20031003-1` at -O0 and -O3, end nonzero on the native run too, with status 134 and 1, and the engines match that); on an Apple M3 host the first 8 manifest tests at both levels were byte-identical to native `clang` arm64 builds on the interpreter and Tier-3 (32/32). CompCert `test/c` now has a committed re-run: `external_scoreboards.sh compcert-c` builds the 24 C programs of `AbsInt/CompCert-small-tests` @ `ddb2ea3` (the `test/` submodule of CompCert v3.16) at -O0, -O2 and -O3 with `zig cc -target aarch64-linux-musl -static -fno-sanitize=undefined`. On Neoverse-N2 ([run 49155253494](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49155253494), `da9cb0c`, 13 Dec 2026) the interpreter, Tier-3 and Tier-4 each matched the native run of the same ELF on 72/72 builds (exit status and stdout; every reference run exited 0). This is a new run with another compiler, not a reproduction of the 69/72. |
| PolyBench/C 60/60 | `qemu-aarch64` and a native x86 build | `a218bc4` | No, scripts not committed |
| musl libc-test 276 pass, 198/199 math | Expected stdout; reference not recorded | `a218bc4` | The `a218bc4` run itself: no, its script was never committed. A committed re-run exists: [`scripts/verify/external_scoreboards.sh`](../scripts/verify/external_scoreboards.sh) `musl-libc-test` (libc-test @ `63e36e9`) compares every engine with a native AArch64 Linux run of the same ELF. On `ubuntu-24.04-arm` ([run 51741883535](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/51741883535), `bdc3e25`, 25 Dec 2026) math matched on 199/199 per engine, **functional on 60 of 77 on the interpreter and 59 on Tier-3 and Tier-4, regression on 57 of 71**. The same run's `qemu-tcg` suite (QEMU v9.2.0 `tests/tcg/aarch64`) **matched on 16 of 33** per engine: 5 did not build, 5 hit unimplemented instructions, 5 printed different output, 1 exited differently and 1 needed an unsupported system call. These mismatches are open; the workflow records them and still ends green |
| MicroPython 581/582 `tests/basics` | `qemu-aarch64` | `a218bc4` | The `a218bc4` run itself: no, its script was never committed. A committed re-run on a newer pin exists: [`scripts/verify/external_scoreboards.sh`](../scripts/verify/external_scoreboards.sh) `micropython` builds the unix port of v1.29.0 (`0fd6c57`; static, no ffi, btree, ssl or frozen modules) with Zig 0.17.1 and runs all 576 `tests/basics` files against native AArch64 Linux. On Neoverse-N2 ([run 49221112501](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49221112501)) 575 matched on each of the interpreter, Tier-3 and Tier-4; 18 of those printed `SKIP` and 12 exit nonzero on the chip too. The one mismatch, `class_setname_hazard_rand`, failed because ounce-core had no `/dev/random`; with it added, all 576 matched on each engine against native AArch64 Linux ([run 49227118035](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49227118035); that log does not record the chip). A match means the same as the chip, not that MicroPython's own test runner passed |
| QuickJS 5/5 at `-O3 -mcpu=apple_m1`; libpng 168/168; libdeflate 1,800 round-trips; bzip2 140/140; brotli 205/205; PCRE2 51/51 | Reference not recorded in the repo | `a218bc4` | No, scripts not committed (the older [`quickjs-harness`](verify/quickjs-harness/README.md) is a different, committed harness) |
| Kahan `Paranoia` 4/4; Shewchuk predicates 90,000 cases | Paranoia's own verdict. Shewchuk: a native Apple M3 host build of the pinned source, and the same ELF run natively by the chip on the arm runner ([run 48946378051](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48946378051)) | `a218bc4` for Paranoia; Shewchuk re-run on 12 Dec 2026 | Paranoia: no, its source is not in this repo. Shewchuk: yes — the [`shewchuk-kat`](verify/shewchuk-kat/shewchuk_kat.c) harness ([`differential.json`](verify/differential.json), `python3 scripts/verify_linux_elf.py --harness shewchuk-kat`) pins Shewchuk's public-domain `predicates.c` (sha256 `f8662c3f…2029`) and runs 22,500 each of `orient2d`, `incircle`, `orient3d` and `insphere` over deterministic uniform, exactly representable and near-degenerate points, printing every result as exact hex: 90,000 cases, 90,001 output lines. On 12 Dec 2026 the interpreter, Tier-3 and Tier-4 were byte-identical to the native Apple M3 host build (exit 0, stdout sha256 `09bc7a9f…61dc`, `instructions=671,525,452 syscalls=2768` at -O2 and 671,525,442 at -O1), and on the `ubuntu-24.04-arm` runner ([run 48946378051](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48946378051)) the chip's own execution of the same ELF was the reference and matched the interpreter, Tier-3, Tier-4 and `qemu-aarch64` (`failed: false`, all checks identical). This supersedes the unverifiable "90,000 cases" number measured on `a218bc4`, whose sources were never committed. |
| 110 published known-answer checks, not 110 paper reproductions (102 existed at `a218bc4`; the other 8 are newer) | Specification/reference vectors or paper numeric results, plus a native host build of the same source (x86-64 locally, `aarch64` in weekly CI); Tier-3 only | Not recorded (release notes say `a218bc4`); runs weekly and on manual dispatch in `ci.yml` | Yes: [`papers/run_all.sh`](verify/paper-checks/run_all.sh) (skipped on PRs; runs Mondays 03:00 UTC and on `workflow_dispatch` in `ci.yml` on `ubuntu-24.04-arm`, keeping `$GITHUB_STEP_SUMMARY` counts and 30-day `paper-checks-logs` artifacts) |
| Big Tech libraries: BLAKE3 822/822, libmpdec 148/148, s2n-bignum 384 passed / 13 skipped (397/397, 0 skipped, after `#570` added `FEAT_AES`: a second rerun on 24 Nov by the Neon bot (an AI agent) on the maintainer's Mac, on PR `#570`'s head `1aa08b0`, squash-merged as `6c57e8b`; not an outside reproduction), libwebp 57/57, simdjson 6/6, secp256k1 119/119 (one `-O2` build, Tier-4 only, at `-iterations=1` where the suite's default is 16; 3 of the 119 skip their checks at that count), SGP4 962/1,222 (260 lines differ; linking musl's libm into the native build reproduces 51 of them and [the other 209 are unexplained](verify/bigtech-2026-11-23.md)) | A native Apple M3 build of the same driver, or the suite's own checks | `f355785` (`d2a4620` for simdjson `-O3` and SGP4 `-O3`) | Partly. First-party drivers and build commands are in [`verify/bigtech/`](verify/bigtech/README.md); upstream sources, native oracles and raw logs are not. Rerun scripts with a pinned upstream, the committed oracle output and a real run log: BLAKE3 [`scripts/verify/blake3.sh`](../scripts/verify/blake3.sh) ([28 Nov 2026 run](verify/blake3-bigtech/run-2026-11-28.log): 822/822 on all three engines at `-O2` and `-O3`, `ounce-core` `f44a7e8`, Apple M3; a maintainer-side rerun, not an outside reproduction); SGP4 [`scripts/verify/sgp4.sh`](../scripts/verify/sgp4.sh) ([28 Nov 2026 run](verify/sgp4-bigtech/run-2026-11-28.log): the six runs are byte-identical to each other, 962/1,222 lines identical to the macOS-libm oracle, the same as 23 Nov); s2n-bignum [`scripts/verify/s2n-bignum.sh`](../scripts/verify/s2n-bignum.sh) ([28 Nov 2026 run](verify/s2n-bignum-bigtech/run-2026-11-28.log): 397 tests run, all passed, 0 skipped, on all three engines at `-O2` and `-O3`); simdjson [`scripts/verify/simdjson.sh`](../scripts/verify/simdjson.sh) ([28 Nov 2026 run](verify/simdjson-bigtech/run-2026-11-28.log), a rerun with six newly chosen and committed or hash-pinned inputs because the 23 Nov inputs were not kept: 36/36 runs byte-identical to the native oracle); libwebp [`scripts/verify/libwebp.sh`](../scripts/verify/libwebp.sh) ([29 Nov 2026 run](verify/libwebp-bigtech/run-2026-11-29.log): 57/57 on all three engines at `-O2` and `-O3`, including the `-O3` interpreter run that was not done on 23 Nov, `ounce-core` `6124d860`, Apple M3; a maintainer-side rerun, not an outside reproduction); secp256k1 [`scripts/verify/secp256k1.sh`](../scripts/verify/secp256k1.sh) ([29 Nov 2026 run](verify/secp256k1-bigtech/run-2026-11-29.log): 119/119 PASSED, 0 FAILED on `-O2` Tier-4 only, `ounce-core` `801536a7`, Apple M3; interpreter, Tier-3 and `-O3` were not run; a maintainer-side rerun, not an outside reproduction). |
| 64-harness Linux ARM64 ELF matrix | Output of a native build of the same source on the ARM64 Linux runner, for 56 of the 59 harnesses at v1.0.1 in [`differential.json`](verify/differential.json); for `kissfft` and `wasm3` (`elf_reference`: `aarch64`), the output of the exact static ELF the engines run, executed directly on the runner CPU (no second build, because GCC and `zig cc` builds of `kissfft` printed different float bits; on a non-ARM64 host they fall back to `qemu-aarch64`), and `root-escape` with its committed `expected-host.txt` (a native run has no sandbox root) | each differential commit, and weekly | Yes: [`scripts/run_linux_arm64_matrix.py`](../scripts/run_linux_arm64_matrix.py). A pull request runs 3 programs (`lz4`, `xxhash`, `lua`); differential-path pushes to `main`, the weekly Monday `differential.yml` run and a manual `workflow_dispatch` execute all 63 and keep a `linux-arm64-elf-matrix-report` artifact. |
| TinyCC self-compile: 902,626-byte AArch64 object, sha256 `f45e541e1b083699eb865b3b4fcf4d6c39e279febac3f25f1b4f07b9ef8b4447`, identical to native on interpreter, Tier-3 and Tier-4 | Native AArch64 Linux on GitHub `ubuntu-24.04-arm` (5 repeats at `dd70e776`); same object hash reported from 5 Apple M3 repeats at `63a126e` (15 engine runs; maintainer-reported, raw Mac logs not in the repo) | `dd70e776` (linux-arm); `63a126e` (Mac) | Partly. [`scripts/verify/tcc.sh`](../scripts/verify/tcc.sh) reproduces the linux-arm path (`target=tcc`, `runners=linux-arm`). Official 29 Nov 2026 record: [`verify/tcc-selfhost-2026-11-29.md`](verify/tcc-selfhost-2026-11-29.md). The first CI figure of 144,808,379 guest instructions is from [`verify/tcc-selfhost/README.md`](verify/tcc-selfhost/README.md) (run 46284854475 at `157d547e`, #676) and was confirmed on all five 29 Nov linux-arm repeats. The Mac path was run by hand because the script needs a native AArch64 Linux or QEMU reference, so no committed script reproduces it. Guest instruction counts differ by 100 (Mac 144,808,279 vs linux-arm 144,808,379) with the same object hash; the difference is unexplained. Maintainer-side, not an outside reproduction. |
| 199-op FP workload on Apple M3 | Apple M3 hardware | [result folder](verify/fp-workload/result-2026-11-19-apple-m3-199ops/summary.tsv) | Yes: [`verify/fp-workload/run.sh`](verify/fp-workload/run.sh) |
| XSBench `-m event -s small -l 5000`, Interpreter wall time 53.628 s -> 26.156 s (2.05x across three changes) | The same program on the earlier build (`bee80e4f`), macOS ARM64, two trials each. A speed figure, not a correctness reference | Before: `bee80e4f`; after: [#844](https://github.com/hffgzktbcc-blip/ounce-core/pull/844), [#851](https://github.com/hffgzktbcc-blip/ounce-core/pull/851) and [#853](https://github.com/hffgzktbcc-blip/ounce-core/pull/853) (`da78acf`) | Partly. The timings are recorded in those three pull requests; raw logs are not committed. |
| 39 real `crates.io` test suites: 12 original (`memchr`, `regex-syntax`, `bytes`, `smallvec`, `miniz_oxide`, `byteorder` 680/680, `bitflags` 48/48, `cfg-if` 3/3, `either` 7/7, `proc-macro2` 68/68, `triomphe` 63/63, `percent-encoding` 18/18) + 12 added in [#1589](https://github.com/hffgzktbcc-blip/ounce-core/pull/1589) (`adler2`, `rustc-hash`, `arrayvec`, `slab`, `fixedbitset`, `scopeguard`, `bytemuck`, `siphasher`, `rustc-demangle`, `bit-vec`, `bit-set`, `bumpalo`: 383 tests across 29 binaries, `rc=0`, `differences 0`) + 13 added 28 Dec 2026 (`aho-corasick`, `fastrand`, `bytecount`, `hashbrown`, `indexmap`, `crossbeam-utils`, `num-traits`, `num-integer`, `unicode-segmentation`, `log`, `ipnet`, `heapless`, `parking_lot`: 1,368 tests across 45 binaries, matching natively on `ubuntu-24.04-arm`, run 52201796170) + `crossbeam-channel` added 29 Dec 2026 (391 tests across 15 binaries, matching natively on `x86_64` Linux and on `ubuntu-24.04-arm`, run 52533149320) + `once_cell` added 29 Dec 2026 (75 tests across 2 binaries, matching natively on `x86_64` and on `ubuntu-24.04-arm`, run 52527734721) | Same tests run natively (`x86_64` or macOS ARM64; `qemu-aarch64` 8.2.2 for `memchr`'s arch-specific tests and the 12 added 24 Dec 2026; all 24 also ran on `ubuntu-24.04-arm`, run 51615495282). See [REAL_CRATES.md](REAL_CRATES.md) | `cee4bdd` for the original five; `ea0ded1b` (`#1589`) for the 12 added 24 Dec 2026 | Yes: [`scripts/verify/crates.sh`](../scripts/verify/crates.sh) |
| `ubuntu-24.04-arm` hardware fuzzing (1M random words + TestFloat) | The host CPU ([method and results](verify/insn-fuzzer/README.md)) | Not recorded for a 1M-word run on this runner; TestFloat: `4085b46` (row above) | Partly. `Nightly instruction fuzz` with `runner=ubuntu-24.04-arm` defaults to 1,000,000 words. The saved 1,000,000-word-per-seed totals in that page are from Apple Silicon; its saved Neoverse-N2 random-word runs (`mem`, `sve`) are 100,000 words each. |

No outside party has reproduced any of these ([REPRODUCE.md](REPRODUCE.md)).

---

**Tested, not proven:** the unit tests and the cross-platform [CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml) jobs run programs and inputs written for this repository. They guard the code against regressions. They do not show that any outside program works.

## Test harness

```bash
cargo test --release
```

The unit and integration tests run synthetic AArch64 programs and Linux ELF fixtures written for this repository ([`tests/linux-elf/`](../tests/linux-elf/src)) through the CPU engines and the Linux process model. Passing them does not establish compatibility with outside software.

CI coverage depends on the trigger and stays feature-specific. Pull requests stay fast: the `changes` job (`scripts/ci_scope.py`) skips the Rust, Tier-4 and native-execution jobs when only docs or release metadata change; runtime PRs run smoke slices (`ubuntu-latest` for unit tests and packaging, `ubuntu-24.04-arm` for `native-jit`/`nce`; Windows and macOS do not run on pull requests); `differential.yml` runs 5 of 64 Linux ARM64 programs (`lz4`, `xxhash`, `lua`, `sve-kat`, `sve-signal`); and published known-answer checks do not run. Pushes to `main` expand `test` and `release-notice-packaging` to `ubuntu-latest`, `macos-latest` and `windows-latest`. A nightly run (01:30 UTC) runs only the `test` job on `macos-latest`. The weekly scheduled `ci.yml` run (Monday 03:00 UTC) and manual `workflow_dispatch` runs bypass the path classifier so every job runs across Linux x86-64 (`ubuntu-latest`), Linux ARM64 (`ubuntu-24.04-arm`: `native-jit`, `nce`, `paper-checks`), macOS ARM64 (`macos-latest`) and Windows (`windows-latest`), including all 110 published known-answer checks (`paper-checks`, `docs/verify/paper-checks/run_all.sh`) on `ubuntu-24.04-arm`, and retain GitHub job logs, `$GITHUB_STEP_SUMMARY` counts and a 30-day `paper-checks-logs` artifact on [the `ci.yml` Actions page](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml). `differential.yml` runs all 64 Linux ARM64 programs on its own weekly Monday schedule and on `workflow_dispatch`. Per-job scope: the default `test` job runs unit and integration tests and deterministic instruction budgets; `native-jit` tests `ounce-recompiler`, runs `jit-selftest`, feature unit tests and ARM64 `diverge` replays; `nce` tests `ounce-nce` and the feature's unit tests. These configured checks describe CI coverage, not the result of the latest run. Test totals are omitted because they can change between revisions.

---

## Safe Rust by construction

The runtime in `src/` is one crate with `#![forbid(unsafe_code)]` at its root ([`src/main.rs`](../src/main.rs)), so the compiler rejects any `unsafe` block there; `forbid` cannot be overridden further down. The CPU engines, the Linux process model and memory in `src` are all safe Rust.

`unsafe` is allowed only where it cannot be avoided, in a separate crate under `crates/` with its boundary named:

- **Native code generation.** [`crates/ounce-recompiler`](../crates/ounce-recompiler/src/lib.rs), the optional Tier-4 recompiler behind `native-jit`, denies `unsafe` crate-wide and allows it only in its `exec` module (W^X executable memory and calls into generated code).
- **Native execution, ported from MIT code.** [`crates/ounce-nce`](../crates/ounce-nce/src/lib.rs), behind the `nce` feature, runs ARM64 code directly on an AArch64 host after rewriting its `svc`, `TPIDR_EL0` and timer instructions into trampolines (rules ported from nxnative, MIT; see [`THIRD_PARTY.md`](../THIRD_PARTY.md)). The rewriter is safe Rust; `unsafe` is denied crate-wide and allowed only in `arena` (guest memory at guest address == host address) and `exec` (entering guest code, trampoline exits, fault signals).

`run-elf --cpu=native` is the one command that uses `ounce-nce` (it once ran Switch homebrew, which was removed). It needs a build with `--features nce` on an AArch64 Linux or AArch64 macOS host (macOS needs static-PIE or an `ET_EXEC` linked above 4 GiB); anything else exits 72 ([`runner.rs`](../src/linux/runner.rs)). Limits: [LIMITS.md](LIMITS.md#native-execution---cpunative).

Determinism is opt-in. With `--deterministic` the guest clock is fixed (real time starts at 1700000000 and advances by one millisecond per clock call); without it the guest reads the host's real-time and monotonic clocks, so a run need not repeat.

Any other code, ported or new, that genuinely needs `unsafe` goes into an isolated crate with focused tests and review of that boundary ([CONTRIBUTING](../CONTRIBUTING.md)). Ported code that can be written safely goes into `src` as safe Rust.

---

## Commands and setup

Install, build and first-run steps are in the [quick start](../README.md#quick-start) and the [fork guide](FORK_IT.md). This is the full reference.

### Prerequisites

- Rust 1.89 or newer (edition 2024) for the default build, checked in CI by the `msrv` job. The optional `native-jit` feature needs 1.97.
- Host: `aarch64` or `x86_64`, Linux, macOS or Windows.
- The default build and the prebuilt release binaries need no C system libraries.

### Commands

```bash
cargo run --release -- info                                       # Show the engines this build has
cargo run --release -- run-elf tests/linux-elf/bin/hello.elf      # Run a committed Linux ELF fixture
cargo run --release -- run-elf prog.elf --report-json=run.json    # Same run, plus ounce.run.v1 JSON
cargo run --release -- run-elf prog.elf --root=alpine-rootfs      # A dynamically linked musl program, libraries from the root
cargo run --release -- diverge prog.elf                           # Compare engines and report the first disagreement
cargo run --release -- cargo-test [args]                           # Run `cargo test` for an aarch64 crate under the emulator
cargo run --release -- census <file>...                            # Rank the instruction words the decoder does not know yet
cargo run --release -- replay-instruction <bundle>                 # Check retained instruction bytes and re-execute the recorded case
cargo run --release -- fuzz-replay <trace|->                       # Replay a single-instruction trace
cargo run --release -- lab                                        # The local workbench page
cargo run --release --features native-jit -- jit-selftest         # Check whether this host can execute Tier-4 code
```

Guides: [cargo-test](QUICKSTART.md#cargo-test-for-aarch64-linux-musl-through-ounce-core), [census](verify/CENSUS_2026-11-08.md), [fuzz-replay](verify/insn-fuzzer/README.md) and [replay-instruction](INSTRUCTION_DIAGNOSIS.md#re-execute-a-dossier).

`--cpu=interpreter|tier3|tier4|native` (or `OUNCE_CPU`) selects the engine. With no flag the default is Tier-3. `--cpu=interpreter` is the one-instruction interpreter. Tier-4 requires `--features native-jit`; without it, `--cpu=tier4` exits 2 (a host the recompiler does not support still falls back, and the report says so with `silent_fallback` true). `--cpu=native` runs the program on the host CPU instead of emulating it: it needs a build with `--features nce` on an AArch64 Linux or macOS host, never falls back to another engine (anything else exits 72), and its limits are in [LIMITS.md](LIMITS.md#native-execution---cpunative). `--max-insns=N` sets the instruction budget.

`--report-json <path>` or `--report-json=<path>` (or `OUNCE_REPORT_JSON`) writes an `ounce.run.v1` file (since v0.10.0, with the additive `guest_exit_status` field). `run-elf --dump-regs` prints PC, X0, D0 and NZCV at the stop. `--deterministic` uses a fixed guest clock. See [OUNCE_RUN_V1_SCHEMA.md](OUNCE_RUN_V1_SCHEMA.md) and [QUICKSTART.md](QUICKSTART.md).

`run-elf --gdb=PORT` serves one GDB session on `127.0.0.1` ([LIMITS](LIMITS.md#gdb-remote-debugging-run-elf---gdbport)). `run-elf --sve-vl=128|256` sets the SVE vector length the guest sees; 256 is experimental and needs the interpreter.

### Browser workbench

`ounce-core ui` (or `lab`) serves a local page that checks a Linux ARM64 program on Tier-3 and Tier-4 and explains the result ([WORKBENCH_UI.md](WORKBENCH_UI.md)). It is the only GUI; the native Mac app was removed on 2026-11-29.

### Diagnosis and reporting

When an execution stops, fails, or produces unexpected output:

- **Read the stop diagnosis:** an unimplemented instruction, unsupported system call or memory fault prints the program counter, the instruction word and a diagnosis; `--dump-regs` adds registers, and `--report-json` records the same in `ounce.run.v1`. If a program needs more instructions than the budget, raise it with `--max-insns=N`.
- **Find where engines disagree:** `diverge` runs the program on several engines and reports the first disagreement in exit status, output or stop diagnosis ([DIVERGE.md](DIVERGE.md)):
  ```bash
  target/release/ounce-core diverge path/to/program.elf
  ```
- **Compare instruction traces:** `OUNCE_TRACE_SUMMARY=<file>` makes `run-elf` record a bounded `ounce.trace.v1` trace; `ounce-core trace-diff a.json b.json` finds the first step where two traces differ.

#### Reporting findings

- **Report emulation bugs:** If a program behaves differently in Ounce-Core than on real ARM64 hardware or in a reference build, open an issue using the [Emulation bug template](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=emulation_bug.yml). Provide:
  1. Pinned program name, commit or version, and build command.
  2. Engine used (`--cpu=interpreter`, `--cpu=tier3`, `--cpu=tier4` or `--cpu=native`).
  3. Expected reference output from real hardware or host build.
  4. Observed output, including the first differing line or `[VM Error]` line.
  5. Exact command line, host OS/architecture, and Git commit (`git rev-parse HEAD`).
- **Submit differential test runs:** follow [REPRODUCE.md](REPRODUCE.md) to build a pinned C library for your host and as an ARM64 Linux ELF and compare the outputs. Review every engine's status, including skips or failures, then share your evidence in [a new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) using the [External Test Report Template](community/EXTERNAL_TEST_REPORT.md). A CI pass or host-only run is not independent hardware reproduction.
- **Propose a new test program:** Suggest an open-source library or test case using the [Program request template](https://github.com/hffgzktbcc-blip/ounce-core/issues/new?template=program_request.yml).
- **Responsible reporting guardrails:** Do not submit or link retail keys, copyrighted firmware, commercial software dumps, or proprietary assets. Only open-source or synthetic test material is accepted.

Use **self-authored, licensed or synthetic material** only. Do not supply retail keys, firmware or commercial software dumps.

---

## The road ahead

*Deliver one reproducible developer result at a time; implementation and historical benchmarks are supporting evidence.*

<!-- BEGIN GENERATED ROADMAP: scripts/render_roadmap.py -->
This section is rendered from [the milestone registry](roadmap/milestones.json). Research stages require reviewed evidence; PR status is observational only. A green badge or merged PR is not proof of compatibility.

| Live check | Current GitHub status | Evidence boundary |
| :--- | :--- | :--- |
| CI | [![CI](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml?query=branch%3Amain) | Configured test jobs only |

| Research track | Reviewed stage | Supporting evidence | Next proof gate |
| :--- | :--- | :--- | :--- |
| Static Linux ARM64 programs | experimental | [The static Linux ARM64 ELF matrix has 64 harnesses and runs in CI; it checks bounded static musl programs and does not establish arbitrary Linux application support or independent reproduction](verify/linux-elf/README.md) | Expand Linux library coverage from observed needs; qualify portable execution recording |
| Differential verification against real ARM64 | measured | [Seeded single-instruction hardware fuzzing and three-engine comparisons; bounded results retained](verify/insn-fuzzer/README.md) | ARM64 fuzzer CI is qualified (hosted Apple Silicon job passed 2026-11-08); next expand per-family and sequence coverage (vision step 2) |
| Failure to reproduction | measured | [One hardware-observed instruction mismatch with exact register snapshots](INSTRUCTION_DIAGNOSIS.md) | The measured vector-multiply discrepancy is repaired; the scalar-FP sibling #362 is closed (fixed in #431); arbitrary-program first divergence remains unestablished |

**Live navigation:** [open PRs](https://github.com/hffgzktbcc-blip/ounce-core/pulls?q=is%3Apr+is%3Aopen) · [open issues](https://github.com/hffgzktbcc-blip/ounce-core/issues?q=is%3Aissue+is%3Aopen) · [Actions](https://github.com/hffgzktbcc-blip/ounce-core/actions) · [verification method](verify/README.md) · [STATUS.md](internal/STATUS.md).

No general compatibility claim is implied.
<!-- END GENERATED ROADMAP -->

---

## Sources and porting policy

ounce-core is **not a clean-room project**. Besides public specifications (Arm ARM, Mesa NAK, Nouveau/envytools), homebrew library source (libnx, deko3d) and observation of outside homebrew, it may read and port MIT-licensed emulator code from **nxnative** and **Ryujinx** to Rust, keeping their notices in [`THIRD_PARTY.md`](../THIRD_PARTY.md) and recording each port there. GPL emulator code, Nintendo SDK code, firmware, keys, leaked material and retail games are never used. The CI guardrail is described in [CAPABILITY_SCOPE.md](CAPABILITY_SCOPE.md).

---

## Responsible research and legal

> [!IMPORTANT]
> Ounce-Core is **unaffiliated** with Nintendo, NVIDIA or their affiliates. Nintendo Switch, Switch 2, NVIDIA, Tegra, Horizon and related names are used descriptively and remain the respective owners' trademarks. This project runs open-source and synthetic Linux ARM64 programs; it is not a commercial-game product.

- **Open-source and synthetic material only.** The runtime loads Linux ARM64 ELF programs; it has no key handling and no encrypted-container support.
- **Distribution scope:** runtime archives exclude SDK files. The notices shipped with them are listed in [THIRD_PARTY.md](../THIRD_PARTY.md).
- **Test fixtures:** the eleven homebrew NRO fixtures were removed from the tree with the Switch runtime; they, their rebuild evidence and their registered inputs remain in git history (last at commit `9078525`). The current fixtures are Linux ELFs built from the sources in `tests/linux-elf/src`.
- **Licensing:** project source is [MIT-licensed](../LICENSE), with [third-party notices](../THIRD_PARTY.md). This does not certify the status of every historical or binary component.

Read [the third-party notices](../THIRD_PARTY.md) and [contribution guidelines](../CONTRIBUTING.md) before contributing.

<details>
<summary><strong>Full legal notice, security advisory and current known issues</strong></summary>

### Full legal notice

**What this repository does not contain**

- No firmware, system archives, or code or data derived from them.
- No encryption keys and no key handling or decryption code. Programs go through the `run-elf` ELF loader, which does not check where a program came from. The `.gitignore` excludes `*.keys`, `*.nsp`, `*.xci`, `*.nca` and `dumps/` but not other key-file names such as `secret.key` or `keys.txt`, and ignore rules do not protect files that are already tracked. A CI check (`scripts/check_legal_guardrails.sh`) fails when it finds the key-file names, ROM/key site links and key-parsing or decryption identifiers it lists; it cannot catch such code written under other names.
- No retail game content, ROMs, or dumps. Tests include generated synthetic programs and Linux ELF fixtures built from the sources in [`tests/linux-elf/src`](../tests/linux-elf/src). The homebrew NRO fixtures of earlier revisions remain in git history; see [`THIRD_PARTY.md`](../THIRD_PARTY.md).
- Earlier revisions contained firmware-derived and third-party-derived byte sequences; they were removed from the current tree but remain in git history. See *Known Issues*.

**Trademarks.** "Nintendo", "Nintendo Switch", "Switch 2", "NVIDIA", "Tegra", "Horizon" and related names are trademarks of their respective owners. This project is not affiliated with, endorsed by, or sponsored by any of them. Names appear only to describe hardware and software that earlier revisions modelled.

**No warranty; not legal advice.** The software is provided as is. Anyone using, modifying or distributing it is responsible for complying with the copyright, anti-circumvention and other laws that apply where they are. Consult a lawyer before any use beyond private research.

**License information.** The repository includes an MIT license ([`LICENSE`](../LICENSE)) and third-party material notes ([`THIRD_PARTY.md`](../THIRD_PARTY.md)). These documents do not determine the licensing status of historical commits or every component in the checked-in binaries.

### Security advisory

> [!WARNING]
> Third parties may distribute executables labelled "ounce-core" that contain malware. The only source of this project is <https://github.com/hffgzktbcc-blip/ounce-core>. Do not run third-party binaries. Use the official installs listed in the [README](../README.md#quick-start) (crates.io, the container image, or this repository's [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases)), or build from source.

### Known issues

- **Linux ELF runner.** wasm3 initially failed to load its first module under `run-elf`; the cause was its own guard-region reservation and it is fixed ([#366](https://github.com/hffgzktbcc-blip/ounce-core/issues/366), [#429](https://github.com/hffgzktbcc-blip/ounce-core/pull/429)). Coverage is still bounded to the pinned programs.
- **Floating point.** The interpreter and Tier-3 now raise the FPSR exception flags (IOC, DZC, OFC, UFC, IXC, IDC) for scalar and vector arithmetic, conversions, FRINT*, compares and FMAX/FMIN (#373). Tier-4 compiled FP cannot raise them: once a program touches FPSR, Tier-4 hands FP arithmetic and compares to the interpreter, and flags raised before that first access are lost ([details](verify/fp-edge/README.md)). FPCR trap enables are not modelled. Scalar half-precision arithmetic, conversions and compares are implemented (#553, #554, #558); every scalar and vector FEAT_FP16 form now decodes. The FPCR rounding, flush and default-NaN fix (#363) matched Linux Arm and Apple M1 hardware on the fp-edge corpus: 0 mismatches at all nine FPCR values on all three engines ([CI run](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/42971358680)); that corpus is bounded.
- **Old history.** Earlier commits held firmware-labelled byte arrays and a 72-byte third-party test function with no redistribution grant. Neither is in the current tree. The 72-byte function was removed from branch and tag history on 27 November 2026 ([old to new commit IDs](history/commit-id-map-2026-11-27.txt)). GitHub still keeps old objects under the read-only reference of pull request #1, and forks are outside the project's control, so no complete purge is claimed.
- **Notice and rights status.** Release notices are listed in [THIRD_PARTY.md](../THIRD_PARTY.md). Collecting a notice does not supply an absent redistribution grant.

</details>

---

## About the maintainer

Ounce-Core is developed from an interdisciplinary background spanning **psychology, education and research**. My academic training includes Clinical, Counselling and Industrial Psychology, honours-level study in Clinical and Research Psychology, master's-programme study in Research Psychology, and a Postgraduate Certificate in Education (PGCE).

That background shapes the project's emphasis on careful experimentation, reproducible evidence and making complex systems understandable. It informs the approach—not a claim of formal computer science credentials.

## Repository layout

```
ounce-core/
├── .github/workflows/ # Cross-platform CI
├── assets/            # Banner, logo, lab page files and related images
├── crates/
│   ├── ounce-recompiler/ # Optional Tier-4 native code and executable-memory boundary
│   └── ounce-nce/        # Native execution on AArch64 hosts (used by run-elf --cpu=native with --features nce)
├── docs/design/       # Architecture and implementation notes
├── docs/media/        # overview video, poster and GIF
├── src/               # CPU engines, memory, the Linux process model and the CLI
├── tests/linux-elf/   # Linux ELF fixtures and their sources
├── AGENTS.md
├── Cargo.lock
├── Cargo.toml
├── CONTRIBUTING.md
├── LICENSE
└── README.md
```
