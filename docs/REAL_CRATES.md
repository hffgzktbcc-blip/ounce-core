# Real crates' test suites under `run-elf`

**Thirty-nine popular pure-Rust crates' own unit and integration tests pass under `ounce-core run-elf`, with the same per-test results as a native run: memchr, regex-syntax, bytes, smallvec, miniz_oxide, byteorder, bitflags, cfg-if, either, proc-macro2, triomphe, percent-encoding, adler2, rustc-hash, arrayvec, slab, fixedbitset, scopeguard, bytemuck, siphasher, rustc-demangle, bit-vec, bit-set, bumpalo, aho-corasick, fastrand, bytecount, hashbrown, indexmap, crossbeam-utils, num-traits, num-integer, unicode-segmentation, log, ipnet, heapless, parking_lot, once_cell and crossbeam-channel.** An agent cross-compiled each crate's tests as static AArch64 Linux (musl) executables with `cargo test --no-run`, ran every test binary under `run-elf` on Tier-4, and compared each test's `ok`/`FAILED`/`ignored` line with the same tests built for the host and run natively (the first batch ran on 29 Nov 2026; the twelve new crates ran on 24 Dec 2026 on `x86_64` Linux against both native `x86_64` and `qemu-aarch64` 8.2.2; thirteen more ran on 28 Dec 2026 on a native AArch64 runner; `once_cell` and `crossbeam-channel`, added last, ran on 29 Dec 2026 on `x86_64` Linux and on a native AArch64 runner). No crate was changed to make its tests pass. Ounce-Core was changed for two: `once_cell`'s 1,000 threads did not fit under the 1 GiB `mmap` limit, so `run-elf` now allocates private anonymous memory when it is first written and lets a process map 16 GiB; `crossbeam-channel` needed two fixes in it (below).

