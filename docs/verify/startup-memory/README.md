# Startup time and memory: ounce-core against a Docker arm64 container

Recorded 9 December 2026 on one Apple M3 Mac (macOS, Docker Desktop, arm64 Linux containers). One machine, one day, not a benchmark suite.

Binary: `ounce-core` v1.0.1 release build from `main` as of 9 Dec 09:34, just after PR #995. The same binary ran all three engines.

## What was measured

| Check | Result |
|---|---|
| Start `tests/linux-elf/bin/hello.elf` (17 guest instructions), median of 20 runs | interpreter 2.9 ms, Tier-3 2.8 ms, Tier-4 2.8 ms |
| Same ELF in `docker run --rm --platform linux/arm64 alpine`, 5 runs | 70 to 73 ms |
| Peak memory of that hello run (macOS `/usr/bin/time -l`) | interpreter 4.9 MiB, Tier-3 5.0 MiB, Tier-4 6.5 MiB |
| Peak memory of a program that really uses 256 MiB (`bigmem_fileio_seek_torture`, Tier-4) | 280 MiB |
| Peak memory of a 4.4M-instruction string-search program (`bwt_sw_bench`, Tier-4) | 25 MiB |

## What this says in plain words

- Starting a tiny program is about 25 times faster than starting a container (2.8 ms against about 72 ms).
- The 256 MiB default heap is not paid up front. A tiny program stays near 5 MiB. Memory grows with what the guest touches: the 256 MiB test peaked at 280 MiB.
- An older note that put ounce-core at about 125 ms and 280 MiB for a tiny program was not reproduced here.

## What this does not say

- It says nothing about long-running speed. The programs here run for a few milliseconds, so they cannot show whether ounce-core is slower than native on big jobs. The one speed data point in [LIMITS.md](../../LIMITS.md) still stands alone. Could not check here.
- Docker's time includes the container start (namespaces, filesystem layers), so this compares "run one tiny program", not "run a real pipeline".
- One Mac, one macOS version, one Docker Desktop. Not compared on Linux or Windows.
- `bwt_sw_bench` and `bigmem_fileio_seek_torture` are not in this repo. Their SHA-256 values are below so a rerun can confirm the same files.

## Rerun

```
cargo build --release --locked
B=target/release/ounce-core
E=tests/linux-elf/bin/hello.elf
for c in interpreter tier3 tier4; do /usr/bin/time -l $B run-elf $E --cpu=$c 2>&1 >/dev/null | grep "maximum resident"; done
docker run --rm --platform linux/arm64 -v "$PWD/tests/linux-elf/bin:/w:ro" alpine:latest /w/hello.elf
```

Tier-4 needs the native-jit build (`cargo build --release --locked --features native-jit`).

Files used (SHA-256):

- `tests/linux-elf/bin/hello.elf` `85a6693e0c8b52a260fbb4ba5f802fa5db46b02e7abd84d2a9b0590deba0dcc8`
- `bigmem_fileio_seek_torture.elf` `d8ed120a955174e79d45a1f7155c58c46ca2ce0e696e9372c18a740b1811f4d2`
- `bwt_sw_bench.elf` `a784c2dd39f44d33361fff8c5d51c6d2b3081f5b27d64de369e2b86f21de684d`
