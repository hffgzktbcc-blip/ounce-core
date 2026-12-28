# Quick start

Run one Linux ARM64 program and, if you want a machine-readable result, write an
`ounce.run.v1` report. This is the short path. Limits are in
[LIMITS.md](LIMITS.md).

You need Rust 1.89 or newer (edition 2024). The default build needs no C system libraries.

## Verify your download

If downloading a prebuilt archive from [Releases](https://github.com/hffgzktbcc-blip/ounce-core/releases) instead of building from source, verify both its SHA-256 checksum and its GitHub build provenance before running it:

```sh
# Single-archive SHA-256 verification:
shasum -a 256 -c ounce-core-macos-arm64.tar.gz.sha256    # macOS
sha256sum -c ounce-core-linux-arm64.tar.gz.sha256        # Linux

# Combined checksums (checks available files, ignoring missing ones):
shasum -a 256 --ignore-missing -c SHA256SUMS             # macOS
sha256sum --ignore-missing -c SHA256SUMS                 # Linux
```

On Windows (PowerShell), compare the archive hash against its `.sha256` file:

```powershell
(Get-FileHash -Algorithm SHA256 ounce-core-windows-x86_64.zip).Hash.ToLower()
Get-Content ounce-core-windows-x86_64.zip.sha256
```

To cryptographically verify that a release archive was built by GitHub Actions from this repository (Sigstore / GitHub build provenance attestation):

```sh
gh attestation verify ounce-core-linux-arm64.tar.gz --repo hffgzktbcc-blip/ounce-core
```

Only the archives are attested. `SHA256SUMS` and the `.sha256` files are not, so a checksum match catches a truncated or corrupted download; the attestation is the check that binds the archive to this repository's release workflow.

From a checkout of this repository, one script runs both checks and prints `OK`, `MISMATCH` or `could-not-check` for each (exit 1 on a checksum mismatch, 3 if neither check could actually run):

```sh
scripts/verify-release.sh ounce-core-linux-arm64.tar.gz   # optional second argument: the tag
```

Prefer to build it yourself? Check out the same tag and build it; `rust-toolchain.toml` pins the compiler:

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core
cd ounce-core
git checkout v1.2.0
cargo build --release --locked                            # ./target/release/ounce-core
```

Every release also ships per-target SPDX 2.3 SBOMs (`ounce-core-<target>.spdx.json`) listing the exact Rust dependency graph.

## Install from crates.io, container, or source

From `v0.13.1` onward, Ounce-Core is published on [crates.io](https://crates.io/crates/ounce-core). Install from source with Cargo or fetch the prebuilt release binary for your platform (Linux x86-64 or arm64, macOS arm64, Windows x86-64, and from the release after v1.3.0 macOS x86-64 and Windows arm64) with [cargo-binstall](https://github.com/cargo-bins/cargo-binstall):

```sh
cargo install ounce-core                         # source build: Interpreter and Tier-3
cargo install ounce-core --features native-jit   # source build with Tier-4 (current stable Rust)
# or the prebuilt release binary, which includes Tier-4:
cargo binstall ounce-core
```

Or pull the Linux container (x86_64 and arm64) published to GitHub Container Registry with each tagged release:

```sh
docker run --rm -v "$PWD":/work -w /work \
  ghcr.io/hffgzktbcc-blip/ounce-core:latest \
  run-elf path/to/program.elf --report-json=-
```

```sh
git clone https://github.com/hffgzktbcc-blip/ounce-core.git
cd ounce-core
cargo build --release --locked
cargo run --release -- run-elf tests/linux-elf/bin/hello.elf
```

A clean run prints `hello from aarch64 linux`, then `[run-elf] engine=Tier-3 instructions=17 syscalls=2` on
stderr, and exits 0. The default engine is Tier-3. `--cpu=interpreter` is one instruction at a time.
Guest arguments go after `--`, for example `ounce-core run-elf tests/linux-elf/bin/args.elf -- --verbose x`; before `--`,
an unknown option is refused with exit status 2 rather than dropped (`ounce-core run-elf --help`).

`--sve-vl=256` (experimental, interpreter only) runs a program built with SVE at a 256-bit vector length instead of 128.
[LIMITS](LIMITS.md#partial-sve-not-implemented-full-sve-sve2-sme-and-mte) says what is and is not checked.
`--cpu=tier4` works in release downloads from v0.13.0 on. v0.12.0 downloads instead print "Not available: rebuild with `--features native-jit`; running Tier-3" and report `silent_fallback` true. Source builds without the feature refuse `--cpu=tier4` with exit status 2, so use `cargo build --release --features native-jit` there. On macOS the binary is ad-hoc signed by the linker with no hardened runtime, so Tier-4 needs no entitlement; if you re-sign it with `codesign --options runtime`, add `com.apple.security.cs.allow-jit`.
`--cpu=native` runs a static (or static-PIE) AArch64 Linux ELF on the host CPU. It works only in a build with `--features nce` (`cargo build --release --features nce`), on an AArch64 Linux or AArch64 macOS machine (on macOS, build with `-static-pie` or link above `0x100000000` so it clears `__PAGEZERO`), and other builds and hosts stop with exit status 72 and a diagnosis; they never run the program on another engine. Native runs report tier `nce` and no instruction count (`instructions=n/a`), and `run-elf` refuses `--root`, `--deterministic`, `--max-insns`, `--seed`, `--trace-syscalls`, `--dump-regs` and `OUNCE_TRACE_SUMMARY` with it (exit status 2). Synchronous `SIGILL`, `SIGBUS`, and guarded `SIGSEGV` faults reach guest handlers natively (matching the interpreter), and so do raised signals (but not a `BRK`'s `SIGTRAP`). It stops a program that makes no system call for 5 seconds. See [LIMITS](LIMITS.md#native-execution---cpunative).
An unknown `--cpu` or `OUNCE_CPU` value (`--cpu=interp3`) is a usage error: exit status 2, with the valid names listed. Every command accepts
the same names and aliases: `interpreter` (`interp`, `tier1`), `tier3` (`3`), `tier4` (`4`), and `native` (`nce`), which only `run-elf` accepts, as above.
Check `silent_fallback` before you trust a comparison between engines.

## A JSON report

`--report-json` ships in v0.9.0 and later (added 14 Nov 2026, `#439`).

```sh
cargo run --release -- run-elf tests/linux-elf/bin/hello.elf --report-json=run.json
```

`run.json` is `ounce.run.v1` (pass `--report-json=-` to emit pure JSON to stdout while routing diagnostics to stderr). Guest text stays on stdout and is flushed as the
guest writes it (with `--report-json=-` the guest's stdout and stderr both go to stderr, so stdout is only the JSON), so a hung program's output shows before a timeout stops it. The same path can be
given as `OUNCE_REPORT_JSON`.

`--deterministic` fixes the guest clock rather than reading host wall-clock time. It makes tested
fixture runs repeatable, but it does **not** guarantee that every program follows the same
instruction path on every host. The deterministic realtime epoch is `1700000000.000000000`; the first
monotonic reading is `0.001000000`. The Linux virtual counter runs at 1 GHz and derives
from retired instructions in deterministic mode. Process and thread CPU-time clocks use
the same deterministic instruction-time model. See [the exact clock and system-register
contract](LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute).

`ounce.run.v1` is **Stage 1 frozen** under the additive-only rule ([CONTRACT_V1.md](CONTRACT_V1.md)): existing keys and `stop_kind` -> `exit_code` mappings are stable, and the seven legacy Switch-only keys were removed.

Field list, stop kinds, and the limits of this report:
[OUNCE_RUN_V1_SCHEMA.md](OUNCE_RUN_V1_SCHEMA.md).

## See a real wrong-answer bug

The [Lua floating-point case study](community/LUA_FP_BUG_WALKTHROUGH.md) explains how a
program returned an incorrect answer even though Ounce-Core's engines initially
agreed. It shows the dated evidence and a correctly flagged optional rerun.

## A Linux ELF

```sh
cargo run --release -- run-elf path/to/program.elf --cpu=tier3 --deterministic
```

That runner loads static, static-PIE and (with `--root=DIR` holding the interpreter and libraries) dynamically linked musl AArch64 programs. See
[verify/linux-elf/README.md](verify/linux-elf/README.md) and [LIMITS](LIMITS.md#known-gaps-in-what-the-linux-elf-runner-and-cpu-models-execute). Put the ELF after `--` to pass it
guest arguments without host option parsing: `ounce-core run-elf -- program.elf arg1 arg2`.
Guest file descriptor 0 is at end-of-file unless you pass `--stdin` (read the host's stdin) or
`--stdin=<path>` (read a file); input over 64 MiB ends `run-elf` with exit status 2. `getrandom` returns host-entropy
bytes that vary between runs, or a fixed reproducible stream with `--deterministic`.

## `cargo test` for aarch64 Linux (musl) through Ounce-Core

Install the target once (`rustup target add aarch64-unknown-linux-musl`), put `ounce-core` on your
`PATH`, and run this in your crate (no config file to write, same command on Linux and macOS):

```sh
ounce-core cargo-test                   # cargo test, every test binary runs under ounce-core
ounce-core cargo-test --lib -- --nocapture   # arguments after the options go to cargo test
ounce-core cargo-test --budget=5_000_000_000 --cpu=tier3
```

`cargo-test` runs `cargo test --target aarch64-unknown-linux-musl` and passes the runner
(`ounce-core run-elf --deterministic --max-insns=N --root=/ --inherit-env --host-cwd --`), the
`rust-lld` linker and static rustflags (`-C target-feature=+crt-static -C relocation-model=static`)
as `--config` overrides, so it writes nothing to your project. Each test binary gets 2_000_000_000
instructions (the same default as `run-elf`); for a larger suite pass `--budget N` or `--max-insns=N`.
`--budgets FILE` (an insn-budgets JSON file, schema `ounce.insn-budgets.v1`) first runs each listed
`run-elf` workload under every listed tier with its stored budget and fails the run when a workload
exceeds its budget, stops non-cleanly, or the tiers disagree on the instruction count.
A test that runs out stops with exit status 73 and an `instruction budget ... exhausted` line. Tests see your environment (with `TMPDIR=/tmp`) and start in
your crate's folder, which the guest reads through `--root=/`. Limits: the guest's `/tmp` and
`/var/tmp` are private scratch, so on Linux, for a crate that lives under either, each test binary stops
before it starts with a `--host-cwd` error (move the crate elsewhere), and the tests cannot write outside
those two directories. If `RUSTFLAGS` is set, cargo ignores the rustflags above and `cargo-test` warns. Doc-tests run on the host, not under ounce-core.

Manual setup, if you want the runner in your own `.cargo/config.toml`:

```toml
[target.aarch64-unknown-linux-musl]
runner = "ounce-core run-elf --"
```

On macOS the default flags fail to link (Apple's linker does not understand the GNU options
rustc passes). Link with `rust-lld` and a static, non-PIE layout (the tested setup):

```sh
RUSTFLAGS="-C linker=rust-lld -C target-feature=+crt-static -C relocation-model=static" \
  cargo test --target aarch64-unknown-linux-musl
```

`--test-threads=1` is not required: libtest spawns its test threads as guest threads, which ounce-core schedules one at a time on one host thread (`--test-threads=1` continues to work). `sched_getaffinity`, `sched_setaffinity`, and `getcpu` complete honest 1-CPU scheduling. The result below is from a three-test library crate on an Apple M3 Mac (Rust 1.98, `ounce-core` built from `main` on Tier-3):

```text
running 3 tests
test tests::adds ... ok
test tests::formats_floats ... ok
test tests::sums_a_vec ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

[run-elf] engine=Tier-3 instructions=164740 syscalls=74
```

This shows that small test binaries run; it does not show that every crate's tests do. That run
predates guest threads, when libtest fell back to running tests inline. Tests that spawn threads
now run them as guest threads; tests that need unsupported instructions or system calls stop
with a diagnosis ([limits](LIMITS.md)).

## Debug with GDB

Start the run; it waits for a debugger on `127.0.0.1`:

```bash
ounce-core run-elf --gdb=1234 tests/linux-elf/bin/hello.elf
```

In a second terminal:

```bash
gdb-multiarch tests/linux-elf/bin/hello.elf -ex 'target remote 127.0.0.1:1234'
```

Then `break *$pc+8`, `continue`, `stepi`, `info registers`, `x/4i $pc` and `continue` to the exit. It runs on the
interpreter; [LIMITS.md](LIMITS.md#gdb-remote-debugging-run-elf---gdbport) lists what is not supported.

## Where the other tools live

`ounce-hb`, `ounce-runtime` and `Ounce-Spark` are archived on GitHub (checked 2026-11-24).
This repository does not build, download or recommend them; the Quick Start above needs only
`ounce-core`.
