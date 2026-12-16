# Verification evidence: how we know it is right

A two-minute map of what is checked against what, and where the record lives: one row per verification
surface. [LIMITS.md](../LIMITS.md) is the deep reference (per claim, what the evidence does not prove);
[REPRODUCE.md](../REPRODUCE.md) is how to rerun a recorded result on your own machine.

Read every row with two rules. The engines share one decoder, so **engine agreement is a regression check,
not independent evidence**: the independent part is the named reference. And a match applies to the
inputs tested, not as a proof. No outside developer has independently reproduced the published results yet.

References named below: real silicon is a physical Arm64 CPU; QEMU is `qemu-aarch64`, an emulator, not a
chip; an oracle is a specification, independent implementation or published expected value.

| Surface | Named outside reference | Where the evidence lives | Known gaps |
| :--- | :--- | :--- | :--- |
| **Decode oracle** (A64 decoder) | `exarmo-aarch64` 0.4.0 (Arm's ISA XML); LLVM as a second, manual cross-check | [`tools/decode-oracle/`](../../tools/decode-oracle/), `scripts/check_decode_gaps.py`, CI job `decode-oracle` in [`differential.yml`](../../.github/workflows/differential.yml); [`decode-llvm/`](decode-llvm/README.md) | Compares accept/reject and checked fields, not execution. A 100k random sweep only sees words it draws; valid-but-unimplemented words are capped per mnemonic in `known_gaps.json`. The LLVM compare is one version, one machine, no CI job. |
| **Instruction fuzzer** | Real Arm silicon: Apple M3 (macOS) and GitHub's Arm runner (Neoverse-N2 or -V3); Arm's Sail model where SVE hardware is unavailable | [`insn-fuzzer/`](insn-fuzzer/README.md) (`fuzz_host.c`, `run.sh`); [`nightly-fuzz.yml`](../../.github/workflows/nightly-fuzz.yml), weekly `differential.yml` | Default families are FP/SIMD data processing; not every instruction, FPCR mode or multi-instruction interaction. The default run uses the host's FPCR and some families are skipped as unsupported. SVE needs a host with SVE at a 128-bit VL. |
| **Known-answer checks** (`tests/linux-elf`, paper checks) | Published vectors (RFC, FIPS/NIST, OEIS, Crypto++) and paper-printed numbers; Linux behaviour for `tests/linux-elf` | [`paper-checks/`](paper-checks/README.md) (108 programs), [`tests/linux-elf/src/`](../../tests/linux-elf/src/), the runner in [`linux-elf/`](linux-elf/README.md); weekly CI job `paper-checks`, and `cargo test` | 108 programs are not 108 paper reproductions. A pass does not show a paper's wider claims are right. Paper checks run on Tier-3 only, and not on pull requests. |
| **Differential vs real ARM64 Linux** (Native execution job) | The host CPU itself: GitHub `ubuntu-24.04-arm` (Neoverse-N2/V3) or Apple Silicon; `--cpu=native` runs guest code on it, and a native build of the same source is the differential reference | CI job `Native execution` in [`ci.yml`](../../.github/workflows/ci.yml); [`native.rs`](../../src/linux/native.rs) tests; [`stepcheck/`](stepcheck/README.md) single-steps a Neoverse-N2 | Static executables only. CI compares two small programs with the interpreter, plus thread and signal tests. Threads run on one host thread; a 5 s stall bound; no instruction count and no speed claim. Stepcheck does not compare memory or syscall results. |
| **QEMU differential** | `qemu-aarch64` (qemu-user; recorded per runner image in [`qemu-user-versions.txt`](qemu-user-versions.txt) and enforced by `scripts/qemu_user_version.py` in CI; 8.2.2 for the 10 Nov 2026 run) | `--qemu qemu-aarch64` in [`differential.yml`](../../.github/workflows/differential.yml); [`differential-linux-arm-2026-11-29.md`](differential-linux-arm-2026-11-29.md); [`REPRODUCE.md`](../REPRODUCE.md) | QEMU is an emulator, not a chip: a second implementation, not an ISA oracle. Most harnesses use it as an extra reference beside the native build; `kissfft` uses it as its configured reference. |
| **Science/paper checks** (Big Tech libraries, receipts) | Each library's own oracle: native M3 build output, the suite's checks, `decTest` files; the paper and its release for receipts | [`bigtech-2026-11-23.md`](bigtech-2026-11-23.md), [`bigtech/`](bigtech/README.md); [`paper-receipts/2202.03401/`](../paper-receipts/2202.03401/RECEIPT.md), CI job `paper-receipt-2202.03401` on real AArch64 hardware | Maintainer-side M3 runs, not independent reproduction; raw logs and upstream sources are not committed. SGP4 differed on 260 of 1,222 lines (libm suspected, not verified). secp256k1 did not finish on the interpreter or Tier-3. A wrong method can reproduce wrong numbers exactly. |
| **Real workloads** | Native Ubuntu 24.04 AArch64 run of the same workload on the same runner (coreutils, gzip/xz, C++ `-O2`, SQLite, Python 3 + NumPy, OpenBLAS); a native run of the same ELF for `heavy` | [`real-workloads-arm.yml`](../../.github/workflows/real-workloads-arm.yml), `scripts/verify/real_workloads_arm.sh`; [`heavy/`](heavy/README.md); [`elf-workloads/`](elf-workloads/README.md) | Tier-4 only for the real workloads. `heavy` ran full sizes only on Tier-4; the interpreter and Tier-3 ran 1/16. Correctness only, no speed claim; one runner, one run. The `elf-*` workloads are first-party bounded checks, not independent reproduction. |
| **Multi-process work** | Linux semantics (`man-pages`, kernel behaviour); guest Python 3.12 under an Ubuntu rootfs, with the fork status matching the same program natively; freestanding guest tests on all three tiers | [`tests/linux-elf/src/`](../../tests/linux-elf/src/) (`forkpipe`, `orphan`, `sigchld`, `killother`, `mtexec`), unit tests in [`runner.rs`](../../src/linux/runner.rs); [`CHANGELOG.md`](../../CHANGELOG.md) (#1092), the process section of LIMITS | Process groups are not modelled and there is no job control; guest processes run one at a time on one host thread, so parallel weak-memory behaviour is not reproduced. `waitid` sees exit events only. No outside reproduction. |

The `qemu-user` version behind every `qemu-aarch64` reference is recorded in [qemu-user-versions.txt](qemu-user-versions.txt), one line per runner image, and checked by `scripts/qemu_user_version.py` after each install in CI: the job fails when the running version differs from the record, and the full `qemu-aarch64 --version` line is written to the job summary. The 10 November 2026 run cited 8.2.2 (Ubuntu 24.04); `ubuntu-latest` moved to Ubuntu 26.04, which ships qemu 10.2.1.

## How to read a verdict

- **identical / MATCH**: the compared outputs (usually stdout, often exit status) are byte-equal on the inputs tested.
- **pass**: the harness's own checks printed their expected result; it can be a self-consistency check, not an outside match.
- **skipped / not run** is never a pass. Records say so rather than filling the cell, for example s2n-bignum's 13 skipped tests or a native engine recorded as skipped on another host.
- **exit 10 (`unimplemented_insn`) or status 73 (`budget_exhausted`)** is an emulator limit or a budget stop, not a guest result.

## Also on real silicon

- [`stepcheck/`](stepcheck/README.md): a Neoverse-N2 steps a program under `ptrace`; the interpreter's registers agree on all 69 steps of `basic_math` and on 131,072 of `crypto_kat`'s 7.8M.
- [`tcc-selfhost/`](tcc-selfhost/README.md): TinyCC compiles itself, and the object matches a native AArch64 reference on all three engines.
- [`differential.json`](differential.json) keeps host disagreements visible instead of hiding them: `qc-flag` (FPSR bits on Linux vs Apple Silicon) and `vector-fp` (NaN operand choice), each with a reason and CI evidence.

See [STATUS.md](../internal/STATUS.md) for what is being worked on now, and [LIMITS.md](../LIMITS.md) for the full list of what each claim does not prove.
