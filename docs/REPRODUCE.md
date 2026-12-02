# Independently rerun Ounce-Core's differential tests

**Use your own machine to check whether a recorded result reproduces.** This guide builds a pinned open-source C library harness twice, once for your host (the reference) and once as a static Linux ARM64 ELF, runs the ELF on Ounce-Core's engines, and compares the outputs byte for byte. You need no ARM64 hardware and no console SDK.

To check your own program instead, start with the [community verification guide](COMMUNITY_VERIFICATION_GUIDE.md). Read [the limits](LIMITS.md) first: a match only applies to the inputs tested.

## What you are reproducing

For each harness listed in `docs/verify/differential.json` (LZ4, xxHash, cJSON, zlib, BLAKE3, Lua, wasm3, Monocypher and others), [`scripts/verify_linux_elf.py`](../scripts/verify_linux_elf.py):

1. fetches the pinned upstream source (a git commit, or a tarball whose SHA-256 is checked);
2. compiles the shared C cases for your host. This is the **reference**;
3. compiles the same cases as a static AArch64 Linux ELF;
4. runs that ELF with `ounce-core run-elf` on each selected engine (`interpreter`, `tier3`, `tier4`);
5. compares each engine's output with the host output **byte for byte**. With `--qemu qemu-aarch64`, the same ELF also runs under `qemu-user` as an independent AArch64 reference.

These are the same commands the `Static Linux ELF` job of [`differential.yml`](../.github/workflows/differential.yml) runs on every pull request that changes `src/`.

## Prerequisites

- Linux, macOS or Windows, on any CPU.
- Rust (stable, via [rustup](https://rustup.rs)), `git` and `python3`.
- A host C compiler and an AArch64 Linux C compiler. The simplest pair is zig, which provides both: `python3 -m pip install ziglang==0.17.1` (the version CI uses).
- Optional: `qemu-aarch64` (`sudo apt-get install qemu-user` on Debian/Ubuntu) for the independent reference.
- Network access (upstream sources are downloaded and hash-checked).

## Steps

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core && cd ounce-core
git rev-parse HEAD                      # write this down; you will report it

cargo build --release --features native-jit

python3 scripts/verify_linux_elf.py --harness lz4 --work target/repro/lz4 \
  --engines interpreter tier3 tier4 \
  --host-cc 'python3 -m ziglang cc' --elf-cc 'python3 -m ziglang cc -target aarch64-linux-musl'
```

Useful options: `--harness NAME` picks another entry of `docs/verify/differential.json`; `--qemu qemu-aarch64` adds the independent reference; `--opt O2` (or `--opt-matrix O1,O2,O3_M1`) changes the optimization level; `--budget N` raises the instruction budget for large harnesses (CI uses `2000000000` for zlib); `--diverge` also runs `ounce-core diverge` on the built ELF. `--work` must be a new directory, so earlier evidence is never overwritten. Without `--features native-jit`, leave `tier4` out of `--engines`. `--engines native` (`run-elf --cpu=native`) needs an AArch64 Linux host and a `--features nce` build; it is compared on exit code and stdout only, and is recorded as skipped (never as a pass) on another host or for a program the native engine refuses.

## Reading the result

The script prints one JSON line with `failed` and the per-check results, and writes the full record (source and binary hashes, commands, stdout and stderr of every step) to `<work>/report.json`. A byte match with a failing exit status or an engine fallback is not a pass, and neither is a skipped check.

| Check | Meaning if it differs |
|---|---|
| an engine (`interpreter`, `tier3`, `tier4`) | An Ounce-Core engine disagrees with the reference. This is the finding the project exists to produce. |
| `qemu` | `qemu-user` disagrees with your host build. Either the harness is not portable between your host and AArch64 (some harnesses are marked to compare against `qemu` for that reason), or the toolchain differs. |

## Report your result

Open a [new issue](https://github.com/hffgzktbcc-blip/ounce-core/issues/new) using this template.

```
Host: (CPU, OS and version, `uname -m`)
Commit: (git rev-parse HEAD)
Compiler / Rust versions: (`python3 -m ziglang version`, `rustc --version`)
Command: (the exact verify_linux_elf.py command)
Result: failed: false / failed: true
Mismatches: (harness, engine, and the first differing line, if any)
report.json: (attach)
```

- **Reproduction confirmed:** every compared check matches on your host and none was skipped. Say so and attach `report.json`. A confirmed outside rerun is the evidence required to move a claim to *independently reproduced* (see [LIMITS.md](LIMITS.md#maturity-labels-and-where-each-claim-sits)); a maintainer will update the label, not you.
- **Mismatch:** open an issue with the template above and the differing lines from `report.json`. A mismatch is a useful result, not a failed run.
- **Could not run:** report the failing step. A missing prerequisite is documentation we should fix.
