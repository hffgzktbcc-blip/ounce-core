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
