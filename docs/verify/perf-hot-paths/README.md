# Repeating the CPU throughput measurements

The raw files for this page (programs, saved outputs, data) are in [ounce-artifacts `probes/perf-hot-paths/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/perf-hot-paths), with checksums.

The Switch homebrew corpus and its drivers (`scripts/benchmark_corpus.py`, `scripts/run_corpus_oracles.py`) were removed in #621, so the corpus timings in [RESULTS.md](RESULTS.md) are a record of past runs and cannot be repeated from this repository. What can still be repeated is the AArch64 Linux ELF driver below.

The ELF driver uses unchanged registered programs and verifies their existing
oracles on **every** run. It never regenerates expected stdout. It needs a
locally built ELF, does not download retail content, and preserves raw
observations in a new output directory. It fails on an oracle, engine, binary
identity, or guest instruction-count mismatch. An interrupted report has
`complete: false`.

Build release CLI executables on the baseline and candidate revisions using the
same toolchain and flags, copying the CLI outside `target` before switching
revisions. Do not mix debug and release builds. Run one cargo build at a time.

For the pinned library harnesses in `docs/verify/differential.json`, first build
and verify an AArch64 Linux ELF with an available static cross compiler:

```sh
python3 scripts/verify_linux_elf.py --harness coremark \
  --elf-cc 'zig cc -target aarch64-linux-musl' \
  --ounce /tmp/after-cli --engines interpreter tier3 --work /tmp/coremark-verify
python3 scripts/benchmark_linux_elf.py \
  --verification /tmp/coremark-verify/report.json \
  --baseline /tmp/before-cli --candidate /tmp/after-cli \
  --output /tmp/coremark-benchmark --repeats 9 --warmups 1
```

The ELF driver checks the verified ELF and host-reference hashes before running,
requires successful exit and the requested engine identity, compares stdout
byte for byte, and requires equal guest instruction counts. Each process runs
with `--deterministic`. Wall and child user+system CPU time both include CLI
startup and ELF loading. CPU time excludes descheduling, helping distinguish
code improvements from contention on a shared host; it is not a substitute for
wall time. The CoreMark port uses a fixed 25 iterations and zero guest timer
ticks for deterministic CRC output: these are guest instructions per second,
**not** an official CoreMark score. Its expected ten-second timing warning is
part of the unchanged host reference.

The driver alternates baseline and candidate (ABAB), retains every measured
sample, and reports paired speedup as `100 * (before_seconds / after_seconds - 1)`.
Warmups are retained but excluded from summaries. Medians and min/max are
observations, not confidence intervals or a universal performance guarantee.
Compare paired differences with their spread before claiming a wall-time win.
The Python CPU-time metrics require a Unix host (`resource.getrusage`).
