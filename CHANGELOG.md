# Changelog

Notable changes to ounce-core. Release notes for the current and recent versions live under `docs/releases/`; older ones are on the GitHub Releases page.

## Unreleased

- Linux syscalls: implemented `mkdirat` (34) for scratch directories under `/tmp` and `/var/tmp` (returning `EROFS` under read-only `--root` and `EEXIST` for existing paths), with matching `openat`, `chdir`, `getdents64`, `stat`, and `unlinkat(AT_REMOVEDIR)` support; fixes GNU `mkdir` and Python 3 imports without `-B`.
- Linux syscalls: implemented `copy_file_range` (285) for regular and `--root` host files into scratch files, respecting file/scratch byte limits and overlapping-range checks; GNU `cp` now copies files from `--root` into `/tmp`.
- Linux syscalls: `fstat` on open `--root` host files and directories now reports the same `st_dev` (11), host `st_ino`, `st_nlink`, and directory size as `newfstatat`/`statx`, fixing GNU `cp` rejecting copied `--root` files as replaced during copy.
- Linux syscalls: `landlock_create_ruleset` (444), `landlock_add_rule` (445), and `landlock_restrict_self` (446) now return `ENOSYS` (as on a kernel built without `CONFIG_SECURITY_LANDLOCK`) instead of stopping as unimplemented, allowing programs such as `xz` to run without Landlock sandboxing.

