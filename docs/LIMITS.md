# What this does not prove

Each result in this project is evidence for a narrow statement. This page says, per claim, what the evidence
does **not** show.

## Contents

- [Terms and sources](#terms-and-sources)
- [Claims and what they do not prove](#claims-and-what-they-do-not-prove)
  - [Tier-3 and Tier-4 are byte-identical to the host reference on a harness](#tier-3-and-tier-4-are-byte-identical-to-the-host-reference-on-a-harness)
  - [QC-flag harnesses match the host (qc-flag/saturating-shifts: 5700 lines, 5684 with qc=1)](#qc-flag-harnesses-match-the-host-qc-flagsaturating-shifts-5700-lines-5684-with-qc1)
  - [Results were compared against real ARM64 hardware](#results-were-compared-against-real-arm64-hardware)
  - [CI passes on pull requests, pushes and weekly full runs](#ci-passes-on-pull-requests-pushes-and-weekly-full-runs)
  - [Harness inputs are random plus edge values](#harness-inputs-are-random-plus-edge-values)
  - [Scalar FMAX/FMIN/FMAXNM/FMINNM NaN handling matches (fmaxnm-nan)](#scalar-fmaxfminfmaxnmfminnm-nan-handling-matches-fmaxnm-nan)
  - [LZ4, xxHash, SQLite, Lua, FP instruction test run correctly](#lz4-xxhash-sqlite-lua-fp-instruction-test-run-correctly)
  - [Heavyweight workloads match native AArch64 Linux (heavy: zstd 256 MiB, SQLite 500k rows, 1024² linear algebra, 256 MiB sort)](#heavyweight-workloads-match-native-aarch64-linux-heavy-zstd-256-mib-sqlite-500k-rows-1024-linear-algebra-256-mib-sort)
  - [Hashes and evidence are retained](#hashes-and-evidence-are-retained)
  - [Loader fuzz run found no panics](#loader-fuzz-run-found-no-panics)
  - [Speed](#speed)
- [Tier-4 instruction counts are not deterministic](#tier-4-instruction-counts-are-not-deterministic)
- [Detail for three long table rows](#detail-for-three-long-table-rows)
  - [QC-flag harnesses (continued):](#qc-flag-harnesses-continued)
  - [Compared against real ARM64 hardware (continued):](#compared-against-real-arm64-hardware-continued)
  - [CI passes (continued):](#ci-passes-continued)
- [Known gaps in what the Linux ELF runner and CPU models execute](#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute)
  - [AT_HWCAP is 0x8ae5ffb](#at_hwcap-is-0x8ae5ffb)
  - [Linux system-register ABI:](#linux-system-register-abi)
  - [Segment permissions:](#segment-permissions)
  - [Guest faults become Linux signals:](#guest-faults-become-linux-signals)
  - [Exclusive monitor:](#exclusive-monitor)
  - [Linux clocks:](#linux-clocks)
  - [Threads are scheduled, not parallel.](#threads-are-scheduled-not-parallel)
  - [Forked processes are copies, scheduled one at a time.](#forked-processes-are-copies-scheduled-one-at-a-time)
  - [execve/execveat replace the process image.](#execveexecveat-replace-the-process-image)
  - [Host memory for translated code is capped, per tier.](#host-memory-for-translated-code-is-capped-per-tier)
  - [Tier-4 can under-report FPSR exception flags.](#tier-4-can-under-report-fpsr-exception-flags)
  - [Files are a bounded in-memory scratch area:](#files-are-a-bounded-in-memory-scratch-area)
  - [Sockets connect guest programs to each other, never to a network.](#sockets-connect-guest-programs-to-each-other-never-to-a-network)
  - [File locks:](#file-locks)
  - [Standard input is empty](#standard-input-is-empty)
  - [select/pselect (pselect6)](#selectpselect-pselect6)
  - [Scheduler, priority and identity calls](#scheduler-priority-and-identity-calls)
  - [madvise gives back private anonymous pages on MADV_DONTNEED.](#madvise-gives-back-private-anonymous-pages-on-madv_dontneed)
  - [Static, PIE and dynamically linked executables.](#static-pie-and-dynamically-linked-executables)
  - [Partial SVE; not implemented: full SVE, SVE2, SME and MTE.](#partial-sve-not-implemented-full-sve-sve2-sme-and-mte)
- [Unknown Linux syscalls](#unknown-linux-syscalls)
- [Native execution (--cpu=native)](#native-execution---cpunative)
  - [Static executables only.](#static-executables-only)
  - [No instruction count.](#no-instruction-count)
  - [kill and socket pairs are partial.](#kill-and-socket-pairs-are-partial)
  - [rt_sigqueueinfo (sigqueue) is partial.](#rt_sigqueueinfo-sigqueue-is-partial)
  - [Raised signals use per-thread masks and queues.](#raised-signals-use-per-thread-masks-and-queues)
  - [`sigaltstack` is per thread.](#sigaltstack-is-per-thread)
  - [A 5 second stall bound is the only limit.](#a-5-second-stall-bound-is-the-only-limit)
  - [Threads are tested on one program.](#threads-are-tested-on-one-program)
  - [Evidence is thin.](#evidence-is-thin)
- [Maturity labels and where each claim sits](#maturity-labels-and-where-each-claim-sits)

## Terms and sources

- Numbers come from [docs/verify](verify/README.md) and [the vision](VISION.md); if a number here disagrees with the
  per-harness README, the README wins.
- Terms: **"0 real mismatches"** is quoted from the CHANGELOG;
- no document in the repo defines "real" or lists any excluded case, and the classification is not saved in the repo;
- a **published known-answer check** is a small program written for this repo and compared with specification/reference
  vectors or a paper's numeric results;
- the umbrella count is not a count of paper reproductions ([checks](verify/paper-checks/README.md));
- **bounded-verified** is defined in [the maturity table](#maturity-labels-and-where-each-claim-sits).

## Claims and what they do not prove

### Tier-3 and Tier-4 are byte-identical to the host reference on a harness

- Agreement on the listed inputs only.
- It says nothing about inputs not in the harness, and nothing about instructions the harness never executes.
- Many vector, floating-point and system instructions are undecoded or untested.
- The engines share one decoder and Tier-3 and Tier-4 fall back to the interpreter, so their agreement with each other
  is a regression check, not independent evidence; the independent part is the reference.

### QC-flag harnesses match the host (`qc-flag/saturating-shifts`: 5700 lines, 5684 with qc=1)

- Most cases saturate (5684 of 5700), so the "QC clear" path and boundary cases just below saturation are barely
  exercised.
- A model that always set QC would pass almost all of them.
- See [the detail below](#detail-for-three-long-table-rows).

### Results were compared against real ARM64 hardware

- Only some were.
- The reference differs per suite: an Apple M3 (the single-instruction fuzzer, the 199-op FP workload, `#558`, the Big
  Tech native oracles), `qemu-aarch64` (the large TestFloat, Csmith, YARPGen, torture, MicroPython and PolyBench sweeps),
  the host CPU of a GitHub Linux AArch64 runner and an Apple M1 VM (TestFloat level-1 vectors, 2 Dec 2026; and a
  step-by-step register comparison of `basic_math` in full and 131,072 of the 7.8 million instructions of `crypto_kat`, 6
  Dec 2026, [stepcheck](verify/stepcheck/README.md): memory and syscall results were not compared), a native host build
  (the published known-answer checks on x86-64 locally or `aarch64` in weekly CI, and PolyBench), or the suite's own
  expected values (s2n-bignum, secp256k1, libmpdec).
- See [the detail below](#detail-for-three-long-table-rows).

### CI passes on pull requests, pushes and weekly full runs

- On pull requests, `changes` (`scripts/ci_scope.py`) skips the Rust, Tier-4 and native-execution jobs when only docs or
  release metadata change;
- PR matrices run smoke slices (`ubuntu-latest` for unit tests and packaging, or `ubuntu-24.04-arm` for Tier-4 and
  native execution; Windows and macOS do not run on pull requests, and the macOS unit tests run on pushes to `main`, a
  nightly 01:30 UTC schedule, the weekly run and manual runs);
- `differential.yml` runs 5 of 64 Linux ARM64 programs (`lz4`, `xxhash`, `lua`, `sve-kat`, `sve-signal`);
- and published known-answer checks do not run.
- See [the detail below](#detail-for-three-long-table-rows).

### Harness inputs are random plus edge values

- Inputs are a finite fixed set (for example 300 or 400 operand sets per form).
- They are not exhaustive and not a proof of instruction-level correctness.
- The [single-instruction fuzzer](verify/insn-fuzzer/README.md) exists, with seeded biased inputs; it does not cover all
  instructions, FPCR modes or multi-instruction interactions.
- The `exec_a64_sequence` libFuzzer target compares the interpreter with Tier-3 on one pass over up to 64 words, and
  with Tier-3 and Tier-4 on 80 passes (16,384-instruction budget). The 80-pass comparison keeps only FPSR.QC, skips
  Tier-4 when the words contain `MRS`/`MSR FPSR`, and compares nothing further when a side hits the budget.
- [`tools/seqfuzz`](../tools/seqfuzz/README.md) compares seeded sequences from a fixed list of encodings between the
  AArch64 host's chip and the interpreter, Tier-3 and Tier-4, by one 8-byte state digest per seed. It does not cover
  half precision. The default `basic` profile has no backward branch other than the
  outer loop, no exclusives, `FPCR` 0 and scalar `D` arithmetic; `--profile structured` adds only short counted loops,
  calls, stack use and more addressing forms, with no nesting. `--profile stateful` adds exclusive sequences, the 16
  `FPCR` `RMode`/`FZ`/`DN` modes and scalar `S`/`D` FP; it compares `FPSR` exception flags on odd seeds only, and no
  store-exclusive status that hardware may vary. Only `--profile vector` and `vector-fp` have vector instructions:
  `vector` has listed integer words, and SIMD&FP loads and stores inside the scratch bytes, none of which faults;
  `vector-fp` has `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMLA` and `FMLS` on `.2S`, `.4S` and `.2D` and `FMUL`, `FMLA` and
  `FMLS` by element, with `FPCR` 0 and `FPSR` flags compared on odd seeds only. Only `--profile atomic` has LSE
  atomics, `LDAR`/`STLR`, `LDLAR`/`STLLR`, `LDAPR` and `LDAPUR`/`STLUR`, on one thread and inside one 16-byte block of
  the scratch bytes, so it says nothing about memory ordering or faults. A
  [nightly workflow](verify/seqfuzz/README.md) runs fresh seeds on the GitHub Arm runner; a run covers only its own
  seeds and that chip.

### Scalar FMAX/FMIN/FMAXNM/FMINNM NaN handling matches ([fmaxnm-nan](verify/fmaxnm-nan/README.md))

- Covers 15 single and 14 double edge values through the scalar forms, compared as output only.
- FMAX/FMIN already matched before the FMAXNM/FMINNM fix, but the scalar signalling-NaN ordering of FMAX/FMIN is not
  checked beyond those pairs, and the vector forms are a separate harness.
- Treat scalar SNaN ordering as unchecked outside the listed edge values.

### LZ4, xxHash, SQLite, Lua, FP instruction test run correctly

- The programs produced the same output as the host on the test cases in the harness.
- This is not a statement that the program or the emulator is correct everywhere.
- Additional merged harnesses are listed in [the manifest](verify/differential.json); each retains its own scope and
  evidence.

### Heavyweight workloads match native AArch64 Linux ([heavy](verify/heavy/README.md): zstd 256 MiB, SQLite 500k rows, 1024² linear algebra, 256 MiB sort)

- One GitHub `ubuntu-24.04-arm` run of four single-threaded drivers.
- Only Tier-4 ran the full sizes; the interpreter and Tier-3 ran 1/16 sizes.
- Correctness only, no speed claim.
- Each workload fits under `run-elf`'s memory limits (1 GiB in one `mmap`, 16 GiB `mmap` in total for
  each process, 512 MiB `brk` growth); a program needing more fails with `ENOMEM`.
- Private anonymous memory takes host memory only when it is written, so the 16 GiB may be mostly untouched. What a run
  really holds is limited to 4 GiB (see processes): a program that writes more stops with status 73, not `ENOMEM`.
  Shared and file mappings hold their pages from the start. `sysinfo` still reports 1 GiB of memory in all.
- `mremap` with `MREMAP_MAYMOVE` can move `brk` pages, as on Linux, and the moved block then counts toward the 16 GiB
  `mmap` total.

### Hashes and evidence are retained

- A matching hash shows the bytes match the declared digest, not independent provenance or a reproducible build.

### Loader fuzz run found no panics

- 300 corrupted programs through the loader produced no panics, no host signals and no hangs on the interpreter engine. Native execution was not fuzzed.
- A small run, not a security audit.

### Speed

- None claimed.
- One measured data point, on an Apple M3 under heavy load (load average 11 to 16, so a quiet machine is faster): the
  v0.12.0 release binary ran the `lucas-lehmer` [known-answer check](verify/paper-checks/README.md) program (470,102,283
  guest instructions, built with the flags in
  [`docs/verify/paper-checks/common/lib.sh`](verify/paper-checks/common/lib.sh)) with
  `ounce-core run-elf lucas-lehmer.elf --cpu=<engine>`.
- The interpreter took 44.8 s and 47.6 s of CPU time in two runs (about 10 million instructions per second); Tier-3
  took 26.9 s in one run (about 17 million per second).
- Tier-4 was not measured there.
- A later run on a quieter M3 with the v1.0.1 release build is in [long-run-speed](verify/long-run-speed/README.md): the
  same program took about 2.9 s on Tier-4, 4 s on Tier-3 and 9 s on the interpreter, against about 0.04 s on the chip
  itself.

## Tier-4 instruction counts are not deterministic

Tier-4 counts guest instructions differently from the interpreter and Tier-3:

- The interpreter counts every guest instruction exactly (one step = one instruction).
- Tier-3 counts every super-block instruction exactly (matches the interpreter).
- Tier-4 runs most instructions natively through its JIT recompiler and runs cold/untranslatable code through Tier-3
  fallback.
- `run-elf` compiles a block to native only after it has been hit 1024 times (`OUNCE_TIER4_THRESHOLD` changes that;
  `diverge` and `lab` use 64);
  before that it runs on Tier-3.
- When `MAX_TRANSLATIONS` (131,072) is reached, `flush_translations()` frees every compiled block and clears the hot
  counters, forcing recompilation on a later pass.

Because block compilation timing depends on JIT warm-up and hash-map iteration order, two runs of the same binary on
Tier-4 can produce different `insns_executed` counts:

| Run | Engine | insns_executed | Diff vs interpreter | Native | Fallback |
|-----|--------|---------------|---------------------|--------|----------|
| 1 | Interpreter | 617,633,394,198 | — | n/a | n/a |
| 1 | Tier-3 | 617,633,394,198 | 0 | n/a | n/a |
| 1 | Tier-4 | 617,633,394,272 | +74 | ~100% | ~0% |
| 2 | Tier-4 | 617,632,753,130 | −641,068 | 391,077,836,201 (63.3%) | 226,554,916,929 (36.7%) |

Both runs printed byte-identical output. The variation is in instruction **counting**, not correctness: Tier-4's JIT
compiles blocks to host code that executes the same guest instructions, but the interpreter counts each step while
Tier-4's `run_linked` counts instructions per compiled block exit, and block boundaries shift between runs.

This means:

- Tier-4 instruction counts are **not comparable across runs** — do not use them for regression detection or budgets.
- `scripts/insn_budgets.py` requires all tiers to count identically; Tier-4 can violate that.
- Exclude Tier-4 from cross-tier exact-count checks, or add a tolerance.
- Output equality (stdout hash, exit code) is the correct regression signal for Tier-4, not instruction count. For a
  program with one process, so is the system call count.
- With several processes Tier-4 system call counts can differ too, from the other engines and between versions, even with
  `--deterministic`. A process's turn can end at a `RET` to code that is not compiled yet, so what is compiled decides
  when another process runs, and so how often a pipe's reader finds it empty.

This is a known trade-off: making Tier-4 deterministic would require counting every instruction on Tier-3 or
interpreter, which forfeits the speed benefit that Tier-4 exists to deliver.

To inspect which instruction variants trigger Tier-4 fallbacks on a run, set `OUNCE_TIER4_FALLBACK_HIST=1` with
`--cpu=tier4` (in a `--features native-jit` build); `run-elf` prints a per-variant `(events, insns)` summary on stderr
after the engine line without changing `ounce.run.v1`. `SimdThreeSame`, `SimdTwoMisc`, `SimdShiftImm` and
`DataProc1` cover many operations, so their rows are keyed by operation (`SimdThreeSame.Cmeq`). The histogram attributes each fallback step to the instruction at
the entry PC when Tier-4 exits to Tier-3 (or `<cold>`, `<fpcr>`, `<bti>`); because Tier-3 may execute a fused
super-block on that step, `sum(insns)` matches `fallback_insns` exactly. As of `#1089` M1, Tier-4 also lowers
`MultiplyLong`, `MultiplyHigh`, `DataProc1` (`RBIT`/`REV16`/`REV32`/`REV64`/`CLZ`/`CLS`), `AddSubCarry`
(`ADC`/`ADCS`/`SBC`/`SBCS`), and `LoadLiteral` (`Wt`/`Xt`/`SW`/`St`/`Dt`/`Qt`) natively. As of M2 it also lowers vector
loads and stores (`B`/`H`/`S`/`D`/`Q`; unscaled, pre/post-index, register offset, `S`/`D`/`Q` pairs). A `Q` store in
those forms checks both pages before it writes, one register at a time in a pair, as the interpreter does (`STR Qt`
with an unsigned immediate offset was already native and still writes its two halves in turn). `LD1R` (every
arrangement; no offset and post-index) is native; a faulting one changes no register. Vector `EXT` (`.8B`
and `.16B`, every index) is native too, as are `FMUL`, `FMLA` and `FMLS` by element on `.2S`, `.4S` and `.2D` and their
scalar `S`/`D` forms (every index), and vector `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMLA` and `FMLS` on `.2S`, `.4S` and
`.2D`. Those FP forms fall back to Tier-3 while FPCR.RMode, FZ or DN is set and, because compiled FP raises no exception
flags, once the program has touched `FPSR` (what ran before is
[not recovered](#tier-4-can-under-report-fpsr-exception-flags)); `FMLA`/`FMLS` also fall back on an x86-64 host without
AVX and FMA3. A block and a region take at most 32 lanes of them, counted together (8 `FMLA .4S`), because compile time
grows much faster than linearly with the lanes in one region, so longer code is split. The cap does not bound compile
time when other instructions share the region: synthetic 257-instruction regions that mix `FMLA`, vector or by element,
with loads and stores of `Q` registers took 0.67 s to 2.4 s, against 0.12 s with `NOP`s in their place. With FP
instructions alone, operands spread over `v0`-`v31`, in straight runs and in blocks with back-edges, the slowest region
compiled in 0.12 s and a run of 248 `FMLA` or `FMLS .4S`, by element or vector, took under 0.5 s; without the budget one
region of those took up to 17 s by element and 23 s in the vector form (measured on a shared x86-64 machine).
As of M3 Tier-4 also lowers LSE `LD<op>`, `ST<op>` and `SWP` (`B`/`H`/`W`/`X`) and
`LDAR`/`STLR` (with `LDLAR`/`STLLR`) to an ordinary load and/or store: guest threads run one at a time on one host
thread and are not switched inside an instruction, so that is atomic for them; parallel guest threads
([#1096](https://github.com/hffgzktbcc-blip/ounce-core/issues/1096)) would need host atomics. `CAS`, `LDXR`/`LDAXR`,
`STXR`/`STLXR` and `CLREX` are lowered too, with the [exclusive monitor](#exclusive-monitor) carried between Tier-4 and
Tier-3; a thread may be switched between a load-exclusive and its store-exclusive, which then fails. Exclusive pairs,
`CASP`, `LDAPR`/`LDAPUR`/`STLUR`, the other vector structure loads/stores (`LD1`-`LD4`, `ST1`-`ST4`,
`LD2R`-`LD4R`), most vector ALU
classes (including the other FP three-same operations, such as `FADDP`, `FABD`, `FMAX`/`FMIN` and the compares, and
`FMULX`, half-precision and `FMLAL`/`FMLSL` by element), `Crc32`, crypto, and SVE continue to fall back to Tier-3.

## Detail for three long table rows

Each bullet moves text unchanged from the row named in bold.

### QC-flag harnesses (continued):

- The cumulative exception flags (IOC, DZC, OFC, UFC, IXC, IDC) are modelled in `FPSR` by the interpreter and Tier-3
  (unit test `fpsr_exception_flags_accumulate_and_clear` in `src/cpu/interpreter.rs`), and Tier-4 hands FP to the
  interpreter once a program touches `FPSR` ([not what Tier-4 compiled before
  that](#tier-4-can-under-report-fpsr-exception-flags)); trap enables are stored but never trap.
- FPCR rounding mode, flush-to-zero and default-NaN are modelled for FP arithmetic, FMA, sqrt, FRINT*, single/double
  FCVT, int conversions and compares, and scalar half precision (#553, #554, #558), and match a qemu-user AArch64
  reference on the fp-edge corpus at all nine FPCR values;
- real-hardware agreement was checked by the `fp-edge` CI job until `#548` (23 Nov 2026) removed that workflow;
- no CI job checks it today.
- The compiled Tier-4 form defers to the interpreter while any of those FPCR fields is set.

### Compared against real ARM64 hardware (continued):

- The [evidence table](DETAILS.md#where-each-headline-number-comes-from) lists each one.
- Committed hardware references were recorded on Apple Silicon macOS arm64.
- The differential workflow also runs on Linux ARM64; [documented host
  differences](verify/README.md#hardware-differences) are retained rather than treated as agreement.
- This does not cover every ARM64 core or compiler.
- No outside machine has reproduced it yet ([REPRODUCE.md](REPRODUCE.md)).

### CI passes (continued):

- The weekly `ci.yml` schedule (Monday 03:00 UTC) and manual `workflow_dispatch` runs force all jobs regardless of
  changed files across Linux x86-64 (`ubuntu-latest`), Linux ARM64 (`ubuntu-24.04-arm`: `native-jit`, `nce`,
  `paper-checks`), macOS ARM64 (`macos-latest`) and Windows (`windows-latest`), run all 110 published known-answer checks
  on `ubuntu-24.04-arm` (`differential.yml` runs all 64 Linux ARM64 programs on its own weekly schedule), and keep full
  GitHub job logs, `$GITHUB_STEP_SUMMARY` counts and 30-day workflow artifacts (`paper-checks-logs`;
  `linux-arm64-elf-matrix-report` in `differential.yml`) on
  [`ci.yml`](https://github.com/hffgzktbcc-blip/ounce-core/actions/workflows/ci.yml).
- Even a green weekly run checks only the committed suites and Tier-3 for published known-answer checks (not Tier-4 on
  published known-answer checks, not uncommitted `a218bc4` sweeps, not the removed `fp-edge` workflow, and not an
  independent outside reproduction).
- Since #1419, `rerun-no-runner.yml` reruns the failed jobs when a CI or Differential verification job was cancelled
  because GitHub never assigned a runner ("not acquired by Runner"), up to four attempts in total (attempts 1-3 are rerun
  automatically); that capacity rerun adds no coverage and does not change the scope limits above. A run that has a
  newer one for the same branch and event is not rerun, because the rerun could cancel the newer one.

## Known gaps in what the Linux ELF runner and CPU models execute

These were last fully checked against the source at `main` (`6085cad`, 17 Dec 2026, v1.1.1; later changes are in the
[changelog](../CHANGELOG.md)) and the [Big Tech run](verify/bigtech-2026-11-23.md):

### `AT_HWCAP` is `0x8ae5ffb`

- (FP, ASIMD, AES, PMULL, SHA1, SHA2, CRC32, ATOMICS, FPHP, ASIMDHP, CPUID, ASIMDRDM, FCMA, SHA3, SM3, SM4, SHA512,
  ASIMDFHM, FLAGM).
- FPHP and ASIMDHP mean every scalar and vector FEAT_FP16 form decodes;
- ASIMDRDM means every `SQRDMLAH`/`SQRDMLSH` form (vector, scalar and by element) does;
- FCMA means `FCMLA` (vector and by element) and `FCADD` on half, single and double lanes do;
- **`AT_HWCAP2` is `0x6080`** (FLAGM2, I8MM, BF16): every AdvSIMD FEAT_I8MM and FEAT_BF16 form decodes, with
  `BFDOT`/`BFMMLA` using Arm's `BFDotAdd` rounding (round to odd, flush to zero, default NaN, no FPSR flags) as without
  FEAT_EBF16;
- `asimdfhm` means every `FMLAL`/`FMLSL`/`FMLAL2`/`FMLSL2` form (vector and by element) decodes, and the `FPCR.FZ16`
  flush of half-precision inputs matches an Apple M3 (`fuzz_host --fpcr-mix`, 100,000 words each for the vector and
  by-element masks, 0 mismatches, [#736](https://github.com/hffgzktbcc-blip/ounce-core/issues/736)).
- `FEAT_AES`, `FEAT_SHA1`, `FEAT_SHA2` and `FEAT_SHA512` execute on every engine and match an Apple M3 bit for bit on
  the inputs listed in the [changelog](../CHANGELOG.md);
- the `FEAT_SM3` instructions (`SM3SS1`, `SM3TT1A/B`, `SM3TT2A/B`, `SM3PARTW1/2`) execute on every engine and give the
  GB/T 32905-2016 sample digests and `SM4E` and `SM4EKEY` execute on every engine and give both GB/T 32907-2016 example
  ciphertexts (one and 1,000,000 encryptions).
- The M3 has neither extension; all 21 SM3 and SM4 forms match a Neoverse-N2 chip bit for bit on 256 chained inputs each
  ([`sm3-sm4-kat`](verify/sm3-sm4-kat/sm3_sm4_kat.c), [run
  48511539359](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48511539359)), so `HWCAP_SM3` and `HWCAP_SM4`
  are advertised.
- PAC and BTI are not advertised in `AT_HWCAP` or `AT_HWCAP2`, as on a chip without them: instructions that sign or
  authenticate a pointer leave it unchanged, so a forged pointer does not fault, and `mprotect` with `PROT_BTI` fails
  with `EINVAL`.

### Linux system-register ABI:

- `HWCAP_CPUID` is advertised, and EL0 `MRS` of `MIDR_EL1`, `MPIDR_EL1`, `REVIDR_EL1` and every register with op0=3,
  op1=0, CRn=0, CRm=4–7 (the `ID_AA64*` group) returns a fixed value on every engine, as Linux's ID-register emulation
  does ([ARM64 CPU Feature Registers](https://docs.kernel.org/arch/arm64/cpu-feature-registers.html)).
- The values match `AT_HWCAP`/`AT_HWCAP2` and name no commercial CPU: `MIDR_EL1` `0x000f0000` (implementer 0, reserved
  for software), `MPIDR_EL1` `0x80000000`, `REVIDR_EL1` 0, `ID_AA64PFR0_EL1` `0x00110011`, `ID_AA64ISAR0_EL1`
  `0x0020011110212120`, `ID_AA64ISAR1_EL1` `0x0010100000010000`, `ID_AA64MMFR0_EL1` `0x00000111ff000000`; every other
  register in that space reads 0.
- Other CRm=0, the AArch32 CRm=1–3, and reserved CRm=8–15 registers raise `SIGILL`, as on Linux.
- `CTR_EL0` reports 64-byte instruction and data cache lines.
- Linux `CNTFRQ_EL0` is 1 GHz and `CNTVCT_EL0` uses host monotonic nanoseconds normally or the retired-instruction
  counter under `--deterministic`; inaccessible or unknown system registers raise guest `SIGILL` (see the next item).

### Segment permissions:

- `PT_LOAD` pages take read, write and execute from `p_flags` (writable pages are also readable, and `PF_X` alone is
  execute-only, as on an arm64 Linux whose CPU supports it); where segments share a 4 KiB page, the later program header
  wins.
- A write to code or read-only data without `mprotect` is a memory fault (status 71 when unhandled, where a shell on
  Linux shows 139 for `SIGSEGV`).
- With `--cpu=native`, host protection still seals only executable pages, so read-only data is not write-protected
  there, and an execute-only page can be read there.

### Guest faults become Linux signals:

- UDF and the rest of the reserved encoding class, `LDXP`/`LDAXP` with `Rt == Rt2`, `MSR` to an EL1 register, and any
  other EL0 system-register access Linux does not expose raise `SIGILL` (`ILL_ILLOPC`, `si_addr` = the PC);
- an unaligned PC fetch, or an `LDXR`/`LDAXR`/`STXR`/`STLXR`/`LDXP`/`LDAXP`/`STXP`/`STLXP`, `LDAR`/`STLR`, `LDAPR` or
  `LDAPUR`/`STLUR` that crosses a 16-byte block, raises `SIGBUS` (`BUS_ADRALN`, `si_addr` = the address or unaligned PC).
- A misaligned one inside a block runs, as on the Apple M3 (FEAT_LSE2 behaviour, although `HWCAP_USCAT` is not
  advertised; a core without it would fault), and a faulting `STXR` neither stores nor writes its status register.
- These follow `arch/arm64/kernel/traps.c` and `arch/arm64/mm/fault.c`; a guest handler runs on the same frame as
  `SIGSEGV` and with no handler, or with the signal ignored or blocked, the run ends with status 132 (`SIGILL`) or 135
  (`SIGBUS`) and a diagnosis.
- A `BRK` raises `SIGTRAP` (`TRAP_BRKPT`, `si_addr` = the PC) for a guest handler on the interpreter, Tier-3 and Tier-4;
  with no handler, or with `SIGTRAP` ignored or blocked, it stays a breakpoint stop with status 71, where Linux
  reports 133.
- Valid encodings ounce-core has not implemented stay a stop with the unimplemented-instruction diagnosis
  (`ounce.run.v1` exit 10), because that is an emulator gap, not a guest fault.
- Ounce-core does not advertise `HWCAP_USCAT` (FEAT_LSE2), so these accesses must be aligned to their size; the Apple M3
  and other LSE2 cores fault only when the access crosses a 16-byte boundary ([evidence](verify/sigill-sigbus/README.md)).
- The `SIGBUS` frame carries Linux's `esr_context` (`ESR_MAGIC`, EC `0x24`, IL, DFSC `0x21`, WnR for stores:
  `0x92000021`/`0x92000061`); `SIGILL` has none, as in the kernel.
- `SIGSEGV` frames still have no `esr_context` (Linux adds one; the access direction and fault level are not tracked).
- The frame record `{fp, lr}` and `x29` follow `setup_return`, and `x1`/`x2` are set only with `SA_SIGINFO`.
- LSE atomics (`LDADD` and the other `LD<op>`/`ST<op>`, `SWP`, `CAS`, `CASP`) may be misaligned and fault with `SIGBUS`
  only when their bytes cross a 16-byte boundary, as on the Apple M3 and Neoverse-N2 (`verify/insn-fuzzer`,
  `--family atomic`).
- UNDEFINED detection is partial: the reserved class, the encodings named in the decoder's tests and five unallocated
  groups (unused data-processing 3-source slots, the Advanced SIMD structure space with bit 31 set, branch-space bits
  30:25 = `111011`, bits 29:24 = `001001` with bit 21 set, and unallocated SYS op1=3 CRn=7 combinations) raise `SIGILL`;
- other unallocated words that the decoder does not know still report as unimplemented.

### Exclusive monitor:

- one local monitor per CPU that tags the address and size of the last load-exclusive.
- `STXR` succeeds only for the same address and size; `CLREX`, any store-exclusive and a thread switch clear it.
- A store-exclusive that fails still faults on a page the guest cannot write (measured on an Apple M3 and a Neoverse-N2;
  the architecture leaves it to the chip).
- Differing size or address is CONSTRAINED UNPREDICTABLE in the architecture (the Apple M3 lets the store succeed;
  ounce-core fails it, the conservative result for a retry loop).
- An *ordinary* store between `LDXR` and `STXR` does not clear the monitor: whether it does is IMPLEMENTATION DEFINED
  and the M3 clears it for the same 16-byte granule, but Tier-4 stores run natively and cannot be observed, so no engine
  clears it, and not clearing cannot turn a correct retry loop into a livelock.
- Code that depends on such a store clearing the monitor is not portable.

### Linux clocks:

- `--deterministic` starts `CLOCK_REALTIME` at `1700000000.000000000` and the monotonic-family clocks at `0.001000000`
  on their first successful read; each later successful wall/monotonic read advances 1 ms.
- `CLOCK_REALTIME_COARSE` and `CLOCK_MONOTONIC_COARSE` read the same time as the fine clocks, so they do not lag by up
  to a tick as on Linux; `clock_getres` answers 4 ms for them (`coarse.elf`).
- `CLOCK_PROCESS_CPUTIME_ID` and `CLOCK_THREAD_CPUTIME_ID` are available as Linux specifies in
  [`clock_gettime(2)`](https://man7.org/linux/man-pages/man2/clock_gettime.2.html); this runner reports
  retired-instruction-derived CPU time in deterministic mode, at one nanosecond per instruction.
- Guest threads still share that one accounting clock.

### Threads are scheduled, not parallel.

- Guest threads run on one host thread, one at a time: `clone` with `pthread_create`'s flags, `futex` (`WAIT`, `WAKE`,
  the `BITSET` forms, `REQUEUE`, `CMP_REQUEUE`, `WAKE_OP`, the PI locks), `CLONE_CHILD_CLEARTID` joins, per-thread
  `TPIDR_EL0`, `gettid` and `prctl(PR_SET_NAME)`.
- A thread runs until it blocks, yields, sleeps while another can run, exits, or has had its turn of 20,000
  instructions (with system calls in between, it stops at the next call after that), so the schedule is the same on
  every run. An `rt_sigtimedwait` or signalfd `read` that returns `EAGAIN` also gives the next thread a turn, so that a
  polling loop lets the sender run.
- Without `--seed`, a futex waiter that is being shut out breaks that order. A thread is taken to be shut out when a
  `FUTEX_WAKE` or `FUTEX_WAKE_BITSET` wakes it, the futex word has changed by the time it gets the CPU, and it sleeps
  on that word again, on the same value, within 2,000 instructions. After 64 such wakes in a row, the next
  `FUTEX_WAKE` or `FUTEX_WAKE_BITSET` that wakes it also gives it the CPU, and the count starts again. Linux has other
  CPUs, where the woken thread can get in before the waker takes the lock again. A counting semaphore looks the same
  when it is posted again before the woken thread runs: a consumer of a musl `sem_t` queue that each time drains what
  was posted within 2,000 instructions is handed the CPU although nothing shut it out. musl's `pthread_cond_t`,
  parking_lot's `Condvar` and Rust std's `thread::park` and `Condvar` do not look like this. Not covered:
  - a waiter that sleeps on a word of its own and not the lock's, as one on a parking_lot `Mutex` does;
  - a waiter that, between the wake and the sleep, calls `sched_yield`, blocks some other way or itself wakes a futex
    with `FUTEX_WAKE` or `FUTEX_WAKE_BITSET`;
  - a waiter woken by `FUTEX_WAKE_OP`, a requeue or a thread's exit, or from another process;
  - a wake of a futex in shared memory whose count is not used up in this process: it hands nothing over;
  - `--cpu=native`, which counts no instructions.
- `run-elf --seed=N` replaces that fixed creation-order choice with a seeded one among the runnable threads: the same
  seed replays the same interleaving and a different seed explores a different one (reproducible race exploration),
  while the quantum, blocking and wake rules are unchanged, apart from the hand-over above, which a seeded run leaves
  out.
- An Armv8-A litmus suite (`tests/linux-elf/src/litmus.c`, `src/linux/litmus_tests.rs`: `MP+dmb.ish`, `MP+rel-acq`,
  `SB+dmb.ish`, `LB+dmb.ish`, `IRIW+dmb.ish`, and 2-thread `LDAXR`/`STLXR`, `LDADDAL`, `CASAL` increment races) runs on
  Interpreter, Tier-3 and Tier-4 under default and seeded schedules; because guest threads run sequentially on one host
  thread, the emulator satisfies sequential consistency (a strict subset of Armv8-A) and never generates weak non-SC
  behaviours permitted on real Arm hardware.
- The engines agree on the output of any program without data races. Instruction counts can differ between them.
- A futex is its address together with `FUTEX_PRIVATE_FLAG`, as on Linux: private and shared waiters on one word are
  woken apart, and the kernel's own wakes (`CLONE_CHILD_CLEARTID`, the robust list) are shared ones (`futexkeys.elf`).
  A shared futex on a `MAP_SHARED` page belongs to the page, so a wake reaches waiters in every process that maps it
  (`shmfork.elf`); on other memory it reaches only the waking process, `CLONE_VM` children included. A
  `FUTEX_REQUEUE` that would move another process's waiters stops the run as unimplemented.
- A timed `futex`, `ppoll`, `pselect6` or `epoll_pwait` wait ends at the first system call or slice boundary after its
  time has passed, whether or not other threads can run (`timedwaits.elf`). Under `--deterministic` the instructions
  retired while it waits count towards it, one nanosecond each. When no guest task can run, the soonest ends first and
  its time passes: the host sleeps, or the virtual clock moves under `--deterministic`. A `futex` wait that would take
  the run's real sleeping past one hour ends at once instead. With no timed wait the run stops as a deadlock
  (`budget_exhausted`, status 73, diagnosis `deadlock: ...`).
- `nanosleep`/`clock_nanosleep` move the clock without waiting under `--deterministic` and sleep the host otherwise, up
  to one hour of real sleep in total per run; a sleep that would pass that stops the run at once as `budget_exhausted`
  (status 73, diagnosis `real sleep limit: ...`) instead of waiting.
- At most 4,096 threads, the main thread included, are alive at once; `clone` beyond that fails with `EAGAIN`, as at a
  Linux thread limit.
- Thread ids are never reused, so once they run out at `u32::MAX` a further `clone` also fails with `EAGAIN`.
- Robust futex lists work as on Linux (`tests/linux-elf/src/robust.c`): `set_robust_list` keeps a head for each
  thread, `get_robust_list` reads it, and when a thread exits, or its process exits, is killed or execs, every listed
  futex the thread still owns is marked `FUTEX_OWNER_DIED` and one waiter is woken. A robust mutex in `MAP_SHARED`
  memory works between processes (`shmfork.elf`). Checked with glibc 2.39's `tst-robust1` to `tst-robust11`,
  `tst-robust-fork` and `tst-robustpi8`; `qemu-aarch64` answers `set_robust_list` with `ENOSYS`, so the reference was
  real `x86_64` Linux 6.18.
- PI futexes (`FUTEX_LOCK_PI`, `LOCK_PI2`, `TRYLOCK_PI`, `UNLOCK_PI`) behave and fail as on Linux between the threads
  of one process (`tests/linux-elf/src/pifutex.c`). There are no thread priorities, so nothing is inherited: the lock
  goes to the longest waiter. A lock whose owner is a thread of another live process stops the run as unimplemented
  (status 70). `FUTEX_WAIT_REQUEUE_PI` and `FUTEX_CMP_REQUEUE_PI` return `ENOSYS`, and a blocked `FUTEX_LOCK_PI` is not
  interrupted by a signal. Checked with glibc 2.39's `tst-mutexpi*` and `tst-robustpi*`: all `robustpi` tests pass, and
  the `mutexpi` tests that fail need one of these: a lock held by a thread of another process (`9`), a timeout that
  moves the clock to its deadline (`5`, `11`), or `pthread_cancel` of a blocked thread (`8`).
- Not supported: `clone3` (ENOSYS; glibc falls back to `clone`), and restartable sequences (`rseq` returns
  ENOSYS, as on a kernel built without `CONFIG_RSEQ`; no registration is kept and no `cpu_id` is written).
- Each thread owns its signal mask (inherited on `clone(CLONE_THREAD)`), its `sigaltstack` (starts `SS_DISABLE` on new
  threads, matching Linux 6.18.65), and its `tgkill`/`tkill` queue; raised signals with guest handlers are delivered to
  the targeted thread (or an unblocked thread for process-directed signals) at syscall and slice boundaries on every
  engine (`mt_signals.elf`). A handled signal ends a waiting `read`, `write` or `flock` with `EINTR`, or with `SA_RESTART`
  has it run again (`tests/linux-elf/src/blockedio.c`), as it ends a waiting `pselect6`, `epoll_pwait` or `ppoll`. A
  blocked `futex` call is still not interrupted by a raised signal.
- `rt_sigtimedwait` (`sigwait`, `sigwaitinfo`, `sigtimedwait`) takes a signal from the thread's queue or the process's,
  in Linux's order, with its `siginfo`. A process-directed signal goes to the first thread in creation order that waits
  for it or does not block it, and a handled signal that is not waited for ends the wait with `EINTR` (`sigwait.elf`).
- A `sigtimedwait` timeout ends the wait at the next system call or slice boundary after the guest clock passes it. When
  no guest task can run, it takes its turn with the timed `futex`, `pselect6` and `epoll_pwait` waits and with a
  `SIGALRM` that ends a wait: the soonest ends first. A wait that nothing can end stops the run as a deadlock, where
  Linux hangs.
- Under `--deterministic` each process has its own virtual clock, moved by its own sleeps and by the run's retired
  instructions (one nanosecond each). Time passes for every process when a wait or a sleep in one of them runs out with
  nothing else to run. `CLOCK_MONOTONIC` does not count the instructions, so
  `EAGAIN` can also come before the guest clock shows the whole timeout.
- A handler is entered only when its thread next runs. If `SIGALRM` goes to a thread blocked in `futex` (in
  `pthread_join`, say) and only its handler would wake the waiter, the run stops as a deadlock, where Linux runs the
  handler.
- Linux can also end a second thread's wait for the same process-directed signal with `EINTR` (seen on `x86_64` Linux
  6.18); here that wait goes on.
- A signalfd (`signalfd4`) `read`, `readv` or `preadv2` takes signals in the mask from the thread's queue and the
  process's, in the `sigtimedwait` order, one 128-byte `signalfd_siginfo` each, and runs no handler for them. A blocking
  one waits for a signal as `sigtimedwait` does; a delivered handler ends it with `EINTR`, or with `SA_RESTART` has it
  run again (`signalfd.elf`). `dup` and forked processes share the mask, and each reader sees its own signals.
- `ppoll` with nothing ready waits, for its timeout or for ever, when it asks only about pipes, `eventfd`s and
  sockets, listening ones among them (`tests/linux-elf/src/polltimeout.c`, `pollwait.c`), under the call's mask; a handled signal ends it with
  `EINTR`, and the time left is written back. With no descriptor at all (a sleep, or `pause` with no timeout) it waits
  the same way (`tests/linux-elf/src/pausewait.c`).
  Anything else (a timerfd, an epoll instance, standard input, a file) is answered at once,
  except signalfds: with no timeout, nothing but signalfds in the array and no interval timer armed it waits for a signal
  (`tests/linux-elf/src/pollsig.c`), and any other one that finds nothing ready, has a timeout other than zero or none at
  all, and asks about a signalfd (for any events) or an epoll instance that watches one stops the run as unimplemented.
  `pselect6` and `epoll_pwait` also wait, with or without a timeout. When no other thread can run, the clock moves to a `SIGALRM` that a signalfd in
  them would read (every thread blocks it, or its default action ends the process), or that ends their wait.
- `rt_sigsuspend`, which a shell's `wait` uses, waits under its mask until a handled signal, returns `EINTR` and gives
  the thread's own mask back (`tests/linux-elf/src/sigsuspend.c`). A wait that nothing can end stops the run as a
  deadlock.
- A handled signal ends a waiting `pselect6` or `epoll_pwait` with `EINTR`, also with `SA_RESTART` (`waitintr.elf`). The
  call's signal mask is in force while it waits, and the thread's own comes back after the handler. `epoll_pwait` also
  ends for an ignored signal that was pending and that its mask unblocks, as in Linux. A call that does not wait does not
  apply its mask, so a `pselect6` with a zero timeout returns 0 where Linux returns `EINTR` for such a pending handled
  signal. A process-directed signal whose thread cannot take it (one blocked in `futex`) runs its handler on the waiting
  thread, and a call that was already waiting then runs again with its whole timeout.
- A signalfd `read` or `readv` with a buffer outside the 48-bit user address space is `EFAULT` before its length or the
  pending signals are looked at, and takes no signal.
- Linux keeps a list of an epoll instance's ready watches, filled as signals arrive and pruned as threads look, where
  this layer asks what the calling thread can read. So an `epoll_pwait`, `ppoll` or `pselect6` that asks an instance
  about a readable signalfd stops the run as unimplemented in these cases: the process has had a second thread and only
  signals sent to a thread (`tgkill`, `pthread_kill`, `raise`) make it readable, which also stops a thread waiting for a
  `pthread_kill` to itself, where Linux reports it; another process added the watch (Linux ties it to that process's
  signals); or another process has asked the instance about it.
- A `signalfd4` mask change while another process's read of that signalfd is blocked stops the run too.
- NUMA memory policy syscalls (`mbind`, `get_mempolicy`, `set_mempolicy`, `set_mempolicy_home_node`) return `ENOSYS`, as
  on a kernel built without `CONFIG_NUMA`.
- `epoll` (`epoll_create1`, `epoll_ctl`, `epoll_pwait`) watches pipes, sockets, eventfds, timerfds, signalfds and the
  standard streams, level-triggered, edge-triggered (`EPOLLET`) and one-shot; an epoll instance inside another is
  `EINVAL` with one note on stderr. The cases of `tests/linux-elf/libc/epollet.c` answer as Linux 6.18 did, on every
  engine. Over `AF_UNIX`, Linux wakes a waiting writer each time its peer finishes a message; here it is woken when the
  peer's queue empties, or when room is made in a full one. Standard input is all there from the start, so an
  edge-triggered watch of it reports `EPOLLIN` again after each read that took something, for the end, where Linux
  reports `EPOLLHUP` when a pipe's writer closes. A `ppoll` with no time limit on a timerfd that is not yet armed
  returns 0 when another thread arms it; Linux waits for it to expire.
- Ready entries are listed in the order they were added and one that has reported goes to the back, where Linux lists
  them in the order they became ready; `epoll_pwait` applies its signal mask only when it waits; `epoll_pwait2` is not
  implemented.
- `membarrier` accepts `GLOBAL`, `GLOBAL_EXPEDITED`, `PRIVATE_EXPEDITED` and their registrations and does nothing, since
  no two guest threads run at once; `PRIVATE_EXPEDITED` without registration is `EPERM`, and the `SYNC_CORE` and `RSEQ`
  commands are `EINVAL`.

### Forked processes are copies, scheduled one at a time.

- `clone` without `CLONE_THREAD` (what `fork`, `vfork` and `posix_spawn` call) creates a second guest process: a
  copy-on-write copy of the address space (the parent's own, shared, under `CLONE_VM`) and a copy of the process state
  (files, working directory, signal handlers), with a new pid (from 2 up, never reused) whose parent is the caller.
- The parent gets the pid in `x0` and the child 0; `CLONE_CHILD_SETTID`, `CLONE_CHILD_CLEARTID`, `CLONE_PARENT_SETTID`,
  `CLONE_SETTLS` and a child stack argument are honoured.
- `wait4` reaps an exited child with Linux's raw wait status: a normal exit's `exit_code << 8`, or a child ended by a
  signal (killed by the parent or by a signal it raised itself) the signal's number, so `WIFSIGNALED`/`WTERMSIG` report
  it; `rusage` is zeroed.
- It blocks the calling thread while a child still runs, returns 0 with `WNOHANG` when nothing has exited yet, and
  `ECHILD` with no matching child;
- a child cloned with an exit signal other than `SIGCHLD` (0 included) is a Linux "clone child" that plain
  `wait4`/`waitid` skip, `__WCLONE` (`0x80000000`) waits for clone children only and `__WALL` (`0x40000000`) for both, as
  Linux's `eligible_child`, while `__WNOTHREAD` is not accepted (`EINVAL`);
- `waitid` takes `P_ALL`, `P_PID`, `P_PGID` and `P_PIDFD` (a `PIDFD_NONBLOCK` pidfd returns `EAGAIN` with a zeroed
  `siginfo` while its target runs, matching Linux 6.18.65; a closed or non-pidfd descriptor is `EBADF`, and a non-child
  pidfd is `ECHILD`), requires one of
  `WEXITED`/`WSTOPPED`/`WCONTINUED` (`EINVAL` otherwise, and for a `P_PID` id of 0 or less or a negative
  `P_PGID`/`P_PIDFD` id, checked before any child lookup), fills Linux's 128-byte `siginfo` (`SIGCHLD`, `CLD_EXITED` with
  the exit code, `CLD_KILLED`/`CLD_DUMPED` with the signal, `CLD_STOPPED` or `CLD_CONTINUED`, decoded from the same raw
  status, the child's pid, uid 1000 and `si_status`) and honours `WNOWAIT` (the child stays waitable) and `WNOHANG` (0
  and a zeroed `siginfo` when there is nothing to report);
- a child that a stop signal stopped or `SIGCONT` resumed is reported with `WUNTRACED`/`WSTOPPED` and `WCONTINUED`,
  once per change unless `WNOWAIT`. `waitid` without `WEXITED` is `ECHILD` when only exited children are left, except
  that with `WNOHANG` it returns 0, where Linux says `ECHILD`;
- Tasks take turns: when every thread of a task blocks, when a child exits, and every 1,000,000 instructions while
  another task can run, so a process that only computes does not keep the CPU;
- the main process is init (pid 1) - when any other process exits, its children (running tasks and unreaped exits alike)
  are reparented to the nearest ancestor that called `prctl(PR_SET_CHILD_SUBREAPER, 1)` (`PR_GET_CHILD_SUBREAPER` reads
  the flag; it is per process, off in a forked child, kept by `execve`), else to it, as Linux reparents orphans to init,
  so `getppid` answers the adopter's pid (1 for init) and it reaps their exits - and the main process's exit ends the run,
  as when pid 1 exits a PID namespace, while a child's exit only records its status for its parent.
- `prctl(PR_SET_PDEATHSIG)` is per thread, off in a forked child and kept by `execve`. Its signal is sent when the thread
  that made the process ends (it exits, its process ends, or another thread of it calls `execve`), and again when a
  process that adopted it ends. As with a `kill` from another process, a handled one does not end a blocked `futex`,
  `wait4` or `waitid`.
- Limits: fork shares the parent's page bytes copy-on-write (a store copies only the page it writes), so a live child
  costs page-table metadata only (the slots, index and maps, tens of bytes per mapped page), not the guest's memory again;
- `CLONE_VM` (what `vfork` and `posix_spawn` pass) instead shares the parent's address space, as Linux shares one `mm`:
  the child is a second handle to it, so a store or mapping change in either process is seen by the other in both
  directions, while `CLONE_VFORK` does block the parent thread until the child execs or exits (a failed exec does not
  release it), as on Linux;
- the child's exec detaches it into a fresh address space (the parent keeps the shared one, with the child's stores
  before the exec) and its exit drops only its handle, so the parent's memory outlives it;
- open file descriptions are shared: pipes, sockets, eventfds, timerfds, epolls, scratch files and host files (opened
  under `--root`) share their offset, status flags and buffer/counter state across all processes that inherited them;
- each process keeps its own descriptor table and `O_CLOEXEC` flags, so an exec'd child closing its cloexec descriptors
  does not affect the parent, and `/proc/self/exe` stays per process (a child's exec does not change the parent's image);
- `pipe_has_writers`/`pipe_has_readers` and socket/EPOLL readiness scan the shared state globally;
- an `alarm`/`setitimer` timer the parent armed is not inherited by a forked child, as on Linux (the parent keeps it,
  and `execve` keeps it too), and pending signals are cleared in the child likewise;
- a child's exit queues the clone exit signal on the parent (`SIGCHLD` for a fork: the low byte of the clone flags,
  nothing for a 0 byte, that signal otherwise) with `si_code` `CLD_EXITED`, `si_pid` the child and `si_status` its exit
  code for a normal exit — or `CLD_KILLED` with the killing signal as `si_status` and the raw signalled wait status for a
  child ended by a signal — standard-signal coalescing as on Linux.
- It is delivered at the parent's next system-call boundary — after a blocking `wait4` returns, so a handler runs then;
- the default disposition and `SIG_IGN` drop it (a blocked one stays pending until unblocked, then follows the
  disposition then in force);
- `SIG_IGN` or `SA_NOCLDWAIT` also makes the kernel auto-reap the exiting child, so `wait4` blocks while a child still
  runs and then reports `ECHILD` (a zombie the parent already had stays waitable).
- Limits: a parent blocked in a `futex` or a similar wait is not woken by it, as for `SIGALRM` (a waiting `read`,
  `write`, `pselect6`, `epoll_pwait` or `ppoll` is);
- tasks also switch at once when a guest polls for another process - a `wait4` or `waitid` with
  `WNOHANG` that found nothing to reap, a `waitid(P_PIDFD)` that returned `EAGAIN`, a `kill(pid, 0)` that found another
  guest process, an `rt_sigtimedwait` or signalfd `read` that returned `EAGAIN`, a `ppoll`, `pselect6` or
  `epoll_pwait` that found nothing without waiting, `sched_yield`, or a `nanosleep`/`clock_nanosleep` that returned at once hands the
  CPU to the next runnable task - so a poll loop lets its child run (the polls and `rt_sigtimedwait` also hand it to the
  process's next thread);
- a `SIGCHLD` disposition of `SIG_IGN`, or `SA_NOCLDWAIT`, makes the kernel reap an exiting child itself, as Linux's
  `do_notify_parent` does (a child cloned with another exit signal is not affected): no zombie stays, so a later
  `wait4`/`waitid` blocks while a child still runs and then says `ECHILD`, and `kill(pid, 0)` on the gone child is
  `ESRCH`;
- `SIG_IGN` also sends no signal, while `SA_NOCLDWAIT` with a handler still queues `SIGCHLD`;
- a zombie the parent already had when the disposition was set stays waitable, and a reaper (init or a subreaper)
  ignoring `SIGCHLD` reaps an adopted zombie the same way.
- `kill` and `rt_sigqueueinfo` (`sigqueue`) aimed at another guest process resolve against the task table: a live target
  gets the signal, a default-terminate action (`SIGKILL` included, which no handler can take) ends it at once — its parent
  reaps the signalled wait status and gets the `CLD_KILLED` exit signal above — while a handler or a blocked signal waits
  for the target's next syscall boundary. A handled signal ends a waiting `read`, `write` or `ppoll` there, and not a
  blocked `futex` (the `SIGALRM` limit).
- A pid that neither lives nor lingers as an unreaped child is `ESRCH`; a zombie's pid answers 0 and drops the signal,
  as on Linux.
- Process groups and sessions are only data for the caller: the first process leads group and session 1, a forked child
  starts in its parent's, `getpgid`/`getsid` answer for the caller (any other pid is `ESRCH`), `setsid` makes a group and
  session of the caller's pid (`EPERM` for a group leader) and `setpgid(0, 0)` or `setpgid(self, pgid)` works for the
  caller (`EPERM` for a session leader, `EINVAL` for a negative group, `ESRCH` for a pid that is neither the caller nor
  its child);
- `setpgid` of a child or into another process's group stops the run as unimplemented.
- Signals do not follow groups: `kill(0)` signals only the caller's own process, every negative pid (`-1` included) is
  `ESRCH`, and `waitid` with `P_PGID` still treats every child as in the caller's group.
- Job control: the default action of `SIGSTOP`, `SIGTSTP`, `SIGTTIN` and `SIGTTOU` stops a process with all its
  threads, `SIGCONT` resumes it (blocked, ignored or caught), `SIGKILL` ends it and other signals stay pending while it
  is stopped. The parent gets `SIGCHLD` (`CLD_STOPPED`, `CLD_CONTINUED`) unless it ignores it or set `SA_NOCLDSTOP`
  (`tests/linux-elf/src/stopcont.c`). Limits:
  - nothing outside the run can send `SIGCONT`, so a run in which no process can go on (the first one stopped itself,
    say) ends as a deadlock (`budget_exhausted`, status 73), where a shell would leave the job stopped;
  - `epoll_wait` and `rt_sigtimedwait` go on waiting after `SIGCONT`, where Linux ends them with `EINTR`;
  - `SIGTSTP`, `SIGTTIN` and `SIGTTOU` stop a process even where Linux drops them for an orphaned process group, and
    no terminal sends them;
  - there is no `/proc/<pid>/status` to read a child's state from.
- `tgkill`/`tkill` still reach only the caller's own threads.
- Pids and thread ids come from one counter, as on Linux, and are never reused.
- At most 1,024 live guest processes (the main process included) can exist at once; a fork beyond that fails with
  `EAGAIN`, as at a Linux process limit.
- All of a run's processes may hold 4 GiB of guest memory together: a page that forked processes still share counts
  once, a private anonymous page counts from its first write, and each process's page table counts too, as do the
  program images, the copies of files that shared mappings keep, and the records of mappings and threads. A run that
  goes over stops with status 73 (`budget_exhausted`) and says so. It is checked between scheduler slices, so a run can
  pass 4 GiB by what one slice or system call adds.
- `--cpu=native` cannot fork: its address space is one host window that cannot be copied, so `clone` there fails as
  unsupported (a `kill` aimed at another pid there is `ESRCH`, the guest being the only process).
- `pidfd_open(pid, flags)` is implemented: `pid` must be positive and exist (a live process, or a zombie of any process;
  else `EINVAL`/`ESRCH`), the only flag is `PIDFD_NONBLOCK` (anything else is `EINVAL`), and the descriptor is `O_RDWR`,
  non-blocking with that flag and always close-on-exec. `poll`/`epoll` report `POLLIN|POLLRDNORM` once the target exits and
  `POLLIN|POLLRDNORM|POLLHUP` once it is reaped, whichever process holds the fd; the fd is not readable or writable.
  `waitid(P_PIDFD)` and `pidfd_send_signal(pidfd, sig, info, 0)` are supported; non-zero `pidfd_send_signal` flags
  (`EINVAL`) are not supported.
- With more than one thread or process, `nanosleep`/`clock_nanosleep` are waits that the others run beside, so four
  `sleep 1` in one pipeline take 1 s, and a signal ends the sleep with `EINTR` and the time left
  (`tests/linux-elf/src/sleepside.c`, `threadsleep.c`).

### `execve`/`execveat` replace the process image.

- `execve(path, argv, envp)` and `execveat(dirfd, path, argv, envp, 0)` load a new ELF (static, PIE, or dynamically
  linked with its interpreter under `--root`) into a fresh address space with the new `argv`/`envp`, and start it at its
  entry: the pid, ppid, working directory, `--root`, children, signal mask and descriptors without `O_CLOEXEC` stay;
- `O_CLOEXEC` descriptors close;
- caught signal handlers go back to default (ignored ones stay ignored) and pending signals are dropped.
- A load failure returns its errno (`ENOEXEC` for a file that is not a runnable ELF, `ENOENT` for a missing file or
  interpreter) and the old program keeps running.
- `execveat` supports `AT_EMPTY_PATH` (an empty path runs the file the descriptor refers to, as `fexecve` does: a
  scratch or `--root` regular file, or the open `/proc/self/exe`; a directory, pipe or other descriptor is `EACCES`, a bad
  one `EBADF`, a script reached through a close-on-exec descriptor is `ENOENT`, and the program is named `/dev/fd/N` for a
  script's argument or its scratch path otherwise), but not `AT_SYMLINK_NOFOLLOW` (`EOPNOTSUPP`; any other flag bit is
  `EINVAL`), the path is limited to the same 4095-byte strings and 65,535-entry vectors as other calls, `argv`/`envp`
  strings are limited to 4095 bytes each, and executing a `#!` script runs its interpreter, as Linux's `binfmt_script`:
  the new `argv` is the interpreter, the line's one optional argument (everything after the interpreter word, blanks
  trimmed), the script path as the caller gave it, then the caller's `argv[1..]`;
- an interpreter that is itself a script is followed, the sixth nested script is `ELOOP`, a missing interpreter is
  `ENOENT`, and an empty or over-256-byte first line is `ENOEXEC`.
- The interpreter is resolved like any exec path (under `--root`), so `AT_EXECFN` and `/proc/self/exe` name the
  interpreter, not the script.
- Exec from a process with more than one live thread runs as on Linux: the calling thread survives as the process leader
  (`gettid` is the pid again) and every other thread is terminated, however it was blocked (futex, I/O, a child wait or a
  vfork wait), taking its tid with it; a failed exec leaves every thread running.
- The terminated threads' `clear_child_tid` words are not zeroed (on Linux that write lands in the old address space
  exec discards, so it is unobservable in the new image); every thread's robust futex list is walked first (see the
  threads bullet).
- `--cpu=native` still cannot exec because its address space is one host window.
- The execute permission bits are checked, as Linux's `do_open_execat` checks `MAY_EXEC` before it reads the image: a
  file, or a `#!` interpreter, without the caller's execute permission is `EACCES`.
- The guest is the owner of every file it sees (`stat` reports uid 1000), so the owner's execute bit decides, as in
  `inode_permission`; a host without POSIX permission bits (Windows) has none to check.

### Host memory for translated code is capped, per tier.

- Tier-3 (the default) keeps at most 262,144 super-blocks, 4,194,304 cached instructions and 1,048,576 hot counters;
  Tier-3, Tier-4 and the interpreter share a decode cache of about 1,048,576 instructions; Tier-4 keeps at most 131,072
  compiled regions and 1,048,576 hot counters.
- Each is freed whole at its cap, so a program with more hot code than a cap runs slower, not differently.
- The caps hold for all processes of a run together. Each process keeps its code while others run and loses it when it
  exits or execs. Over a cap, or with the code of more than 64 waiting processes, the code of the process that ran
  longest ago is freed and compiled again if it returns. The caps are checked each time a process gets the CPU or
  comes back from a system call, so they can be passed by what one turn adds.
  A waiting process's tables keep room for at most twice the entries they hold, plus 8,192 each.
- These are caps on counts, not a memory limit on the whole process: guest memory (4 GiB at most, see processes) comes
  on top.
- Measured on one Apple M3 (peak memory footprint, programs of 1,000,000 and 4,000,000 basic blocks run 6 times,
  [script](../scripts/verify/tier3_memory.sh)): Tier-3 292 MB and 280 MB, Tier-4 357 MB and 348 MB.
- With hot code (run 70 times) Tier-4's compiled regions cost much more: about 2.3 GB at 500,000 blocks.

### Tier-4 can under-report `FPSR` exception flags.

- Compiled FP raises no flags: scalar arithmetic, fused multiply-add, square root, compares and conversions,
  `FMUL`/`FMLA`/`FMLS` by element, and vector `FADD`/`FSUB`/`FMUL`/`FDIV`/`FMLA`/`FMLS`.
- Flags raised only by compiled code before the program first accesses `FPSR` are lost, so that first `MRS FPSR` can
  read too few. A loop that first overflows after it has been compiled reads `0x14` (OFC, IXC) on the interpreter,
  Tier-3 and `qemu-aarch64`, and `0` on Tier-4.
- From that first access on, Tier-4 leaves FP to Tier-3 and the flags accumulate. A program that accesses `FPSR` before
  it computes, as `feclearexcept` does, is not affected.

### Files are a bounded in-memory scratch area:

- `/tmp`, `/var/tmp` and `/dev/shm` (up to 4096 scratch files, pipes, and subdirectories and 1024 open descriptors, 64
  MiB per file, 256 MiB in total (raised from 256 files; all of it is host memory, used
  only as files are filled); `mkdirat` creates subdirectories inside them and returns `EEXIST`, `ENOENT`, `ENOTDIR` or
  `EROFS` under `--root`), plus `open(dir, O_TMPFILE | O_RDWR)` on `/tmp`, `/var/tmp` or a scratch directory, which gives
  a nameless scratch file (not `/dev`, not a `--root` directory, and it cannot be given a name later), plus `/dev/null`,
  `/dev/zero` (it cannot be mapped), `/dev/urandom` and `/dev/random` (the same stream as `getrandom`; a `--root` tree
  with its own `dev/zero`, `dev/urandom` or `dev/random` is used instead), `/proc/self/auxv`, `/proc/self/stat` (read-only, one Linux-shaped line of 52 fields whose
  numbers are fixed zeros, not a live reading; no other file under `/proc/self` besides these and `fd/N`) and `/proc/self/exe` (also
  `/proc/1/exe`: it opens the program image, but its inode number is not that of the program's path, and
  `O_PATH|O_NOFOLLOW` on it fails with `ELOOP`).
- `/dev/fd/N`, `/proc/self/fd/N`, `/dev/stdin`, `/dev/stdout` and `/dev/stderr` open what descriptor N refers to, so
  a shell's `<(command)` and `>(command)` work: a pipe gives another end of the same pipe, a file opens anew at offset
  0, and a socket, eventfd, timerfd, signalfd, epoll or pidfd is `ENXIO`. The three standard streams are shared rather
  than opened anew. `/dev/fd` itself cannot be listed, and `readlink` does not answer for these links.
- Other paths fail with `ENOENT` unless `run-elf --root=DIR` is given: then they name files under `DIR`, read-only
  (writes and creates are `EROFS`; `stat` reports the host permission bits, `0444` for files and `0555` for directories on
  a host without them, where `access(X_OK)` on a file is therefore `EACCES`; elsewhere `X_OK` follows the owner's
  execute bit), resolved as in a chroot: ounce-core walks each
  path one component at a time, reads symlinks itself and resolves an absolute target from `DIR` and a relative one from
  the link's directory, and `..` stops at `DIR`, so no path or link reaches the host outside it (at most 40 links per
  lookup, then `ELOOP`). A program that is itself inside `DIR` gets its path there as `argv[0]`, not the host path
  `run-elf` was given, so that it can start itself again.
- With `--root` and no environment passed in (no `--inherit-env`), the guest gets two variables:
  `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`, and `HOME`, which is the home directory of the
  first entry for uid 1000 in `DIR/etc/passwd`, or `/tmp` if there is no such entry or its home is empty. Neither comes
  from the host, but the stack and instruction counts differ from those of a run with an empty environment. If
  `DIR/etc/passwd` has no entry for uid 1000, the guest reads it with `ounce:x:1000:1000:ounce:/tmp:/bin/sh` added, and
  if `DIR/etc/group` has none for gid 1000, with `ounce:x:1000:` added. A file that gets a line is read when the run
  starts and the guest sees that copy; the files under `DIR` are not written, and a missing one is not made up. With
  `--inherit-env` the guest gets the host's variables and both files as they are.
- `newfstatat` with `AT_SYMLINK_NOFOLLOW` reports a link itself, `readlinkat` returns its text and `O_NOFOLLOW` on a
  link is `ELOOP`.
- `getdents64` also lists `/tmp`, `/var/tmp` and `/dev` (`.`, `..`, `null`, `random`, `shm`, `urandom`, `zero`; `/dev` is a read-only
  directory, and its entries show `d_type` `DT_REG` as in the reference's Docker `/dev`).
- `getdents64` gives each name the `d_ino` that `stat` reports for it (for a name under `--root`, the host directory's;
  a host that reports none, such as Windows, gets the entry's position instead).
- A listing of a scratch directory carries on after the last name it gave, so names removed or added between two
  `getdents64` calls do not make it skip one. `lseek` back to an earlier `d_off` goes by position, so after removals
  it can land further on than on Linux.
- `lseek` `SEEK_DATA`/`SEEK_HOLE` treat every file as non-sparse: all of `[0, length)` is data and the only hole starts
  at the length, so a file grown by `ftruncate` (or a seek past the end and a write) reports no holes, where Linux reports
  them at page granularity (the reference returns `SEEK_HOLE` = 4096 for an 18-byte file extended to 65536 bytes).
- Host files are read in full when opened (at most 256 MiB each, else `EFBIG`; at most 1 GiB over all open host files,
  else `ENOMEM`, given back when the last descriptor closes; non-regular host entries such as character/block devices
  including `/dev/urandom` and `/dev/zero`, FIFOs, and sockets return `ENODEV`; a program interpreter over 256 MiB is
  refused before it is read);
- `getdents64`, `newfstatat` and `faccessat` work on them.
- `statfs`/`fstatfs` report the scratch area as a tmpfs with the limits above and its free space, and `--root` as a
  read-only file system of unknown type (`f_type` 0) with no free space, so the guest does not see the host's file system
  type or sizes.
- No file has extended attributes: `listxattr` returns an empty list, `getxattr` `ENODATA`, and `setxattr` fails
  (`EROFS` under `--root`, `EOPNOTSUPP` in the scratch area).
- `dup`, `dup3` and `fcntl(F_DUPFD)` give a new descriptor for the same open file, sharing its offset and status flags,
  with its own close-on-exec flag, as on Linux; descriptors above 1023 are refused.
- `ioctl` answers `FIONBIO`, `FIOCLEX` and `FIONCLEX` on any open descriptor (`tests/linux-elf/src/fionbio.c`); every
  other request, terminal queries among them, is `ENOTTY`, apart from `FIOASYNC` below.
- `O_ASYNC` (`fcntl(F_SETFL)` or `ioctl(FIOASYNC)`) sends `SIGIO` to the owner of a socket or pipe
  (`tests/linux-elf/libc/sigio.c`, compared with real Linux). The owner is a process or a process group (`F_SETOWN`,
  `F_SETOWN_EX`): another single thread as the owner is `EINVAL`, the main thread named as one reads back as the
  process, and `F_GETOWN` still names an owner that has gone. `F_SETSIG` with a signal on a socket or pipe is `EINVAL`,
  so only `SIGIO` is sent. A socket's writer is told of room only after a send (not a `poll`) found none while `O_ASYNC`
  was on, and as soon as there is any, where Linux waits until much of the buffer is free. A refused blocking `connect` signals once, where
  Linux signals twice. Standard input, output and error answer `ENOTTY`, as do the `FIOSETOWN` ioctls and every
  descriptor under `--cpu=native`; urgent data (`SIGURG`) is not there.
- `pipe2` creates an in-memory 64 KiB pipe sharing the 4096-file / 1024-descriptor scratch limits (`O_CLOEXEC` and
  `O_NONBLOCK` are accepted; `read`/`readv` of an empty pipe while a write end is still open blocks the calling guest
  thread, or returns `EAGAIN` with `O_NONBLOCK` (set by `pipe2`, `fcntl(F_SETFL)` or `ioctl(FIONBIO)`); a
  write with no room waits or returns `EAGAIN` the same way, and one of up to 4096 bytes goes in whole or not at all; a
  blocking write of more than there is room for goes in piece by piece and returns once all of it is in, short only when
  a signal or the last reader closing ends it (`tests/linux-elf/src/pipebig.c`), as a stream socket's does; a run in
  which every
  guest thread is blocked stops as a deadlock, closing the last write end yields EOF, and closing the last read end
  yields `EPIPE` on write and sends `SIGPIPE`).
- `socketpair` creates connected `AF_UNIX` stream or datagram ends only, each pair taking two of the 1024 descriptors; a
  stream buffers 64 KiB each way.
- `AF_INET` and `AF_INET6` answer as Linux does for families that cannot pair (`EOPNOTSUPP`), other families
  `EAFNOSUPPORT`, and `SOCK_SEQPACKET` `ESOCKTNOSUPPORT`.
- `getsockname` and `getpeername` answer on them with the family alone (a pair has no name).
- `read`, `write`, `send`, `recv`, `sendmsg`, `recvmsg`, `shutdown`, `setsockopt`, `getsockopt`, `ppoll`, `dup` and `close`
  work on them:
  - `setsockopt` accepts common `SOL_SOCKET` options (`SO_REUSEADDR`, `SO_DONTROUTE`, `SO_BROADCAST`, `SO_SNDBUF`,
    `SO_RCVBUF`, `SO_KEEPALIVE`, `SO_OOBINLINE`, `SO_LINGER`, `SO_PASSCRED`, `SO_RCVLOWAT`, `SO_RCVTIMEO`/`SO_SNDTIMEO`,
    `SO_SNDBUFFORCE`/`SO_RCVBUFFORCE`) after `optlen`/`optval` checks. **Accepted options have no effect**: a receive or
    send waits as long as it would without `SO_RCVTIMEO` or `SO_SNDTIMEO` (a wait that nothing can end stops the run as
    a deadlock), `SO_PASSCRED` adds no `SCM_CREDENTIALS`, and the buffers keep their size. It returns `EOPNOTSUPP` for
    `SO_REUSEPORT` and non-`SOL_SOCKET` levels, and `ENOPROTOOPT` for every other `SOL_SOCKET` option, including some
    that Linux accepts, such as `SO_PRIORITY`. With `optlen` under 4, Linux answers `EINVAL` for nearly all of those
    `SOL_SOCKET` options instead;
  - `getsockopt` supports `SOL_SOCKET`/`SO_TYPE` (`SOCK_STREAM` or `SOCK_DGRAM`), returning `ENOPROTOOPT` for other
    `SOL_SOCKET` options and `EOPNOTSUPP` for other levels;
  - `shutdown` (`SHUT_RD`, `SHUT_WR`, `SHUT_RDWR`): on a stream pair it also closes the matching half of the peer (end
    of file after the buffered data, `EPIPE` on writes, `POLLRDHUP`/`POLLHUP` in `ppoll`/`epoll`). On a datagram pair the
    peer is not changed and gets `EPIPE` when it sends to an end shut for reading. On the end shut for reading, once
    nothing is queued, a receive that would wait returns 0 and one that must not wait still returns `EAGAIN`;
  - `sendmsg`/`recvmsg` support `iovec` scatter/gather and `SCM_RIGHTS` descriptor passing (`MSG_CMSG_CLOEXEC`, `MSG_PEEK`,
    `MSG_DONTWAIT`, `MSG_NOSIGNAL`, `MSG_TRUNC`, `MSG_CTRUNC`), datagram `recvmsg` sets `MSG_TRUNC` when truncated, and a
    bad `msg_control` or full descriptor table on receive returns the data with `MSG_CTRUNC`. `sendto` with an address,
    and `sendmsg` with one on a datagram pair, stop the run as unimplemented;
  - a stream receive reads on through the message that carries descriptors and stops after it, and `read`, `readv` and
    `recvfrom` drop the descriptors they pass. Linux stops after the first 36,544 bytes of such a message; here a receive
    can take the whole message, or, of one whose send had to wait for room, all that went in before it waited.
- `read`/`readv`/`recvmsg` and `write`/`writev`/`send`/`sendmsg` block as on pipes, `ppoll` waits on them as on pipes,
  `EPIPE` comes with `SIGPIPE` on stream sockets unless `send`/`sendmsg` has `MSG_NOSIGNAL` (datagram `EPIPE` does not
  raise `SIGPIPE`; the guest starts with `SIGPIPE` at its default even when `run-elf`'s own parent ignored it), and
  `fstatfs` reports the tmpfs.
- **Descriptors in flight are capped and can leak.** One message carries at most 253 (`EINVAL`), and 1,024 may be queued
  on all sockets together (`ETOOMANYREFS`). There is no garbage collector: descriptors queued on sockets that can then
  only be reached through each other's queues (two pairs, each with an end passed through the other, then closed) are
  never freed and stay counted. Each such round with one descriptor each way leaks two, and after 512 of them every send
  that carries a descriptor fails with `ETOOMANYREFS`, in every process of the run.
- Where socket pairs differ from Linux, beyond the above:
  - passing either end of a pair over itself or its peer is `EINVAL` (Linux accepts it);
  - a control message other than `SOL_SOCKET`/`SCM_RIGHTS` is `EINVAL` (Linux skips other levels and takes
    `SCM_CREDENTIALS`), as is one whose length is not 16 plus a multiple of 4 (Linux rounds down);
  - more than 1024 buffers in one `sendmsg` or `recvmsg` is `EINVAL` (Linux: `EMSGSIZE`);
  - `recvmsg` does not report `MSG_CMSG_CLOEXEC` in `msg_flags`;
  - a `MSG_PEEK` that ends before the message with descriptors gets none (Linux 6.18 hands them over anyway);
  - a blocking stream send whose reader closes or shuts down part way returns what it sent and also raises `SIGPIPE`
    (Linux raises none then);
  - a blocked `sendmsg` that has sent nothing yet looks up and counts its descriptors again when it goes on, so closing
    one in another thread meanwhile gives `EBADF` (Linux takes them when the call is made);
  - a zero-length stream `recvmsg` at a message that carries descriptors gets none, and they come with the next receive
    of its bytes (Linux hands them over with the count of 0);
  - more than 4096 bytes of control data in a `sendmsg` is `EINVAL` (Linux takes more, up to `net.core.optmem_max`);
  - on a stream pair one call sends at most 64 MiB: a `sendmsg` or `writev` of more is `EINVAL`, and a `write` or
    `send` takes only the first 64 MiB (Linux sends it all);
  - `SO_REUSEPORT` is `EOPNOTSUPP` for value 0 too (Linux returns 0), and for an `optlen` of 0 to 3 (Linux: `EINVAL`);
  - an epoll instance reports a watched file only while the calling process has a descriptor of it. So one passed with
    `SCM_RIGHTS` misses events for files its receiver does not hold, and a watched descriptor that is sent and then
    closed goes quiet (Linux reports both; the same happens after `fork` and `close`).
- A blocked `write` or send to a pipe or socket does not hold its file open, as Linux does. If another thread closes or
  reuses the descriptor meanwhile, the call returns what it had sent; if that was nothing, it goes on with whatever the
  descriptor names by then (`EBADF` if nothing).
- `eventfd2` (`EFD_CLOEXEC`, `EFD_NONBLOCK`, `EFD_SEMAPHORE`) takes one of the same descriptors; a `read` of a zero
  counter blocks the calling guest thread like an empty pipe, as does a `write` that would overflow, and `writev` adds
  only the first 8 bytes.
- `timerfd_create` (`CLOCK_REALTIME`, `CLOCK_MONOTONIC`, `CLOCK_BOOTTIME`; `TFD_CLOEXEC`, `TFD_NONBLOCK`),
  `timerfd_settime` (relative or `TFD_TIMER_ABSTIME`; `TFD_TIMER_CANCEL_ON_SET` is accepted and does nothing, since the
  guest never sets the clock) and `timerfd_gettime` follow Linux's argument checks and errnos, `read` returns the 8-byte
  expiration count (`EINVAL` under 8 bytes, `EAGAIN` with `TFD_NONBLOCK` and nothing expired) and `ppoll` reports `POLLIN`
  only;
- each timerfd takes one of the 1024 descriptors.
- Expirations are counted when the timer is next looked at, not by a background clock.
- A blocking `read` of an armed timer waits for it (a host sleep counted in the one-hour real-sleep total, or the
  virtual clock moving under `--deterministic`). While another thread of the process can run, the host does not sleep:
  that thread runs and the read is tried again (not under `--deterministic`, where the clock moves at once, so a thread
  that reads a timer in a loop makes guest time run fast). `ppoll` never waits, and a blocking `read` of a timer that is
  not armed parks the thread like an empty pipe (a deadlock stop if no other thread can run).
- The alarm clocks (`CLOCK_REALTIME_ALARM`, `CLOCK_BOOTTIME_ALARM`) fail with `EPERM`, as without `CAP_WAKE_ALARM`;
  `fchmod` of a timerfd is accepted and changes nothing.
- `preadv` and `pwritev` work on seekable files.
- `preadv2` and `pwritev2` add the offset `-1` (use and move the file offset) and the `RWF_*` flags as Linux 7.0 answers
  them: `HIPRI`, `DSYNC`, `SYNC` and `NOSIGNAL` are accepted and do nothing, `APPEND` and `NOAPPEND` act as `O_APPEND` for
  that call, `NOWAIT` is `EOPNOTSUPP` on files (as on tmpfs) and keeps a pipe or socket read from waiting, and any other
  bit is `EOPNOTSUPP`.
- Instruction fetch needs `PROT_EXEC`: a call into a page without it raises `SIGSEGV` (`SEGV_ACCERR`), `PROT_EXEC` alone
  is execute-only (a load there raises the same, and a system call that has to read it returns `EFAULT`), the stack is
  executable only when `PT_GNU_STACK` asks for it, and the signal frame of a `SIGSEGV` has no `esr_context`.
- `readlink` of `/proc/self/exe` returns the program path as given on the command line, made absolute from `/`; opening
  or `stat`ing it reaches the program image.
- `getrlimit`, `setrlimit` and `prlimit64` answer `RLIMIT_CPU`, `RLIMIT_FSIZE`, `RLIMIT_DATA`, `RLIMIT_NPROC` and
  `RLIMIT_AS` as infinite, `RLIMIT_CORE` as 0, `RLIMIT_MEMLOCK` as 65536, `RLIMIT_NOFILE` as the 1024-descriptor cap and
  `RLIMIT_STACK` as the guest stack size, which is 8 MiB, Linux's default. A guest can lower its own limits (`rlim_cur <= rlim_max`, and `rlim_max` not
  above the hard limit in force) and read them back; lowering a hard limit is one-way, and the other resources return
  `EINVAL`. The lowered values are reported only: they do not change the descriptor cap or the address-space layout.
- The working directory starts at `/`: `chdir` (to `/tmp`, `/var/tmp` or a directory under `--root`), `fchdir` and
  `getcwd` work, and relative paths in `openat`, `newfstatat`, `faccessat`, `unlinkat`, `mkdirat`, `symlinkat`, `linkat`,
  and `renameat`/`renameat2` resolve against it or against `dirfd` (and in `statfs`, against it).
- Paths are normalized by their text, so `..` after a symlink goes up from the link, not from its target.
- Without `--root` nothing reaches the host file system.
- Guest `getrandom`, `/dev/urandom` and `/dev/random` give a stream seeded from host entropy (not cryptographic), and
  `AT_RANDOM` too, so they vary between runs; `--deterministic` fixes the seed so a run replays byte for byte. All the
  processes of a run draw from one stream, as from one kernel, so a forked child does not repeat its parent's bytes
  (`tests/linux-elf/src/forkrandom.c`).
- `fchown` and `fchownat` accept only the guest's own ids (1000) or -1, otherwise `EPERM`: files never change owner.
- `truncate`, `fallocate` (extend, `KEEP_SIZE` and punch-hole only; other modes answer `EOPNOTSUPP`; `KEEP_SIZE`
  reserves nothing), `sync`, `syncfs` and `close_range` (`CLOSE_RANGE_UNSHARE` has no effect: threads keep one descriptor
  table) work.
- `alarm`, `setitimer` and `getitimer` work for `ITIMER_REAL`: `SIGALRM` is noticed at system calls and at least every
  200,000 instructions, and it cuts short `nanosleep`, `clock_nanosleep` and `pause`, and a waiting `pselect6`,
  `epoll_pwait`, `read`, `write` or `flock`, with `EINTR` (`read`, `write` and `flock` run again under `SA_RESTART`).
- It does not interrupt a blocked `futex` wait.
- With several threads, a `SIGALRM` that one thread takes can also make another thread's `pause` or `nanosleep` return
  `EINTR` with no handler run on that thread, where Linux leaves it waiting.
- With `--deterministic` the timer counts one nanosecond per instruction on top of the virtual clock, so in a loop with
  no system call the engines can run the handler at different instructions.
- `ITIMER_VIRTUAL` and `ITIMER_PROF` count the CPU time of their process as one nanosecond for each instruction it
  retires, so they do not follow the host's clock or the CPU-time clocks. No system time is kept apart: the two count
  alike, and both are noticed between slices like `SIGALRM`.
- `ITIMER_REAL`'s `SIGALRM` handler is delivered to an unblocked thread when more than one thread exists.
- File times: a file under `--root` reads its times from the host, and a scratch file reads when it was made or last
  changed, or what `utimensat` (`touch -d`, `cp -p`, `tar`) set. What has no file of its own (a terminal, `/proc`)
  reads the time the run started. Renaming or linking a scratch file does not move its change time, and reading one
  does not move its access time. Under `--deterministic` every file reads the virtual clock, from `1700000000`, and
  set times are not kept.

### Sockets connect guest programs to each other, never to a network.

- `socket` makes `AF_INET` and `AF_UNIX` stream sockets. They live in the emulator's memory and no host socket is
  opened, so a guest reaches no network, not the host's own loopback, and no socket file under `--root`.
- `AF_INET` is 127.0.0.0/8 and `0.0.0.0` only: `connect` to any other address is `ENETUNREACH`, `bind` to one
  `EADDRNOTAVAIL`. A port under 1024 is `EACCES`, as for uid 1000 on Linux (Docker lowers that limit; this does not).
- `AF_INET6`, datagram (`SOCK_DGRAM`), `SOCK_SEQPACKET` and raw sockets, and every other family, are `EAFNOSUPPORT`.
  So there is no DNS: a name resolves only from `/etc/hosts` under `--root`.
- `bind`, `listen`, `accept`, `accept4`, `connect`, `getsockname`, `getpeername`, `shutdown`, `send`, `recv`, `read`,
  `write`, `ppoll` and `epoll` answer as Linux 6.18 did in the cases of `tests/linux-elf/libc/sockets.c`, on every
  engine.
- Where they differ from Linux:
  - a connection is made at once, and a TCP `connect` to a listener whose backlog is full succeeds (Linux retries
    until there is room);
  - a program that waits for ever for a connection none of the run's programs will make is stopped as a deadlock;
  - `SO_RCVTIMEO` and `SO_SNDTIMEO` with a time other than zero are `ENOPROTOOPT` on these sockets. The other options
    that are accepted are kept for `getsockopt` and have no effect, and `SO_SNDBUF`/`SO_RCVBUF` report 65536, what a
    connection holds each way;
  - `SO_PEERCRED` and other options not listed are `ENOPROTOOPT`, and an `AF_UNIX` `bind` with no name (autobind) is
    `EINVAL`;
  - `MSG_OOB`, `MSG_WAITALL`, `MSG_MORE` and most other send and receive flags stop the run as unimplemented;
  - `sendfile` into a socket is `EINVAL`, so a server that needs it fails;
  - TCP has no `TIME_WAIT`: a port is free as soon as its sockets are closed;
  - after a peer closes with data unread, `SO_ERROR` is 0 where Linux reports `ECONNRESET`;
  - a TCP send to a peer that called `shutdown` with `SHUT_RDWR` and has not closed does not reset the connection, so
    no `POLLERR` follows;
  - a datagram `socketpair` end keeps its unread datagrams after a send finds the other end closed; Linux drops them.

### File locks:

- `flock` works between a program's own open files and threads; nothing outside the run can hold a lock.
- If every thread is waiting for a lock the run stops as a deadlock, where real Linux would hang.
- `fcntl` record locks (`F_SETLK`) always succeed and are not enforced between threads' opens.

### Standard input is empty

- unless you pass `--stdin` or `--stdin=<path>`. The limit is 64 MiB: a longer input ends `run-elf` with exit status
  2 before the program starts.

### `select`/`pselect` (`pselect6`)

- answer for the descriptors above as Linux 7.0 does (`tests/linux-elf/src/select_kat.c`) and wait: for
  another guest thread, a timerfd in the read set, a `SIGALRM` for a signalfd in it, a handled signal (`EINTR`), or the
  timeout.
- The limits: the time left in the timeout is not reduced by time spent waiting for another thread;
- the signal mask is applied only while the call waits, so a pending signal that it unblocks does not interrupt a call
  with a zero timeout;
- and the descriptor table that bounds `nfds` does not stay large after a high descriptor is closed.

### Scheduler, priority and identity calls

- (`times`, `getpriority`, `setpriority`, `sched_getscheduler`, `sched_getparam`, `sched_get_priority_max`/`min`,
  `getsid`, `getresuid`, `getresgid`) answer as Linux 7.0 does for an unprivileged process
  (`tests/linux-elf/src/procinfo_kat.c`).
- `sched_setscheduler` and `sched_setparam` answer as for an unprivileged process: it may use `SCHED_OTHER`,
  `SCHED_BATCH` and `SCHED_IDLE`, but not leave `SCHED_IDLE`, and a real-time policy is `EPERM`
  (`tests/linux-elf/src/procsched.c`, compared with `qemu-aarch64` 8.2.2 on x86-64 Linux).
- The limits: a pid argument of these, the affinity calls and `getpriority`/`setpriority` names the caller (0, its pid
  or the calling thread's id). Another thread's id or another process's pid gets `ESRCH`, except that a forked child may
  still give pid 1 to all but `sched_setscheduler` and `sched_setparam`, which then act on the child itself. Each
  process has one nice value and one policy, shared by its threads; neither changes scheduling, and `/proc/self/stat`
  shows 0 for both. `times` reports all CPU time as user time and no children.

### `madvise` gives back private anonymous pages on `MADV_DONTNEED`.

- Calling `madvise` with `MADV_DONTNEED` (`4`) gives back the pages of `MAP_PRIVATE | MAP_ANONYMOUS` mappings and the
  `brk` heap, which then read as zeros, while leaving file-backed and `MAP_SHARED` mappings intact.
- Under `--cpu=native` the pages are cleared but their host memory is not given back: they lie in the engine's host
  window.
- Other advice values remain no-ops (returning 0, or `EINVAL` for an unaligned address or overflowing length).

### `mlock`, `mlock2`, `munlock`, `mlockall` and `munlockall` validate flags and ranges as no-ops.

- Because the emulator has no swap, these calls do not pin host memory and do not enforce `RLIMIT_MEMLOCK`.
- `mlock`, `munlock` and `mlock2` return `EINVAL` for unknown flags (only `MLOCK_ONFAULT` = `1` is accepted by `mlock2`) or address/length overflow, `0` for `len == 0` with valid flags, and `ENOMEM` when the page-rounded range is not fully mapped (checked against Linux 6.18.65).
- `mlockall` accepts non-empty combinations of `MCL_CURRENT` (`1`), `MCL_FUTURE` (`2`) and `MCL_ONFAULT` (`4`) except `MCL_ONFAULT` alone (`EINVAL`); `munlockall` returns `0`.

### Static, PIE and dynamically linked executables.

- A position-independent executable (`ET_DYN`) loads at `0x5555550000`.
- A dynamically linked one needs its program interpreter (`PT_INTERP`, e.g. `/lib/ld-musl-aarch64.so.1`) under
  `--root=DIR`: ounce-core loads it at `0x3f0000000000`, passes `AT_BASE`, `AT_ENTRY` and `AT_PHDR`, and starts it, and it
  relocates the program and itself.
- The interpreter loads the program's shared libraries from `--root` with `mmap` of a file descriptor.
- A file mapping is a copy of the file made by `mmap` (`MAP_PRIVATE`; a `MAP_SHARED` mapping of a descriptor not open
  for writing is the same copy, so it does not see later writes to the file, other processes' stores included);
- a page wholly past the end of the file raises `SIGBUS` (`BUS_ADRERR`) and the rest of the last file page reads as
  zeros, as on Linux, but the end of the file is the one at the time of `mmap` (growing the file later leaves those pages
  raising `SIGBUS`, where Linux would read them), and `mremap` of a mapping with such pages returns `EFAULT`;
- a `MAP_SHARED` mapping of a descriptor open for reading and writing is also a copy, merged with the file before and
  after every system call and change of process, so stores reach `read`/`pread` and `write`/`pwrite` reaches the
  mapping (`msync` has nothing left to do and returns its argument errors).
- `MAP_SHARED` memory stays shared across `fork`, anonymous or of such a descriptor, and two processes that each map a
  page of one file see one page. Only one guest process runs at a time, so each sees what the others stored when it
  next runs.
- Where this cannot be coherent the run stops as unsupported: a second mapping of that file in one process while such a
  mapping is or has been writable (in either order, even of other pages, and including a later `mprotect` to
  `PROT_WRITE`), a change of the file's size (`ftruncate`, an appending `write`, `O_TRUNC`), `mremap` of a file mapping
  of this kind, and `mremap` that grows a shared anonymous one. A forked child that maps the file again while it still
  has the inherited mapping is such a second mapping (Python's `shared_memory.SharedMemory(name)` in a forked worker).
- The merge reads every such mapped page at every system call, so a large mapping makes system calls slow.
- System V shared memory (`shmget`, `shmat`, `shmdt`, `shmctl`) is shared the same way, between the processes of one
  run only. A second `shmat` of a segment in a process that still has it attached stops the run as unsupported, as do
  `mremap` of an attached segment, the `shmctl` commands that list segments (what `ipcs` uses) and giving a segment to
  another user. Segments hold at most 1 GiB together. System V semaphores and message queues return `ENOSYS`, and so do
  these calls under `--cpu=native`.
- `shm_nattch` counts the pieces a partial `munmap` leaves, as Linux does, but not those of an `mprotect`. A child that
  shares its parent's memory (`vfork`, `posix_spawn`) is counted as if it had its own, so it should only `execve` or
  `_exit`, as POSIX asks of a `vfork` child.
- Alpine 3.20's `apk --version`, which loads `libapk`, `libssl`, `libcrypto` and `libz`, runs on all three engines.
- Ubuntu 24.04's dynamically linked `aarch64-linux-gnu` `/bin/echo`, `/bin/cat`, `/usr/bin/tr`, `/usr/bin/wc`,
  `/usr/bin/base64`, `/usr/bin/sha256sum`, `/bin/grep`, `/bin/sed`, `/usr/bin/sort`, `/usr/bin/awk`, `/bin/gzip`,
  `/usr/bin/diff`, `/bin/tar --version`, `/usr/bin/git --version`, and `/usr/bin/python3 -S` (including `json`, `hashlib`,
  `math` stdlib imports) — plus `/usr/bin/file`, `/usr/bin/jq`, and `/usr/bin/sqlite3` when installed on the runner — (via
  `/lib/ld-linux-aarch64.so.1` and `libc.so.6` under `--root=/`) run on all three emulated engines in `ubuntu-24.04-arm`
  CI.
- Separately, `real-workloads-arm.yml` (#1415) compares a pinned, sha256-checked NumPy 2.5.5 wheel (cp312, imported with
  `python3 -S`; one 64×64 `numpy.dot`) and the unpinned distribution NumPy package with a native `ubuntu-24.04-arm` run
  under Tier-4 only.
- Broader glibc workloads (NSS, complex dynamic binaries) remain lightly exercised.
- Fault symbols of a PIE are not adjusted for its load base.
- The guest is user 1000 with no supplementary groups: `setuid`/`setgid`/`setreuid`/`setregid`/`setresuid`/`setresgid`
  succeed only for its own ids. `setfsuid`/`setfsgid` answer 1000, the previous id, as Linux does.
- There is no networking: [sockets](#sockets-connect-guest-programs-to-each-other-never-to-a-network) reach only the
  run's own programs; `sendfile` between two files copies (matching the Apple M3 on 15 of 16 probe calls,
  [verify/sendfile](verify/sendfile/README.md)), but `sendfile` into a pipe, a socket or the terminal still fails with
  `EINVAL`.

### Partial SVE; not implemented: full SVE, SVE2, SME and MTE.

- The vector length is 128 bits on every engine. `run-elf --sve-vl=256` (experimental) runs the instructions below at
  256 bits, on the interpreter only: `--cpu=tier3`, `tier4` and `native` are refused with it.
  [`scripts/verify/sve_programs.sh`](../scripts/verify/sve_programs.sh) builds lz4, zstd, zlib's `minigzip`, `xxhsum`, the
  `sqlite3` shell and Lua with gcc for `-march=armv8.2-a+sve`, and with gcc and clang for `armv9-a` (SVE2), and requires
  each to exit 0 and print the same bytes under ounce-core at 128 and at 256 bits as natively on an `ubuntu-24.04-arm`
  runner.
  [`scripts/verify/sve_string_routines.sh`](../scripts/verify/sve_string_routines.sh) does the same with Arm's test
  programs for the SVE string functions of ARM-software/optimized-routines (`strlen`, `strcmp`, `memchr` and eight
  more), which use first-fault loads.
  [`scripts/verify/sve_math_routines.sh`](../scripts/verify/sve_math_routines.sh) does the same with Arm's SVE maths
  routines and its `ulp` tool, in all four rounding modes, at the test intervals Arm gives. **No 256-bit chip has run this**: the
  runner's vectors are 128 bits, and a correct program prints the same at any length. Only the instructions those builds
  use are covered. `prctl(PR_SVE_SET_VL)` and `PR_SVE_GET_VL` fail with `EINVAL`, and `AT_HWCAP` does not advertise SVE.
- Unpredicated and predicated SVE auto-vectorisation subsets (`P0..P15`, `RDVL`,
  `CNTB`/`CNTH`/`CNTW`/`CNTD`, `CNTP`, `INCB`/`INCH`/`INCW`/`INCD`, `DECB`/`DECH`/`DECW`/`DECD`, `ADDVL`/`ADDPL`,
  `PTRUE`/`PTRUES`, `PFALSE`, `PTEST`, `BRKA`/`BRKB`/`BRKAS`/`BRKBS`, predicate `AND`/`BIC`/`EOR`/`ORR`/`NAND`/`NOR`/`ORN`
  (`S`), `WHILELT`/`WHILELO`/`WHILELE`/`WHILELS`, `INDEX`, `SEL`, `COMPACT`, vector and predicate
  `ZIP1`/`ZIP2`/`UZP1`/`UZP2`/`TRN1`/`TRN2`, `EXT` (destructive), one-register `TBL`, `REV` (vector and predicate),
  `SUNPKLO`/`SUNPKHI`/`UUNPKLO`/`UUNPKHI`, `PUNPKLO`/`PUNPKHI`,
  predicated `SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU`/`FCVT` (half, single, double), `MOVPRFX`, `DUP` element/GPR/imm, `CPY` imm,
  `LDR`/`STR Zt`, `LDR`/`STR Pt`, `LD1{B,H,W,D}`/`ST1{B,H,W,D}` including widening `LD1`/`LD1S{B,H,W}` and narrowing
  `ST1{B,H,W}`, unpredicated and predicated `ADD`/`SUB`/`MUL`/`MLA`/`MLS`/`MAD`/`MSB`,
  `ABS`/`NEG`/`SMAX`/`UMAX`/`SMIN`/`UMIN`, `AND`/`ORR`/`EOR`/`BIC`, `LSL`/`LSR`/`ASR` `#imm`, `CMP{EQ,NE,GT,GE,HI,HS}`
  (vector or immediate), `CMP{LT,LE,LO,LS}` (immediate), `FCM{EQ,NE,GT,GE}`, `UADDV`/`SADDV`,
  `SMAXV`/`UMAXV`/`SMINV`/`UMINV`, `FADDV`/`FMAXNMV`/`FMINNMV`/`FMAXV`/`FMINV`, and unpredicated/predicated
  `FADD`/`FSUB`/`FMUL`, `FABS`/`FNEG`/`FSQRT`, `FMAX`/`FMIN`/`FMAXNM`/`FMINNM`,
  `FMLA`/`FMLS`/`FNMLA`/`FNMLS`/`FMAD`/`FMSB`/`FNMAD`/`FNMSB` via `softfp`) are implemented on the interpreter, Tier-3 and
  Tier-4 (via Tier-3 fallback).
- The forms with an immediate operand also run on all three: `ADD`/`SUB`/`SUBR`/`SQADD`/`UQADD`/`SQSUB`/`UQSUB`,
  `SMAX`/`SMIN`/`UMAX`/`UMIN`/`MUL`, `AND`/`ORR`/`EOR`/`DUPM`, `FMOV` (`FDUP`, and predicated `FCPY`), unpredicated
  `LSL`/`LSR`/`ASR`, `ASRD`, predicated `FADD`/`FSUB`/`FSUBR`/`FMUL`/`FMAXNM`/`FMINNM`/`FMAX`/`FMIN` with their
  constant, and `FCM{GE,GT,LT,LE,EQ,NE}` with `#0.0`. These were
  checked against `qemu-aarch64` 8.2.2 (`-cpu max,sve128=on`), **not against SVE hardware**: every immediate value of
  every encoding, with mostly fixed register fields and random plus edge-case inputs (`FPCR` `RMode`/`FZ`/`FZ16`/`DN`
  swept for the FP forms), gave the same results, `FPSR` and NZCV on all three, and the decoder accepts exactly the
  words of these encodings that qemu runs. Counts, from a local run that is not committed: 134,688 words
  enumerated against the decoder, and 64,738 defined words (438,720 executions) with identical results. The `sve-kat`
  harness now includes these forms.
- The floating-point forms that Arm's SVE maths routines use (indexed `FMLA`/`FMLS`/`FMUL`, predicated `FSUBR`/`FDIV`/`FDIVR`/`FABD`/`FSCALE`/`FMULX`, `FRINTN`/`P`/`M`/`Z`/`A`/`X`/`I`, `FRECPE`/`FRSQRTE`, `FRECPS`/`FRSQRTS`, `FTSMUL`/`FTSSEL`/`FTMAD`, `FEXPA`, `FCMUO`, `FACGE`/`FACGT`) and `PFIRST` also run on all three at both
  vector lengths.
- The element counts on vectors (`INCH`/`INCW`/`INCD`, `DECH`/`DECW`/`DECD`) and the saturating counts `SQINC`, `UQINC`,
  `SQDEC` and `UQDEC` (`H`/`W`/`D` on a vector; `B`/`H`/`W`/`D` on a general register, `X` and `W` forms) also run on all
  three. From a local run that is not committed: the decoder accepts exactly the 819,200 words that `objdump` names as
  these instructions, and 26,100 of them (156,600 executions) gave the same results in `qemu-aarch64` 8.2.2, the
  interpreter and Tier-3. The `sve-kat` harness includes them, so CI compares them with its `ubuntu-24.04-arm` runner.
- The SVE2 bitwise ternary instructions `EOR3`, `BCAX`, `BSL`, `BSL1N`, `BSL2N` and `NBSL`, the
  absolute-difference-and-accumulate pair `SABA`/`UABA`, and the predicated halving adds and subtracts
  `SHADD`/`UHADD`/`SHSUB`/`UHSUB`/`SRHADD`/`URHADD`/`SHSUBR`/`UHSUBR`, and the predicated saturating adds and subtracts
  `SQADD`/`UQADD`/`SQSUB`/`UQSUB`/`SUQADD`/`USQADD`/`SQSUBR`/`UQSUBR`, and the predicated saturating absolute value and
  negate `SQABS`/`SQNEG`, and the predicated saturating and rounding shifts by a register
  `SRSHL`/`URSHL`/`SQSHL`/`UQSHL`/`SQRSHL`/`UQRSHL` with their reversed `..R` forms (all four element sizes), and the
  predicated saturating and rounding shifts by a fixed amount `SQSHL`/`UQSHL`/`SQSHLU`/`SRSHR`/`URSHR`, and the predicated
  pairwise `ADDP`/`SMAXP`/`UMAXP`/`SMINP`/`UMINP`, and the unpredicated saturating doubling multiply high
  `SQDMULH`/`SQRDMULH` (all four element sizes), and the unpredicated widening adds and subtracts
  `SADDLB`/`SADDLT`/`UADDLB`/`UADDLT`/`SSUBLB`/`SSUBLT`/`USUBLB`/`USUBLT`, and the add and subtract wide forms
  `SADDWB`/`SADDWT`/`UADDWB`/`UADDWT`/`SSUBWB`/`SSUBWT`/`USUBWB`/`USUBWT`, and the unpredicated widening multiplies
  `SMULLB`/`SMULLT`/`UMULLB`/`UMULLT` and widening absolute differences `SABDLB`/`SABDLT`/`UABDLB`/`UABDLT` and their
  accumulating forms `SABALB`/`SABALT`/`UABALB`/`UABALT`, and the widening multiply-accumulates and multiply-subtracts
  `SMLALB`/`SMLALT`/`UMLALB`/`UMLALT`/`SMLSLB`/`SMLSLT`/`UMLSLB`/`UMLSLT`, and the unpredicated saturating doubling
  widening multiplies `SQDMULLB`/`SQDMULLT` (the three wide element sizes) and their accumulating forms
  `SQDMLALB`/`SQDMLALT`/`SQDMLSLB`/`SQDMLSLT`, and the saturating extract narrow
  `SQXTNB`/`SQXTNT`/`UQXTNB`/`UQXTNT`/`SQXTUNB`/`SQXTUNT` (all three source sizes), and the shift right narrow
  `SHRNB`/`SHRNT`/`RSHRNB`/`RSHRNT`/`SQSHRNB`/`SQSHRNT`/`SQRSHRNB`/`SQRSHRNT`/`UQSHRNB`/`UQSHRNT`/`UQRSHRNB`/`UQRSHRNT`/`SQSHRUNB`/`SQSHRUNT`/`SQRSHRUNB`/`SQRSHRUNT` (all three source sizes and every shift amount), and the narrowing adds and subtracts `ADDHNB`/`ADDHNT`/`RADDHNB`/`RADDHNT`/`SUBHNB`/`SUBHNT`/`RSUBHNB`/`RSUBHNT` (all three source sizes), and the shift left long `SSHLLB`/`SSHLLT`/`USHLLB`/`USHLLT` (all three source sizes and every shift amount), and the shift right and accumulate `SSRA`/`USRA`/`SRSRA`/`URSRA` and shift and insert `SRI`/`SLI` (all four element sizes and every shift amount), and the polynomial multiply long `PMULLB`/`PMULLT` (H from B and D from S), also run.
- The predicated unary instructions `SXTB`/`SXTH`/`SXTW`/`UXTB`/`UXTH`/`UXTW`, `CLS`, `CLZ`, `CNT`, `CNOT`, `NOT`,
  `REVB`/`REVH`/`REVW` and `RBIT` also run on all three.
- The predicated shifts by vector `ASR`, `LSR` and `LSL`, their reversed forms `ASRR`, `LSRR` and `LSLR`, and the forms
  that take 64-bit shift amounts also run on all three.
- First-fault and non-fault loads (`LDFF1*`, contiguous and gather, and `LDNF1*`) and `SETFFR`, `RDFFR`, `RDFFRS`
  and `WRFFR` run on all three at both vector lengths, and signal frames keep `FFR`. A load stops at the first element it
  cannot read and clears `FFR` from there; it never stops earlier, and the elements it does not read are zero. A chip may
  stop earlier and leave other values there, so only a program that goes by `FFR` gets the same answer everywhere.
- `INCP`, `DECP`, `SQINCP`, `UQINCP`, `SQDECP` and `UQDECP`, and the SVE2 `WHILEGE`, `WHILEGT`, `WHILEHS` and `WHILEHI`,
  also run on all three.
- The gather loads and scatter stores (`LD1*` and `ST1*` with vector addresses) also run on all three. A scatter store that faults writes nothing.
- The non-temporal loads and stores `LDNT1*` and `STNT1*` (contiguous, and the SVE2 vector-plus-scalar gathers and
  scatters) run as their ordinary counterparts, and the prefetches `PRFB`/`PRFH`/`PRFW`/`PRFD` do nothing, on all three
  at both vector lengths. From a local run that is not committed: 960 cases at each length gave the same registers and
  memory as `qemu-aarch64` 8.2.2 (at 128 bits on the interpreter and Tier-3, at 256 on the interpreter).
  The `sve-kat` harness includes these forms, so CI compares them with its `ubuntu-24.04-arm` runner at 128 bits.
- The bitwise reductions `ORV`, `EORV` and `ANDV` also run on all three.
- `LASTA`, `LASTB`, `CLASTA` and `CLASTB` also run on all three.
- The SVE2 `HISTSEG`, `HISTCNT`, `MATCH` and `NMATCH` also run on all three.
- `CPY` from a general or SIMD&FP register (`MOV Zd.T, Pg/M, ...`) and predicate `SEL` also run on all three.
- `ADR` (vector address calculation, all four forms) also runs on all three at both vector lengths.
- The unpredicated `MUL`, `SMULH`, `UMULH`, `SQADD`, `UQADD`, `SQSUB` and `UQSUB` on vectors, and the SVE2
  two-register `TBL` and `TBX`, also run on all three.
- The multi-register loads and stores `LD2`, `LD3`, `LD4`, `ST2`, `ST3` and `ST4` (B, H, W, D, immediate and register
  offsets) also run on all three. A store among them that faults writes nothing.
- The load-and-broadcast instructions `LD1RB` to `LD1RD` (signed forms too) and `LD1RQB`/`H`/`W`/`D` also run on all
  three.
- The predicated `SDIV`, `UDIV`, `SDIVR`, `UDIVR`, `SUBR`, `SABD`, `UABD`, `SMULH` and `UMULH` also run on all three.
- The SVE2 pointer overlap predicates `WHILEWR` and `WHILERW` also run on all three. For pointers less than one element
  apart but not equal they follow the Arm pseudocode (every element active); `qemu-aarch64` 8.2.2 makes none active
  there. The `sve-kat` harness includes these cases, so CI compares them with its `ubuntu-24.04-arm` runner.
- The other SVE and SVE2 instructions that do not touch memory and that a Neoverse-N2 has also run on all three:
  integer multiplies by element, `SDOT`/`UDOT`/`USDOT`/`SUDOT`, `CMLA`, `SQRDCMLAH`, `CDOT` and `SMMLA`/`UMMLA`/`USMMLA`;
  `BRKPA`/`BRKPB`/`BRKN`, `PNEXT`, `CTERMEQ`/`NE`, constructive `EXT`, `SPLICE`, `INSR`; the unpredicated shifts by 64-bit
  elements, `XAR`, `RAX1`, `ADCLB`/`SBCLB`, `EORBT`/`EORTB`, `BEXT`/`BDEP`/`BGRP`, `CADD`/`SQCADD`, `PMUL`, `PMULLB`/`T`
  with a 128-bit result, `SADALP`/`UADALP`, `URECPE`/`URSQRTE`, AES and SM4; and in floating point the pairwise
  `FADDP`/`FMAXP`/`FMINP`/`FMAXNMP`/`FMINNMP`, `FCADD`, `FCMLA`, `FMLALB`/`T`, `FMLSLB`/`T`, `BFMLALB`/`T`, `BFDOT`,
  `BFMMLA`, `FCVTNT`, `FCVTLT`, `FCVTX`, `FCVTXNT`, `BFCVT`, `BFCVTNT`, `FLOGB`, `FRECPX` and `FADDA`. On a chip: a
  dispatched run on an `ubuntu-24.04-arm` runner (Neoverse-V3, 128-bit vectors; run 52174044362, seed 20261227) compared
  505,524 random SVE words that do not touch memory with Tier-3 and Tier-4: 0 unimplemented, 0 mismatches. Also checked
  against `qemu-aarch64` 8.2.2 (`-cpu neoverse-n2`, 128-bit vectors), from local runs that are not
  committed: of 160,000 random SVE words that do not touch memory, QEMU ran 80,714, and ounce-core gives the same
  registers, predicates and NZCV for all but the one `WHILEWR` case above; about a million more cases of the new
  floating-point forms, under `FPCR` 0 and eight other values, gave the same results and `FPSR`; and 1,536 cases of the
  new forms at 256 bits (`--sve-vl=256`) matched QEMU at the same length. `cargo test` replays 384 of the results, one or
  more for each form ([`src/cpu/sve2_qemu.trace`](../src/cpu/sve2_qemu.trace)).
- Still unimplemented: some SVE loads and stores; the SVE forms that need features a Neoverse-N2 lacks (`PSEL`, `REVD`, `SCLAMP`, `UCLAMP`, `.Q`
  `ZIP`/`UZP`/`TRN`, `FMMLA` and the rest of SVE2.1); SME and MTE. SVE is not advertised in `AT_HWCAP` or `AT_HWCAP2` yet.
- Tried unimplemented encodings (e.g. `SADDV .D`, SME `ZERO`, MTE `STG` and `IRG`) stop the run as `unimplemented_insn`
  (`exit_code` 10, status 71).
- The EL0 DC operations that require MTE - DC GVA, GZVA, CGVAC, CGDVAC, CGVAP, CGDVAP, CGVADP, CGDVADP, CIGVAC and
  CIGDVAC - are UNDEFINED instead and raise `SIGILL`; DC ZVA still zeroes and the other EL0 cache-maintenance operations
  are NOPs.
- Native execution (`--cpu=native`) raises `SIGILL` for these ten words too, except on code pages that share a host page
  with writable data: native mode runs the interpreter there, and an undefined instruction stops the run with a fault
  instead of reaching a guest `SIGILL` handler.
- Builds targeting up to `armv8.6-a`, including the default, do not emit SVE/SVE2 and run.
- Builds targeting `armv9-a` (SVE2 is on by default) may hit rejected instructions; the six programs
  `scripts/verify/sve_programs.sh` builds that way, with gcc and with clang, run.
- Feature-gated SVE paths in glibc and the Rust standard library are unused, because the feature is not advertised.
- Implementation is tracked in [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648).
- The SVE subset is checked against values derived from the Arm specification, not against SVE hardware, with
  exceptions: the permutes (vector and predicate `ZIP1`/`ZIP2`/`UZP1`/`UZP2`/`TRN1`/`TRN2`, `EXT` with all 256 immediates,
  one-register `TBL`, `REV`) and the conversions (`SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU`/`FCVT`, every size pair, under all 64
  combinations of `FPCR` `RMode`/`FZ`/`FZ16`/`AHP`/`DN`, with the `FPSR` flags compared) were also compared with an
  `ubuntu-24.04-arm` runner at a 128-bit vector length, where the interpreter, Tier-3 and Tier-4 printed the same output
  as the native build in all 392,752 cases of the `sve-kat` harness, 205,040 of them conversions (dispatch run
  47540521129; the permutes alone were 187,712 cases in run 47533095411);
- that is one program, one core type and one vector length, with random plus crafted inputs, and other SVE instructions
  were compared with the runner later (LD1/ST1, integer compares, WHILELT/LE/LO/LS and several SVE2 forms; see the
  [changelog](../CHANGELOG.md)).
- `FEAT_FlagM` (`CFINV`, `SETF8`, `SETF16`, `RMIF`) and `FEAT_FlagM2` (`AXFLAG`, `XAFLAG`) execute on all three emulated
  engines, verified against Apple Silicon hardware vectors, and `HWCAP_FLAGM` / `HWCAP2_FLAGM2`
  (`ID_AA64ISAR0_EL1.TS = 2`) are advertised.
- **Memory ordering:** guest threads never run in parallel (see above), so the weak-memory reorderings real ARM64 cores
  allow are not reproduced; a data race that needs true parallelism can pass here and fail on hardware.
- MTE has no real-chip check available here: on 10 December 2026 GitHub's ARM runner (a Neoverse-V3) offered SVE2 to
  programs but not MTE ([run 48504838299](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/48504838299), one
  machine), and the Apple M3 does not have it.

Not established at all: running arbitrary ARM64 or Linux applications, and automatic root-cause finding.

## GDB remote debugging (`run-elf --gdb=PORT`)

`run-elf --gdb=PORT` listens on `127.0.0.1` only (port 0 picks a free one, printed on stderr), waits for one debugger
and runs the guest on the interpreter; asking for another engine is an error. There is no access token: whichever
local user or program connects first gets the session, with the guest's registers and memory and the power to kill it. Supported: read and write registers and
memory, `stepi`, `continue`, software breakpoints (a PC check, guest memory is never patched), Ctrl-C, detach and kill.
Not supported: watchpoints, hardware breakpoints, reverse execution, delivering a signal from the debugger, and more
than one thread (the debugger sees the thread that runs next, and breakpoints apply to every guest thread and
process). Memory writes obey guest permissions, so code pages cannot be rewritten. The target description covers
`x0`-`x30`, `sp`, `pc`, `cpsr`, `v0`-`v31`, `fpsr` and `fpcr`; SVE, SME and system registers are not described.
Checked with `gdb-multiarch` 15.1 on one program.

## Unknown Linux syscalls

`run-elf` answers a syscall number it does not implement with `-ENOSYS` and one stderr line
(`[run-elf] unimplemented Linux syscall 280 (bpf): returning -ENOSYS`), printed once per number, and the guest carries
on. The run can then exit 0 although the guest asked for something it did not get, so read stderr, or pass
`--strict-syscalls` to stop at the first such call with exit status 70 (`unhandled_svc`). The report has no field for
these calls. A real kernel may implement the call, so a guest that takes its fallback path can behave differently from
the same program on Linux.

`--strict-syscalls` covers unknown numbers only. An unimplemented mode of a known syscall and a non-zero
`SVC #imm` stop with status 70 with or without it. The library `run_elf` is always strict. `diverge`, `ui` and `cargo-test` do not pass the flag.

## Native execution (`--cpu=native`)

`run-elf --cpu=native` runs the program's own instructions on the host CPU. It needs a build with `--features nce` on an
AArch64 Linux or AArch64 macOS host; anything else stops with exit status 72 and never runs the program on another
engine. On macOS, `__PAGEZERO` reserves `0x0..0x100000000`, so static-PIE (`ET_DYN`, `-static-pie`) or `ET_EXEC` linked
above 4 GiB run natively, while low-address non-PIE `ET_EXEC` binaries (e.g. `0x400000`) stop with exit status 72. What
it does not do or show:

### One `x18` form is refused.

- A `CASP` with `x18` in a register pair stops the run with a rewrite error, also if the program never reaches it
  (`casp_keeps_both_registers_of_each_pair`).

### `mmap` has a 64 GiB address range.

- Reserved space counts too: a `PROT_NONE` mapping that does not fit is `ENOMEM`, though Linux and the other engines
  accept larger ones. wasm3 asks for 1 TiB first and settles for what fits, at least 8 GiB for a module's memory.
- The range is reserved on the host, without memory behind it, when the program starts. A host that will not reserve
  that much, as under `ulimit -v`, gets a 1 GiB range instead.

### Static executables only.

- A dynamically linked program (one with `PT_INTERP`), which needs `--root`, is refused with a load error
  (`a_dynamically_linked_program_is_a_load_error`).
- `--root`, `--deterministic`, `--max-insns`, `--trace-syscalls`, `--dump-regs` and `OUNCE_TRACE_SUMMARY` are refused
  with exit status 2.

### Code that rewrites itself is refused.

- A program that changes a code page the engine has already rewritten (self-modifying code, or a just-in-time compiler
  reusing a page) stops with exit status 71 (`native rewritten code changed`). The other engines run it.

### No instruction count.

- `instructions=n/a` on stderr, and `insns_counted` is `false` in the report with `insns_executed` `0`.

### `kill` and socket pairs are partial.

- The guest is the only process, so `kill` reaches it by its pid or `0`.
- `socketpair` makes `AF_UNIX` stream and datagram pairs, not `SOCK_SEQPACKET`; `send`/`recv` take no destination
  address and few flags, and other uses stop the run. Socket options have no effect, and descriptors passed over sockets
  that are only reachable through each other are never freed (see the `socketpair` entries above).
- One datagram end queues at most 256 datagrams or 212960 bytes.

### `rt_sigqueueinfo` (`sigqueue`) is partial.

- It reaches only the guest itself.
- It differs from Linux here: at most 1024 real-time signals are held (then `tkill` and `sigqueue` give `EAGAIN`),
  whatever `RLIMIT_SIGPENDING` says; and a positive `si_code` with data past byte 48 of `siginfo` stops the run.

### Raised signals use per-thread masks and queues.

- A signal raised with `tgkill` or `tkill` targets the named live thread's queue and mask; process-directed signals
  (`kill`, `rt_sigqueueinfo`, child exit, `SIGALRM`) are delivered to any unblocked thread, or to one waiting for them
  in `rt_sigtimedwait` (`mt_signals.elf`,
  `a_raised_signal_with_a_handler_and_two_threads_delivers_to_the_target_thread`,
  `raised_signals_and_brk_reach_guest_handlers_on_every_tier`).
- Delivery happens at syscall return (`rt_sigreturn` included), thread switches, and slice boundaries; a waiting
  `read`, `write`, `flock`, `pselect6`, `epoll_pwait` or `ppoll` is ended by a handled signal, a blocked `futex` call
  is not.
- `--cpu=native` delivers raised signals the same way but not a `BRK`'s `SIGTRAP`
  (`raised_signals_reach_guest_handlers_natively_but_brk_does_not`).
- Synchronous `SIGILL`, `SIGBUS`, and guarded `SIGSEGV` faults reach guest handlers natively
  (`sigill_and_sigbus_handlers_match_the_interpreter`, `sigsegv_with_a_guest_handler_matches_the_interpreter`), matching
  the interpreter; `SIGSEGV` faults inside engine areas or the stack guard gap stay `NativeError::Fault` (exit status 71).
- `SIG_IGN` and a default action that terminates work: `tgkill(SIGABRT)` exits 134 like the interpreter
  (`sigabrt_without_a_handler_exits_134_like_the_interpreter`, `an_ignored_signal_is_dropped_like_the_interpreter`).

### `sigaltstack` is per thread.

- It follows Linux's `do_sigaltstack` (the Apple M3 under Linux is the reference, [break
  test](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/skeptic/2026-12-09)): `SS_ONSTACK` enables like `0`,
  `SS_AUTODISARM` disarms the stack on delivery and `rt_sigreturn` re-arms it, changing the stack while on it is `EPERM`,
  a stack under 5120 bytes (arm64 `MINSIGSTKSZ`) is `ENOMEM` unless disabled, and `old_ss` reports `SS_ONSTACK` or
  `SS_DISABLE`.
- Each guest thread keeps its own alternate stack; a newly cloned thread starts with `SS_DISABLE` (`mt_signals.elf`,
  matching Linux 6.18.65).
- The "on the stack" test uses the `sp` at the system call, so it is checked on 64 KiB stacks and the edges, not on
  every layout.

### A 5 second stall bound is the only limit.

- A program that makes no system call for 5 seconds is stopped with exit status 73.
- There is no instruction budget and no deterministic clock.

### Threads are tested on one program.

- `clone(CLONE_THREAD)` threads are green threads preempted on a 1 ms tick, as in the interpreter.
- `threads.elf` (two threads, futex hand-off, 200,000 racing LDXR/STXR increments, a join) gives the same output and
  exit status as the interpreter (`threads_match_the_interpreter`).
- Nothing else exercises them natively, and the program shares one host thread, so it says nothing about parallel
  speed-up.

### Evidence is thin.

- In CI the reference is the interpreter, on two small programs (`hello.elf`, `exitcode.elf`), an argument check, a
  standard input check and the thread and signal tests, run by the `Native execution (ubuntu-24.04-arm)` job.
- Separately, the `Differential verification` dispatch with `engines="interpreter native"` compared exit code and
  standard output with a host build of the same source on an `ubuntu-24.04-arm` runner for four programs (lz4, xxhash,
  cjson, zlib; one run each, 2 Dec 2026, ounce-core runs 46870289263, 46870294129, 46870298584, 46870303040), all
  identical.
- Nothing here says native is faster or deterministic, and four programs are not a general result.

## Maturity labels and where each claim sits

| Label | Meaning |
|---|---|
| research-only | explored, not dependable |
| bounded-verified | matches a named reference (hardware, `qemu-aarch64`, a native host build or the suite's own expected values) on the listed inputs, with retained evidence; says nothing about other inputs, and the engines share a decoder, so engine-vs-engine agreement alone does not qualify |
| independently reproduced | someone outside the project reran it and got the same result |
| publicly supported | documented, versioned, and maintained for users |

| Claim | Label today |
|---|---|
| Tier-3 / Tier-4 match the host on LZ4, xxHash, SQLite, Lua | bounded-verified |
| Differential harnesses for floating-point, vector, QC and saturating instructions (hardware reference) | bounded-verified on the listed inputs |
| Additional library harnesses | see individual harness results; merging alone establishes no correctness claim |
| Instruction-level checking against hardware in general | research-only |
| Anything reproduced by an outside party | none yet; this is what [REPRODUCE.md](REPRODUCE.md) and the tracking issue ask for |

No outside reproduction is recorded here.