| Crate | Version | Test binaries | Tests passed under `run-elf` | Native | Differences |
|---|---|---|---|---|---|
| [memchr](https://crates.io/crates/memchr) | 2.8.3 | 1 | 112 / 112 | 142 / 142 (x86-64) | none: all 112 match `qemu-aarch64`, and the 83 shared with the x86-64 build match native |
| [regex-syntax](https://crates.io/crates/regex-syntax) | 0.8.12 | 1 | 149 / 149 | 149 / 149 | none |
| [bytes](https://crates.io/crates/bytes) | 1.12.2 | 14 | 1,080 / 1,080 | 1,080 / 1,080 | none |

Two more crates were run the same way and also match: [smallvec](https://crates.io/crates/smallvec) 1.16.6 (63/63) and [miniz_oxide](https://crates.io/crates/miniz_oxide) 0.9.1 (29/29). [byteorder](https://crates.io/crates/byteorder) 1.5.0 was added later on macOS ARM64 via `scripts/verify/crates.sh byteorder` and passed 680/680 tests identically to native (`rc=0`, `differences 0`). [bitflags](https://crates.io/crates/bitflags) 2.9.0 (48/48) and [cfg-if](https://crates.io/crates/cfg-if) 1.0.5 (2/2 lib + 1/1 `xcrate` integration) were added the same way on macOS ARM64 (`differences 0`). [either](https://crates.io/crates/either) 1.15.0 (7/7 lib tests) was added the same way on macOS ARM64 on 12 Dec 2026 (`rc=0`, `differences 0`, engine Tier-4). [proc-macro2](https://crates.io/crates/proc-macro2) 1.0.103 was added the same way on macOS ARM64 on 12 Dec 2026: 7 test binaries, 68/68 tests ok under `run-elf` and natively (`rc=0` on both sides for every binary, `differences 0`; 5 binaries on Tier-4, 2 on Tier-3, largest `engine=Tier-4 instructions=4,788,934 syscalls=892`). [triomphe](https://crates.io/crates/triomphe) 0.1.17 was added the same way on macOS ARM64: 1 test binary, 63/63 tests ok under `run-elf` and natively (`rc=0` on both sides, `differences 0`; the suite exercises `Arc`-style atomic refcounting). [percent-encoding](https://crates.io/crates/percent-encoding) 2.3.2 was added the same way on macOS ARM64 on 14 Dec 2026 (`differences 0`, engine Tier-4): 1 test binary, 18/18 tests ok under `run-elf` and natively (`rc=0` on both sides; `engine=Tier-4 instructions=1,170,080 syscalls=402`). On 24 Dec 2026 twelve more crates were verified on `x86_64` Linux (Rust 1.99.0, `run-elf --deterministic --cpu=tier4` built with `--features native-jit`) against both native `x86_64` and `qemu-aarch64` 8.2.2 (all `rc=0`, `differences 0`): [adler2](https://crates.io/crates/adler2) 2.0.1 (1 bin, 6/6), [rustc-hash](https://crates.io/crates/rustc-hash) 2.1.5 (1 bin, 7/7), [arrayvec](https://crates.io/crates/arrayvec) 0.7.9 (4 bins, 56/56), [slab](https://crates.io/crates/slab) 0.4.12 (3 bins, 47/47), [fixedbitset](https://crates.io/crates/fixedbitset) 0.5.9 (2 bins, 65/65), [scopeguard](https://crates.io/crates/scopeguard) 1.2.0 (1 bin, 8/8), [bytemuck](https://crates.io/crates/bytemuck) 1.25.2 (10 bins, 33/33), [siphasher](https://crates.io/crates/siphasher) 1.0.5 (1 bin, 13/13), [rustc-demangle](https://crates.io/crates/rustc-demangle) 0.1.28 (1 bin, 58/58), [bit-vec](https://crates.io/crates/bit-vec) 0.10.2 (1 bin, 61/61), [bit-set](https://crates.io/crates/bit-set) 0.11.1 (3 bins, 24/24) and [bumpalo](https://crates.io/crates/bumpalo) 3.20.4 (1 bin, 5/5) — 383 tests across 29 test binaries. Dropped from this pass: `once_cell` 1.21.4 (`it` test binary exited 73 with 682 threads waiting in futex — kept out as a visible follow-up, not skipped), `crc32fast` 1.5.6 (`cc-rs` wanted `aarch64-linux-musl-gcc`), `base64` 0.23.1 / `fastrand` 2.5.0 / `bytecount` 0.6.9 (timed out within 60–120 s on `x86_64`), `unicode-ident` 1.0.27 / `tinyvec` 1.13.3 (AArch64 dev-dep build failed), `hex` / `fnv` / `strsim` (no shipped `Cargo.lock`), and `equivalent` / `foldhash` / `form_urlencoded` (0 default tests). itoa 1.0.19 and pin-project-lite 0.2.19 were tried earlier and dropped: their benchmark/compile-fail test dev-dependencies need an AArch64 C compiler or trybuild, which the crates' own test code does not. No test failed on either side for any crate listed up to there, the only ignored tests are ones the crates mark so (on both sides), no test was missing except memchr's architecture-specific ones (explained below), and no run hit an unsupported system call or instruction.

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
| percent-encoding (lib, macOS ARM64) | 18 | — | 1,170,080 | 402 |
| adler2 (lib, Linux x86-64) | 6 | — | 776,034,627 | 170 |
| rustc-hash (lib, Linux x86-64) | 7 | — | 557,387 | 183 |
| arrayvec (4 binaries, Linux x86-64) | 56 | — | 1,659,577,424 (largest) | 1,104 (largest) |
| slab (3 binaries, Linux x86-64) | 47 | — | 2,314,987 (largest) | 967 (largest) |
| fixedbitset (2 binaries, Linux x86-64) | 65 | — | 591,965,286 (largest) | 1,707 (largest) |
| scopeguard (lib, Linux x86-64) | 8 | — | 434,354 | 204 |
| bytemuck (10 binaries, Linux x86-64) | 33 | — | 1,732,107 (largest) | 292 (largest) |
| siphasher (lib, Linux x86-64) | 13 | — | 1,557,204 | 297 |
| rustc-demangle (lib, Linux x86-64) | 58 | — | 649,819,211 | 1,242 |
| bit-vec (lib, Linux x86-64) | 61 | — | 245,179,984 | 1,221 |
| bit-set (3 binaries, Linux x86-64) | 24 | — | 9,531,802 (largest) | 524 (largest) |
| bumpalo (lib, Linux x86-64) | 5 | — | 234,178 | 149 |

`test_serde` runs no tests in either build, because its tests need the crate's `serde` feature, which the default build leaves off.

memchr's suite needs about 17 seconds natively on one thread, so it was split into three `run-elf` runs that ran side by side: `-- arch::aarch64` (29 NEON tests, about 32 minutes, 69.5 billion instructions), `-- arch::all` (58 tests, about 19 minutes, 49.3 billion) and `-- --skip arch::` (the other 25 tests, 1.6 billion). Together they cover each of the 112 tests exactly once. On x86-64, memchr compiles 59 `arch::x86_64` tests instead of the 29 `arch::aarch64::neon` ones, so the native run has 142 tests and shares 83 names with the AArch64 build. The same AArch64 binary was therefore also run under `qemu-aarch64` (QEMU user mode, `--test-threads=1`): it passed 112/112, and every test's result under `run-elf` matches it.

### On a native AArch64 runner (29 Nov 2026)

The same five suites also ran on GitHub's `ubuntu-24.04-arm` runner with `scripts/verify/crates.sh`, dispatched from the `Differential verification` workflow with target `crates` on `main` at `7a0f2de` ([run 46267384156](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/46267384156)). There the native side is AArch64 hardware running the same tests, NEON code included. All 18 test binaries matched: 1,433 tests passed under `run-elf` on Tier-4 and natively, with no differences and every exit status 0. memchr's 112 tests, including the 29 `arch::aarch64::neon` ones, all have a native twin on that runner. The run took 3,112 seconds, memchr included unsharded.

### All twenty-four crates on a native AArch64 runner (24 Dec 2026)

All twenty-four crates ran on `ubuntu-24.04-arm` with `scripts/verify/crates.sh` and Rust 1.99.0, dispatched from the `Differential verification` workflow with target `crates` at `0744a5a` ([run 51615495282](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/51615495282)). All 61 test binaries matched: 2,703 tests passed under `run-elf` and 2,703 natively, with no differences and every exit status 0.

### All thirty-seven crates on a native AArch64 runner (28 Dec 2026)

All thirty-seven crates ran on `ubuntu-24.04-arm` (Neoverse-N2) with `scripts/verify/crates.sh` and Rust 1.99.0, dispatched from the `Differential verification` workflow with target `crates` at `47920ad` ([run 52201796170](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52201796170)). All 106 test binaries matched: 4,071 tests passed under `run-elf` on Tier-4 and 4,071 natively, with no differences and every exit status 0; 5 tests that the crates mark ignored (4 in proc-macro2, 1 in log) were ignored on both sides. The run took 95 minutes. It is from before the 29 Dec change to when `run-elf` allocates guest memory. The thirteen crates added here:

| Crate | Version | Test binaries | Tests passed under `run-elf` | Native (AArch64) | Differences |
|---|---|---|---|---|---|
| [aho-corasick](https://crates.io/crates/aho-corasick) | 1.1.5 | 1 | 150 / 150 | 150 / 150 | none |
| [fastrand](https://crates.io/crates/fastrand) | 2.5.0 | 3 | 32 / 32 | 32 / 32 | none |
| [bytecount](https://crates.io/crates/bytecount) | 0.6.9 | 2 | 11 / 11 | 11 / 11 | none |
| [hashbrown](https://crates.io/crates/hashbrown) | 0.17.2 | 7 | 115 / 115 | 115 / 115 | none |
| [indexmap](https://crates.io/crates/indexmap) | 2.15.0 | 5 | 190 / 190 | 190 / 190 | none |
| [crossbeam-utils](https://crates.io/crates/crossbeam-utils) | 0.8.23 | 7 | 62 / 62 | 62 / 62 | none |
| [num-traits](https://crates.io/crates/num-traits) | 0.2.19 | 2 | 67 / 67 | 67 / 67 | none |
| [num-integer](https://crates.io/crates/num-integer) | 0.1.47 | 3 | 262 / 262 | 262 / 262 | none |
| [unicode-segmentation](https://crates.io/crates/unicode-segmentation) | 1.14.0 | 2 | 40 / 40 | 40 / 40 | none |
| [log](https://crates.io/crates/log) | 0.4.35 | 3 | 32 / 32 | 32 / 32 | none |
| [ipnet](https://crates.io/crates/ipnet) | 2.12.3 | 4 | 36 / 36 | 36 / 36 | none |
| [heapless](https://crates.io/crates/heapless) | 0.9.4 | 3 | 271 / 271 | 271 / 271 | none |
| [parking_lot](https://crates.io/crates/parking_lot) | 0.13.0 | 3 | 100 / 100 | 100 / 100 | none |

`fastrand` and `bytecount` were left out on 24 Dec for running past 60-120 s; they finish with a longer limit. Left out this time:

- `once_cell` 1.21.4: its `it` test binary exited 73, at the 1 GiB `mmap` limit of the time (added on 29 Dec, below).
- `unicode-width` 0.2.3: one of its own tests fails natively as well as under `run-elf`.
- `itertools` 0.16.0: three of its test targets do not build for AArch64 with `rust-lld` here.
- `semver` 1.0.28: its benchmark dev-dependency still needs an AArch64 C compiler.
- `base64` 0.23.1: did not finish within an hour.
- `httparse` 1.10.1: building and running its two test binaries took 42 minutes. The only tests that differed from an x86-64 native run are in its per-architecture SIMD modules.
- `crossbeam-channel` 0.5.17: its `golang` test binary did not finish, because a `ret` ended a guest thread's turn early on Tier-4 ([#1731](https://github.com/hffgzktbcc-blip/ounce-core/pull/1731) fixed that in v1.3.0; the crate joined the list afterwards, below).

### crossbeam-channel (29 Dec 2026)

[crossbeam-channel](https://crates.io/crates/crossbeam-channel) 0.5.17 ran with `scripts/verify/crates.sh crossbeam-channel` and Rust 1.99.0 on `x86_64` Linux, against the same tests built for that host: 15 test binaries, 391 tests passed under `run-elf` on Tier-4 and 391 natively, with no differences and every exit status 0. It also ran on `ubuntu-24.04-arm` (Neoverse-N2) on 29 Dec, with target `crate-crossbeam-channel` at `9ac705b` ([run 52533149320](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52533149320)): 391 passed under `run-elf` on Tier-4 and 391 natively, with no differences. It needed two fixes in Ounce-Core: the one in v1.3.0 above, and one for its `select_macro` test `loop_try`, where threads that kept taking a futex lock again shut the waiter out, so the test did not finish ([LIMITS](LIMITS.md#threads-are-scheduled-not-parallel)).

### once_cell (29 Dec 2026)

`once_cell` 1.21.4 ran with `scripts/verify/crates.sh once_cell` and Rust 1.99.0 on a Linux x86-64 host, against the same tests built for that host. Both test binaries matched, with every exit status 0:

| Crate | Version | Test binaries | Tests passed under `run-elf` | Native (x86-64) | Differences |
|---|---|---|---|---|---|
| [once_cell](https://crates.io/crates/once_cell) | 1.21.4 | 2 | 75 / 75 | 75 / 75 | none |

It also ran on `ubuntu-24.04-arm` (Neoverse-N2) on 29 Dec, with target `crate-once_cell` at `d64c0ff` ([run 52527734721](https://github.com/hffgzktbcc-blip/ounce-core/actions/runs/52527734721)): 75 passed under `run-elf` on Tier-4 and 75 natively, with no differences.

Its `get_or_init_stress` test starts 1,000 threads with the default 2 MiB stacks, which works because `run-elf` allocates guest memory only when it is written. Its `reentrant_init` test starts an example program built beside the test binary, so the script passes `--root` for this crate.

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
| percent-encoding-2.3.2.crate | `9b4f627cb1b25917193a259e49bdad08f671f8d9708acfd5fe0a8c1455d87220` |
| adler2-2.0.1.crate | `320119579fcad9c21884f5c4861d16174d0e06250625266f50fe6898340abefa` |
| rustc-hash-2.1.5.crate | `2af34bff64b5830c0d8e220b4e63492bc310b6abc7a97cd7dd4e28899b98ffbf` |
| arrayvec-0.7.9.crate | `47a64a0fd06e123e9e3cf3ad01432af17dcab8185e8023edcf184fe696f9675d` |
| slab-0.4.12.crate | `0c790de23124f9ab44544d7ac05d60440adc586479ce501c1d6d7da3cd8c9cf5` |
| fixedbitset-0.5.9.crate | `5905ec755cc8386d7928353e4d356d2be3e89e81e5ca01fe630a1ca4d08dc175` |
| scopeguard-1.2.0.crate | `94143f37725109f92c262ed2cf5e59bce7498c01bcc1502d7b9afe439a4e9f49` |
| bytemuck-1.25.2.crate | `95832e849adfb21180ccb6826a99da14e5d266ae5c2e668e1602cf234f153797` |
| siphasher-1.0.5.crate | `54b968a05db2b6e4775083dace666558c5ebb5fce602385006c48dfe8d68454e` |
| rustc-demangle-0.1.28.crate | `b74b56ffa8bb2830709a538c2cbcae9aa062db0d2a42563bfb09bdaae44020eb` |
| bit-vec-0.10.2.crate | `72503af1e72be411d74ca45cd6b309878fcb35354e252fc2a3a8bda3a97082a0` |
| bit-set-0.11.1.crate | `56d87354e4229f54a44f7bf2435906a4656dba36026ab6eaca629a2c436a691c` |
| bumpalo-3.20.4.crate | `87a0cf66fd1eb2fb7b822cb78370d82303750809bc6ba855f3f58e517d3238db` |
| aho-corasick-1.1.5.crate | `c982642fa9e8606056828ee9a8505737230110bb1099153c79efe865c59d12ba` |
| fastrand-2.5.0.crate | `da7c62ceae207dd37ea5b845da6a0696c799f85e97da1ab5b7910be3c1c80223` |
| bytecount-0.6.9.crate | `175812e0be2bccb6abe50bb8d566126198344f707e304f45c648fd8f2cc0365e` |
| hashbrown-0.17.2.crate | `735eaa21a6a5ffb2e84362faaeb90c05ba8e19797ca30428478cb6ea3a4921bc` |
| indexmap-2.15.0.crate | `79f7d9f3c5adb32b20c91a75e49ba642d67cf8a0c3df7432e685f2bfefa14b78` |
| crossbeam-utils-0.8.23.crate | `a31eee39dddec8330830986fcd7625edb5a24ec90ea038215273bbc3adb08ac6` |
| num-traits-0.2.19.crate | `071dfc062690e90b734c0b2273ce72ad0ffa95f0c74596bc250dcfd960262841` |
| num-integer-0.1.47.crate | `7ce2d95d4b3734dc35aa2f45e1aa22cd416814592a4f9d9205e11affd5b8e10b` |
| unicode-segmentation-1.14.0.crate | `8d309bcbf7a8c8c9b320728bfe9b8c49c0f177e26fd5bff47528db4cb7df8ddc` |
| log-0.4.35.crate | `5d15f86d12da44cd8d4ec3c73984537eb7f4cadcb9776a575a0a8a05ca11005c` |
| ipnet-2.12.3.crate | `007d6e6b91097094791302ccc6cd0588e0700ddac5c6829035bcd71eff4dc433` |
| heapless-0.9.4.crate | `411fdef4df93751117bd9ef8caa0e7f99c65dafec5bd84313eb8e2fdd75e32f2` |
| parking_lot-0.13.0.crate | `a9cf937ca4e1d0b7578784559063422fc39ae7c5a00f02471f2614d5486fd226` |
| once_cell-1.21.4.crate | `9f7c3e4beb33f85d45ae3e3a1792185706c8e16d043238c593331cc7cd313b50` |
| crossbeam-channel-0.5.17.crate | `98b0cc327b5bc766e7fda9c9260cc0fa81b43a8e240440422dff70788e3f9ef1` |

`--max-insns` must be raised: the default budget of 2 billion instructions stops memchr, regex-syntax and `test_bytes` before they finish. `run-elf` reports one CPU, so libtest runs one test at a time.

## What this does and does not show

- It covers each crate's unit and integration tests in the configuration above: default features, the `test` profile, Tier-4. Doc-tests are not included (`cargo test --no-run` does not build them), and the interpreter and Tier-3 were not run on every suite.
- In the first runs above, the native comparison runs x86-64 code, not AArch64 code; the run on the AArch64 runner compares with AArch64 hardware. Tests whose names exist only on one architecture (memchr's `arch::aarch64` and `arch::x86_64` modules) are compared with `qemu-aarch64` running the same AArch64 binary instead.
- Guest threads in `run-elf` take turns on one host thread, so a passing threaded test (bytes `test_bytes`) shows correct results under that scheduling, not under true parallelism. See [LIMITS](LIMITS.md).
- Passing these suites is evidence for these crates and versions only, not for arbitrary Rust programs.
