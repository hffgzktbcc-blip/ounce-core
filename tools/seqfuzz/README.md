# seqfuzz: instruction sequences against real hardware

Each seed gives one sequence of A64 words, wrapped in a static AArch64 Linux ELF that runs the words 400 times,
writes an 8-byte digest of the final state to stdout and exits. An AArch64 Linux host runs the ELF directly (the
reference); `ounce-core` runs the same file on the interpreter, Tier-3 and Tier-4. A seed agrees when all four exit 0
with the same 8 bytes. Each agreeing seed then runs once more on Tier-4 without the words (the control, for the
native share); a crash or hang there is a Tier-4 mismatch. ([#1095](https://github.com/hffgzktbcc-blip/ounce-core/issues/1095) M2.)

A match says these words, with these starting values, left the same digest on that chip. It says nothing about other
words or other chips.

## Run it

On AArch64 Linux, from the repository root:

```
cargo build --release --locked --features native-jit
cargo run --release --locked --manifest-path tools/seqfuzz/Cargo.toml -- \
  --ounce target/release/ounce-core --seed 1 --count 100
```

| Flag | Default | Meaning |
| :--- | :--- | :--- |
| `--ounce PATH` | required | `ounce-core` binary, built with `--features native-jit` |
| `--seed N` | 1 | first seed |
| `--count N` | 100 | number of seeds (`N`, `N+1`, ...) |
| `--len N` | 48 | words per sequence, 1 to 614 |
| `--reference-runner PATH` | none | on a host that is not AArch64 Linux, run the ELF under this program (for example `qemu-aarch64`); the output says `not hardware`. Ignored on AArch64 Linux |
| `--keep-dir DIR` | a temporary directory | where ELF files are written; only those of failed or unchecked seeds remain |

Each child run is limited to 30 seconds; on a timeout its whole process group is killed, including what a
`--reference-runner` wrapper started. Because of that group, Ctrl-C on `seqfuzz` does not reach a running child. Of a
child's output, the first 64 KiB of stdout and the last 64 KiB of stderr are kept.

The words depend only on the seed and `--len`, so a failing seed replays with `--seed S --count 1` and the same
`--len`.

Exit status: 1 on any mismatch, or if Tier-4 compiled none of the generated words; otherwise 2 if anything could not
be checked (including: no AArch64 host and no `--reference-runner`); otherwise 0. The last lines give the counts and
the share of the generated words' instructions that Tier-4 ran as native code, counted over agreeing seeds only.

An AArch64 build run under user-mode QEMU (for example an arm64 container on an x86 host) cannot tell, and labels
QEMU as hardware, so such a run is not a hardware result. If `/tmp` is mounted `noexec`, pass `--keep-dir` with a
directory on an executable filesystem.

The [`seqfuzz` workflow](../../.github/workflows/seqfuzz.yml) runs it on GitHub's `ubuntu-24.04-arm` runner and
prints that chip's `CPU part`.

## What is covered

- `ADD`/`ADDS`/`SUB`/`SUBS` (shifted register; `LSL`, `LSR`, `ASR`)
- `AND`/`ORR`/`EOR`/`ANDS` (shifted register)
- `ADC`/`ADCS`/`SBC`/`SBCS`, `MADD`/`MSUB`, `SMULH`/`UMULH`
- `CSEL`/`CSINC`, `CCMP` (register)
- `RBIT`, `REV16`, `REV32`/`REV`, `CLZ`
- `UDIV`/`SDIV`, `LSLV`/`LSRV`/`ASRV`/`RORV`
- `B.cond`, `CBZ`, `CBNZ`: forward only, at most 8 words
- `LDR`/`STR` of `B`, `H`, `W`, `X` (unsigned offset, 0 to 56 bytes from three fixed bases in a 256-byte scratch area)
- `FADD`, `FSUB`, `FMUL`, `FDIV` (scalar double)

W and X forms are used where both exist. Some starting registers hold edge values (0, 1, all ones, the sign bit; for
`d0` to `d7`, the zeros, infinity and a quiet NaN).

## What is not covered

- Exclusives (`LDXR`/`STXR` and the rest) and atomics.
- `FPCR` other than 0.
- `FPSR` exception flags; only `QC` is in the digest.
- Vector instructions beyond scalar `D` arithmetic (no SIMD, no SVE).
- Backward branches other than the outer 400-pass loop.
- Every other instruction and addressing form not listed above.

The comparison is of one 8-byte digest at exit, not of the state after each instruction, and a failing sequence is not
minimised automatically.
