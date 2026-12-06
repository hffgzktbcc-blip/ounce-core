# Differential rerun on GitHub `linux-arm`, 29 Nov 2026

For the v0.13.0 release notes, a maintainer-side agent dispatched the `Differential verification` workflow once for each harness of the Linux ARM64 ELF matrix (the 51 harnesses that, on that date, [`scripts/run_linux_arm64_matrix.py`](../../scripts/run_linux_arm64_matrix.py) selects from [`differential.json`](differential.json)), with `runners=linux-arm`. Every run used `ounce-core` at `main` [`bd9c22a`](https://github.com/hffgzktbcc-blip/ounce-core/commit/bd9c22a1d1005135a57d15fc7abce751b1e1d872) (`chore(release): prepare v0.13.0`, #668).

This is **GitHub's `ubuntu-24.04-arm` runner only**, not macOS or Windows. It is a maintainer-side rerun, not an outside reproduction.

## Result

**50 of 51 targets passed. 1 failed: `pmull`, which did not build, so no engine ran it.** No run reported a difference between an engine and its reference.

- **Environment:** every run was on `ubuntu-24.04-arm`, runner image `20261111.635`, rustc 1.100.1 (`20ddd0171`, 2026-11-25), with guests and host references built by zig 0.17.1 (`python3 -m ziglang cc`).
- **Build and options:** `ounce-core` was built with `cargo build --release --locked --features native-jit`. The workflow defaults were `--opt O1`, `--budget 4000000000` and `--qemu qemu-aarch64`.
- **Engines:** each harness ran on the interpreter, Tier-3 and Tier-4.
- **Reference:** 48 harnesses compare each engine's output with a native AArch64 build of the same harness on the runner, and also check `qemu-aarch64` against it. `kissfft` compares with `qemu-aarch64`, its configured reference. Its report also records that the host and `qemu-aarch64` outputs match.
- **Two exceptions:**
  - `blake3`: the dispatch resolves the name to the `scripts/verify/blake3.sh` suite before the harness of the same name, so the BLAKE3 harness itself was not run. The suite passed.
  - `pmull`: the host build failed before any engine ran (see the table).

Each harness was built at `-O1` only. The scheduled matrix job (`run_linux_arm64_matrix.py`) also builds `-O2` and `-O3 -mcpu=apple_m1` (`-O2` only for its heavy harnesses), so this rerun covers fewer builds than a full matrix run.

Engine agreement alone is a regression check, because the engines share one decoder. The independent part is the reference named in each row.

## Per target

"Run s" is the run step's wall time in seconds (build and compare). "Job s" is the whole job, including the checkout, toolchain setup and the `ounce-core` build. The run step took 2565 s in total across all 51 runs, and the runs ran in parallel.

| Target | Result | Reference | Engines | Run s | Job s | Run |
|---|---|---|---|---|---|---|
| `lz4` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 76 | [46281562949](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281562949) |
| `xxhash` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 33 | 78 | [46281568701](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281568701) |
| `zlib` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 75 | 126 | [46281574215](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281574215) |
| `monocypher` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 140 | 183 | [46281579695](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281579695) |
| `cjson` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 37 | 81 | [46281585562](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281585562) |
| `lua` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 48 | 90 | [46281591353](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281591353) |
| `sqlite` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 83 | 131 | [46281597346](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281597346) |
| `wasm3` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 72 | 115 | [46281603123](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281603123) |
| `quickjs` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 380 | 428 | [46281609037](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281609037) |
| `pmull` | **fail**: host build failed (`zig cc` on the ARM64 runner rejects the harness's `-march=armv8-a+crypto` with `unknown CPU: 'armv8'`); no engine ran | — | none | 1 | 65 | [46281615476](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281615476) |
| `qoi` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 68 | 111 | [46281621822](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281621822) |
| `tiny-aes` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 33 | 80 | [46281627094](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281627094) |
| `heatshrink` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 75 | 133 | [46281632425](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281632425) |
| `stb-image` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 71 | 118 | [46281637474](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281637474) |
| `lodepng` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 144 | 194 | [46281642593](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281642593) |
| `blake3` | pass: the `blake3` target ran `scripts/verify/blake3.sh` (the BLAKE3 Big Tech suite), not this harness; 822/822 lines on all 6 runs (`-O2`, `-O3` × 3 engines) | native AArch64 oracle + `expected.txt` | interpreter, Tier-3, Tier-4 | 90 | 136 | [46281648169](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281648169) |
| `crypto-algorithms` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 82 | [46281653643](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281653643) |
| `fastlz` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 36 | 82 | [46281658632](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281658632) |
| `tinf` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 35 | 83 | [46281664220](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281664220) |
| `jsmn` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 82 | [46281669458](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281669458) |
| `sha3` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 77 | [46281674954](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281674954) |
| `picohttpparser` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 82 | [46281680568](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281680568) |
| `inih` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 43 | 96 | [46281686067](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281686067) |
| `coremark` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 80 | [46281692082](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281692082) |
| `kissfft` | pass: identical | `qemu-aarch64` (the harness's `elf_reference`) | interpreter, Tier-3, Tier-4 | 32 | 76 | [46281697641](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281697641) |
| `yyjson` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 43 | 90 | [46281703027](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281703027) |
| `stb-truetype` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 78 | [46281708700](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281708700) |
| `zstd` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 64 | 117 | [46281714006](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281714006) |
| `elf-strops` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 32 | 89 | [46281719346](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281719346) |
| `elf-sorts` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 29 | 84 | [46281724541](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281724541) |
| `elf-hashes` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 30 | 77 | [46281729805](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281729805) |
| `elf-bigint` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 84 | [46281734804](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281734804) |
| `elf-printfmt` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 76 | [46281739894](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281739894) |
| `elf-intmath` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 55 | 97 | [46281744747](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281744747) |
| `elf-memstream` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 81 | [46281749780](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281749780) |
| `elf-heapmix` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 39 | 84 | [46281754535](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281754535) |
| `elf-fpmath` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 29 | 74 | [46281759390](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281759390) |
| `elf-wordfreq` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 28 | 78 | [46281764130](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281764130) |
| `elf-codecs` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 34 | 82 | [46281769261](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281769261) |
| `elf-bytecode` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 30 | 76 | [46281774704](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281774704) |
| `elf-puzzles` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 34 | 78 | [46281780053](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281780053) |
| `elf-rng` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 78 | [46281785263](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281785263) |
| `elf-calendar` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 34 | 77 | [46281790552](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281790552) |
| `elf-control` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 84 | [46281796135](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281796135) |
| `elf-trees` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 27 | 73 | [46281801847](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281801847) |
| `elf-graphs` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 29 | 85 | [46281807469](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281807469) |
| `elf-dp` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 80 | [46281813291](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281813291) |
| `elf-geometry` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 30 | 76 | [46281818928](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281818928) |
| `elf-compress` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 31 | 76 | [46281824355](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281824355) |
| `elf-automata` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 33 | 80 | [46281830082](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281830082) |
| `elf-linalg` | pass: identical | native AArch64 host build; `qemu-aarch64` also identical | interpreter, Tier-3, Tier-4 | 29 | 73 | [46281835808](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46281835808) |

Each run uploaded `dispatch-<target>-ubuntu-24.04-arm` with `verdict.json`, `run.log` and the harness `report.json`, outputs and errors. GitHub keeps these artifacts for its default retention period, and they are not committed here.

## Follow-ups (not fixed in this docs-only record)

- **`pmull` on ARM64 hosts:** `differential.json` gives the harness `cflags` `-march=armv8-a+crypto`. On an AArch64 host, `zig cc` reads that as a CPU name and stops with `error: unknown CPU: 'armv8'`. The harness needs a flag spelling that zig accepts on both host architectures.
- **`blake3` name clash:** a dispatch with `target=blake3` always runs the suite. Running the BLAKE3 harness on demand needs a distinct name.

## For the release notes

> On 29 Nov 2026, from `main` at `bd9c22a`, 50 of the 51 Linux ARM64 ELF matrix harnesses passed at `-O1` on GitHub's `ubuntu-24.04-arm` runner on the interpreter, Tier-3 and Tier-4, with output identical to a native AArch64 build (and to `qemu-aarch64`). `pmull` did not build there: a compiler-flag issue, not an engine difference ([#674](https://github.com/hffgzktbcc-blip/ounce-core/issues/674)).
>
> One of the 50 is an exception: the `blake3` target ran the BLAKE3 Big Tech suite (822/822 on all six runs), not its matrix harness.
>
> This is a maintainer-side rerun on one runner type, not an outside reproduction ([record](https://github.com/hffgzktbcc-blip/ounce-core/blob/main/docs/verify/differential-linux-arm-2026-11-29.md)).
