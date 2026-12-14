# Real crates' test suites under `run-elf`

**Twenty-four pure-Rust crates' own unit and integration tests pass under `ounce-core run-elf`, with the same per-test results as a native run: memchr, regex-syntax, bytes, smallvec, miniz_oxide, byteorder, bitflags, cfg-if, either, proc-macro2, triomphe, fnv, scopeguard, adler2, arrayvec, slab, crossbeam-utils, fixedbitset, percent-encoding, lru, indexmap, log, fastrand and heck.** All twenty-four ran together on native AArch64 Linux in [run 49144787432](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/49144787432) (see below). For the first five, an agent cross-compiled each crate's tests as static AArch64 Linux (musl) executables with `cargo test --no-run`, ran every test binary under `run-elf` on Tier-4, and compared each test's `ok`/`FAILED`/`ignored` line with the same tests built for the x86-64 host and run natively. Run on 29 Nov 2026; nothing was changed in Ounce-Core or in the crates to make them pass.

| Crate | Version | Test binaries | Tests passed under `run-elf` | Native | Differences |
|---|---|---|---|---|---|
| [memchr](https://crates.io/crates/memchr) | 2.8.3 | 1 | 112 / 112 | 142 / 142 (x86-64) | none: all 112 match `qemu-aarch64`, and the 83 shared with the x86-64 build match native |
| [regex-syntax](https://crates.io/crates/regex-syntax) | 0.8.12 | 1 | 149 / 149 | 149 / 149 | none |
| [bytes](https://crates.io/crates/bytes) | 1.12.2 | 14 | 1,080 / 1,080 | 1,080 / 1,080 | none |

Two more crates were run the same way and also match: [smallvec](https://crates.io/crates/smallvec) 1.16.6 (63/63) and [miniz_oxide](https://crates.io/crates/miniz_oxide) 0.9.1 (29/29). [byteorder](https://crates.io/crates/byteorder) 1.5.0 was added later on macOS ARM64 via `scripts/verify/crates.sh byteorder` and passed 680/680 tests identically to native (`rc=0`, `differences 0`). [bitflags](https://crates.io/crates/bitflags) 2.9.0 (48/48) and [cfg-if](https://crates.io/crates/cfg-if) 1.0.5 (2/2 lib + 1/1 `xcrate` integration) were added the same way on macOS ARM64 (`differences 0`). [either](https://crates.io/crates/either) 1.15.0 (7/7 lib tests) was added the same way on macOS ARM64 on 12 Dec 2026 (`rc=0`, `differences 0`, engine Tier-4). [proc-macro2](https://crates.io/crates/proc-macro2) 1.0.103 was added the same way on macOS ARM64 on 12 Dec 2026: 7 test binaries, 68/68 tests ok under `run-elf` and natively (`rc=0` on both sides for every binary, `differences 0`; 5 binaries on Tier-4, 2 on Tier-3, largest `engine=Tier-4 instructions=4,788,934 syscalls=892`). [triomphe](https://crates.io/crates/triomphe) 0.1.17 was added the same way on macOS ARM64: 1 test binary, 63/63 tests ok under `run-elf` and natively (`rc=0` on both sides, `differences 0`; the suite exercises `Arc`-style atomic refcounting). No test failed or was ignored on either side, no test was missing except memchr's architecture-specific ones (explained below), and no run hit an unsupported system call or instruction.

## Why the original five

All five are pure Rust. Their test suites need no network and no files outside the binary, and none needs a C compiler for its dev-dependencies. memchr, regex-syntax and bytes are among the most-downloaded crates on crates.io; much of the ecosystem depends on them directly or through `regex`, `tokio` and `hyper`. Each of those three exercises a different part of the emulator:

- **memchr** has hand-written AArch64 NEON search routines (`arch::aarch64::neon`) and builds its tests with `opt-level = 3`, so they run optimised SIMD code rather than debug code. Its `quickcheck` property tests drive them with thousands of random inputs.
- **regex-syntax** is a large, branchy parser with big Unicode tables and heavy allocation. Its single test binary runs about 11.5 billion guest instructions.
- **bytes** uses atomic reference counting, custom global allocators (`test_bytes_odd_alloc`, `test_bytes_vec_alloc`) and, in `test_bytes`, tests that start threads, which run on `run-elf`'s guest threads.

semver and ryu were tried first and dropped: their benchmark dev-dependency (`criterion`, through `alloca`) needs an AArch64 C compiler to build, which the crates' own test code does not.

## Results in detail

Every run printed libtest's `test result: ok` and ended with `run-elf`'s `engine=Tier-4` summary line, with no fallback to another engine. Each run's exit status was recorded except memchr's three shards, and every recorded status was 0, under `run-elf` and natively.

| Test binary | Tests | `run-elf` seconds | Guest instructions | System calls |
|---|---|---|---|---|
| memchr (lib), 3 shards | 112 | about 1,900 (longest shard) | 120,406,911,756 | 124,131 |
| regex-syntax (lib) | 149 | 246.8 | 11,521,918,990 | 5,171 |
| bytes (lib) | 4 | 0.6 | 305,172 | 129 |
| bytes `test_buf` | 876 | 8.8 | 77,270,997 | 18,147 |
| bytes `test_buf_mut` | 26 | 4.2 | 81,504,478 | 586 |
| bytes `test_bytes` | 123 | 245.6 | 10,184,043,020 | 132,275 |
| bytes `test_bytes_odd_alloc` | 8 | 0.8 | 460,993 | 220 |
| bytes `test_bytes_vec_alloc` | 4 | 0.7 | 9,654,691 | 130 |
| bytes `test_chain` | 15 | 1.0 | 575,756 | 339 |
| bytes `test_debug` | 1 | 0.5 | 286,345 | 73 |
| bytes `test_iter` | 2 | 0.3 | 139,833 | 88 |
| bytes `test_limit` | 8 | 1.3 | 518,146 | 206 |
| bytes `test_reader` | 3 | 0.3 | 154,941 | 109 |
| bytes `test_serde` | 0 | 0.2 | 98,692 | 48 |
| bytes `test_take` | 4 | 1.1 | 348,824 | 129 |
| bytes `test_writer` | 6 | 0.6 | 216,713 | 164 |
| smallvec (lib) | 63 | 5.5 | 16,328,584 | 1,335 |
| miniz_oxide (lib) | 29 | 3.6 | 12,059,306 | 733 |
| byteorder (lib, macOS ARM64 rerun) | 680 | — | — | — |
| bitflags (lib, macOS ARM64) | 48 | — | — | — |
| cfg-if (lib + `xcrate`, macOS ARM64) | 3 | — | — | — |
| either (lib, macOS ARM64) | 7 | — | 236,162 | 185 |
| proc-macro2 (7 binaries, macOS ARM64) | 68 | — | 4,788,934 (largest) | 892 (largest) |
| triomphe (lib, macOS ARM64) | 63 | — | — | — |

`test_serde` runs no tests in either build, because its tests need the crate's `serde` feature, which the default build leaves off.

memchr's suite needs about 17 seconds natively on one thread, so it was split into three `run-elf` runs that ran side by side: `-- arch::aarch64` (29 NEON tests, about 32 minutes, 69.5 billion instructions), `-- arch::all` (58 tests, about 19 minutes, 49.3 billion) and `-- --skip arch::` (the other 25 tests, 1.6 billion). Together they cover each of the 112 tests exactly once. On x86-64, memchr compiles 59 `arch::x86_64` tests instead of the 29 `arch::aarch64::neon` ones, so the native run has 142 tests and shares 83 names with the AArch64 build. The same AArch64 binary was therefore also run under `qemu-aarch64` (QEMU user mode, `--test-threads=1`): it passed 112/112, and every test's result under `run-elf` matches it.

### On a native AArch64 runner (29 Nov 2026)

The same five suites also ran on GitHub's `ubuntu-24.04-arm` runner with `scripts/verify/crates.sh`, dispatched from the `Differential verification` workflow with target `crates` on `main` at `7a0f2de` ([run 46267384156](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46267384156)). There the native side is AArch64 hardware running the same tests, NEON code included. All 18 test binaries matched: 1,433 tests passed under `run-elf` on Tier-4 and natively, with no differences and every exit status 0. memchr's 112 tests, including the 29 `arch::aarch64::neon` ones, all have a native twin on that runner. The run took 3,112 seconds, memchr included unsharded.

### Thirteen more crates (13 Dec 2026)

Versions and SHA-256 pins are in [`scripts/verify/crates.sh`](../scripts/verify/crates.sh). Counts are tests passed under `run-elf` on Tier-4, each with the same result natively. They were first run on macOS ARM64 (native side: macOS builds of the same tests), then on the Linux AArch64 runner (run 49144787432).

| Crate | Version | Tests passed |
|---|---|---|
| fnv | 1.0.7 | 1 |
| scopeguard | 1.2.0 | 8 |
| adler2 | 2.0.1 | 6 |
| arrayvec | 0.7.9 | 56 |
| slab | 0.4.12 | 47 |
| crossbeam-utils | 0.8.23 | 62 |
| fixedbitset | 0.5.9 | 65 |
| percent-encoding | 2.3.2 | 18 |
| lru | 0.19.2 | 72 |
| indexmap | 2.15.0 | 190 |
| log | 0.4.35 | 32 (1 more ignored on both sides) |
| fastrand | 2.5.0 | 32 |
| heck | 0.5.0 | 111 |

Two more were tried and are **not** on the list:

- **once_cell 1.21.4** fails 2 of its tests under `run-elf` that pass natively (macOS ARM64). `get_or_init_stress` starts 1,000 threads with Rust's default 2 MiB stacks; thread creation failed with `EAGAIN` after about 510, at `run-elf`'s [1 GiB `mmap` limit](LIMITS.md), and the run then reported a deadlock. With `RUST_MIN_STACK=65536` (`--inherit-env`) that test passes. `reentrant_init` starts a child process, which `run-elf` does not support (`ENOSYS`).
- **unicode-width 0.2.3**: `emoji_test_file` needs a data file the published crate does not ship, so it fails under `run-elf` and natively alike (35 passed, 1 failed on both).

## How to rerun it

To rerun these suites on a GitHub ARM64 runner, dispatch the `Differential verification` workflow with target `crates` (or `crate-smallvec` and so on for one); `scripts/verify/crates.sh` does the steps below and compares each test's result with a native run.

The runs used Rust 1.97.0 on Linux x86-64 and an Ounce-Core binary built from `main` at commit `cee4bdd` (no file under `src/` or `crates/`, and not `Cargo.lock`, changed between that commit and the commit that added this page). Rust's `rust-lld` links the static executables, so no AArch64 C toolchain is needed.

```sh
rustup target add aarch64-unknown-linux-musl
cargo build --release --features native-jit          # in the ounce-core checkout

# Download a crate (here bytes 1.12.2), compare its SHA-256 with the table below, and unpack it.
curl -LO https://static.crates.io/crates/bytes/bytes-1.12.2.crate
sha256sum bytes-1.12.2.crate
tar xzf bytes-1.12.2.crate && cd bytes-1.12.2

# Static AArch64 test binaries, and native twins for the comparison.
RUSTFLAGS="-C linker=rust-lld -C target-feature=+crt-static -C relocation-model=static" \
  cargo test --locked --no-run --target aarch64-unknown-linux-musl --target-dir ../target-arm
cargo test --locked --no-run --target-dir ../target-native

# Run each test binary that cargo listed ("Executable ... (path)") under run-elf, then natively.
/path/to/ounce-core/target/release/ounce-core run-elf --deterministic --cpu=tier4 \
  --max-insns=1000000000000 ../target-arm/aarch64-unknown-linux-musl/debug/deps/test_buf-<hash>
../target-native/debug/deps/test_buf-<hash>
```

Each crate ships a `Cargo.lock`, so `--locked` builds the same dependency versions. The `.crate` files had these SHA-256 values:

| File | SHA-256 |
|---|---|
| memchr-2.8.3.crate | `cf8baf1c55e62ffcace7a9f06f4bd9cd3f0c4beb022d3b367256b91b87513d98` |
| regex-syntax-0.8.12.crate | `d902046e6a28a1e4c3cab97258a0ce11e994903f01c2d97a9447a0b3df85f4f6` |
| bytes-1.12.2.crate | `776dfebd015e2d8732c684a2c71003674ccb49457b539b9e82151ba38e96dd7c` |
| smallvec-1.16.6.crate | `3244542535d5de959d90ec55d1b5ff0fd2bb7b1310223907d5f11932847f7b59` |
| miniz_oxide-0.9.1.crate | `b63fbc4a50860e98e7b2aa7804ded1db5cbc3aff9193adaff57a6931bf7c4b4c` |
| byteorder-1.5.0.crate | `1fd0f2584146f6f2ef48085050886acf353beff7305ebd1ae69500e27c67f64b` |
| bitflags-2.9.0.crate | `5c8214115b7bf84099f1309324e63141d4c5d7cc26862f97a0a857dbefe165bd` |
| cfg-if-1.0.5.crate | `4e7648175b45a9a48536d676f68d918270699102aa8dab5496df06904c914600` |
| either-1.15.0.crate | `48c757948c5ede0e46177b7add2e67155f70e33c07fea8284df6576da70b3719` |

`--max-insns` must be raised: the default budget of 2 billion instructions stops memchr, regex-syntax and `test_bytes` before they finish. `run-elf` reports one CPU, so libtest runs one test at a time.

## What this does and does not show

- It covers each crate's unit and integration tests in the configuration above: default features, the `test` profile, Tier-4. Doc-tests are not included (`cargo test --no-run` does not build them), and the interpreter and Tier-3 were not run on every suite.
- In the first runs above, the native comparison runs x86-64 code, not AArch64 code; the run on the AArch64 runner compares with AArch64 hardware. Tests whose names exist only on one architecture (memchr's `arch::aarch64` and `arch::x86_64` modules) are compared with `qemu-aarch64` running the same AArch64 binary instead.
- Guest threads in `run-elf` take turns on one host thread, so a passing threaded test (bytes `test_bytes`) shows correct results under that scheduling, not under true parallelism. See [LIMITS](LIMITS.md).
- Passing these suites is evidence for these crates and versions only, not for arbitrary Rust programs.
