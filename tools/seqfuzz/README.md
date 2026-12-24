# seqfuzz: instruction sequences against real hardware

Each seed gives one sequence of A64 words, wrapped in a static AArch64 Linux ELF that runs the words 400 times,
writes an 8-byte digest of the final state to stdout and exits. An AArch64 Linux host runs the ELF directly (the
reference), twice, and once more before reporting a mismatch; a seed whose reference runs differ is `could_not_check`; `ounce-core` runs the same file on
the interpreter, Tier-3 and Tier-4. A seed agrees when the reference and all three engines exit 0 with the same 8 bytes. Each agreeing seed then runs once more on Tier-4 without the words (the control, for the
native share); a crash or hang there is a Tier-4 mismatch. ([#1095](https://github.com/hffgzktbcc-blip/ounce-core/issues/1095) M2 to M4.)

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
| `--profile NAME` | `basic` | `basic`, `structured`, `stateful`, `vector`, `atomic` or `vector-fp`; see [What is covered](#what-is-covered) |
| `--minimise` | off | on a mismatch, replace units with `NOP` while the failure stays |
| `--reference-runner PATH` | none | on a host that is not AArch64 Linux, run the ELF under this program (for example `qemu-aarch64`); the output says `not hardware`. Ignored on AArch64 Linux |
| `--keep-dir DIR` | a temporary directory | where ELF files are written; only those of failed or unchecked seeds remain |

Each child run is limited to 30 seconds; on a timeout its whole process group is killed, including what a
`--reference-runner` wrapper started. Because of that group, Ctrl-C on `seqfuzz` does not reach a running child. Of a
child's output, the first 64 KiB of stdout and the last 64 KiB of stderr are kept.

The words depend only on the profile, the seed and `--len`, so a failing seed replays with the arguments on its
`replay:` line: `--profile P --seed S --count 1 --len L`.

With `--minimise`, a seed whose engine differs from the reference is shrunk. The unit (see below) is the smallest
thing replaced, and lengths and branch targets do not change. A candidate counts only if the reference still writes a
digest and the same engine still differs and ends with the same status. The result is printed as `.inst` words with
both digests and the path of `min-S.elf`. If the failure does not happen again, the output says `not reproducible`.
Either way the exit status stays 1. Only the first differing engine is minimised, and a mismatch on the control ELF
is not. Minimising stops after 150 seconds over the whole run (a candidate already running finishes), and the output
says so.

Exit status: 1 on any mismatch, or if Tier-4 compiled none of the generated words; otherwise 2 if anything could not
be checked (including: no AArch64 host and no `--reference-runner`); otherwise 0. The last lines give the counts and
the share of the generated words' instructions that Tier-4 ran as native code, counted over agreeing seeds only.
Once the arguments are accepted, the very last line, also after an early stop, is for scripts:
`RESULT profile=P seed=S count=N len=L agree=A mismatch=M unchecked=U tier4_native=X/Y exit=E`.

QEMU without the fix for [QEMU issue 2419](https://gitlab.com/qemu-project/qemu/-/issues/2419) (Ubuntu's
`qemu-aarch64` 8.2.2 lacks it) reads a negative `LDAPUR` or `STLUR` offset as unsigned, so `atomic` seeds that have one
can mismatch under it although the engines follow the architecture.

An AArch64 build run under user-mode QEMU (for example an arm64 container on an x86 host) cannot tell, and labels
QEMU as hardware, so such a run is not a hardware result. If `/tmp` is mounted `noexec`, pass `--keep-dir` with a
directory on an executable filesystem.

The [`seqfuzz` workflow](../../.github/workflows/seqfuzz.yml) runs it on GitHub's `ubuntu-24.04-arm` runner and
prints that chip's `CPU part`.
The [nightly workflow](../../.github/workflows/nightly-seqfuzz.yml) runs every profile on fresh seeds there; see
[docs/verify/seqfuzz](../../docs/verify/seqfuzz/README.md).

## What is covered

The profiles are frozen, so an old seed replays the same words.

`basic`, one word per unit:

- `ADD`/`ADDS`/`SUB`/`SUBS` (shifted register; `LSL`, `LSR`, `ASR`)
- `AND`/`ORR`/`EOR`/`ANDS` (shifted register)
- `ADC`/`ADCS`/`SBC`/`SBCS`, `MADD`/`MSUB`, `SMULH`/`UMULH`
- `CSEL`/`CSINC`, `CCMP` (register)
- `RBIT`, `REV16`, `REV32`/`REV`, `CLZ`
- `UDIV`/`SDIV`, `LSLV`/`LSRV`/`ASRV`/`RORV`
- `B.cond`, `CBZ`, `CBNZ`: forward only, at most 8 words
- `LDR`/`STR` of `B`, `H`, `W`, `X` (unsigned offset, 0 to 56 bytes from three fixed bases in a 256-byte scratch area)
- `FADD`, `FSUB`, `FMUL`, `FDIV` (scalar double)

`structured` draws units, which no branch from outside enters in the middle:

- Every `basic` word except the branches.
- Immediate `ADD`/`ADDS`/`SUB`/`SUBS`, `AND`/`ORR`/`EOR`/`ANDS`, `MOVZ`/`MOVN`/`MOVK`, `SBFM`/`BFM`/`UBFM`, `EXTR`,
  `CCMP`.
- Forward `B.cond`, `CBZ`/`CBNZ`, `TBZ`/`TBNZ` to the start of one of the next 8 units, or to the end.
- A counted loop: 2 to 6 passes over 1 to 4 `basic` non-branch words (`SUBS`, `B.NE`).
- A call: `BL` or `ADR` + `BLR` to 1 to 3 such words and a `RET`, with `x30` saved in `x17`.
- `STP` with pre-index on SP, 1 to 3 such words, `LDP` with post-index of the same 16 bytes.
- `LDP`/`STP` (`W`, `X`) and `LDPSW` with a signed offset; `LDR`/`STR` `X` with a register offset
  (`x16` masked to 0..7, `LSL #3`); `LDR`/`STR` of `B`, `H`, `W`, `X` with pre- or post-index through `x17`, whose
  new value is then folded into a register. All stay in the 256 scratch bytes.

`stateful` draws every `structured` unit kind (with the same limits) and these:

- Exclusives at offset 0 from `x0`, `x1` or `x2`, with an ordinary store never inside a pair:
  - a retry loop `LDXR`/`LDAXR` (`B`, `H`, `W`, `X`), one `ADD`/`SUB`/`AND`/`ORR`/`EOR` (shifted register) word,
    `STXR`/`STLXR w16`, `CBNZ`; and the same with `LDXP`/`LDAXP` and `STXP`/`STLXP` (`W`, `X`);
  - a compare-and-swap (`LDAXR`, `CMP`, `B.NE`, `STLXR w16`, `CBNZ`), half of them after an `LDR` of the current value;
  - a store-exclusive that must fail, after `CLREX` or after a retry loop's store, whose status 1 is in the digest.

  Hardware may fail any store-exclusive spuriously, so a retry status (`w16`) is never in the digest, and a loop's
  body reads only the loaded values and registers the loop does not write, and sets no flags.
- `MSR FPCR` to each of the 16 `RMode`, `FZ` and `DN` combinations. Every pass starts at 0 and puts the `FPCR` it
  ends with in the digest.
- Scalar `S` and `D` `FADD`, `FSUB`, `FMUL`, `FDIV`, `FSQRT`, `FMADD`, `FMSUB`, `FNMADD`, `FNMSUB`, `FCMP` (register
  and zero), `FCSEL`, `FCVT` between them, `FRINTI`, `SCVTF` and `FCVTZS` (`W` and `X`).
- `d0` to `d7` can also start as `S` or `D` subnormal and normal limits, 1.0, a signalling NaN, a quiet NaN with a
  payload or the `S` infinity.
- Exception flags, on odd seeds only: each pass clears `FPSR` and puts `QC`, `IDC`, `IXC`, `UFC`, `OFC`, `DZC` and
  `IOC` in the digest. Once a guest touches `FPSR`, Tier-4 leaves FP to the interpreter, so even seeds do not touch it
  inside the loop (only `QC`, at exit). One seed cannot test both.

`vector` draws these units ([#1089](https://github.com/hffgzktbcc-blip/ounce-core/issues/1089)), so that vector words are
compared with a chip before Tier-4 compiles them:

- `basic` non-branch words and `structured`'s forward branches, about a quarter of the units, so that Tier-4 has
  integer code to compile whatever it does with the rest.
- Integer three same, in every lane size and length each defines: `ADD`, `SUB`, `ADDP`, the logical and select forms,
  the compares, min and max (also pairwise), halving, saturating and rounding add, subtract and register shifts,
  absolute difference, `MUL`, `MLA`, `MLS`, `PMUL`, `SQDMULH`, `SQRDMULH`, `SQRDMLAH` and `SQRDMLSH`.
- Integer two-register miscellaneous: compares with zero, `ABS`, `NEG`, `SQABS`, `SQNEG`, `SUQADD`, `USQADD`, `CNT`,
  `NOT`, `RBIT`, `CLS`, `CLZ`, `REV16`, `REV32`, `REV64`, `XTN`, `SHLL`, `URECPE`, `URSQRTE`.
- `DUP` (element, scalar and general, also from `XZR`), `EXT`, `SHRN` and `USHLL` (with their `2` forms) by every shift.
- `LDR`/`STR` of `B`, `H`, `S`, `D`, `Q` with an unsigned offset (the whole 12-bit range), `LDUR`/`STUR`, pre- and
  post-index, and a register offset (`LSL`, `UXTW`, `SXTW`, `SXTX`, shifted or not; negative indexes too, junk above a
  `W` index, and `XZR` as the index).
- `LDP`/`STP` of `S`, `D`, `Q` with a signed offset, pre- and post-index, and `LDNP`/`STNP`.

The accesses stay in the 256 scratch bytes, aligned or not. Their base is `x0`, `x1`, `x2`, or `x17` or SP, which the
unit first sets for the access (SP to a multiple of 16 in those bytes; `x17` below them when the offset is large) and
afterwards folds into a register. A load pair names two registers. Each pass sets all of `v0` to `v31`, a quarter of the
halves to lane limits and small shift amounts, and its digest takes both halves of each, `x3` to `x15`, `NZCV` and the
scratch bytes; it multiplies after each value, so that equal differences in two places do not cancel. Odd seeds compare
the `FPSR` flags, as in `stateful`; `QC` is in every final digest.

`SQRDMLAH` and `SQRDMLSH` need FEAT_RDM (Armv8.1). On a chip without it, a seed that has one is `could_not_check`.

`atomic` draws these units ([#1089](https://github.com/hffgzktbcc-blip/ounce-core/issues/1089)), so that atomic and
ordered accesses are compared with a chip before Tier-4 compiles them:

- `basic` non-branch words and `structured`'s forward branches, about a quarter of the units, so that Tier-4 has
  integer code to compile whatever it does with the rest.
- `LDADD`, `LDCLR`, `LDEOR`, `LDSET`, `LDSMAX`, `LDSMIN`, `LDUMAX`, `LDUMIN` and `SWP` of `B`, `H`, `W`, `X`, with
  every acquire and release bit, also with `XZR` as the operand or the destination (the `ST<op>` forms).
- `CAS` (`B`, `H`, `W`, `X`) and `CASP` (`W` and `X` pairs), with every acquire and release bit. Three in four first
  load what they compare with and leave it as it is (the store happens), put junk above the element (it still does) or
  flip one bit (it does not); an `X` has no room for junk.
- `LDAR`, `STLR`, `LDLAR`, `STLLR` and `LDAPR` of `B`, `H`, `W`, `X`; `LDAPUR`, `STLUR` and the signed `LDAPURSB`,
  `LDAPURSH` and `LDAPURSW` with any offset.

Every access stays in the 256 scratch bytes and inside one aligned 16-byte block, aligned or not. Its base is `x0`,
`x1`, `x2`, or `x17`, SP or one of `x3` to `x15` that the unit first points there (SP at a multiple of 16); `x17` and
SP are afterwards folded into a register. A base in `x3` to `x15` can also be a data register of the same instruction.
Each pass sets `d0` to `d7`, `x3` to `x15` and every scratch word, a quarter of the integer values to element limits,
and its digest takes those registers, `NZCV` and the scratch bytes, multiplying after each value. Only `QC` of `FPSR`
is compared.

These need FEAT_LSE and FEAT_LOR (Armv8.1) and FEAT_LRCPC (Armv8.3); `LDAPUR` and `STLUR` need FEAT_LRCPC2, and a
misaligned access needs FEAT_LSE2 (both Armv8.4). On a chip without one, a seed that needs it is `could_not_check`.

`vector-fp` draws these units ([#1089](https://github.com/hffgzktbcc-blip/ounce-core/issues/1089)), so that vector
floating point is compared with a chip before Tier-4 compiles it:

- `basic` non-branch words and `structured`'s forward branches, about a quarter of the units, so that Tier-4 has
  integer code to compile whatever it does with the rest.
- `FADD`, `FSUB`, `FMUL`, `FDIV`, `FMLA` and `FMLS` (three same) on `.2S`, `.4S` and `.2D`.
- `FMUL`, `FMLA` and `FMLS` by element on `.2S`, `.4S` and `.2D` and scalar `S` and `D`, with every index and any of
  the 32 registers as the element.
- About one unit in 46 (special units that do not fit are replaced) sets three registers and then runs one of those words on them, so that each lane it computes
  is `inf * 0` (both ways round, any signs, mostly with a quiet-NaN addend for `FMLA` and `FMLS`) or has two or three
  NaN operands (signalling or quiet, any sign and payload). These values are the same in every pass.

One destination in four is also a source. Each pass sets all of `v0` to `v31`: a quarter of the halves to edge values
(signed zeros, infinities, ±1, 1 + an ulp, the subnormal and normal limits, signalling and quiet NaNs of both signs
with different payloads, as two `S` lanes or one `D`), a half to numbers whose sign and fraction change every pass,
with exponents near the bias or near half or three halves of it, and a quarter to any bits. The digest and the `FPSR`
flags on odd seeds are as in `vector`; only those even seeds can test compiled FP. `FPCR` stays 0.

W and X forms are used where both exist. Some starting registers hold edge values (0, 1, all ones, the sign bit; for
`d0` to `d7`, the zeros, infinity and a quiet NaN).

## What is not covered

- Exclusives in `basic` and `structured`. In `stateful`: a status register that overlaps the data or the base, and a
  store-exclusive whose size or address differs from its load-exclusive (both unpredictable); an ordinary store
  between the two (the result depends on the chip).
- LSE atomics, and acquire or release accesses other than exclusives, outside `atomic`.
- In `atomic`: faulting accesses (one that crosses a 16-byte block, or one to a page that cannot be written); the
  ordering the acquire and release bits ask for, which one thread cannot see; barriers; exclusives; FEAT_LSE128,
  FEAT_LRCPC3 and `RCW` words.
- `FPCR` other than 0 in `basic` and `structured`. In `stateful`: the trap enables, `FIZ`, `AH` and `NEP` (optional
  per chip), `AHP` and `FZ16` (there are no half-precision words).
- `FPSR` exception flags, except on odd `stateful`, `vector` and `vector-fp` seeds; elsewhere only `QC` is in the
  digest.
- Vector instructions outside `vector` and `vector-fp`. `basic` and `structured` have scalar `D` arithmetic only.
- In `vector`: vector floating point and conversions; `MOVI`, `INS`, `UMOV`, `SMOV`, `TBL`, the permutes; shifts by
  immediate other than `SHRN` and `USHLL`; widening, narrowing (but `XTN`), across-lanes, by-element and crypto
  arithmetic; `LD1`/`ST1` and the other structure loads and stores; a load pair into one register (unpredictable);
  faulting accesses.
- In `vector-fp`: the other vector floating point (`FMULX`, `FABD`, the pairwise forms, the reciprocal steps, compares,
  `FMAX`/`FMIN`, two-register and across-lanes operations, conversions, `FMLAL`/`FMLSL`); `FPCR` other than 0; vector
  loads and stores. The flags of a pass are ORed together, so a flag one lane misses is hidden when another word of
  the pass raises it.
- Half precision (no FP16) and SVE.
- Backward branches other than the outer 400-pass loop, the counted loop and `stateful`'s retry loops. Loops and calls do
  not nest, and their bodies are straight-line.
- Indirect branches other than `structured`'s `BLR` and `RET`.
- Signed single-register loads (`LDRSB`, `LDRSH`, `LDRSW`), and any use of the SP value the kernel set.
- Every other instruction and addressing form not listed above.

The comparison is of one 8-byte digest at exit, not of the state after each instruction.