- Changed: the decoder rejects more words that it used to accept ([#887](https://github.com/hffgzktbcc-blip/ounce-core/pull/887)). These now raise `SIGILL`: some unallocated integer load/store and prefetch encodings, `LDNPSW`/`STNPSW`, barrier-space words with `Rt` other than 31, and `SYS` cache operations with `op1` = 0 (`0xD5087xxx`, privileged at EL0), some of which ran as `NOP` or as a memory access before. `BRKAS`/`BRKBS` with the merging bit set now stop as unimplemented instead of executing.
- Verification: added `tools/decode-oracle`, a manually run check of the A64 decoder against `exarmo-aarch64` 0.4.0, behind the off-by-default `decode-oracle` feature. With seed 20261206, 1,000,000 random words and 8,999 words from 19 test ELFs gave no word that ounce-core accepts and the oracle rejects, and no field mismatch among the fields it checks. It does not check execution, no CI job runs it, and it is not evidence about v1.0.1: the oracle accepts 102,115 random words and 1 ELF word that ounce-core rejects, and 75,227 random words and 687 ELF words that both accept have no field check.
- Security: updated `serde_json` from 1.0.154 to 1.0.157 for [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649) and [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650). Licences are unchanged. The change applies to builds from `main`; published releases are not rebuilt.
- Verification: on an AArch64 Linux host, `kissfft` and `wasm3` (`elf_reference`: `aarch64`) now take their expected output from the exact static ELF the engines run, executed directly, instead of a second GCC build. The `kissfft` rows of the ARM64 matrix had failed since 5 December 2026 because that GCC build and the `zig cc` ELF contract multiply-adds differently. The matching `qemu` check is reported as `qemu-vs-elf-direct`. Other harnesses and hosts are unchanged.
- Docs: fixed contradictions found by reading the code. `docs/verify/linux-elf/README.md` now describes `--cpu=native`, glibc dynamic programs and segment permissions as `docs/LIMITS.md` and the code do. The Linux ELF matrix is 58 harnesses (selected from 65 entries in `differential.json`), and docs that said 51 or 53 now say what date they describe. There are 108 paper checks, up from 102 or 105 in the docs (the three newest were missing from the paper README table). Interpreter speed is about 10 million instructions per second, from the single Apple M3 measurement in `docs/LIMITS.md`, not 20 MIPS. Three long `docs/LIMITS.md` table rows moved their detail into sub-bullets with no claim changed.
- Docs: removed the agent handoff tooling (`scripts/handoff.sh`, `scripts/handoff.py`), `scripts/next.sh` and `docs/AGENT_HUB.md`, and trimmed `docs/AGENT_SETUP.md`, `GEMINI.md` and the Copilot instructions to what agents still use.
- Docs: removed historical material no check, workflow or live page reads: old handoffs, outreach and community drafts, the independent-corpus notes, the two family roadmaps, the 20 Nov repository review, `docs/superpowers/` and release notes for v0.5.0 to v0.8.1, v0.10.0 and the diagnosis 0.2.0 proof (all stay in git history).
- Docs: [docs/WORKBENCH_UI.md](docs/WORKBENCH_UI.md) is now the single page for `ounce-core ui`, the scripted `site/lab.html` preview and the WebAssembly playground. It replaces `docs/INTERACTIVE_LAB.md` and `docs/PLAYGROUND.md`; every command and limit moved over unchanged and the links in the docs map, DETAILS, VISION and the playground page point to it. The legal and provenance pages stay separate because they cover different questions.

## v1.0.1 (2026-12-07)

- Fixed: the crates.io package builds with `--features native-jit` and `--features nce` again. `ounce-recompiler` and `ounce-nce` had changed since their published `0.1.0` without a version bump; both are now `0.2.0`, which `ounce-core` requires. `0.1.0` is unchanged, so `0.13.1` installs are not affected. `ounce-core` `1.0.0` was not published to crates.io.
- Changed: the crates.io package no longer includes agent, CI and repository-hosting files.
- Docs: README and Quick Start said a plain `cargo install ounce-core` includes Tier-4. It does not; add `--features native-jit`. Release binaries include Tier-4.
- Tests: `scripts/check_packaged_features.py` builds the packaged crate outside the workspace with `native-jit` and `nce`, and CI runs it.

## v1.0.0 (2026-12-07)

- Tested: expanded `ubuntu-24.04-arm` CI coverage (`ubuntu_glibc_dynamic_cli_tools_run_under_root`) to run `/usr/bin/git --version` (plus `/usr/bin/file`, `/usr/bin/jq`, and `/usr/bin/sqlite3` when installed on the runner) under `--root=/` across `Interpreter`, `Tier3`, and `Tier4`.

- Added: PR 5 for [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648) — fixed 128-bit VL SVE FP horizontal reductions (`FADDV`, `FMAXNMV`, `FMINNMV`, `FMAXV`, `FMINV` via `softfp`), `CNTP`, `COMPACT` (`.S`/`.D`), and `BRKA`/`BRKB`/`BRKAS`/`BRKBS` on the interpreter, Tier-3, and Tier-4 (via Tier-3 fallback). `AT_HWCAP` does not advertise SVE yet.

- Added: PR 4 for [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648) — fixed 128-bit VL SVE predicate save/restore (`LDR`/`STR Pt`), immediate `DUP`/`CPY`, predicated integer `ABS`/`NEG`/`SMAX`/`UMAX`/`SMIN`/`UMIN`, predicated FP `FABS`/`FNEG`/`FSQRT`/`FMAX`/`FMIN`/`FMAXNM`/`FMINNM`, and horizontal `SMAXV`/`UMAXV`/`SMINV`/`UMINV` on the interpreter, Tier-3, and Tier-4 (via Tier-3 fallback). `AT_HWCAP` does not advertise SVE yet.

- Tested: expanded `ubuntu-24.04-arm` CI coverage (`ubuntu_glibc_dynamic_cli_tools_run_under_root`) to run Ubuntu 24.04 `/usr/bin/python3 -S` with `json`, `hashlib`, and `math`, `/usr/bin/diff`, and `/bin/tar --version` under `--root=/` across `Interpreter`, `Tier3`, and `Tier4`.

- Added: PR 3 for [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648) — fixed 128-bit VL SVE control, logic, shift, and compare instructions (`INCB`/`INCH`/`INCW`/`INCD`, `DECB`/`DECH`/`DECW`/`DECD`, `INDEX`, `SEL`, `MOVPRFX` unpredicated and `/M`/`/Z`, `AND`/`ORR`/`EOR`/`BIC` unpredicated and predicated, predicated `LSL`/`LSR`/`ASR` `#imm`, `PFALSE`, `PTEST`, predicate `AND`/`BIC`/`EOR`/`ORR`/`NAND`/`NOR`/`ORN` (`S`), `CMP{EQ,NE,GT,GE,HI,HS}` reg/imm, and `FCM{EQ,NE,GT,GE}` via `softfp`) on the interpreter, Tier-3, and Tier-4 (via Tier-3 fallback). `AT_HWCAP` does not advertise SVE yet.

- Changed (pre-v1.0, #481 Stage 2 Freeze): removed the unused `RunOptions::headless` field and unreachable Switch-era `StopClass::{WindowClosed, FrameLimit, SvcBreak}` variants from `src/lib.rs`, and froze **Stage 2** of the progressive v1.0 contract ([`docs/CONTRACT_V1.md`](docs/CONTRACT_V1.md): core `run-elf` CLI flags and cleaned-up public Rust library API). `ounce.trace.v1` and Stage 3 (`v1.0.0` tag) remain open.

- Added: `FEAT_FlagM2` (`AXFLAG`, `XAFLAG`) on Interpreter, Tier-3, and Tier-4 (via Tier-3 fallback), verified against Apple Silicon hardware vectors across all 16 `NZCV` states, and advertised `HWCAP_FLAGM` (`1 << 27`), `HWCAP2_FLAGM2` (`1 << 7`), and `ID_AA64ISAR0_EL1.TS = 2`.

- Tests/Docs (#481 Stage 2): pinned core `run-elf` CLI flags (`--cpu`, `--deterministic`, `--max-insns`, `--root`, `--stdin`, and all three `--report-json` spellings) in `tests/contract_v1.rs`, pinned the public Rust library API (`EngineKind`, `RunOptions`, `StopClass`, `StopReport`, `run_elf`) in `tests/lib_api.rs`, and documented Stage 2 in [`docs/CONTRACT_V1.md`](docs/CONTRACT_V1.md).

- Added: `mincore` (`232`), `sysinfo` (`179`), and `getpgid` (`155`) in the Linux syscall layer, plus `ubuntu-24.04-arm` CI coverage running Ubuntu 24.04 dynamically linked `/bin/grep`, `/bin/sed`, `/usr/bin/sort`, `/usr/bin/awk`, `/bin/gzip`, and `/usr/bin/python3 -S -c 'print(6*7)'` under `--root=/` across all three emulated engines.

- Verify: added `bitflags` `2.9.0` (`48/48` tests) and `cfg-if` `1.0.5` (`2/2` lib + `1/1` `xcrate` tests) to `scripts/verify/crates.sh` and [`docs/REAL_CRATES.md`](docs/REAL_CRATES.md), matching native `arm64` with `0` differences ([#642](https://github.com/hffgzktbcc-blip/ounce-core/issues/642)).

- Added: `fadvise64` (`223`) in the Linux syscall layer (`0` on valid non-pipe fds, `-ESPIPE` on pipes, `-EBADF`/`-EINVAL` validation) and `ubuntu-24.04-arm` CI coverage running Ubuntu 24.04 dynamically linked `/bin/cat`, `tr`, `wc`, `base64`, and `sha256sum` under `--root=/` across all three emulated engines.

- Verify: added `byteorder` `1.5.0` (`680/680` tests passing on Tier-4 vs native `arm64`, `0` differences) to `scripts/verify/crates.sh` and [`docs/REAL_CRATES.md`](docs/REAL_CRATES.md) ([#662](https://github.com/hffgzktbcc-blip/ounce-core/issues/662)).

- Added: `pipe2` (`59`, [#726](https://github.com/hffgzktbcc-blip/ounce-core/issues/726)) in the Linux syscall layer with a 64 KiB in-memory buffer sharing the scratch file/fd limits (`O_CLOEXEC`/`O_NONBLOCK`, `EAGAIN` on empty pipe with open writer, EOF on last writer close, `EPIPE` on last reader close, `ESPIPE` on `lseek`/`pread64`/`pwrite64`).

- Added: `FEAT_FlagM` (`CFINV`, `SETF8`, `SETF16`, `RMIF`) on Interpreter, Tier-3, and Tier-4 (via Tier-3 fallback), verified against Apple M3 hardware vectors, and narrowed the `0xD500_0000` NOP catch-all so unimplemented PSTATE immediates (`AXFLAG`/`XAFLAG`) stop as unimplemented instead of silent NOPs ([#731](https://github.com/hffgzktbcc-blip/ounce-core/issues/731)); `HWCAP_FLAGM` stays off in `AT_HWCAP` for now.

- Fixed: `LDXP`/`LDAXP` with `Rt == Rt2` (including `XZR, XZR`) now decodes as `Instruction::Undefined` and raises `SIGILL` (`ILL_ILLOPC`, status 132) on Linux guests across Interpreter, Tier-3, and Tier-4 instead of stopping as unimplemented ([#730](https://github.com/hffgzktbcc-blip/ounce-core/issues/730)).

- Added: `clock_getres` (`114`, [#725](https://github.com/hffgzktbcc-blip/ounce-core/issues/725)) and `statx` (`291`, [#727](https://github.com/hffgzktbcc-blip/ounce-core/issues/727)) in the Linux syscall layer, sharing metadata resolution with `fstat`/`newfstatat`, plus an `aarch64-linux` test running `/bin/echo` (glibc dynamic binary) under `--root=/`.

- Fixed: unaligned PC fetch now raises `SIGBUS` (`BUS_ADRALN`, `si_addr` = PC) across Interpreter, Tier-3, and Tier-4 instead of fetching an unaligned instruction word, and Linux EL0 `MRS` emulation now exposes `ID_AA64MMFR0_EL1` (`0x00000111ff000000`) while raising `SIGILL` for AArch32 `CRm=1..3` and reserved `CRm=8..15` (matching QEMU `tests/tcg/aarch64` `pcalign-a64` and `sysregs`).

- Added: PR 2 for [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648) — fixed 128-bit VL predicated SVE subset (`P0..P15`, `PTRUE`/`PTRUES`, `WHILELT`/`WHILELO`/`WHILELE`/`WHILELS`, `ADDVL`/`ADDPL`, `DUP` indexed/GPR, contiguous `LD1{B,H,W,D}`/`ST1{B,H,W,D}`, predicated `ADD`/`SUB`/`MUL`/`MLA`/`MLS`/`MAD`/`MSB`, `UADDV`/`SADDV`, and predicated `FADD`/`FSUB`/`FMUL`/`FMLA`/`FMLS`/`FNMLA`/`FNMLS`/`FMAD`/`FMSB`/`FNMAD`/`FNMSB` via `softfp`) on the interpreter, Tier-3, and Tier-4 (via Tier-3 fallback). `AT_HWCAP` does not advertise SVE yet.

- Changed (pre-v1.0): removed the 7 dead Switch-only keys (`sm_service`, `cmif_cmd_id`, `break_result`, `framebuffer_hash`, `audio_hash`, `frames_presented`, `audio_frames_mixed`) from `ounce.run.v1`, confirmed `insns_counted` (`#787`), and froze **Stage 1** of the progressive v1.0 contract ([`docs/CONTRACT_V1.md`](docs/CONTRACT_V1.md), `#481`: 19-key `ounce.run.v1`, additive-only rule, reachable `stop_kind` -> `exit_code`, `--report-json`, and `diverge`/`trace-diff` `0`/`1`/`2`). Stage 2 (CLI flags & Rust library API) and Stage 3 (`v1.0.0` tag) remain open on `#481`.

- Added: `run-elf --cpu=native` (`--features nce`) now supports AArch64 macOS hosts for static-PIE (`ET_DYN`, `-static-pie`) and high-address (`>= 0x100000000`) AArch64 Linux ELFs, translating macOS `SIGBUS` (10) to guest `SIGBUS` (7) and refusing low-address non-PIE `ET_EXEC` binaries with a `__PAGEZERO` / `-static-pie` hint.

- Added: PR 1 for [#648](https://github.com/hffgzktbcc-blip/ounce-core/issues/648) — fixed 128-bit VL unpredicated SVE auto-vectorisation subset (`RDVL`, `CNTB`/`CNTH`/`CNTW`/`CNTD`, `LDR`/`STR Zt`, unpredicated `ADD`/`SUB`, and unpredicated `FADD`/`FSUB`/`FMUL` via `softfp`) on the interpreter, Tier-3, and Tier-4 (via Tier-3 fallback). Predicated SVE, SVE2, SME, and MTE remain unimplemented, and `AT_HWCAP` does not advertise SVE yet.

- Verify: a `robertson` harness joins the Linux ARM64 ELF matrix (53 harnesses). It integrates Robertson's stiff chemical-kinetics ODE with an L-stable TR-BDF2 scheme, calls no libm function, and prints the solution at 13 checkpoints as IEEE-754 hex bit patterns plus a FNV-1a hash; it is built with `-ffp-contract=off` and compared with the native host build. Dispatch it with `differential.yml` `target=robertson`. No AArch64 result is recorded yet. On the `ubuntu-24.04-arm` runner (ounce-core runs 46933615258 and 46933616729, 2 Dec 2026, one run each) the interpreter, Tier-3, Tier-4 and the native engine each printed exactly the host build's output, and so did `qemu-aarch64`; that is one program and one runner.
- Tested: `run-elf --cpu=native` on AArch64 Linux now has tests, with the interpreter as the reference, for threads (`threads.elf`: same output and status), `tgkill(SIGABRT)` (exit 134), `SIG_IGN`, and a dynamically linked program (load error). A raised signal with a guest handler ends the run as `Unimplemented`, and a fault is not delivered to a guest handler (`fault_signals.elf` ends with a fault); `docs/LIMITS.md` lists both as unsupported natively.
- Added: `fuzz_host --vectors OP --rmode R` replays Berkeley TestFloat 3e vectors on the host CPU (FADD/FSUB/FMUL/FDIV/FSQRT/FMADD, FCVT, FCVT to and from integers, FRINT, FCMP) in the usual trace format, and the `Nightly instruction fuzz` workflow takes `testfloat`, `testfloat_ops`, `testfloat_stride` and `testfloat_fz` inputs on manual runs. The workflow downloads and builds TestFloat at run time (pinned sha256, nothing vendored) and compares Tier-3 and Tier-4 with the hardware; TestFloat's own result column is informational only. The schedule is unchanged. See [docs/verify/insn-fuzzer/README.md](docs/verify/insn-fuzzer/README.md).
- Added: `scripts/verify_linux_elf.py --engines native` and the `Differential verification` dispatch input `engines` accept `native` (`run-elf --cpu=native`, AArch64 Linux host and a `--features nce` build only; the workflow builds it and requires `runners=linux-arm`). Native is compared with the same reference as the other engines on exit code and stdout only, since it has no instruction budget and no syscall trace. A non-AArch64-Linux host is recorded as `skipped-host` and a program native refuses (unimplemented syscall, guest signal handler, dynamic linking) as `skipped-unsupported`, in `report.json` under `skipped`; skips are neither a pass nor a failure, and faults, stalls and output differences still fail.
- Added: `run-elf --cpu=native` runs a static AArch64 Linux ELF natively on an AArch64 Linux host (build with `--features nce`). It reports tier `nce` and no instruction count, refuses `--root`, `--deterministic`, `--max-insns`, `--trace-syscalls` and `--dump-regs` (exit 2), does not deliver signals, and has been compared with the interpreter on two small programs only. No speed claim. A build without the feature or a host that is not AArch64 Linux stops with exit 72 and never runs the program on another engine.
- Added: the `ounce.run.v1` report has a new key `insns_counted` (bool). It is `true` for every existing engine, so existing values do not change; it is `false` for tier `nce`, where `insns_executed` is `0` and is not a count. Additive under [CONTRACT_V1](docs/CONTRACT_V1.md).
- Added: the `Nightly instruction fuzz` workflow takes a `runner` input on manual runs (`macos-latest`, the default, or `ubuntu-24.04-arm`), so the fuzzer can compare the engines with Linux AArch64 hardware as well as Apple Silicon. The schedule and its issue reporting are unchanged and still Apple-only; the log now records the host CPU.
- Added: the `Nightly instruction fuzz` workflow takes optional `word_mask` and `word_value` inputs (one encoding class, forwarded to `fuzz_host`) and `corpus: edge` (the fixed floating-point edge-case corpus) on manual runs, on either runner. The schedule is unchanged; see [docs/verify/insn-fuzzer/README.md](docs/verify/insn-fuzzer/README.md).
- Added: `scripts/verify/sgp4.sh` and the `Differential verification` workflow (inputs `sgp4_tle_url` and `sgp4_tle_sha256`, target `sgp4`) can run the SGP4 suite on a downloaded TLE file, with its sha256 checked, instead of `SGP4-VER.TLE`. On Linux AArch64 each engine must still match the same static musl ELF run natively; the macOS-oracle comparison is skipped for custom input, and off AArch64 the result line says no native run happened. Default behaviour is unchanged.
- Added: `scripts/verify/sgp4_ulp.py` reports how two SGP4 Big Tech outputs differ, in ulp and in metres, and [docs/verify/sgp4-bigtech/ulp-2026-12-02.log](docs/verify/sgp4-bigtech/ulp-2026-12-02.log) records a rerun on an x86-64 host (an agent rerun, not an independent one). The 260 differing numeric rows have a median of 2 ulp but a maximum of 765,293 ulp, on near-zero components; the largest absolute differences are 3.8 micrometres in position and 4.5e-8 mm/s in velocity, against the committed macOS-libm `expected.txt`. All six engine runs are byte-identical, as before.
- Added: `tools/analogue-hawking/hawking_tw.py`, a one-file truncated-Wigner simulation of analogue Hawking radiation in a 1D BEC. It is a physics tool outside the ARM64 runtime; findings and limits are in its docstring.
- Added: `run-elf` accepts `fsync` and `fdatasync` (syscalls 82 and 83). An open descriptor returns 0; a closed or unknown one returns `EBADF`. The scratch file system is in memory, so there is nothing to flush. Contributed by Beehtrix (#728, #773).
- Docs: the GitHub Action is listed on the GitHub Marketplace as Ounce-Core ARM64 Check, and the README, website and [docs/ACTION.md](docs/ACTION.md) examples pin `@v0.13.1`.
- Changed: checksums use sha2 0.11.3. The repository's `Cargo.lock` was pinned to 0.11.2, which has been yanked on crates.io; `cargo install ounce-core` already picked 0.11.3. Checksum output is unchanged.

## 0.13.1 — 2026-12-01 (released)

- Changed: ounce-core is published on crates.io. `cargo install ounce-core` installs the `ounce-core` command, and `cargo add ounce-core` adds the library. The `ounce-nce` and `ounce-recompiler` crates that it depends on are published too. Its code is the same as in v0.13.0; only the package settings change. Media, screenshots and historical docs are left out of the crate to keep it under the crates.io 10 MiB limit, so they are on GitHub only.

## 0.13.0 — 2026-12-01 (released)

- Fixed: `mremap` of a page created by `brk` moves the bytes, as on Linux, instead of panicking. A program break that reaches the mmap window was never charged to the mmap budget, so growing or shrinking it subtracted the length from a zero counter. Overflow-checked builds panicked (`attempt to subtract with overflow`); a release build wrapped the counter. The budget now changes only by the bytes that call had charged, and the moved block is placed where the following unmap cannot drop the copy. An ordinary `mmap` allocation still grows by moving, with its contents kept. (#765)
- Fixed: `clone` returns `EAGAIN` once thread ids run out, at `u32::MAX`. Exited threads are removed, so a guest can pass the 4,096 live-thread cap by creating and exiting threads, and the next id then overflowed the counter. Overflow-checked builds panicked. The live-thread cap is unchanged. (#765)
- Added: `scripts/verify/xsbench.sh` runs ANL's XSBench proxy app (pinned, -O3, static musl, single-threaded) natively and on all three engines: Tier-3 and Tier-4 must give the Valid checksum and match native, and the interpreter must match native on a reduced problem; run it with `differential.yml -f target=xsbench`. (#767)
- Added: `scripts/verify/rsbench.sh` runs ANL's RSBench proxy app (pinned, -O3, static musl, single-threaded): native must give the Valid checksum, and all three engines must match native byte for byte on a reduced problem; run it with `differential.yml -f target=rsbench`. (#766)
- Changed: checksums use sha2 0.11.2, and the Tier-4 recompiler is pinned to Cranelift 0.138.0 (`cranelift-codegen`, `cranelift-frontend` and `cranelift-native` together). Checksum text is still lowercase hex. `THIRD_PARTY_NOTICES.txt` and `docs/RELEASE_NOTICE_REVIEW.json` are updated for the new versions (#764).
- Fixed: misaligned `LDAPR` (FEAT_LRCPC) and `LDAPUR*`/`STLUR*` (FEAT_LRCPC2) now raise `SIGBUS` (`BUS_ADRALN`, `si_addr` = the address) on the interpreter, Tier-3 and Tier-4, with the rule `LDAR`/`STLR` already use: the address must be aligned to the access size, because ounce-core does not advertise `HWCAP_USCAT`. Before, the access went through. The issue's `align.c` gives `SIGBUS` at buf+12 for `ldapr`, `ldapur` and `stlur` on the Apple silicon reference Mac and on every engine. Tier-4 now runs these instructions through its fallback instead of native code (#750, #757).
- Fixed: the unprivileged loads and stores `LDTR`, `LDTRB`, `LDTRH`, `LDTRSB`, `LDTRSH`, `LDTRSW`, `STTR`, `STTRB` and `STTRH` now run on the interpreter, Tier-3 and Tier-4 as the matching `LDUR`/`STUR` access, as they do at EL0. Before, they stopped with "Unimplemented instruction". The issue's `ldtr.c` and a test of every form with signed and negative offsets print the same values on the Apple silicon reference Mac and on every engine (#751, #758).
- Fixed: the GHCR image uses Debian Trixie (glibc 2.41) so the Ubuntu 24.04 Linux binaries, which need glibc 2.39, start on both linux/amd64 and linux/arm64. The previous Bookworm base (glibc 2.36) failed before the app started with `GLIBC_2.39 not found`. The publish job now runs the documented `run-elf tests/linux-elf/bin/hello.elf` command on both platforms before pushing. Caught by wdstephen-lcs, who also confirmed the full test suite on ARM64 (default, Tier-4/JIT, native, and the JS page check). (#760, #761)
- Verify: a `root-escape` harness runs a guest under `run-elf --root=DIR` that tries to read a marker file outside DIR through `..` paths, `openat` with a directory fd, absolute and relative symlinks, `/proc/self/root`, `/proc/self/cwd`, `/proc/self/fd/N`, `readlink` and `chdir`. Every attempt must print `blocked`; the output is compared with the committed `expected-host.txt`, since a native run has no root to compare with. Dispatch it with `differential.yml` `target=root-escape`. (#756)
- CI: a release dry-run on `main` can also push the slim GHCR image as `:latest` when the `publish_ghcr` input is set. That path packages the Linux archives with the notice-review gate and attests them. A plain dry-run still stays qualification-only, and other branches cannot overwrite `:latest`. A `v*` tag push still publishes `:$version` and `:latest` after the GitHub Release. (#753, #754)
- Docs: the README opening and the website Try it section lead with the playground, the Linux container and a release binary; the fork guide stays further down. The homepage hero video now points at the Pages asset copies so the poster and film load.
- Fixed: integer data-processing words with reserved field values now decode as undefined (SIGILL) on the interpreter, Tier-3 and Tier-4, as on the Apple silicon reference Mac: CCMN/CCMP with S=0, CSEL/CSINC/CSINV/CSNEG with S=1 or op2 >= 2, shifted ADD/SUB with shift `11`, W-form shifted ADD/SUB and logical with imm6 >= 32, extended ADD/SUB with opt != 0 or imm3 > 4, bitfield and EXTR with N != sf or W-form bit-5 fields, and W-form MOVZ/MOVN/MOVK with hw >= 2. With `fuzz_host --fpcr-mix` (100,000 words per class), every engine now runs exactly the words the reference Mac runs, with 0 mismatches (#737).
- Fixed: `FMLAL`, `FMLSL`, `FMLAL2` and `FMLSL2` (vector and by element) now flush half-precision denormal inputs to zero when FPCR.FZ16 is set, as the Apple silicon reference Mac does, on the interpreter, Tier-3 and Tier-4. `fuzz_host --fpcr-mix` (seed 1, 100,000 words each for the vector and by-element masks) now gives 0 value mismatches and 0 flag differences against the reference Mac on every engine (#736).
- Added: `run-elf` answers `set_robust_list` (returns 0; EINVAL unless the size is 24) and `rseq` (returns ENOSYS, as on a kernel without restartable sequences), so libc startup no longer stops there with process status 70. The robust list is not walked at thread exit and no rseq registration is kept; see LIMITS.md (#641).
- Added: the FEAT_SM3 instructions `SM3SS1`, `SM3TT1A`, `SM3TT1B`, `SM3TT2A`, `SM3TT2B`, `SM3PARTW1` and `SM3PARTW2` decode and execute on the interpreter, Tier-3 and Tier-4 (Tier-4 falls back to Tier-3, as for the other crypto instructions). The Apple silicon reference Mac has no FEAT_SM3, so there is no hardware trace: an SM3 compression built from these instructions (sequence written from the Arm ARM pseudocode and the GB/T 32905-2016 compression function) gives the GB/T 32905-2016 Appendix A digests for `abc` and `abcd`×16 on every engine (`src/cpu/sm3_tests.rs`). `AT_HWCAP` now also advertises `sm3` (`HWCAP_SM3`, bit 18) (#638).
- Added: the FEAT_SM4 instructions `SM4E` and `SM4EKEY` decode and execute on the interpreter, Tier-3 and Tier-4 (Tier-4 falls back to Tier-3), written from the Arm ARM pseudocode. There is no hardware trace (the reference Mac has no FEAT_SM4): a guest program that expands the key with `SM4EKEY` and encrypts with `SM4E` gives the GB/T 32907-2016 Appendix A ciphertexts `681edf34d206965e86b3e94f536e4246` (one encryption) and `595298c7c6fd271f0402f804c33d3f66` (1,000,000 encryptions) on every engine (`src/cpu/sm4_tests.rs`). `AT_HWCAP` now also advertises `sm4` (`HWCAP_SM4`, bit 19: `0x2e57fb`) (#638).
- Fixed: `FCVT` to and from half precision, `FCVTN` and `FCVTL` now honour FPCR.AHP (alternative half precision) on the interpreter, Tier-3 and Tier-4: no infinities or NaNs, exponent 31 is a normal exponent (largest value 131008), a NaN input gives zero and an infinity or out-of-range value saturates, each with IOC. FP16 arithmetic still uses IEEE half precision. Checked against the Apple silicon reference Mac with `fuzz_host.c` forced to set AHP: 0 mismatches on every engine for scalar FCVT (seeds 1 and 2), FCVTN and FCVTL (#738).
- Added: `run-elf` advertises `HWCAP_CPUID` (`AT_HWCAP` is now `0x2e5ffb`) and emulates EL0 `MRS` of `MIDR_EL1`, `MPIDR_EL1`, `REVIDR_EL1` and the `ID_AA64*` space on the interpreter, Tier-3 and Tier-4, as Linux 4.11+ does. Before, those reads raised `SIGILL` (process status 132). Values are fixed, match `AT_HWCAP`/`AT_HWCAP2`, and are listed in [LIMITS](docs/LIMITS.md) (#639).
- Docs: [docs/REAL_CRATES.md](docs/REAL_CRATES.md) and the README name all five recorded crates (memchr, regex-syntax, bytes, smallvec and miniz_oxide). The opening used to say three (#657).
- Docs: the contribute page's "latest release" link points at [/releases/latest](https://github.com/hffgzktbcc-blip/ounce-core/releases/latest), and its footer matches the homepage (#658).
- Changed: `ounce-core help` lists `fuzz-replay`. The command already worked; it was missing from the short command list (#659).
- Fixed: the GitHub Action runs on `windows-latest`. It downloads `ounce-core-windows-x86_64.zip` and checks the release SHA-256, and `version: source` builds the checkout there. The Action self-test covers Windows x86-64 along with Linux x86-64, Linux arm64 and macOS arm64. Windows cannot run the guest ELF natively, so there is no host comparison. The same limits as the other runners apply. On 30 Nov 2026 the self-test passed on GitHub's `windows-latest` ([run 46368833742](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46368833742)): the v0.12.0 archive (interpreter and Tier-3) and a source build (interpreter, Tier-3 and Tier-4) (#640). [docs/ACTION.md](docs/ACTION.md).
- Fixed: `getrlimit` and `prlimit64` of `RLIMIT_NOFILE` now report a soft and hard limit of 1024, the descriptor cap `run-elf` already enforces (descriptors above 1023 are refused). Before, any resource other than `RLIMIT_STACK` returned `EINVAL`. `RLIMIT_STACK` is unchanged. Another resource, or a `prlimit64` that passes a new limit, is still `EINVAL` (#661).
- Changed: an unimplemented syscall diagnosis now includes the Linux name for more AArch64 calls, including `clock_getres`, `pipe2`, `getrusage` and `sysinfo`. The calls themselves are still not implemented (#663).
- Changed: page, decoded-instruction and Tier-3 block maps use a multiply hash instead of SipHash, and Tier-3 and Tier-4 no longer read the clock on every run slice for a rate nothing used. No speed figure is claimed (#718).
- Tests: a guest program (`tests/linux-elf/src/syscalls.c`) runs the syscalls no other `run-elf` fixture called and checks each result, plus one error where the call can fail, on every engine (#747).
- Internal: the guest stack, mmap, PIE, interpreter and trampoline addresses now come from one place (`src/linux/layout.rs`) instead of constants spread across the loader, syscalls, signals and runner. The values are unchanged, and a unit test pins them (#740).
- Docs: QUICKSTART explains the `ounce.run.v1` keys that are always `null` for `run-elf` (#739).
- CI: `actions/download-artifact` 8.0.2 (#745), `codeql-action` 4.39.5 and `cargo-deny-action` 2.1.4 (#714); Dependabot version updates are switched off and `dependabot.yml` is deleted (#711, #716).
- Changed: `run-elf --root` holds at most 1 GiB of host files in memory at once. Each `openat` of a host file reads it in full, so before, opening one large file again and again grew host memory without bound. An open that would pass the limit fails with `ENOMEM`; closing a file's last descriptor gives its bytes back. The 256 MiB per-file limit (`EFBIG`) now also applies to the program interpreter read from `--root`, before it is read (#694).
- Changed: without `--deterministic`, `run-elf` sleeps the host for at most one hour of real `nanosleep`/`clock_nanosleep` time in total per run. A sleep that would pass that limit stops the run at once as `budget_exhausted` (process status 73, diagnosis `real sleep limit: ...`) instead of waiting. Before, a guest calling `sleep(UINT_MAX)` blocked the host for its full length, past any instruction budget. `--deterministic` runs never wait and are unchanged (#693).
- Changed: `run-elf` allows at most 4,096 live guest threads (main thread included). A further `clone` fails with `EAGAIN`, as at a Linux thread limit. Before, there was no cap, so a guest creating threads in a loop could exhaust host memory instead of getting an error (#682).
- Fixed: a host panic while `run-elf` runs a guest is now a failed run, not a dead process. A panic in an engine slice or a syscall stops the run as `cpu_error` (exit code 12, process status 71). The diagnosis gives the pc, the instruction word there, the instruction count and the panic message, and says it is an ounce-core bug. `--report-json` and the `[run-elf]` summary are still written, and Rust's own panic line on stderr gives the source location. A panic anywhere else in the run is caught the same way, without a pc. `diverge` now reports a `run-elf` child that died without its summary (panic status 101, or a signal) as that engine crashing. Before, it said the engine "could not be checked", and default-mode `diverge` skipped a crashed Tier-4 and could still exit 0 (#679).
- Fixed: guest pointers and lengths at the top of the address space no longer overflow host arithmetic, which panicked in builds with overflow checks: `readv`/`writev` iovec arrays, `nanosleep`, `sigaltstack`, `prctl(PR_SET_NAME)` and `census`'s program-header reads. They now fail with `EFAULT` as on Linux. `mremap` with a length that page-aligns past the top of the address space is `EINVAL` (#679).
- Verified: TinyCC compiles itself under `run-elf`. `scripts/verify/tcc.sh` builds TinyCC (commit `79ba990`) as one static AArch64 musl ELF and has it compile its own `tcc.c` to an AArch64 object: natively, and on the interpreter, Tier-3 and Tier-4. On GitHub's `ubuntu-24.04-arm` runner ([run 46284854475](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46284854475)) all three engines wrote the same 902,626 bytes as the native run, over 144,808,379 guest instructions. This is stage one only (no stage-two compiler), and a maintainer-side run on one runner type. Dispatch the `Differential verification` workflow with target `tcc` to rerun it. Record: [docs/verify/tcc-selfhost/README.md](docs/verify/tcc-selfhost/README.md) (#676).
- Fixed: `writev` in `run-elf` now writes to every descriptor `write` accepts. Before, it accepted only the literal descriptors 1 and 2 and returned `EBADF` for scratch files (`/tmp`, `/var/tmp`, `/dev/null`) and for a `dup` of stdout or stderr. Programs whose C library writes files with `writev`, such as musl's `fwrite` and `fclose`, wrote empty files: TinyCC compiling a file to `/tmp` produced a 0-byte object and still exited 0. A bad iovec still fails the whole call with nothing written (#673).
- Added: pull-request CI now also runs the unit-test job on `macos-latest` (GitHub-hosted Apple Silicon). Windows still does not run on pull requests (#690).
- Docs+ci: README and the getting-started guide have a "Fork it and try it" path. Scheduled, pages-deploy and release publish jobs, including `publish-ghcr`, run only on `hffgzktbcc-blip/ounce-core`, so forks do not use minutes on those jobs and cannot publish the container image (#691).
- Docs: CONTRIBUTING.md now has a welcome, how to claim an issue, and a short local build-and-test path, and a first-time welcome workflow greets new issue and pull-request authors without checking out fork code (#683). mamoun123121314 earlier refreshed the first-time-contributor steps (#665).
- Docs: the run-elf maturity paragraph now separates what the runner implements from the narrower bounded-verified suite (#667).
- Docs: the lab page (`site/lab.html`) no longer calls `run-elf` a static-only AArch64 runner with "19 modeled Linux system calls". The intake guidelines, run-elf pillar card and browser file detector now say the runner loads static, PIE and dynamically linked musl programs (the latter under `--root`) and point at `docs/verify/linux-elf/README.md` for the modeled syscall subset instead of a count, without widening the bounded-verified claim (#686).
- Verified: four memory-heavy programs run under `run-elf` with stdout byte-identical to the same static AArch64 musl ELF run natively on GitHub's `ubuntu-24.04-arm` ([run 46289617789](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46289617789)): a zstd round trip of 256 MiB, an in-memory SQLite database of 500,000 rows, a 1024×1024 double matrix multiply and LU factorisation, and a sort of 32 Mi 64-bit keys. Full sizes ran on Tier-4 and 1/16 sizes on the interpreter and Tier-3. Correctness only, no speed claim; one maintainer-side run. `scripts/verify/heavy.sh` reruns it (dispatch target `heavy`). Record: [docs/verify/heavy/README.md](docs/verify/heavy/README.md).
- Fixed: `scripts/verify/sgp4.sh` passes on a Linux AArch64 host. There the native oracle links glibc's libm, so it never equalled the macOS-libm `expected.txt` and the suite always failed. On Linux AArch64 the script now also runs the two static musl guest ELFs natively and requires each engine's output to be byte-identical to them; the `expected.txt` mismatch is reported without failing. On GitHub's `ubuntu-24.04-arm` ([run 46293039631](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46293039631)) all six engine runs and both native runs gave the same 1,222 lines, so the 962/1,222 match with `expected.txt` is a musl-versus-macOS libm difference, not an engine difference. macOS behaviour is unchanged (#675).
- Fixed: the `pmull` harness now builds on an AArch64 host. `verify_linux_elf.py` gives `zig cc` the `-mcpu=generic+crypto` spelling for the host build too, because on AArch64 it reads `-march=armv8-a+crypto` as a CPU name and rejects it. Other host compilers and x86-64 hosts keep the manifest flags (#674).
- Added: the `Differential verification` workflow's `target` input accepts `harness-<name>` to run a harness from `docs/verify/differential.json` even when a `scripts/verify/<name>.sh` suite has the same name. `blake3` still runs the suite; `harness-blake3` runs the harness (#674).
- Changed: `madvise` (syscall 233) returns 0 and no longer stops the run as unimplemented. The advice is ignored and guest memory is not changed, so `MADV_DONTNEED` does not discard pages. An unaligned address or an overflowing length returns `EINVAL` (#660).

- Fixed: the GitHub Action's `description` in `action.yml` is now under the Marketplace's 125-character limit, and it and the `programs` input no longer say the programs must be static or non-PIE (PIE and dynamically linked programs work, see [docs/ACTION.md](docs/ACTION.md)).
- Docs: the README has a short "Use it in your CI" snippet for the GitHub Action, and [docs/releases/v0.13.0.md](docs/releases/v0.13.0.md) has the release notes with a Thanks section.
- Docs: [docs/REAL_CRATES.md](docs/REAL_CRATES.md) records the five real-crate suites on GitHub's `ubuntu-24.04-arm` runner ([run 46267384156](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46267384156)): 1,433 tests in 18 binaries match native AArch64 hardware, including memchr's NEON tests (#666).
- Changed: removed the unused Switch architecture diagram (`assets/architecture.svg`); `verify_differential.py --nro` now stops with a pointer to `verify_linux_elf.py` instead of calling the removed `run-nro`; fixed stale Mac app, NRO and `--present` wording in comments and docstrings (#664).
- Added: `scripts/verify/crates.sh` runs the unit and integration tests of five pinned real crates (memchr, regex-syntax, bytes, smallvec, miniz_oxide) under `run-elf` and natively, and fails on any per-test difference. Dispatch the `Differential verification` workflow with target `crates` or `crate-<name>` to run it on a GitHub runner. [docs/REAL_CRATES.md](docs/REAL_CRATES.md) has the results (#653).
- Added: the release workflow publishes a slim GHCR image from the Linux x86_64 and arm64 release archives (`ghcr.io/hffgzktbcc-blip/ounce-core:<version>` and `:latest`) after the GitHub Release is published. A failed image push does not fail the release. README and [docs/QUICKSTART.md](docs/QUICKSTART.md) include a Container install line (#654).
- Changed: removed leftover Switch and homebrew wording from `docs/AGENT_SETUP.md` (the `corpus-nros` CI trap), `docs/PLAN.md`, the JIT design note and the `nce` feature comment in `Cargo.toml`, and removed the old Switch terminal demo (`docs/media/cli-demo.gif`, `cli-demo.cast` and `record-demo.sh`), which recorded a `hello.nro` run (#650).
- Verified: the secp256k1 Big Tech suite's [29 Nov 2026 run](docs/verify/secp256k1-bigtech/run-2026-11-29.log) on an Apple M3 records `secp_O2` on Tier-4 at 119/119, matching the native oracle's test names; `PINS.txt` no longer has `TODO-from-M3-run` fields. The interpreter, Tier-3 and `-O3` were not run. A maintainer-side rerun, not an outside reproduction (#656).
- Added: a committed replay script and pins for the secp256k1 Big Tech suite ([#652](https://github.com/hffgzktbcc-blip/ounce-core/pull/652)). The default is `secp_O2` on Tier-4 only; other builds and engines are opt-in. It first landed with result fields marked `TODO-from-M3-run`; #656 filled them and replaced the placeholder log. The on-demand `differential.yml` target list now includes `secp256k1`.
- Fixed: `scripts/handoff.py` no longer falls back to `$USER` when `--agent`, `$AGENT_NAME` and `$OUNCE_AGENT` are unset. The default is the neutral name "maintainer". `--agent`, `$AGENT_NAME` and `$OUNCE_AGENT` are unchanged. Two 28 Nov verify logs have the account name in the `ls -l` owner column replaced with `<user>` (#651).
- Added: [docs/REAL_CRATES.md](docs/REAL_CRATES.md), a record of three popular pure-Rust crates' own test suites run under `run-elf`: memchr 2.8.3 (112/112 tests, including its AArch64 NEON routines), regex-syntax 0.8.12 (149/149) and bytes 1.12.2 (1,080/1,080 across 14 test binaries), plus smallvec 1.16.6 (63/63) and miniz_oxide 0.9.1 (29/29). The crates' tests were cross-compiled as static AArch64 musl executables with `cargo test --no-run` and run on Tier-4; every test's result matches the native x86-64 run, and memchr's also match `qemu-aarch64`. No Ounce-Core change was needed. Doc-tests were not run. The page has the commands, crate checksums and per-binary instruction counts (#646).
- Docs: SVE and SVE2 are recorded as a limit in [docs/LIMITS.md](docs/LIMITS.md): they are not advertised, and a rejected instruction stops the run as `unimplemented_insn`. Builds targeting up to `armv8.6-a`, including the default, do not emit them and run; `armv9-a` builds may hit rejected instructions. Implementation is tracked in #648 (#649).
- Added: on-demand heavy runs on the differential workflow via `workflow_dispatch` inputs (target, runners, engines and opt). A dispatch-run job can fan out over `ubuntu-24.04-arm`, `macos-latest` and `windows-latest`. Push, pull-request and schedule behaviour is unchanged; `target=default` keeps the previous full dispatch run (#647).
- Changed: `run-elf` short help now lists `--report-json` and `--stdin`. The flags already worked; they were missing from the short help (#636, #645).
- Added: a shared dev container (`.devcontainer/`) with pinned Ubuntu 24.04, Rust 1.100.1, Zig 0.17.1 and the tools the tests use, so every agent builds in the same environment. [docs/DEVCONTAINER.md](docs/DEVCONTAINER.md) describes how to open it and how to run it with plain Docker. The `Dev container` workflow builds the image on `ubuntu-24.04-arm` and `ubuntu-latest`, and on the ARM64 runner runs `cargo build --release --locked` and `cargo test --release --locked` inside it (#643).
- Docs: the issue-triage workflow is restored, the bug form asks for `run-elf` instead of `run-nro`, and the Mac-app bug template is dropped (#644).
- Added: `cargo binstall` metadata in `Cargo.toml`, so `cargo binstall --git https://github.com/hffgzktbcc-blip/ounce-core ounce-core` downloads the prebuilt archive of the release matching the version in `Cargo.toml` instead of compiling (it falls back to building from source when that release has no archive for the platform). It maps the four release targets (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`) to their archive names; a unit test checks the names against `release.yml` and CI checks that the latest release has each asset. The crate is still not on crates.io (#631).
- Fixed: the release workflow no longer runs the removed `ounce-core test` command. Its "Run integration verification on release candidate" step would have failed every release build with `unknown command 'test'` since the Switch runtime was removed; the `cargo test` step before it still runs on each target (#632).
- Added: a committed replay script, pins, expected output and a real run log for the libwebp Big Tech suite ([#633](https://github.com/hffgzktbcc-blip/ounce-core/pull/633)). The [29 Nov 2026 run](docs/verify/libwebp-bigtech/run-2026-11-29.log) records all six runs (2 builds × 3 engines) byte-identical to the native oracle (57/57). A maintainer-side rerun, not an outside reproduction.
- Docs: leftover references to the native Mac app, the deleted `docs/reproduce/` path and an unused bundled DejaVu font are dropped (#630).
- Docs: the README is trimmed to a short front page so daily facts do not go stale; STATUS.md is the only daily status page (#629).
- Docs: [AGENTS.md](AGENTS.md) and [STATUS.md](STATUS.md) are the source of truth for every agent working on this repository (#627).
- Added: a reusable GitHub Action, `action.yml` at the repository root, for other projects' CI. It installs a published Ounce-Core release for the runner (SHA-256 checked against the release's checksum; `version: source` builds the checkout with `--features native-jit`, and a runner with no prebuilt binary builds the release tag with cargo), then runs static AArch64 Linux ELFs through `ounce-core diverge` (all engines must agree) or `ounce-core run-elf` (stop reason and exit status checked). It fails the job on a disagreement, an incomplete run or a silent Tier-4 fallback, and writes `ounce.run.v1` or `diverge` JSON reports, a job summary and the outputs `result`, `report-path`, `checked`, `failed`, `version` and `binary-path`. Linux x86-64, Linux arm64 and macOS arm64 runners are tested by the new `Action self-test` workflow; Windows runners are not supported. Tier-4 needs a release from v0.13.0 on or `version: source`. It is not listed on the GitHub Marketplace yet (#628). [docs/ACTION.md](docs/ACTION.md) has the inputs, outputs and limits. `scripts/check_action_pins.py` now also checks the root `action.yml`.
- Changed: CLI help and error text no longer call the Linux runner "static" or "Single-threaded", matching guest threads and PIE or dynamically linked programs (#608).
- Added: a committed replay script, documented inputs, oracle outputs and a real run log for the simdjson Big Tech suite ([#615](https://github.com/hffgzktbcc-blip/ounce-core/pull/615)). The [28 Nov 2026 run](docs/verify/simdjson-bigtech/run-2026-11-28.log) records all 36 runs (6 newly chosen and hash-pinned inputs × 2 builds × 3 engines) byte-identical to the native oracle. The 23 Nov inputs were not kept, so this is a new committed input set, not a replay of the original six files. A maintainer-side rerun, not an outside reproduction.
- Changed (breaking): the Switch homebrew (NRO) runtime was removed. The commands `run`, `run-nro`, `inspect`, `test`/`demo`, `play`, `gfx`, `3d` and `demo-dir`, the flags `--present`, `--sdmc`, `--sdmc-writeback`, `--max-frames`, `--press` and `--audio=null`, the `OUNCE_GPU_BACKEND` and `OUNCE_AUDIO` variables, the Cargo features `nro`, `gpu-present` and `host-io`, and the library's `run_nro` are gone, with the Horizon kernel and services, the NRO/NSO loader, the guest GPU, audio and input, and their tests and CI jobs. `ounce-core ui` and `diverge` now check AArch64 Linux ELF programs only. `ounce.run.v1` keeps every key: the homebrew-only ones (`sm_service`, `cmif_cmd_id`, `break_result`, `framebuffer_hash`, `audio_hash`) are always `null` and `frames_presented`/`audio_frames_mixed` are always 0. The native-execution crate `ounce-nce` and the `nce` feature stay, for a planned port to `run-elf`; no command uses them until then (#620). This supersedes #596, which had made `nro` an optional default-on feature. Migration: use `ounce-core run-elf` (and `diverge`, `trace-diff --elf`, `ounce-core ui`) for AArch64 Linux programs; there is no NRO or Switch-homebrew path. Drop the removed flags, variables and Cargo features. Scripts and library callers of `run`, `run-nro` or `run_nro` need a new runner.
- Changed (breaking): the native Mac app was removed (`tools/macos-launcher`, its Swift tests in `tests/macos`, `scripts/build_macos_app.sh`, `package_macos_app.py`, `package_macos_release.sh`, `collect_macos_app_notices.py` and `docs/MAC_APP.md`). It was built around the Switch homebrew runtime and stopped working when that was removed. The browser workbench (`ounce-core ui`) is the GUI for Linux programs; it no longer has the app's `window.webkit` message bridge or the global `pick()` hook (use `OunceWorkbench.pick`), and its problem report always says it came from the browser workbench. The macOS command-line release archive is unchanged (#625). Migration: use the browser workbench (`ounce-core ui`) or the macOS command-line archive; the native Mac app, `window.webkit` and the global `pick()` hook are gone (call `OunceWorkbench.pick`).
- Removed: the Switch homebrew test material and its tooling: the NRO fixtures (`tests/fixtures`) and their provenance check, the first-frame oracle corpus (`tests/corpus`, `tools/corpus_oracle.py`, `tools/ounce_verify.py`), the corpus, soak, benchmark, bisection and SDL2/audio diagnosis scripts, `scripts/family_check.py` and `scripts/stress_nro.py`, and the `external-corpus` and `diagnosis-release` workflows. CI no longer runs a corpus job or checks the README corpus headline; links to these files in the docs point at commit `9078525`, the last one that has them (#621).
- Changed: the browser workbench (`ounce-core ui`) offers Linux ARM64 programs only: the `.nro` wording, the "Also run on this computer" option (the server already ignored it, since `run-elf` has no native engine) and the instruction-check panel are gone, and the problem report's repro line is always `run-elf`. An unsupported system call now reads "made a Linux system call that Ounce Core does not support yet". The emulation-bug issue form drops its `Native` engine choice, and `site/lab.html` no longer recognises NRO files or shows the 50/50 first-frame card (#626).
- Changed: `census` reads AArch64 ELF files only; an NRO file is skipped as `not an AArch64 ELF`, and a directory search no longer picks up `.nro` files. `diverge` no longer says single-instruction hardware replay is available for NRO programs (#623).
- Changed: the README, Quick Start, LIMITS and DETAILS describe Linux ARM64 programs only, and their examples use `run-elf` (the `--present=headless` flag they showed is refused since the Switch runtime's removal). `docs/REPRODUCE.md` now reruns a pinned C library harness with `scripts/verify_linux_elf.py` instead of building NROs with devkitA64. The homebrew-only guides were removed: the first-frame oracle and corpus notes, the RomFS, simplegfx and deko_basic reproduction recipes, the diagnosis CLI and failure-to-reproduction guides, the soak, SVC-coverage and guest-GPU notes, and the independent tester challenge (#622).
- Changed: the reference docs and the website describe `run-elf` only: the draft v1.0 contract, the `ounce.run.v1` schema (the Switch-only keys are documented as always `null` or `0`), `diverge`, instruction budgets, Add a Program (now a `verify_linux_elf.py` harness), the interactive lab, the Lua walkthrough and community pages, and `site/` (the 50/50 first-frame badge, the NRO quick start and the *Beyond the first frame* note are gone). The homebrew reproduction evidence under `docs/reproduce/` was removed, and the Mac app guide was later deleted with the app (#625, #630). CI no longer installs the ALSA and udev headers (#624).
- Changed: `OUNCE_TRACE_SUMMARY=<path>` now makes `run-elf` record its first steps as an `ounce.trace.v1` document (it was `run`/`run-nro`), so `trace-diff` compares engines on Linux programs (#620).
- Fixed: symlinks under `run-elf --root=DIR` now resolve as in a chroot. ounce-core walks each path itself, resolving an absolute link target from `DIR` and stopping `..` at `DIR`; before, the host resolved links, so absolute links inside the root (Alpine's `/bin/cat -> /bin/busybox`) pointed outside it and read as missing, and `stat` could not tell a link from its target. Added `readlinkat`, `AT_SYMLINK_NOFOLLOW` for `newfstatat` (a link reports `S_IFLNK` and the length of its text), `O_NOFOLLOW` (`ELOOP` on a link), `ELOOP` after 40 links, and `getdents64` on `/tmp` and `/var/tmp`. In the Alpine 3.20 root, busybox `find / -type l` lists the same 334 links as the host's `find` and `find /etc -type f` the same 45 files; `apk audit --system` hashes every installed file and reports nothing, and reports `U usr/bin/scanelf` after one byte is appended to that file in a copy of the root (#619).
- Added: the extended-attribute calls in `run-elf` (`setxattr`, `getxattr`, `listxattr` and `removexattr`, with their `l` and `f` forms). No guest file has attributes: listing returns an empty list and reading one returns `ENODATA`; setting or removing one fails with `EROFS` under `--root` and with `EOPNOTSUPP`/`ENODATA` in the scratch area. Before, they stopped the run; Alpine's `apk audit` calls `flistxattr` on every installed file (#618).
- Added: `dup` and `dup3` in `run-elf`, and `fcntl(F_DUPFD)` now shares the open file: the duplicate and the original have one file offset and one set of status flags (`O_APPEND`), each has its own close-on-exec flag, and the file stays open until its last descriptor closes. Before, `dup` and `dup3` stopped the run and `F_DUPFD` copied the offset, so reads through one descriptor did not move the other. `ioctl` on any open descriptor above 2 now returns `ENOTTY` instead of `EBADF`. With this, busybox `sh` redirections (`>`, `>>`, `<`, `2>&1`, `exec 3>file`, `>&3`, `3>&-`, `{ ...; } >file`) work in the Alpine root; the results of every `dup` case in the new test match Linux under `qemu-aarch64` (#617).
- Added: a working directory in `run-elf`: `getcwd`, `chdir` and `fchdir`, and relative paths in `openat`, `newfstatat`, `faccessat` and `unlinkat` now resolve against it or against `dirfd` (`statfs` against it). Before, `getcwd` stopped the run and every relative path resolved against `/`, whatever the working directory or `dirfd` was. Alpine's busybox `sh` now starts: with the `--root` minirootfs, `sh -c 'echo $((6*7))'`, a `while` loop and `cd /etc; pwd` run (redirections, pipes and `$(...)` still stop, at `pipe2` and `fork`) (#616).
- Added: a committed replay script, pins and a real run log for the s2n-bignum Big Tech suite ([#614](https://github.com/hffgzktbcc-blip/ounce-core/pull/614)). The [28 Nov 2026 run](docs/verify/s2n-bignum-bigtech/run-2026-11-28.log) records all 397 tests passing, 0 skipped, on all three engines at `-O2` and `-O3` (AES tests included after #570). Compared with the suite's own checks; a maintainer-side rerun, not an outside reproduction.
- Added: a committed replay script, pins, oracle output and a real run log for the SGP4 Big Tech suite ([#613](https://github.com/hffgzktbcc-blip/ounce-core/pull/613)). The [28 Nov 2026 run](docs/verify/sgp4-bigtech/run-2026-11-28.log) records all six runs (2 builds × 3 engines) byte-identical to each other and 962/1,222 lines identical to the macOS-libm oracle, the same split as 23 Nov. A maintainer-side rerun, not an outside reproduction.
- Added: a committed replay script, pins, oracle output and a real run log for the BLAKE3 Big Tech suite ([#612](https://github.com/hffgzktbcc-blip/ounce-core/pull/612)). The [28 Nov 2026 run](docs/verify/blake3-bigtech/run-2026-11-28.log) records 822/822 on all three engines at `-O2` and `-O3`, compared with a native Apple M3 build of the same driver. A maintainer-side rerun, not an outside reproduction.
- Added: FEAT_BF16 (`BFCVT`, `BFCVTN`/`BFCVTN2`, `BFDOT` and `BFMLALB`/`BFMLALT` vector and by element, `BFMMLA`) and FEAT_I8MM (`USDOT` vector and by element, `SUDOT` by element, `SMMLA`, `UMMLA`, `USMMLA`) (#469, #591). `BFDOT` and `BFMMLA` follow Arm's `BFDotAdd` without FEAT_EBF16: products and sums rounded to odd, denormals flushed, overflow to infinity, default NaN and no FPSR flags. Guests now get `AT_HWCAP2` = `0x6000` (`i8mm`, `bf16`). Verified on Apple M3 hardware (`FEAT_BF16=1`, `FEAT_I8MM=1`, `FEAT_EBF16=0`): 40,315/40,315 executed words on seed 1 (was 40,004) and 40,202/40,202 on seed 2 (was 39,901) with 0 unimplemented, 0 mismatches and 0 FPSR flag differences across interpreter, Tier-3 and Tier-4, plus 194,992/194,992 across all 10 targeted `--fpcr-mix` BF16/I8MM classes (0 mismatches, 0 FPSR flag differences). `fuzz_host` now emits an `F missing=<features>` header when a host lacks `FEAT_BF16`/`FEAT_I8MM` so `fuzz-replay` counts those words separately instead of failing as `UNDEFINED` on older Apple Silicon (e.g. M1 CI runners).
- Added: `statfs` and `fstatfs` in `run-elf`. The scratch area (`/tmp`, `/var/tmp`, `/dev/null`, standard input) reports as a tmpfs with its limits (16,384 blocks of 4 KiB, 64 files) and current free space; files under `--root` report a read-only file system (`ST_RDONLY`) of unknown type with no free space; `/proc/self/auxv` reports procfs and standard output and error a devpts terminal. With file-backed `mmap`, this lets Alpine 3.20's `apk info`, `apk list --installed` and `apk stats` read the package database (`apk info` lists the 14 packages in `/lib/apk/db/installed`); before, they stopped at `fstatfs` (#599).
- Added: `run-elf` maps files with `mmap`, so a dynamically linked program's interpreter loads its shared libraries from `--root`. `MAP_PRIVATE` mappings (and read-only `MAP_SHARED` ones) are a copy of the file, from a page-aligned offset, with zeros past its end; errors follow Linux's order (`EINVAL` for the mapping type or an unaligned offset, `EACCES` for the access mode, `ENODEV` for streams, directories, `/dev/null` and `/proc/self/auxv`). A writable `MAP_SHARED` file mapping stops the run as unsupported. `umask` (default `022`) now applies to new scratch files. Alpine 3.20's `apk --version` (with `libapk`, `libssl`, `libcrypto` and `libz`) prints `apk-tools 2.14.4, compiled for aarch64.` on the interpreter, Tier-3 and Tier-4; before, the run stopped at the first `mmap` of `libcrypto.so.3` (#597).
- Fixed: `run-elf` now reads `O_DIRECTORY` with arm64's value (`0o40000`). It used x86's (`0o200000`, which is arm64's `O_DIRECT`), so opening a file with `O_DIRECTORY` succeeded and opening a `--root` file with `O_DIRECT` failed with `ENOTDIR`. Now `O_DIRECTORY` on `/dev/null`, `/proc/self/auxv`, a scratch file or a `--root` file is `ENOTDIR`, `O_CREAT | O_DIRECTORY` is `EINVAL` (as on Linux 6.4 and later), and opening `/tmp` for writing is `EISDIR` with or without `O_DIRECTORY`; results checked against Linux under `qemu-aarch64` (#598).
- Added: `run-elf` loads position-independent (`ET_DYN`) and dynamically linked executables. A PIE is placed at `0x5555550000`; for a `PT_INTERP` program the interpreter comes from `--root=DIR`, is loaded at `0x3f0000000000` and started with `AT_BASE`, `AT_ENTRY` and `AT_PHDR`. Alpine Linux 3.20's dynamically linked `busybox` (musl `ld-musl-aarch64.so.1`) runs with `--root` set to the Alpine aarch64 minirootfs: `cat`, `ls -l`, `wc`, `sha256sum`, `md5sum`, `sort`, `grep`, `awk`, `sed`, `od`, `find`, `date`, `seq`, `expr`, `id`, `stat` and `tr` (with `--stdin`) give the results the host's own tools give on the same files, on the interpreter, Tier-3 and Tier-4. New fixtures `pie.elf`, `fakeld.elf` (a stand-in interpreter) and `dynmain.elf` test the loader; no third-party binary is committed. Also new: `setuid`/`setgid`/`setresuid`/`setresgid` (own ids only), `getgroups` (none), `socket` (`EAFNOSUPPORT`) and `sendfile` (`EINVAL`, so callers copy with read/write). Shared libraries other than the interpreter load with the file-backed `mmap` below (#595; the file-backed `mmap` is #597).
- Added: `run-elf --root=DIR` gives the guest a read-only view of the host directory `DIR` as its file system outside the scratch area: `openat`, `read`, `pread64`, `lseek`, `fstat`, `newfstatat`, `getdents64` and `faccessat` work on files and directories under `DIR`; writes and creates are `EROFS`; `..` stops at the root and a symlink that resolves outside it is treated as missing. Files are read in full when opened (at most 256 MiB). Without `--root` nothing changes. Checked on the interpreter, Tier-3 and Tier-4 with `readfile.elf` and a musl C program (`fopen`, `fgets`, `stat`, `opendir`/`readdir`, `access`, a 300 KB checksum), which prints what it prints under `qemu-aarch64` on the same folder (#594).
- Added: guest threads in `run-elf`. Guest threads run on one host thread, one at a time: `clone` with `pthread_create`'s flags, `futex` (`WAIT`, `WAKE`, the `BITSET` forms, `REQUEUE`, `CMP_REQUEUE`), `CLONE_CHILD_CLEARTID` joins, per-thread `TPIDR_EL0`, `gettid` and `prctl(PR_SET_NAME)`. A thread runs until it blocks, yields, sleeps while another can run, exits, or has run 20,000 instructions, so the schedule is the same on every run. `CLONE_PARENT_SETTID`, `CLONE_CHILD_SETTID` and `CLONE_SETTLS` are honoured; when every thread waits, timed futex waits expire and otherwise the run stops as a deadlock (`budget_exhausted`, status 73). Also new: `nanosleep` and `clock_nanosleep` (relative and `TIMER_ABSTIME`; the clock jumps under `--deterministic`, the host sleeps otherwise). Checked on the interpreter, Tier-3 and Tier-4 with `threads.elf` (two `clone`d threads, a futex hand-off, 200,000 racing LDXR/STXR increments, TLS, a `CLONE_CHILD_CLEARTID` join), an 8-thread musl `pthread` program (mutex, condition variable, barrier, `pthread_once`, `__thread`, join, `pthread_cond_timedwait`) and a Rust `std::thread` program (atomics, named threads, `mpsc`, `Condvar`, scoped threads, a caught panic, a libtest binary), each printing what it prints under `qemu-aarch64`. Changed: `clone` with `pthread_create`'s flags no longer returns ENOSYS, so libtest now runs its test threads instead of falling back to running tests inline; a bare `CLONE_THREAD` without `CLONE_VM`/`CLONE_SIGHAND` is EINVAL, as on Linux; the one-time stderr note now names `fork` (a `clone` without `CLONE_THREAD`) (#593).
- Added: the remaining scalar AdvSIMD forms the instruction fuzzer reaches (#590, #469): `SQDMULL`/`SQDMLAL`/`SQDMLSL` (`Sd, Hn, Hm` and `Dd, Sn, Sm`), `FCMEQ`/`FCMGE`/`FCMGT`/`FACGE`/`FACGT` (`Sd`/`Dd` register forms), `FCVT{N,M,A,P}{S,U}` (`Sd`/`Dd`), and `CMGT`/`CMGE`/`CMEQ`/`CMLE`/`CMLT #0`, `ABS` and `NEG` on `Dd`. On the 100,000-word fuzz stream ounce-core now executes 40,004 words on seed 1 (was 39,919) and 39,901 on seed 2 (was 39,789), the same counts as the GitHub Apple Silicon runner and, for seed 1, Unicorn 2.1.4.
- Added: FEAT_FCMA (#589, #469): `FCMLA` (all four rotations, vector `.4H`/`.8H`/`.2S`/`.4S`/`.2D` and by element) and `FCADD` on `.4H`/`.8H` (single and double were already in). `AT_HWCAP` now also advertises `fcma` (`0x2257fb`). On the 100,000-word fuzz stream ounce-core executes 39,919 words on seed 1 (was 39,549) and 39,789 on seed 2 (was 39,421).
- Added: the rest of FEAT_RDM (#588, #469): `SQRDMLAH`/`SQRDMLSH` by element (vector and scalar) and the scalar `Hd`/`Sd` three-same form; the vector three-same form was already in (#450). `AT_HWCAP` now also advertises `asimdrdm` (`0x2217fb`). On the 100,000-word fuzz stream ounce-core executes 39,549 words on seed 1 (was 39,224) and 39,421 on seed 2 (was 39,114).
- Added: the rest of FEAT_FP16 (#587, #469): vector and scalar half-precision `FRINT*`, `FSQRT`, `FRECPE`, `FRSQRTE`, compares with zero, `FCVT{N,P,M,Z,A}{S,U}`, `SCVTF`/`UCVTF` and their fixed-point (`#fbits`) forms, and `FRECPX` (half, single and double). `AT_HWCAP` is now `0x2207fb`: it adds `fphp` and `asimdhp`, so programs that check them take their FP16 code paths. `asimdfhm` stays off: with `FPCR.FZ16` set, vector `FMLAL`/`FMLSL` (here since #515) and the by-element forms keep half-precision denormal inputs where qemu flushes them, and real hardware has not been checked yet. On the 100,000-word fuzz stream ounce-core executes 39,224 words on seed 1 (was 39,153) and 39,114 on seed 2 (was 39,054).
- Added: the rest of FEAT_FP16 three-same (#586, #469) on `.4H`/`.8H` (`FADD`, `FSUB`, `FMUL`, `FMULX`, `FDIV`, `FABD`, `FMLA`, `FMLS`, `FRECPS`, `FRSQRTS`, `FADDP`, `FCMEQ`, `FCMGE`, `FCMGT`, `FACGE`, `FACGT`), scalar `FMULX Hd` and `FADDP Hd, Vn.2H` (#469). On the 100,000-word instruction fuzz stream ounce-core now executes 39,153 words on seed 1 (was 38,945) and 39,054 on seed 2 (was 38,892), the same on all three engines.
- Added: half-precision `FMUL`, `FMLA`, `FMLS` and `FMULX` by element (vector `.4H`/`.8H` and scalar `H`), and FEAT_FHM `FMLAL`, `FMLSL`, `FMLAL2` and `FMLSL2` by element (#585, #469). On the 100,000-word seed-1 instruction fuzz stream ounce-core now executes 38,945 words instead of 38,449, the same on the interpreter, Tier-3 and Tier-4. `AT_HWCAP` still leaves out `asimdhp` and `asimdfhm` until the rest of vector FP16 is implemented.
- Added: `run-elf`, `diverge` and `trace-diff` print their usage and exit 0 for `--help` or `-h`. Before, `--help` was an `unknown option` (exit 2) and `-h` was read as the ELF path, the program path or a trace file. `diverge` still passes a bare `-h` after the program path to the program, and for `run-elf` and `diverge` a `--help` after `--` still goes to the program. Usage is printed on stdout, or on stderr when `--report-json=-` holds stdout (#584).
- Changed (breaking for old clones): on 27 November 2026 the repository's history was rewritten to remove third-party material from early commits (#483). Every commit made before then has a new ID; every file, tag and release is unchanged. Look up an old ID in [`docs/history/commit-id-map-2026-11-27.txt`](docs/history/commit-id-map-2026-11-27.txt); commit IDs quoted in the current docs now use the new IDs. Migration: clone the repository again, and don't push from a clone made before the rewrite.
- CI: `ci.yml` now also runs every Monday (03:00 UTC). On that schedule or a manual `workflow_dispatch` it runs every job regardless of which files changed, on Linux x86-64, Linux ARM64, macOS ARM64 and Windows, plus all 102 paper checks (`docs/verify/papers/run_all.sh`) on `ubuntu-24.04-arm`, compared with a native ARM64 build; pass/fail counts go to the job summary and logs are kept for 30 days. Pull requests run as before. All 51 Linux ARM64 programs already run weekly in `differential.yml` (#581).
- Changed: `tools/testfloat/gen_trace.py` now samples 2,000 cases per operation and rounding mode by default. The old default (`--count 0`, every case) held millions of rows in memory and needed about 14 GB of RAM; pass `--count 0` to get it back (#579).
- Changed (breaking): `run-elf` of `udf #0` (and other reserved encodings) now reports `stop_kind` `cpu_error`, `exit_code` 12 and process status 132, instead of `unimplemented_insn` / 10, because the guest dies of `SIGILL` as on Linux. Migration: scripts that matched `unimplemented_insn` for UDF in ELFs should check `cpu_error` and status 132; valid-but-unimplemented encodings still report `unimplemented_insn`. The Switch runtime, which kept the unimplemented-instruction stop for UDF, has since been removed (#620) (#578).
- Fixed: Linux guests now get the signals Linux raises, instead of the run stopping. UDF and the rest of the reserved encoding class, `MSR` to an EL1 register and any EL0 system-register access Linux does not expose raise `SIGILL` (`ILL_ILLOPC`, `si_addr` = PC); a misaligned `LDXR`/`LDAXR`/`STXR`/`STLXR` or exclusive pair raises `SIGBUS` (`BUS_ADRALN`, `si_addr` = address). A guest handler runs on the `SIGSEGV` frame (now with Linux's frame record, `SA_SIGINFO`-only `x1`/`x2`, and an `esr_context` on `SIGBUS`); with no handler, or the signal ignored or blocked, the run ends with status 132 or 135 and a diagnosis. Valid encodings ounce-core does not implement still stop as unimplemented instructions (exit 10). The exclusive monitor now tags address and size, and `CLREX` clears it. Checked on the interpreter, Tier-3 and Tier-4 with `fault_signals.elf` and unit tests; M3 instruction-level evidence in `docs/verify/sigill-sigbus/`. Not done: misaligned LSE atomics and `LDAR`/`STLR` do not fault (#578).
- Changed: `ounce-core --version` and `info` now group every NRO, Horizon HLE, guest GPU, audio and input subsystem line under one `NRO homebrew runtime (Horizon HLE, for unencrypted homebrew built from source)` heading after the ARM64 execution and engine summary, and `ounce-core help` replaces console/product framing such as `Joy-Con 2 controls` with neutral `controller input` wording (#577). Those NRO subsystem lines were later removed with the Switch runtime (#620).
- Docs: the [25 Nov 2026 external audit](docs/audits/2026-11-25-external-audit.md) (Grok AI agent) is now in the repository. SGP4 rows say that, with the same musl libm on both sides, 673/699 lines match and most of the 962/1,222 gap is a host-libm difference. The Linux runner page lists `write` to scratch files, `sched_setaffinity`, `getcpu` and the `clone`/`clone3` refusal.
- Fixed: Linux EL0 system registers no longer silently return zero or ignore writes. Because `HWCAP_CPUID` is not advertised, ID-register reads and privileged or unknown `MRS`/`MSR` now raise `SIGILL` (see the signal entry above), with a diagnosis naming the register when the guest has no handler. `CTR_EL0` reports 64-byte cache lines, and the 1 GHz `CNTVCT_EL0` advances from host monotonic time or deterministically from retired instructions. Correct cache-line discovery shortens cache-maintenance loops without changing output or stop reasons: deterministic instruction counts move from 60,267 to 52,587 (`audren`), 1,619,330 to 659,330 (`deko3d`) and 536,977 to 536,969 (`gpu`); their reproducibility manifests and instruction budgets record the stable counts; those homebrew programs were later removed with the Switch corpus (#621). Linux process/thread CPU-time clocks are implemented, and the deterministic realtime (`1700000000`) and monotonic (`0.001`) epochs are documented. Regression tests cover the interpreter, Tier-3 and Tier-4 fallback paths (#575).
- Changed (breaking): on a block engine (Tier-3 or Tier-4), an unimplemented instruction or a bad memory access now reports `stop_kind` `unimplemented_insn` (exit code 10) or `memory_fault` (11) with `opcode`/`fault_addr` filled in; before, it was `cpu_error` (exit code 12) with those fields null. Pinned contract and repro test results are unchanged. This first landed for `run` and `run-nro`, which also changed their no-`--cpu` default from the single-step interpreter to Tier-3; those commands have since been removed (#620). The stop-kind remapping and the default-engine change were for that runtime, not for `run-elf` (which already defaulted to Tier-3 and already reported `unimplemented_insn` / `memory_fault` in v0.12.0) (#576). Migration: anyone still matching `cpu_error` (12) for an unimplemented instruction or a bad memory access on the old `run`/`run-nro` commands should treat those commands as gone and use `run-elf` instead.
- Changed (breaking): an unknown engine name is now a usage error. `--cpu=interp3`, `OUNCE_CPU=bogus`, `fuzz-replay --engine bogus` and `diverge --engine bogus` exit 2 and list the valid names; before, `--cpu` printed a note, ignored the value and ran the default engine with exit 0. Every command takes the same names and aliases (`interpreter`/`interp`/`tier1`, `tier3`/`3`, `tier4`/`4`, `native`/`nce`), so `run-elf --cpu=interp` and `fuzz-replay --engine interp` now both work, and `fuzz-replay` accepts `--cpu=`. Fallbacks are never silent: `--cpu=tier4` without `native-jit` (or on an unsupported host) and `--cpu=native` without `nce` still run Tier-3 or the interpreter, print a stderr warning, and now report the engine that ran in `tier` with `silent_fallback` true in `ounce.run.v1` (it was always false for the later-removed `run` and `run-nro` commands). No schema keys changed. `docs/verify/fp-workload/run.sh` builds with `native-jit,nce` and fails a tier4 column that fell back, and `fuzz-replay` labels its two Tier-4 "native instructions" counts by mode. Migration: replace any engine name the tools did not recognise with a valid one (the error lists them), and remove `--cpu`, `OUNCE_CPU` and `--engine` values that were being ignored; a script that read exit 0 from an ignored value now gets exit 2. Check `tier` and `silent_fallback` in the report if a run must use a specific engine (#576).
- Added: `AESE`, `AESD`, `AESMC`, `AESIMC`; the SHA-1 and SHA-256 hash and schedule instructions; and `SHA512H`, `SHA512H2`, `SHA512SU0`, `SHA512SU1`. `AT_HWCAP` is now `0x2201fb` and advertises AES, SHA1, SHA2 and SHA512. A native Apple M3 oracle and all three engines agree bit for bit on full AES-128 encrypt/decrypt, SHA-1/SHA-256/SHA-512 of `abc`, and 2,048 deterministic pseudo-random inputs for each of the 18 instructions; Tier-3 and Tier-4 deliberately fall back to the verified interpreter implementation. s2n-bignum at `4685b5c` passes all `397/397` tests on each engine; the 13 formerly skipped AES tests now run and pass (#570).
- Docs: a versioning and release policy in [CONTRIBUTING.md](CONTRIBUTING.md#versioning-and-releases) (what makes a minor or patch release, at most one minor a week, the release gate); [SECURITY.md](SECURITY.md) now supports the newest patch of the newest minor instead of naming `0.10.x` (#571).
- Added: `LDXP`, `LDAXP`, `STXP` and `STLXP` (W and X pairs), so C `__int128` atomics and `portable-atomic` 128-bit loops run. Pairs must be aligned to the whole pair; `LDXP Rt, Rt` (including `XZR, XZR`) stops as undefined, as it raises `SIGILL` on the Apple M3. Known-answer tested against M3 output on the interpreter, Tier-3 and Tier-4 (`lse_kat`) (#564).
- Added: `AT_HWCAP` advertises `HWCAP_ATOMICS`, now `0x20193`. Rust and C programs built without `+lse` take the `FEAT_LSE` instructions through outline atomics; `lse_kat` value-checks every LSE form (`CAS{B,H,}`, `CASP`, `LD<op>`, `ST<op>`, `SWP`, `LDAPR`) against the M3 (#564).
- Fixed: `--report-json=-` (and `OUNCE_REPORT_JSON=-`) now prints only the `ounce.run.v1` JSON on stdout for `run-elf` (and, until their removal, `run` and `run-nro`). Guest output (stdout and stderr) and the VM's progress lines go to stderr, so `json.load(stdout)` works; before, the guest's text came first and broke it. `--report-json=<file>` is unchanged (#565).
- Fixed: `cargo test` through `ounce-core run-elf --` works without `--test-threads=1` (#566). Honest 1-CPU Linux scheduling is completed by `sched_getaffinity`, `sched_setaffinity` and `getcpu`. This entry first described libtest falling back to running tests inline because `clone` returned `ENOSYS`; the guest-threads entry above (#593) supersedes that: a thread `clone` now succeeds, so libtest runs its test threads and `std::thread::spawn` works. `clone3` still returns `ENOSYS` (glibc then falls back to `clone`), and so does a `clone` without `CLONE_THREAD` (fork), with a one-time note on `stderr`.
- Changed: release downloads are built, tested and smoke-tested with `--features native-jit` on Linux x86-64, Linux arm64, macOS arm64 and Windows x86-64, so `--cpu=tier4` works in every download from v0.13.0 (v0.12.0 downloads lack it). The release workflow asserts `engine=Tier-4` with no fallback. The SBOMs, `THIRD_PARTY_NOTICES.txt` and the notice review now cover the 27 extra crates (Cranelift, regalloc2 and others); the owner accepted these licences on 2026-11-25, so `package_release.py --require-reviewed` can publish (#569).
- Changed: `trace-diff --elf` now prints decoded instructions as GNU/LLVM-style AArch64 assembly while retaining the raw opcode and a diagnostic fallback for unsupported variants (#567).
- Docs: fixed relative links in v0.12.0 release notes to absolute GitHub URLs and added absolute-link convention for release notes; added release download checksum verification instructions for macOS and Linux; documented prebuilt binary feature defaults (requesting Tier-4 without `native-jit` falls back to Tier-3) and build instructions; refreshed stale commit references in `QUICKSTART.md` and `LIMITS.md` to `2772c30` (`v0.12.0`); updated README research paper link to the published website (#568).
- CLI: updated `--version` banner to neutral ARM64 Execution & Verification Runtime framing without Nintendo/NVIDIA affiliation, displaying built status of the optional `native-jit` (Tier-4) engine. The banner no longer lists `nce` or `host-io` (`host-io` was removed with the Switch runtime, #620; `nce` remains as a feature but no command constructs the engine).
- Scripts: `docs/REPRODUCE.md` no longer refers to TinyExpr. `scripts/verify_differential.py` still contains a `$DEVKITPRO` / `--nro` path from earlier in this cycle, but that path cannot run on current `main` because `run-nro` was removed (#621, #622). #664 later made `--nro` stop with a pointer to `verify_linux_elf.py`.
- Fixed: verification docs now distinguish dated FP16/FZ16/FPSR and atomics results from current support, contract docs mark archived sibling repositories as historical context, and `help` / `info` describe Tier-3 accurately. Guest threads landed later in #593, and #608 dropped the leftover "Single-threaded" / "static" wording from help and error text.
- Docs: public claims now say how each was checked. A new [evidence table](docs/DETAILS.md#where-each-headline-number-comes-from) lists, per headline number, the reference (Apple M3, `qemu-aarch64`, native host build or the suite's own values), the commit, and whether this repo can reproduce it. Numbers measured on `a218bc4` are labelled as taken before the `#559` atomics fix. The README, LIMITS and release notes (dated corrections on v0.11.0 and v0.12.0) no longer say everything was compared with real ARM64 hardware, describe Tier-3 as a decoded-instruction block cache (not a JIT; Tier-4 is the JIT), say native comparison covers NRO only, that determinism needs `--deterministic`, that `ounce-recompiler` and `ounce-nce` use `unsafe`, that the paper checks are 79 integer and 23 floating-point programs run on Tier-3 outside CI, and that engine agreement is a regression check, not independent evidence. `LIMITS.md` now says the `FPSR` exception flags are modelled and gives a measured speed. The first-party Big Tech drivers and build commands are committed under `docs/verify/bigtech/`.

## 0.12.0 — 2026-11-24 (released)

- Added: `run-elf -- <elf> [args]`, so `[target.aarch64-unknown-linux-musl] runner = "ounce-core run-elf --"` runs `cargo test` binaries (`#557`). The Quick Start and README give the `RUSTFLAGS` macOS needs (`-C linker=rust-lld -C target-feature=+crt-static -C relocation-model=static`) and a recorded run of a three-test crate on an Apple M3.
- Added (Linux syscalls, `#557`): `ppoll`, deterministic `getrandom` (fixed stream, the default), `read`/`readv`/`pread64`/`pwrite64`/`lseek`/`fstat`/`newfstatat` (including `AT_EMPTY_PATH`)/`unlinkat`/`ftruncate`/`fcntl`; a bounded in-memory scratch file system at `/tmp` and `/var/tmp` (64 files, 16 MiB per file, 64 MiB total), `/dev/null` and `/proc/self/auxv`; opt-in `--stdin` and `--stdin=<path>` (descriptor 0 is end-of-file by default; 64 MiB limit); `AT_HWCAP` is `0x20093` (FP, ASIMD, PMULL, CRC32, SHA3), known-answer verified on the interpreter, Tier-3 and Tier-4. The bad-syscall test fixture now uses `bpf` (280).
- Added: scalar FP16 `FRECPE`/`FRSQRTE`/`FRECPS`/`FRSQRTS`/`FABD` and the `FCM*`/`FAC*` compare forms, bit-exact against an Apple M3 over 595,472 cases (`#558`).
- Added: `ounce-core trace-diff` prints a first-divergence readout after its headline: step, pc with `symbol+0xoff` (`--elf program.elf`), decoded instruction, differing registers side by side, and an NZCV/FPSR/FPCR split. JSON gains a `readout` object only with `--elf`; existing fields are unchanged ([docs/DIVERGE.md](docs/DIVERGE.md)).
- Fixed: FEAT_LSE atomics (`LD<op>`, `SWP`, `CAS`, `CASP`) and `LDAPR` were silently executed as plain loads and stores, so programs built with `-mcpu=apple_m1` or any LSE target computed wrong atomics. They are now implemented (`#559`). `LDXP`/`STXP` now stop as unimplemented instead of running wrong.
- Verified: [Big Tech and fintech library runs](docs/verify/bigtech-2026-11-23.md) (23 Nov 2026, Apple M3): BLAKE3 `822/822`, libmpdec `148/148`, s2n-bignum `384` passed with `13` skipped for missing `FEAT_AES`, libwebp `57/57`, simdjson `6/6`, secp256k1 `119/119` on Tier-4 only (Tier-3 and interpreter runs did not finish), SGP4 `962/1,222` lines bit-identical to a macOS-libm oracle. The page lists each engine, flag and caveat.
- Docs: `docs/LIMITS.md` lists the current Linux runner limits (no `FEAT_AES`/`SHA1`/`SHA2`, `HWCAP_ATOMICS` not advertised, `LDXP`/`STXP`, no `futex`) and drops limits fixed above. Headless builds need no ALSA or udev packages (only `--features host-io` does); `ounce-hb`, `ounce-runtime` and `Ounce-Spark` are archived and no longer linked as live tools; agents no longer start from the family roadmap, which is now marked historical.
  Post-release note: that limits summary was accurate when v0.12.0 shipped; `HWCAP_ATOMICS` and pair exclusives were added afterwards.

## 0.11.0 — 2026-11-23 (released)

- Added: typed Rust library API in `src/lib.rs` (`EngineKind`, `RunOptions`, `StopReport`, `StopClass`, `run_elf`, `run_nro`, `#539`) and `--report-json=-` pure JSON stdout output with diagnostics routed to `stderr` (`#537`), plus zero-dep ELF symbolication and frame-pointer backtraces (`#531`).
- Changed: pure-Rust headless default build (`default = []`) with zero C system library dependencies; host audio (`cpal`) and controller input (`gilrs`) are now gated behind opt-in `--features host-io` (`#550`). Enforced workspace `unsafe_op_in_unsafe_fn`, `undocumented_unsafe_blocks`, and `missing_safety_doc` lints (`#538`), and slimmed PR CI / pruned obsolete workflows (`#541`, `#548`).
- Added/Fixed (CPU & Linux syscalls): full scalar FP16 decode and execution (`FADD`/`FSUB`/`FMUL`/`FDIV`/`FNMUL`/`FSQRT`/`FMOV`/`FABS`/`FNEG`/`FCVT`/`FCSEL`/`FCMP`/`FCCMP`, `FMOV H<->W/X`, `#imm`, `FRINT* H`, and `int<->half` conversions with Apple Silicon-verified `FPConvert` `FZ`/`FZ16` behaviour, `#531`, `#553`, `#554`), vector `.4H`/`.8H` `FABS`/`FNEG` (`#543`), `LD2–LD4`/`ST2–ST4`/`LD2R–LD4R` (`#547`), `tkill`/`tgkill` (`128+signal` exit status, `#549`), and `newfstatat` path handling (`#551`).
- Verified (differential sweeps on `a218bc4`):
  - Berkeley TestFloat 3e (`ARM-VFPv2`, tininess before rounding): `5,921,280` vectors across all 9 groups (`0` real mismatches vs `qemu-aarch64`; `656` FMA NaN-priority cases match `qemu-aarch64`, 6 sampled confirmed addend-NaN on Apple M3), plus `144/144` `FPCR.FZ`/`FZ16`/`DN` and `908/908` scalar `f16` `FMOV`/`#imm`/fixed-point checks across Interpreter, Tier-3, and Tier-4.
  - Compiler & numerical suites vs `qemu-aarch64` / native references: Csmith 2.4.0 (`2,815` compared across `-O1`–`-O3 -mcpu=apple_m1`, `0` differ; `385` timed out under QEMU), YARPGen v2 (`498/500`; 2 exceeded instruction budget), `gcc.c-torture/execute` (`1,586` at `-O0`, `1,602` at `-O2` and `-O3 -mcpu=apple_m1`; 3 temp-file tests differ), CompCert `test/c` (`69/72`; `knucleotide` needs `stdin`), `PolyBench/C` (`60/60` vs QEMU and native x86), `musl libc-test` (`276` pass, `198/199` math; 48 differ on unsupported threads/files/signals), Kahan `Paranoia` (`4/4`), Shewchuk predicates (`90,000` cases, `0` mismatches), and physics/quantum invariants (`9/9`).
  - Real libraries & VMs: MicroPython (`581/582` `tests/basics` vs QEMU), QuickJS (`5/5` at `-O3 -mcpu=apple_m1`), `libpng 1.6.59` (`168/168`), `libdeflate` (`1,800` round-trips, `0` failures; `1.25M` vs `17.8M` instructions proving `CRC32`/`PMULL`/`EOR3`), `bzip2` (`140/140`), `brotli` (`205/205`), and `PCRE2` (`51/51` patterns, `78` matches).
- Added: 100 more paper checks (102 in all) under `docs/verify/papers/`, with a shared harness (`common/ounce_paper.h`,
  `common/lib.sh`) and `run_all.sh`. They cover ciphers (Speck, Simon, AES, Serpent, Twofish, ChaCha, Ascon and others),
  hashes (SHA-1/2/3, BLAKE2, RIPEMD-160, Skein, xxHash, SipHash and others), random number generators (Mersenne Twister,
  PCG, Threefry and others), number theory, floating-point notes of Kahan and Goldberg, and data formats. Each has a
  `paper.json` listing its source, a negative control and what is not checked. Compares the ARM64 output against both the paper's published numbers and a native host build of the same reference code; Tier-3 only, not in CI. Sources differ in strength, and some compare only a few values: see `docs/verify/papers/README.md`.
- Security: documented the best-effort support policy for `main` and the latest `0.10.x` patch, and recorded the evidence-based review of ten CodeQL cleartext-logging alerts. The alerts are false positives caused by a synthetic offline account response sharing a generic IPC result path with numeric guest/test diagnostics; none of the sinks logs account payloads, host credentials or network identities.
- Repository metadata: declared Rust 1.89 as the package MSRV, added canonical repository/homepage/readme metadata, explicitly disabled crates.io publication, and corrected the README footer to point packaged downloads at GitHub Releases.

## 0.10.0 — 2026-11-20 (released)

- Added: half-precision FP3-source (`FMADD`/`FMSUB`/`FNMADD`/`FNMSUB H`), vector `FMLAL`/`FMLSL`/`FMLAL2`/`FMLSL2`
  (FEAT_FHM), and vector `FCVTN`/`FCVTN2`/`FCVTL`/`FCVTL2` (`4H <-> 4S`) with `softfp::F16` and `FPCR.FZ16` (#469, #515).
  On native Apple M3 silicon (100,000 random fuzzer words, seed 1), executed words increased from 36,345 to 37,909
  (+1,564 words) with 0 mismatches and 0 FPSR flag differences across Interpreter, Tier-3, and Tier-4; `docs/verify/fp-edge/run.sh`
  passes 359,136/359,136 cases with 0 value or FPSR flag mismatches across all 9 FPCR modes (including `FZ16` not raising `IDC`).
- Added: `ounce.run.v1` exit-14 (`unhandled_svc`) telemetry fields `sm_service` and `cmif_cmd_id` (#475, #513), tracking
  the last requested `sm:` service name / CMIF command ID and unimplemented HIPC `(iface, cmd)` in `IpcManager` and
  surfacing them in `ounce.run.v1` and stop diagnostics, pinned by `tests/contract/run-v1-keys.json` and `tests/contract_v1.rs`.
- Added: metadata-only `ounce.repro.v1` regression corpus (#472, #513): 10 JSON manifests in `tests/repro/` (zero binaries)
  covering `audren`, `deko3d`, `gpu`, `hello`, `input`, `input_multi`, `nvdrv`, `romfs`, `services`, and `threads`, verified
  deterministically in CI by `tests/repro_corpus.rs`.
- Added: 6 additional first-party deterministic static C workloads (`elf-graphs`, `elf-dp`, `elf-geometry`, `elf-compress`,
  `elf-automata`, `elf-linalg`) bringing the Linux ARM64 ELF matrix from 45 to 51 harnesses (23 `elf-*`, achieving the 50+
  workload goal, #474, #510), plus a Tier-4 fallback test for scalar-SIMD fixed-point converts.
- Verified: native Apple M3 hardware agreement across all 199 FP workload ops (185,328 cases, 199/199 `identical` on Tier-3
  and Tier-4; `docs/verify/fp-workload/result-2026-11-19-apple-m3-199ops/summary.tsv`) and `fjcvtzs_nzcv.c` (62/62 rows across
  FPCR `0` and `FZ`); all 199 ops now gate CI in `docs/verify/fp-workload/gated-ops.txt` (#488, #509).

- Added: scalar-SIMD fixed-point converts `SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU` `Sd, Sn, #fbits` and `Dd, Dn, #fbits` (#469). They share the
  vector arithmetic (one lane converted, the rest of Vd zeroed), run in the interpreter (Tier-3 and Tier-4 fall back to it), and
  are covered by decode, behaviour and engine-agreement tests. The FP workload gains 12 ops for them and for the unsigned vector
  forms; they are reported, not gated, and have not been compared with hardware yet. Half-precision forms are still undecoded.
- Paper checks (#503): `docs/verify/papers/` reproduces published results as freestanding ARM64 programs run with `run-elf`.
  `philox/` (Salmon et al., SC'11) matches the authors' three known-answer vectors for Philox4x32-10 and passes a statistical
  smoke battery that fails Philox with 1 to 6 rounds (not the paper's BigCrush claim). `accurate-sum/` (Ogita, Rump, Oishi,
  2005) checks Theorem 3.4 and Propositions 4.5, 4.10 and 5.5 on 240 generated cases with an exact long-integer reference
  and reproduces Table 6.2 within 1.0 digit; its output is identical to a native x86-64 build, fused multiply-add included.
  Each has a manifest listing what is not checked. Run on x86-64 and Tier-3 only; not in CI. A guide for adding more is in
  `docs/verify/papers/README.md`.
- Docs: the crate description, README, `docs/DETAILS.md` and the site footer no longer say ounce-core loads only homebrew. It
  also runs static Linux ARM64 programs and open-source C programs, as the README results already showed. The roadmap line for
  the action pins (done in #501) was brought up to date.
- Added: `docs/verify/fp-workload/fjcvtzs_gate.sh` builds `fjcvtzs_nzcv.c`, runs it natively and requires `run-elf` on Tier-3 and
  Tier-4 to print the same 62 lines (result, NZCV, FPSR for 31 inputs at FZ 0 and 1), with a negative control; the `fp-workload`
  job runs it on the ARM64 runner, so FJCVTZS is now compared against silicon in CI as well as by hand. Run by hand on an Apple
  M-series Mac, it settled the Z flag of a denormal flushed by FZ.
- Changed: the six action refs that were unpinned (`actions/attest`, `softprops/action-gh-release`, `actions/configure-pages`,
  `actions/upload-pages-artifact`, `actions/deploy-pages`, `taiki-e/install-action`) are now pinned to the commit their tag
  points to, read with `git ls-remote`, and `PENDING` in `scripts/check_action_pins.py` is empty. Only the pins changed:
  release, pages and coverage workflows have still not run with them.
- Family check: `scripts/family_check.py` runs the same programs (default `tests/fixtures/nro`) through two or more Ounce
  tools and compares their `ounce.run.v1` reports. Five keys (`schema`, `stop_kind`, `exit_code`, `frames_presented`,
  `framebuffer_hash`) must agree or the check fails; other keys (`insns_executed`, the audio keys, `lr`, `sp`,
  `guest_exit_status`) are only reported. Run on 2026-11-19 with ounce-core and ounce-runtime both built from `main`, 11 of 11
  programs agree on every strict key and neither tool is missing an advisory key. `insns_executed` still differs: ounce-core
  counts 15 more on 10 programs and 1 fewer on `threads`; that is unexplained. The first run (2026-11-18, before
  ounce-runtime wrote `lr`, `sp`, `guest_exit_status` and the audio keys) showed the same 11 of 11 on the strict keys. Data and
  CLI only; no code is shared between the tools.
- Contract (#481, DRAFT, not a freeze): `docs/CONTRACT_V1.md` states the additive-only rule and lists what `ounce.run.v1`,
  `ounce.trace.v1`, the exit codes and the flags `--max-frames`, `--sdmc`, `--timeout`, `--json` are today, with the
  questions the owner must answer before anything is frozen. `tests/contract_v1.rs` and `tests/contract/*.json` pin the
  exact report and trace keys and JSON types, the `exit_code` for every reachable `stop_kind`, the process exit
  statuses, and the flags, by running the binary. Findings: `--timeout` and `--json` are not `run` flags in ounce-core,
  ounce-core does not define the proposed infrastructure meanings for exit codes `2-5` (its own status 2 is the usage error) and has no `ounce.repro.v1`, and `cpu_halted` (15) cannot be produced.
- CLI: `--max-frames N` and a repeatable `--press BUTTON@FRAME` (for example `PLUS@60`) let scripted runs
  exit cleanly and press buttons (#458).
- Fuzzer: `--word-mask` / `--word-value` targeted generation, with hardware evidence for FCADD, SQRDMLAH/SQRDMLSH,
  FCVTXN and half-precision FMOV (#457).
- Docs: one roadmap entry point for agents (#461); past handoffs moved under `docs/history/`.
- CI: a `lint` job fails on any rustc or clippy warning (default, `native-jit,nce` and `gpu-present` features, pinned
  toolchain), and an `msrv` job builds default features with Rust 1.89. The tree now has zero warnings.
- Fixed: guest debug output (`svcOutputDebugString`) on `run` / `run-nro` waited in stdout's buffer until the next
  newline, so a hung program's last partial line was lost when an outer timeout killed the run (#476). It is now
  flushed as it is written; `run-elf` already did this.
- CI: the whole-program FP workload (`docs/verify/fp-workload`, 48 ops x 8 FPCR modes, native vs `run-elf` Tier-3
  and Tier-4) runs on a Linux ARM64 runner for pull requests that touch the engines (#485). Any op that is not
  identical on both tiers fails it, and a deliberately edited reference must fail it too.
- `framebuffer_hash` for 3D frames (#486): `--deterministic` / `OUNCE_DETERMINISTIC=1` on `run` / `run-nro` now draws
  3D with the software rasterizer even in a GPU window, so every presented frame is hashed, with the same value a
  headless run reports. Only a `gpu-present` GPU window outside deterministic mode still reports `null`; the schema
  doc says so. Fixed: a `gpu-present` build whose GPU window failed to open sent 3D draws to a GPU that was not
  there, so frames were presented without them; the backend is now opened before that choice is made.
- Fixed: `run` / `run-nro` reported `insns_executed` without the instructions that ran in the slice that ended in a
  fault, so a program that faulted early reported 0 (and the interpreter and Tier-3 could not be compared). A fault
  now counts the instructions that completed before it. A new test faults the fourth instruction of a minimal NRO and
  expects 3 on every tier.
- Supply chain (#480): `release.yml` writes an SPDX 2.3 SBOM for each release target (`scripts/generate_sbom.py`: the
  crates reachable through normal and build dependencies for that target, with declared licenses, crates.io download
  locations and lockfile SHA-256 checksums). It also runs on a manual dry run, is uploaded with the archives and is
  listed in `SHA256SUMS`. Every workflow `uses:` is now pinned to a commit SHA, with `# version` comments for
  Dependabot, and `scripts/check_action_pins.py` fails on a tag or branch; six refs used only by release, pages and
  coverage workflows could not be pinned yet and are listed there by name. `dtolnay/rust-toolchain` steps now say
  `toolchain:` explicitly, which the action requires once pinned.
- Fixed: in `--deterministic` mode on `run` / `run-nro`, guest time advanced only inside system calls, so a thread
  asleep on a timeout never woke while another thread spun on a shared flag without making any; the run ended on the
  instruction budget. Each scheduler time slice (20,000 instructions) now also advances guest time by 1 ms, the same
  on every run and host. Found by review of #479; the 14 instruction budgets did not change.
- `run` / `run-nro` refuse an empty guest argument (exit 2, before the program starts). libnx drops an empty argv
  token even inside quotes, so the program used to see a smaller `argc` without any message. The `--help` text no
  longer says `--deterministic` leaves the homebrew clock alone.
- CI scripts: `insn_budgets.py` rejects a run-elf program that exits non-zero even though it stopped cleanly (its
  short run would pass as an improvement or be recorded as a baseline); the FP workload's `FP_WORKLOAD_OPS` rejects a
  name `--list` does not know and an empty host reference, instead of reporting two empty files as identical.
- `ounce.run.v1` gains `lr` and `sp` (#475, first part): the link register and stack pointer at the stop, set exactly
  when `pc` is, on `run`, `run-nro` and `run-elf`. With `pc` they locate a fault without a debugger: the `BL` that
  made the innermost call is at `lr - 4`. Additive. Symbolication (function names from DWARF/ELF) is not done: it
  needs a new dependency, which is left for the owner to decide.
- `ounce.run.v1` gains `audio_frames_mixed` and `audio_hash` (#478): the stereo frames of audio the guest mixed through
  `audout` or `audren`, and `fnv1a64:` of every sample. They are counted as audio is mixed, so `--present=headless`
  (no sound device) and a playing run report the same values, and a fixed program gives the same hash on every run,
  host and CPU tier. A program with no audio reports `0` and `null`. Additive; `run-elf` writes `0` and `null`.
  Tested against the audren fixture's documented waveform (2,640 frames, and 96,000 in `long` mode).
- CI: instruction budgets (#479). The Runtime job runs 14 committed NRO and ELF fixtures with `--deterministic` on the
  interpreter and Tier-3 and fails when `insns_executed` goes over its budget (baseline + 2%), the stop changes, the
  tiers disagree or a fixture was rebuilt; wall time is shown but never fails. Budgets live in
  `tests/insn-budgets.json` (`scripts/insn_budgets.py --update` records new ones); see `docs/INSN_BUDGETS.md`.
- Fixed: `--deterministic` / `OUNCE_DETERMINISTIC=1` on `run` / `run-nro` left the homebrew kernel on the host clock,
  so a guest that waited on time executed a different number of instructions from run to run (`input.nro` gave
  7,602 or 8,207). The kernel now uses the same fixed clock as the corpus runner: guest time advances per SVC and the
  date is fixed. Tested by `deterministic_runs_execute_the_same_instructions_while_waiting_on_time` (#479).
- CI: `ci-rerun-infra.yml` re-runs a second time when every job that failed the run was cancelled without ever
  reaching a runner, as macOS jobs were on two attempts of run 44144034971. At most two automatic re-runs. A real
  failure is never re-run, and after the first attempt neither is a job that started and was then cancelled.
  Tested by `scripts/test_ci_rerun_infra.py`.
- Docs: the stated minimum Rust version was wrong. The committed lockfile and code need Rust 1.89 for the default
  build (not 1.85); `gpu-present` needs 1.90 and `native-jit` 1.97.
- `run-elf` writes the `ounce.run.v1` report (`--report-json` / `OUNCE_REPORT_JSON`), with `stop_kind`, `pc`, `opcode`,
  `fault_addr` and `svc_id` (the Linux syscall number) filled in, and `silent_fallback` true when Tier-4 fell back. New
  additive field `guest_exit_status` carries the program's own exit status; `exit_code` stays the engine's. `--dump-regs`
  prints PC, X0, D0 and NZCV at the stop (#473). Tests now check the emitted fields and exit-code mapping against
  `docs/OUNCE_RUN_V1_SCHEMA.md`.
- Fixed: `run` / `run-nro` silently dropped every guest argument starting with `-`, including after `--` (#487).
  Everything after `--` now reaches the program unchanged; an unknown option before `--` exits 2 with the corrected
  command; `--gui` after `--` is the guest's, not a window request. `ounce-core run-nro --help` documents this.
- Fixed: `scripts/done.sh '#N'` found nothing on macOS, because `\b` in `git log -E --grep` is a GNU extension (#484).
- FP workload (`docs/verify/fp-workload/`): 151 more ops (199 total), the same 18 operand patterns x 8 FPCR values, one
  process per op: vector `.4s`/`.2d` arithmetic, FMLA/FMLS, compares, FRECPE/FRSQRTE, rounding, converts, FCVTN/FCVTL and
  reductions, plus the remaining scalar `FCVT*` forms, fixed-point converts, FJCVTZS and FCVTXN. The native ARM64
  host comparison has not been run locally (it runs in the `fp-workload` CI job, which gates only the original 48 ops); an informational Tier-3 versus qemu-user run
  on x86_64 found 147 of the 151 new ops (plus `fcvtzs.sw`, an original op) identical and 5 unimplemented
  (`FJCVTZS`, vector fixed-point `FCVTZS`/`SCVTF`) (#488).
- New instructions (#469): `FJCVTZS` (FEAT_JSCVT; truncate toward zero, wrap modulo 2^32, writes NZCV `0 Z 0 0`) and the
  vector fixed-point converts `SCVTF`/`UCVTF`/`FCVTZS`/`FCVTZU Vd.<2S|4S|2D>, Vn, #fbits`, the five ops the informational
  qemu run found stopping with exit 71. Unit tests use hand-derived expected values (saturation, NaN to 0, rounding,
  FPSR flags, FZ/RMode), a per-lane cross-check against the existing scalar fixed-point converts, and an interpreter vs
  Tier-3 vs Tier-4 agreement test. `run-elf --cpu=tier3` output for the five fp-workload ops is byte-identical to
  `qemu-aarch64` (informational, not hardware); the native ARM64 comparison has not been run. The scalar-SIMD fixed forms
  (`scvtf s0, s1, #n`) and half precision are still undecoded.
- Trace: `ounce.trace.v1`, a bounded step trace and first-divergence summary ([schema](docs/OUNCE_TRACE_V1_SCHEMA.md), #477).
  `OUNCE_TRACE_SUMMARY=<file>` makes `run` / `run-nro` write the first `OUNCE_TRACE_STEPS` (default 1024, max 65536)
  retired instructions (pc, opcode, changed registers); `ounce-core trace-diff <expected> <actual> [--window N] [--json out]`
  reports the first differing step, both values and the steps before it (exit 0 / 1 / 2). Registers only; no memory deltas
  recorded yet, and ounce-runtime does not implement the contract yet.
- Linux ARM64 ELF matrix: 17 new first-party, single-threaded, deterministic static musl workloads (`elf-*` harnesses
  in `docs/verify/elf-workloads/`: strings, sorts, hashes, bignum, printf, 64/128-bit integer math, in-memory file
  streams, allocator churn, floating point, word counts, codecs, a bytecode VM, puzzles, RNGs, calendar, control flow,
  trees) take the matrix from 28 to 45 harnesses toward the 50+ goal (#474, in progress). Each is original MIT source with
  a per-workload provenance entry; none is vendored or downloaded. Verified locally on x86-64 against host builds at
  O1/O2/O3_M1 on Tier-3, Tier-4 and `diverge`; not yet run on the native ARM64 CI job.

## 0.9.0 — 2026-11-16 (released)

Published as [v0.9.0](https://github.com/hffgzktbcc-blip/ounce-core/releases/tag/v0.9.0), tagged at `d3380a0`. The release-infrastructure
PRs are merged, and the Linux ARM64 ELF matrix passed on `main` at `9c22a53`
([run 43803024996](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/43803024996)).
The downloaded report records 28/28 harnesses and 76/76 optimization rows passing.
See [Q1 release readiness](docs/releases/v0.9.0.md) for the pre-tag
evidence record. The list below was drafted against `v0.8.2..9c22a53` and may not itemise every commit up to the
tag (for example #452 and #456); `git log v0.8.2..v0.9.0` is the full list.

### Added
- `run` and `run-nro` can write an `ounce.run.v1` JSON report with
  `--report-json <path>` or `--report-json=<path>`, or `OUNCE_REPORT_JSON`.
  Guest stdout stays on stdout. The file records schema, engine, version, tier,
  stop kind, exit code, PC, opcode, fault address, SVC id, break result,
  instructions executed, and an optional message (#439). `run-elf` does not
  write this file yet.
- `--audio=null` or `OUNCE_AUDIO=null` skips the host audio device even when a
  window is open. `--present=headless` already skipped it.
- `--deterministic` on `run-elf` uses a fixed guest clock. The same flag and
  `OUNCE_DETERMINISTIC=1` (or `true`) are accepted on every command. They do
  not switch the homebrew kernel clock; that path still follows the host clock
  unless a caller such as the corpus runner sets it itself.
- `scripts/run_linux_arm64_matrix.py` runs the Linux ELF harnesses from
  `docs/verify/differential.json` and writes one JSON report. CI job
  `linux-arm64-elf-matrix` on `ubuntu-24.04-arm` calls it (`differential.yml`,
  #440). `docs/verify/linux-elf/README.md` now calls `run-elf` bounded-verified
  for static musl AArch64 `ET_EXEC` programs.
- Family and education roadmaps under `docs/roadmap/` (#441, #443).

### Fixed
- `inspect` on a file that is not an NRO0 or NSO0 executable, or whose header
  does not load, prints the reason and exits 1. It used to report an unknown
  format and exit 0 (#385, #433). Inspecting a loose directory is unchanged.
- The software-keyboard applet returns a deterministic cancelled result instead
  of deadlocking in `swkbdShow` (#446); interactive text entry is not implemented.
- Scalar FMULX decoding (#445), FCVTXN/FCVTXN2 round-to-odd (#449), vector
  SQRDMLAH/SQRDMLSH (#450), FCADD (#451), and half-precision vector FMOV
  immediates (#444) now have interpreter coverage. These bounded changes do not
  establish general application compatibility.

### Release infrastructure
- The package declares MIT licensing and PR checks run `cargo-deny`.
- Release archives include Linux ARM64; Linux checksum generation covers the
  archives produced by all four release targets (#442).

### Known limits at release
- `silent_fallback` is always `false`. `frames_presented` and
  `framebuffer_hash` are not fields on ounce-core's report.
- Asking for Tier-4 without `native-jit` still runs Tier-3, and the report's
  `silent_fallback` field does not say so.
- This candidate does not publish or merge the synchronized family releases. The
  sibling version bumps and final-candidate CI remain separate publication steps.

## 0.8.2 — 2026-11-14 (released)

The tag commit only bumped the version and the notice-review hashes. The
changes below landed between v0.8.1 and that tag and were not listed here at
the time. This section is reconstructed from that git history for review.

### Added
- Static AArch64 Linux ELFs can be compared with `diverge`, and the ELF loader
  and decoder have a fuzzer (#430).
- Twelve measured ARM64 v0.2.0 conformance cases (#427).
- A multi-optimisation matrix and the high-star C programs yyjson,
  stb_truetype, and zstd (#434), with the README and community guide updated
  to match (#436, #437).
- The Growing Family section and banner in the README (#423, #424, #425).

### Fixed
- Tier-4 no longer treats `u64::MAX` as a sentinel in a way that collided with
  a real value (#391). Scalar NaN regression tests were added with that fix
  (#362, #431).
- Decoder accepts the LRCPC2 unscaled atomic loads and stores `LDAPUR` and
  `STLUR` (#426).
- FEAT_SHA3 SIMD bitwise instructions used by the Apple M1 xxHash build (#428).
- Guarded wasm3 Linux ELF reservations and faults (#429).

## 0.8.1 — 2026-11-13 (released)

### Removed
- The release workflow no longer builds or attaches a prebuilt Mac app (`ounce-core-macos-arm64-app.zip`). The app stays
  build-from-source. Releases carry the Linux, macOS and Windows command-line archives and `SHA256SUMS`.

### Fixed
- `run-nro` and `run` refuse a guest argument string over 62,855 bytes with a `[Loader Error]` and exit 1 before the
  program starts (#418). The string is the program path (`sdmc:/<file>`) and the guest arguments joined by spaces, so a
  longer path leaves less room for the guest arguments. Before, a longer string overwrote the program's first
  instruction. The limit is the 64 KiB between the homebrew config block and the NRO load address, less the 5 config
  entries and the 2,560 bytes of next-load buffers.

### Changed
- `--present=headless` (or `OUNCE_PRESENT=headless`) opens no host audio device, so a run on a machine with no audio output
  no longer prints ALSA or `[HostAudioSink]` errors to stderr (#419). Guest audio is discarded in that mode. The other
  modes (`auto`, `gpu`, `minifb`) still open the default output device as before. Documented in `docs/DETAILS.md` and
  `--help`.

## 0.8.0 — 2026-11-12 (released)

### Removed
- Key handling and encrypted-container support (NCA/XCI, `prod.keys` parsing). Ounce-core is homebrew-only; a CI guard
  (`scripts/check_legal_guardrails.sh`) rejects reintroducing it.

### Added
- The workbench and the Mac app check static AArch64 Linux ELF programs as well as `.nro` files; real-program runs are
  recorded under `docs/mac-app-real-programs/`.
- Contributor bots: welcome, claim and gentle-nudge workflows, plus `scripts/outside_activity.py` for drafting replies.

### Changed
- Report This Problem, Copy details and Help > Report a Problem now fill in every field the app knows: program name,
  size and SHA-256, the engine, what was compared and the expected output fingerprint, the stop reason (an unimplemented
  instruction keeps its word and address), the command to reproduce, and the OS, chip and Ounce Core version and commit.
  The issue form says nothing is sent until you press Submit and asks you to search open issues first. See
  `docs/WORKBENCH_UI.md`.
- The Mac app is one window, the workbench. The older launcher window is gone. The menu bar is File (Check a Program, Open
  Recent, Open Saved Results), View (with Advanced inside it) and Help (Report a Problem, Documentation). Run in a
  Window, Graphics Demo, Run Settings, SD Card Folder and the session log are under View > Advanced. Verify Against Host
  Reference is gone: the page's "Compare with the recorded reference" does it. A program can be dropped anywhere on the
  window or on the Dock icon. Clicked through on a Mac; see `docs/MAC_APP.md` for what was and was not seen.
- The workbench page follows the approved mockup: heading "Check whether a program behaves the same everywhere", verdicts
  "Results match / Results differ / Could not run this program", a chosen-program row with "Choose another", a progress
  state, and Save Report….
- Saved results and the app's results window use the same words as the page (this Mac, Results match) instead of
  "Tier-3 and Tier-4 agree".
- Dialogs and file panels in the app are sheets, so Quit is never blocked by one.

### Added
- FPSR cumulative exception flags (IOC, DZC, OFC, UFC, IXC, IDC) are set by FP arithmetic, conversions, FRINT*, compares and FMAX/FMIN in the interpreter and Tier-3, scalar and vector (`src/cpu/softfp.rs`, `Cpu::step`). FP arithmetic now always goes through the soft-float path, so interpreter FP is slower than before (not measured). Tier-4 compiled FP does not set the flags until the program first accesses FPSR; after that FP arithmetic and compares run in the interpreter. The fp-edge gate now compares flags (0 mismatches over 294,156 cases per engine against qemu-user; hardware left to CI). `tools/testfloat/gen_trace.py` emits flags, all four rounding modes, conversions, FRINT* and compares, with a CI job (`testfloat` in `fp-edge.yml`) that has not run yet.

## 0.7.0 — 2026-11-11 (released)

### Changed
- `ounce-core diverge` now traces Tier-3 and Tier-4 as well as the interpreter (one-instruction slices), reports a tier
  it could not run as NOT CHECKED, and adds `--engine`; the JSON report gains `engines` and `not_checked`.
- CI: notices and provenance records under `tests/fixtures/` no longer trigger the Rust jobs; a run that fails only
  because hosted-runner jobs were cancelled is re-run once (`ci-rerun-infra.yml`, never for a real failure); an
  advisory job builds the Mac app bundle and checks a program through the bundled runtime.
- A long-running soak workload joins the differential suite (`docs/verify/soak-harness`), byte-identical to the host
  on Tier-3 and Tier-4.

### Added
- `run-elf` answers `sched_getaffinity`; the pinned xxHash, cJSON and zlib harnesses run as static musl ELFs and match a host build on Tier-3 and Tier-4 (joining LZ4).
- TestFloat vectors for `fuzz-replay`; every committed `.nro` replayed on the host CPU (22k instructions, 0 disagreements).
- LodePNG joins the differential suite (`docs/verify/lodepng-harness`): 15 colour formats, all filter strategies, Adam7, deflate settings, corrupt files, zlib and the colour converter; byte-identical to the host on Tier-3 and Tier-4.
- stb_image joins the differential suite (`docs/verify/stb-image-harness`): generated PNG (all filters and depths), BMP and JPEG inputs plus corrupt files, with the NEON JPEG path active; byte-identical to the host on Tier-3 and Tier-4.
- heatshrink joins the differential suite (`docs/verify/heatshrink-harness`): 7 window/lookahead settings, chunked and byte-at-a-time streaming, malformed streams; byte-identical to the host on Tier-3 and Tier-4.
- tiny-AES-c joins the differential suite (`docs/verify/tiny-aes-harness`): NIST AES-128 ECB/CBC/CTR vectors plus generated buffers; byte-identical to the host on Tier-3 and Tier-4.
- QOI joins the differential suite (`docs/verify/qoi-harness`): 360 generated images encoded, decoded and fuzzed with malformed streams; byte-identical to the host on Tier-3 and Tier-4.
- QuickJS joins the differential suite (`docs/verify/quickjs-harness`): 46 scripts covering numbers, BigInt, Unicode, regexps, JSON, classes, generators, typed arrays and error paths; byte-identical to the host on Tier-3 and Tier-4 (about 95 s per engine).
- The workbench shows an "Instruction check" card when "Compare with this computer" is on (AArch64 hosts): how many sampled register-only instructions were replayed on this CPU and the first disagreement, if any. Same method and limits as `ounce-core diverge`.
- `ounce-core diverge <program.nro>` replays a sample of a program's register-only instructions on this machine's CPU and names the first one where Ounce-Core disagrees: program counter, opcode, register, both values. AArch64 hosts only. See `docs/DIVERGE.md` for what it does not cover.
- The Mac app now opens the workbench in its window (`tools/macos-launcher/Workbench.swift`, a `WKWebView` around the
  local `ounce-core ui` server, started from the bundled runtime). Opening an `.nro` or "Check a Program…" (⌘O) sends it
  to the workbench, emulator-only; the Mac reference stays a choice made in the page. The server exits when the app does
  (`ui --parent-pipe`). The earlier launcher window is still there under "Show Classic Launcher" and
  "Run in a Window (Classic)…".
- `ounce-core ui` is now a real local workbench, not a printout. It serves a page on 127.0.0.1 (random port,
  per-session key, Host/Origin checks, 64 MiB upload cap). Drop a homebrew `.nro` and it runs on Tier-3 and
  Tier-4 in separate processes, and, only if you turn on "Compare with this Mac" and confirm, on this Mac's CPU
  as the hardware reference. It compares how each run stopped, its exit code, every file written to `sdmc:/` and
  the guest's console text, names the first differing line, and says plainly that this is one run, not a proof.
  Results are saved under `~/Library/Application Support/Ounce Core/Checks` (macOS) or `~/.ounce-core/checks`.
  `site/lab.html` stays a scripted design preview.
- Scalar `FADDP Dd, Vn.2D` / `Sd, Vn.2S` and scalar `FMUL/FMLA/FMLS/FMULX` by element; `run-elf` answers `mremap` for anonymous mappings.
- Ten more programs run as static Linux ELFs and match host, qemu-user, Tier-3 and Tier-4: BLAKE3 (NEON), crypto-algorithms, FastLZ, tinf, jsmn, SHA3, picohttpparser, inih, CoreMark, KISS FFT; Monocypher, Lua, QuickJS, SQLite and four more existing harnesses now also run as ELFs. `verify_linux_elf.py --qemu` adds qemu-user as an independent reference. Summary and limits (wasm3 does not run as an ELF yet): `docs/verify/linux-elf/PROGRAMS.md`.
- `docs/verify/fp-edge` and `.github/workflows/fp-edge.yml`: a fixed 389,556-case floating-point edge corpus (NaNs, denormals,
  signed zeros, infinities, rounding modes, FZ/DN, conversions, FMA, min/max) run on real AArch64 hardware and replayed through
  the interpreter, Tier-3 and Tier-4, with raw per-case results kept as CI artifacts. `fuzz_host` now also builds on Linux
  AArch64; `fuzz-replay` accepts `TF <fpcr> ...` trace lines and `--results FILE`.
- `FMAXP`/`FMINP`/`FMAXNMP`/`FMINNMP` (vector, 2S/4S/2D), `FMAXV`/`FMINV`/`FMAXNMV`/`FMINNMV` (4S) and the scalar pairwise `FMAXP` family (`Sd, Vn.2S` / `Dd, Vn.2D`) are decoded and honour FPCR flush-to-zero and default-NaN like `FMAX`/`FMIN`; before they were undefined instructions. Unit tests also pin the `.2D` forms under FZ/DN. The half-precision (FEAT_FP16) forms are decoded too: `.4H`/`.8H` three-same and pairwise, `FMAXV` family on `.4H`/`.8H`, scalar pairwise `.2H` and scalar `FMAX/FMIN/FMAXNM/FMINNM Hd, Hn, Hm`; halves flush denormals under FPCR.FZ16 (not FZ) and honour DN. Checked only against the ARM pseudocode (unit tests), not replayed on hardware.

### Fixed
- FPCR rounding mode, flush-to-zero and default-NaN are now honoured by ordinary FP arithmetic (#363): scalar and vector `FADD/FSUB/FMUL/FDIV/FNMUL/FMULX/FABD`, `FMLA/FMLS` and `FMADD` family, `FSQRT`, `FRINT*`, `FCVT` single/double, `SCVTF/UCVTF/FCVTZ*` and FP compares, through a pure-integer soft-float (`src/cpu/softfp.rs`) used only when one of those FPCR fields is set. The fp-edge corpus shows 0 mismatches at all nine FPCR values against a qemu-user reference (was 36,941). The bounded corpus also passed on Linux Arm and Apple Silicon hardware in CI run 42971358680; see docs/verify/fp-edge/README.md for supported and unsupported case counts. Tier-4 defers to the interpreter while those FPCR fields are set. FPSR exception flags and half-precision arithmetic are still not modelled.
- `FMAX`/`FMIN`/`FMAXNM`/`FMINNM` now honour FPCR flush-to-zero and default-NaN (scalar and vector). Before, 1,208 of 4,800 replayed operand sets disagreed with the host CPU when either was set; now none do. Tier-4 no longer compiles scalar FMAX/FMIN natively so every engine takes the same path.
- `ounce-nce`'s arena test no longer fails when another test thread claims the address it just released.
- Workbench on Windows keeps checks under `%LOCALAPPDATA%\Ounce Core\Checks` (it used a temp folder) and opens the browser with `start`. On Linux/Windows the wording says "this computer"; a closed stdout no longer kills the server. The Mac launcher records Stop Session in the session log.
- `run`/`run-nro --cpu=tier3|tier4` (or `OUNCE_CPU`) now runs the guest on the selected block engine. Before, the
  flag was ignored for homebrew programs: every run used the one-instruction interpreter, so the "Tier-3" and
  "Tier-4" columns of the NRO differentials had not exercised those engines. With no flag the default path is
  unchanged. Measured on a 200-iteration mixed integer/float/heap workload: interpreter 52 s, Tier-3 36 s,
  Tier-4 16 s, output byte-identical to the host. All 15 differential harnesses still match on every engine.
- CLI help and profile banners print the crate version instead of a hardcoded `v0.3.0`.
- The qc-flag harness masks FPSR[31:28], which are RES0 without FEAT_AA32 (resolves #257).
- `LDPSW` now sign-extends both loaded words (it was decoded as a 32-bit `LDP`); this made Monocypher's X25519 differ on every engine.
- FP results that depended on the host CPU or ignored Arm NaN rules, found by the new FP edge-case experiment: vector
  `FADD/FSUB/FMUL/FDIV` (.4S/.2D) now pick the NaN operand like Arm (signalling first, quieted); invalid operations
  (inf-inf, 0*inf, 0/0, sqrt of a negative) return the positive default NaN on every host (x86 gave the negative one) in
  scalar and vector arithmetic, FNMUL, fused multiply-add and FSQRT; scalar `FRINT*` and `FSQRT` quiet signalling NaNs. Tier-4 scalar `FADD/FSUB/FMUL/FDIV/FNMUL` follow the same NaN rules on non-AArch64 hosts.

## 0.6.1 — 2026-11-09 (released)

### Fixed
- ASTC texture decoding: the bilinear weight `w00` underflowed in `u32` when
  `fs + ft > 16`, panicking debug builds (`compressed_formats_match_reference_vectors`).
- Tier-4: an instruction the lowerer rejects no longer leaves partially emitted IR in the
  block; the block is rolled back so the Tier-3 fallback sees no partial effect. Replaces a
  debug assertion that failed in `random_blocks_match_interpreter_and_tier3` and
  `random_linked_loops_match_interpreter_and_tier3` with `--features native-jit`.
- CI: `actions/setup-python` 5 → 7 and `actions/dependency-review-action` 4 → 5 (supersedes Dependabot #275 and #274).
- Default and `nce native-jit` builds are free of compiler warnings.

## 0.6.0 — 2026-11-09 (released)
Default CLI release for Linux x86-64, macOS arm64 and Windows x86-64. See
`docs/releases/v0.6.0-publication-proof.json` and the
[release page](https://github.com/hffgzktbcc-blip/ounce-core/releases/tag/v0.6.0).
