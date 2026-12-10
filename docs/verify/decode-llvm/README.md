# ounce-core decoder against LLVM

The raw files for this page (programs, saved outputs, data) are in [ounce-artifacts `probes/decode-llvm/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/decode-llvm), with checksums.

**Question:** the three engines share one instruction decoder, so their agreement does not show the decoder is right. Does a decoder written by someone else (LLVM, the compiler project's disassembler) agree with it?

**Answer on 200,000 random words (two seeds): LLVM never rejected a word ounce-core accepts, and the two disagree in one direction only.** LLVM decodes about a quarter more words than ounce-core does (40,260 against 32,044 in the first seed); those are instructions ounce-core does not implement yet.

| check (seed 20261206, 100,000 random 32-bit words) | words | share |
|---|---:|---:|
| both accept the word | 32,044 | 32.04% |
| both reject the word | 59,740 | 59.74% |
| ounce-core accepts, LLVM rejects | 0 | 0.00% |
| LLVM accepts, ounce-core rejects | 8,216 | 8.22% |

Seed 7 gives the same picture: 0 words that ounce-core accepts and LLVM rejects, 8,086 that only LLVM accepts. The full tables, including which LLVM mnemonics line up with each ounce-core instruction kind, are in [`summary-seed20261206-100000.md`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/decode-llvm/summary-seed20261206-100000.md) and [`summary-seed7-100000.md`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/decode-llvm/summary-seed7-100000.md).

## What the 8,216 words are

They are instructions newer or rarer than ounce-core's target, for example `ldtp`/`sttp` (unprivileged pair loads and stores), `stgp`/`addg`/`subg` (memory tagging), `cbne`/`cbgt` (the newer compare-register-and-branch), many SVE loads/stores such as `st1w`, `ld1w`, `ldff1h`, and `ldapur`/`stlur` forms. LLVM is run with every extension switched on, so this is a coverage gap in ounce-core (such a word stops the run as unimplemented), not a wrong answer.

## What the Apple M3 says about the same words (10 December 2026)

LLVM knows many chips, so "LLVM accepts it" does not mean the chip we copy has the instruction. So every one of the same 200,000 words was run on the Apple M3 itself (Linux in Docker), one word per process, and the chip's answer recorded: **refused** (it raised `SIGILL` at the word) or **ran** (anything else).

| question | answer |
|---|---|
| Words the M3 runs that ounce-core refuses | **No: 0 of 200,000** |
| Of the words LLVM accepts and ounce-core refuses (8,079 and 7,971 today; fewer than above because more SVE2 has landed since), how many does the M3 run? | **None** |
| Words ounce-core accepts that the M3 refuses, in the SVE space | 1,073 and 1,082. Expected: the M3 has no SVE; ounce-core implements it to match chips that do |
| Words ounce-core accepts that the M3 refuses, outside SVE | **209 and 230** |

The 439 non-SVE words over both seeds, as first measured:

| words | what they are |
|---:|---|
| 142 | a load pair with both targets the same register, such as `ldp x2, x2, [x1]` |
| 92 | a load or store pair that writes the address back over one of its own data registers |
| 24 | a single load that does the same, such as `ldr x1, [x1], #8` (one of them `ldraa`) |
| 82 | SM3 hashing instructions, which the M3 does not have. Kept on purpose: they match a Neoverse-N2 chip that has them ([`sm3-sm4-kat`](../sm3-sm4-kat/sm3_sm4_kat.c)) |
| 99 | system register reads and writes. Only the decoder was compared here; run one by one, ounce-core refuses all of them, as the M3 does (below) |

**One real difference, proven end to end:** three words of the load/store kinds above were put into a small program. The M3 kills it with exit 132 (`SIGILL`). ounce-core's interpreter and Tier-3 run past the word and exit 0 ([`overlap-results.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/decode-llvm/overlap-results.txt)). Compilers do not emit these forms, so no ordinary program should hit it. That was before the fix: the decoder now raises `SIGILL` for the load pair and writeback forms (the first three rows above), matching the M3 on 762 variants ([`overlap_chip.txt`](../../../src/cpu/overlap_chip.txt)). SM3 is unchanged. Arm leaves the load/store forms up to each chip, so another chip may run them.

**The 99 system register words, run one by one (10 December 2026): no difference.** Each was put in a program and run. The M3 kills all 99 with exit 132 (`SIGILL`), and so do ounce-core's interpreter, Tier-3 and Tier-4. Two control words (`nop` and a read of `TPIDR_EL0`) run in all four, so the program itself works ([`sysreg-results.txt`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/decode-llvm/sysreg-results.txt), program [`sysreg.S`](https://github.com/hffgzktbcc-blip/ounce-artifacts/blob/main/probes/decode-llvm/sysreg.S)). Only these 99 words and one chip; the macOS native engine was not tried.

Limits: one chip, 200,000 random words, not the whole 2^32 space. "Ran" means only that the chip decoded the word, not that ounce-core computes the same result. Tier-4 and the macOS native engine were not part of the three-word test.

Raw answers and summary tables: [`probes/decode-llvm/`](https://github.com/hffgzktbcc-blip/ounce-artifacts/tree/main/probes/decode-llvm) (`chip-m3-*`). Reproduce (any AArch64 Linux, or Docker on an Apple Silicon Mac):

```
cd tools/decode-oracle
cut -d' ' -f1 words.txt > list.txt        # words.txt from the --dump step below
cc -O2 -static chip_probe.c -o chip_probe  # on the AArch64 Linux side
./chip_probe < list.txt > chip.txt
python3 chip_compare.py words.txt chip.txt report.md   # needs llvm-objdump
```

## What this does and does not show

- **Does show:** on these words, whenever ounce-core accepts a word LLVM also accepts it, and the instruction names line up by eye (each ounce-core kind maps to the LLVM mnemonics you would expect: `Adr` is `adr`/`adrp`, `TestBranch` is `tbz`/`tbnz`, `LoadStorePair` is `stp`/`ldp`/`ldnp`/`stnp`, and so on). `Nop` lines up with `prfm`, `prfum` and `rprfm` on purpose: ounce-core treats prefetch as a no-op.
- **Does not show:** that register numbers, immediates or what the instruction does are right. Only accept versus reject and the instruction name are compared; the operand check is the separate [`decode-oracle`](../../../tools/decode-oracle) (Arm's ISA XML via `exarmo-aarch64`), and execution is checked against the Apple M3 elsewhere. The name comparison was read by a person, not enforced by a script, so a wrong name would be missed if it looked plausible.
- Random words are mostly unallocated space (about 60% rejected by both), so rare instruction kinds appear few times. 200,000 words is a sample, not the whole 2^32 space.
- LLVM here is Apple's build (`Apple LLVM 21.0.0`, Xcode toolchain) with `--mattr=+all`. One LLVM version, one machine. LLVM's `udf` is counted as "LLVM rejects".
- This is a second independent decoder, but it is still a regression and cross-check, not a proof of correctness.

## Reproduce

```
cd tools/decode-oracle && cargo build --release
./target/release/decode-oracle --sweep --seed 20261206 --count 100000 --dump words.txt
python3 llvm_compare.py words.txt summary.md      # needs clang and llvm-objdump (Xcode or LLVM)
```

`--dump` writes one `<hex word> <A|R> <instruction kind>` line per random word (A = ounce-core accepts, R = rejects); the same seed gives the same words. `cargo test` in `tools/decode-oracle` checks the dump's accept/reject rule on four known words. No CI job runs this check.
